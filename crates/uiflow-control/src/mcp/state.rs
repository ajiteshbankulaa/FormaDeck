//! Shared control-plane state exposed to MCP tools, resources, and the local
//! API. Agents never receive a mutation path to the org policy or to
//! escalation resolutions: those stay behind `SignedPolicyEvaluator::install`
//! and [`crate::escalation::EscalationBroker::resolve`] (local trusted API).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::watch;
use uiflow_core::{AvatarState, CoreError, CoreResult};

use crate::audit::AuditService;
use crate::escalation::{EscalationBroker, EscalationDispatcher};
use crate::events::EventBus;
use crate::mcp::leases::PathLeaseManager;
use crate::mcp::skills::SkillRegistry;
use crate::mcp::swarm::SwarmRegistry;
use crate::policy::SignedPolicyEvaluator;
use crate::util::{now_rfc3339, HttpPoster};

/// Visual state requested by an agent for the companion overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualSignal {
    pub agent_id: String,
    pub state: AvatarState,
    pub label: Option<String>,
    pub updated_at_rfc3339: String,
}

/// Current visual signal plus a watch channel for overlay subscribers.
#[derive(Debug)]
pub struct VisualSignalState {
    current: Mutex<Option<VisualSignal>>,
    tx: watch::Sender<Option<VisualSignal>>,
}

impl Default for VisualSignalState {
    fn default() -> Self {
        Self::new()
    }
}

impl VisualSignalState {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel::<Option<VisualSignal>>(None);
        Self {
            current: Mutex::new(None),
            tx,
        }
    }

    /// Store and broadcast a new visual signal.
    pub fn set(&self, signal: VisualSignal) -> CoreResult<()> {
        let mut guard = self
            .current
            .lock()
            .map_err(|_| CoreError::Internal("visual signal mutex poisoned".into()))?;
        *guard = Some(signal.clone());
        let _ = self.tx.send(Some(signal));
        Ok(())
    }

    pub fn current(&self) -> Option<VisualSignal> {
        self.current
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<VisualSignal>> {
        self.tx.subscribe()
    }
}

/// Shared control-plane state.
pub struct ControlPlane {
    pub workspace_root: PathBuf,
    pub evaluator: SignedPolicyEvaluator,
    pub audit: AuditService,
    pub broker: EscalationBroker,
    /// Policy-channel escalation routing (signed webhooks + local broker).
    pub dispatcher: EscalationDispatcher,
    pub swarm: SwarmRegistry,
    pub leases: PathLeaseManager,
    pub skills: SkillRegistry,
    pub visual: VisualSignalState,
    pub event_bus: EventBus,
    pub started_at_rfc3339: String,
}

impl ControlPlane {
    /// Compose a control plane from explicit policy, audit, and broker parts.
    pub fn new(
        workspace_root: impl Into<PathBuf>,
        evaluator: SignedPolicyEvaluator,
        audit: AuditService,
        broker: EscalationBroker,
    ) -> Self {
        let dispatcher = EscalationDispatcher::new(broker.clone());
        Self {
            workspace_root: workspace_root.into(),
            evaluator,
            audit,
            broker,
            dispatcher,
            swarm: SwarmRegistry::new(),
            leases: PathLeaseManager::new(),
            skills: SkillRegistry::new(),
            visual: VisualSignalState::new(),
            event_bus: EventBus::default(),
            started_at_rfc3339: now_rfc3339(),
        }
    }

    /// Inject a TLS-capable HTTP poster for signed policy webhook channels.
    pub fn with_webhook_poster(mut self, poster: Arc<dyn HttpPoster>) -> Self {
        self.dispatcher = self.dispatcher.with_poster(poster);
        self
    }

    /// Override the HTTP timeout used when delivering escalation webhooks.
    pub fn with_webhook_timeout(mut self, timeout: Duration) -> Self {
        self.dispatcher = self.dispatcher.with_http_timeout(timeout);
        self
    }

    /// OSS standalone defaults: OSS policy fallback (L1/L2 allow, L3 escalate),
    /// in-memory audit sink, fresh escalation broker.
    pub fn local_default(workspace_root: impl Into<PathBuf>) -> Self {
        Self::new(
            workspace_root,
            SignedPolicyEvaluator::default(),
            AuditService::default(),
            EscalationBroker::new(),
        )
    }

    /// Current working directory, or `.` if unavailable.
    pub fn default_workspace_root() -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    /// Compact policy summary for `uiflow://workspace/context`.
    pub fn policy_summary(&self) -> Value {
        match self.evaluator.active_policy() {
            Some(policy) => json!({
                "active": true,
                "verified": true,
                "policy_id": policy.policy_id,
                "org_id": policy.org_id,
                "version": policy.version,
                "expires_at": policy.expires_at,
                "hootl_mode": policy.autonomy_ceiling.hootl_mode,
                "max_capability_tier": policy.autonomy_ceiling.max_capability_tier
            }),
            None => match self.evaluator.rejection_reason() {
                Some(reason) => json!({
                    "active": false,
                    "verified": false,
                    "rejected": true,
                    "reason": reason,
                    "fallback": "deny_all"
                }),
                None => json!({
                    "active": false,
                    "verified": false,
                    "rejected": false,
                    "fallback": "oss_default"
                }),
            },
        }
    }

    /// Read-only view of the active policy for `uiflow://policy/active`.
    pub fn active_policy_view(&self) -> Value {
        match self.evaluator.active_policy() {
            Some(policy) => json!({
                "active": true,
                "verified": true,
                "read_only": true,
                "agents_can_modify": false,
                "policy": policy,
                "summary": self.policy_summary()
            }),
            None => json!({
                "active": false,
                "verified": false,
                "rejected": self.evaluator.rejection_reason().is_some(),
                "reason": self.evaluator.rejection_reason(),
                "read_only": true,
                "agents_can_modify": false,
                "summary": self.policy_summary()
            }),
        }
    }

    /// Async workspace context resource payload.
    pub async fn workspace_context(&self) -> Value {
        let topology = self.swarm.topology();
        let latest_hash = self
            .audit
            .latest_hash()
            .await
            .unwrap_or_else(|_| "unavailable".to_string());
        json!({
            "workspace_root": self.workspace_root.display().to_string(),
            "server_time_rfc3339": now_rfc3339(),
            "started_at_rfc3339": self.started_at_rfc3339,
            "schema_version": uiflow_core::SCHEMA_VERSION_V1,
            "control_plane": "uiflow-control",
            "policy": self.policy_summary(),
            "swarm": {
                "total": topology.total,
                "alive": topology.alive
            },
            "active_leases": self.leases.active_leases().len(),
            "skills_equipped": self.skills.list().len(),
            "visual_signal": self.visual.current(),
            "audit": {
                "latest_hash": latest_hash
            }
        })
    }
}
