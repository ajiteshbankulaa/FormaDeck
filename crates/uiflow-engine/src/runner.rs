//! Async workflow runner: applies L1/L2 auto-actions, produces HOOTL escalation
//! requests, and blocks unapproved L3 shims.
//!
//! The runner never spawns processes. Approved L3 shims are reported in
//! [`DispatchReport::approved_shims`] together with their SHA-256 digest so the host
//! application can execute them under its own sandbox. Unapproved L3 shims are
//! blocked and counted in [`DispatchReport::blocked_l3`].

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::sync::Mutex as AsyncMutex;
use uiflow_core::{
    CapabilityTier, CoreError, CoreResult, EscalationRequest, Event, PolicyDecision, PolicyEffect,
    PolicyEvaluator, WorkflowAction, WorkflowManifest,
};

use crate::rules::RuleEngine;
use crate::skills::TrustStore;
use crate::state::WorkspaceState;
use crate::util::now_unix_millis;
use crate::workflows::{interpolate_template, validate_workflow};

/// Default timeout attached to HOOTL escalation requests (seconds).
pub const DEFAULT_ESCALATION_TIMEOUT_SECS: u64 = 300;

/// Notification raised by a `notify` action (after template interpolation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub rule_id: Option<String>,
    pub title: String,
    pub message: String,
}

/// An L3 shim that passed trust + policy checks and is ready for host execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedShim {
    pub rule_id: Option<String>,
    pub shim_id: String,
    /// SHA-256 digest of the approved command specification.
    pub digest: String,
}

/// Result of executing (or refusing) one workflow action.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionDisposition {
    /// L1/L2 action applied to the workspace state or recorded in the report.
    AutoApplied,
    /// HOOTL escalation request created; no state change was applied.
    EscalationRequested(EscalationRequest),
    /// Trusted L3 shim handed to the host application for controlled execution.
    ShimApproved { shim_id: String, digest: String },
    /// Action was blocked (policy, tier ceiling, or missing/revoked L3 trust).
    Blocked { reason: String },
    /// Action could not be evaluated (for example a missing template payload path).
    Failed { reason: String },
}

/// Outcome record for one action attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcome {
    /// Rule that triggered the action, or `None` for actions queued by a mode switch.
    pub rule_id: Option<String>,
    pub action: WorkflowAction,
    pub tier: CapabilityTier,
    pub disposition: ActionDisposition,
}

/// Full report for one dispatched event.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DispatchReport {
    pub workflow_id: String,
    pub event_id: String,
    pub matched_rules: Vec<String>,
    pub outcomes: Vec<ActionOutcome>,
    pub notifications: Vec<Notification>,
    pub escalations: Vec<EscalationRequest>,
    pub approved_shims: Vec<ApprovedShim>,
    /// Number of L3 shim actions that were blocked by tier or trust checks.
    pub blocked_l3: usize,
    /// Workspace state after all actions were applied.
    pub state: WorkspaceState,
}

impl DispatchReport {
    /// Count of dispositions that were applied automatically.
    pub fn actions_executed(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| matches!(outcome.disposition, ActionDisposition::AutoApplied))
            .count()
    }

    pub fn has_blocked_l3(&self) -> bool {
        self.blocked_l3 > 0
    }
}

struct PendingAction {
    rule_id: Option<String>,
    action: WorkflowAction,
    tier: CapabilityTier,
}

struct EscalationDraft {
    rule_id: Option<String>,
    action: String,
    tier: CapabilityTier,
    reason: String,
    extra: BTreeMap<String, Value>,
}

struct DispatchContext<'a> {
    manifest: &'a WorkflowManifest,
    event: &'a Event,
    state: WorkspaceState,
    queue: VecDeque<PendingAction>,
    report: DispatchReport,
    escalation_seq: u64,
}

impl DispatchContext<'_> {
    fn request(&mut self, draft: EscalationDraft) -> EscalationRequest {
        let seq = self.escalation_seq;
        self.escalation_seq += 1;
        let rule_part = draft.rule_id.clone().unwrap_or_else(|| "mode".to_string());
        let mut metadata = BTreeMap::new();
        metadata.insert("workflow_id".to_string(), json!(self.manifest.id));
        metadata.insert("event_id".to_string(), json!(self.event.id));
        metadata.insert("event_kind".to_string(), json!(self.event.kind));
        if let Some(rule_id) = &draft.rule_id {
            metadata.insert("rule_id".to_string(), json!(rule_id));
        }
        metadata.extend(draft.extra);
        EscalationRequest {
            request_id: format!(
                "esc-{}-{}-{rule_part}-{seq}",
                self.manifest.id, self.event.id
            ),
            action: draft.action,
            target: format!("workflow:{}", self.manifest.id),
            capability_tier: draft.tier,
            severity: self.event.severity,
            reason: draft.reason,
            metadata,
            timeout_secs: DEFAULT_ESCALATION_TIMEOUT_SECS,
        }
    }

    fn push_outcome(
        &mut self,
        rule_id: Option<String>,
        action: WorkflowAction,
        tier: CapabilityTier,
        disposition: ActionDisposition,
    ) {
        self.report.outcomes.push(ActionOutcome {
            rule_id,
            action,
            tier,
            disposition,
        });
    }
}

/// Async event -> action runner over a [`WorkflowManifest`].
pub struct WorkflowRunner {
    state: Mutex<WorkspaceState>,
    dispatch_gate: AsyncMutex<()>,
    rules: RuleEngine,
    trust: Option<TrustStore>,
    policy: Option<Arc<dyn PolicyEvaluator>>,
}

impl fmt::Debug for WorkflowRunner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkflowRunner")
            .field("state", &self.snapshot_state().ok())
            .field("has_trust_store", &self.trust.is_some())
            .field("has_policy", &self.policy.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for WorkflowRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkflowRunner {
    /// Create a runner with default state, no policy gate, and no L3 trust store.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(WorkspaceState::default()),
            dispatch_gate: AsyncMutex::new(()),
            rules: RuleEngine::new(),
            trust: None,
            policy: None,
        }
    }

    /// Attach an L3 shim trust store (required before any `run_shim` can be approved).
    pub fn with_trust_store(mut self, trust: TrustStore) -> Self {
        self.trust = Some(trust);
        self
    }

    /// Attach a policy evaluator (`uiflow-control` or `OssDefaultPolicyEvaluator`).
    pub fn with_policy(mut self, policy: Arc<dyn PolicyEvaluator>) -> Self {
        self.policy = Some(policy);
        self
    }

    /// Start from an existing workspace state.
    pub fn with_state(mut self, state: WorkspaceState) -> Self {
        self.state = Mutex::new(state);
        self
    }

    /// Snapshot the current workspace state.
    pub fn snapshot_state(&self) -> CoreResult<WorkspaceState> {
        self.state
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| CoreError::Internal("runner state mutex poisoned".into()))
    }

    /// Overwrite the current workspace state.
    pub fn restore_state(&self, state: WorkspaceState) -> CoreResult<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| CoreError::Internal("runner state mutex poisoned".into()))?;
        *guard = state;
        Ok(())
    }

    /// Access the cooldown-aware rule engine.
    pub fn rule_engine(&self) -> &RuleEngine {
        &self.rules
    }

    /// Dispatch `event` against `manifest` and return the number of auto-applied
    /// actions. For escalations, blocked shims, and full outcome details use
    /// [`WorkflowRunner::dispatch_detailed`].
    pub async fn dispatch(&self, manifest: &WorkflowManifest, event: &Event) -> CoreResult<usize> {
        let report = self.dispatch_detailed(manifest, event).await?;
        Ok(report.actions_executed())
    }

    /// Dispatch `event` using the current wall clock and return the full report.
    pub async fn dispatch_detailed(
        &self,
        manifest: &WorkflowManifest,
        event: &Event,
    ) -> CoreResult<DispatchReport> {
        self.dispatch_at(manifest, event, now_unix_millis()).await
    }

    /// Dispatch `event` at a caller-supplied timestamp (milliseconds since the Unix
    /// epoch) for deterministic cooldown behavior.
    pub async fn dispatch_at(
        &self,
        manifest: &WorkflowManifest,
        event: &Event,
        now_ms: u64,
    ) -> CoreResult<DispatchReport> {
        validate_workflow(manifest)?;
        let _gate = self.dispatch_gate.lock().await;
        let initial_state = self.snapshot_state()?;
        let matched = self.rules.take_matching(manifest, event, now_ms)?;

        let mut ctx = DispatchContext {
            manifest,
            event,
            state: initial_state.clone(),
            queue: VecDeque::new(),
            report: DispatchReport {
                workflow_id: manifest.id.clone(),
                event_id: event.id.clone(),
                matched_rules: matched.iter().map(|m| m.rule_id.clone()).collect(),
                state: initial_state,
                ..DispatchReport::default()
            },
            escalation_seq: 0,
        };

        for rule_match in matched {
            // `requires_tier` is the rule-level tier gate (validated against the
            // manifest ceiling); each action is gated by its own capability tier so
            // L1/L2 actions in an L3 rule still auto-apply.
            if rule_match.requires_tier > manifest.capability_tier {
                continue;
            }
            for action in rule_match.actions {
                let tier = inherent_tier(&action);
                ctx.queue.push_back(PendingAction {
                    rule_id: Some(rule_match.rule_id.clone()),
                    action,
                    tier,
                });
            }
        }

        while let Some(pending) = ctx.queue.pop_front() {
            self.run_action(&mut ctx, pending).await?;
        }

        ctx.report.state = ctx.state.clone();
        let mut guard = self
            .state
            .lock()
            .map_err(|_| CoreError::Internal("runner state mutex poisoned".into()))?;
        *guard = ctx.state;
        Ok(ctx.report)
    }

    async fn evaluate_policy(
        &self,
        action: &str,
        manifest: &WorkflowManifest,
        tier: CapabilityTier,
    ) -> CoreResult<Option<PolicyDecision>> {
        let Some(policy) = &self.policy else {
            return Ok(None);
        };
        let target = format!("workflow:{}", manifest.id);
        policy.evaluate(action, &target, tier).await.map(Some)
    }

    async fn run_action(
        &self,
        ctx: &mut DispatchContext<'_>,
        pending: PendingAction,
    ) -> CoreResult<()> {
        let PendingAction {
            rule_id,
            action,
            tier,
        } = pending;

        if let WorkflowAction::RunShim { shim_id } = &action {
            return self
                .run_shim_action(ctx, rule_id, shim_id.clone(), action)
                .await;
        }

        let (action_name, policy_tier) = action_policy_name(&action, tier);
        if let Some(decision) = self
            .evaluate_policy(&action_name, ctx.manifest, policy_tier)
            .await?
        {
            match decision.effect {
                PolicyEffect::Allow => {}
                PolicyEffect::Deny => {
                    ctx.push_outcome(
                        rule_id,
                        action,
                        policy_tier,
                        ActionDisposition::Blocked {
                            reason: format!("policy denied: {}", decision.reason),
                        },
                    );
                    return Ok(());
                }
                PolicyEffect::Escalate => {
                    let mut extra = BTreeMap::new();
                    if let Some(policy_id) = decision.policy_id.clone() {
                        extra.insert("policy_id".to_string(), json!(policy_id));
                    }
                    let request = ctx.request(EscalationDraft {
                        rule_id: rule_id.clone(),
                        action: action_name,
                        tier: policy_tier,
                        reason: format!("HOOTL approval required by policy: {}", decision.reason),
                        extra,
                    });
                    ctx.report.escalations.push(request.clone());
                    ctx.push_outcome(
                        rule_id,
                        action,
                        policy_tier,
                        ActionDisposition::EscalationRequested(request),
                    );
                    return Ok(());
                }
            }
        }

        match &action {
            WorkflowAction::ApplyTheme { theme_id } => {
                ctx.state.active_theme_id = Some(theme_id.clone());
                ctx.push_outcome(
                    rule_id,
                    action.clone(),
                    policy_tier,
                    ActionDisposition::AutoApplied,
                );
            }
            WorkflowAction::SetAvatarState { state } => {
                ctx.state.avatar_state = *state;
                ctx.push_outcome(
                    rule_id,
                    action.clone(),
                    policy_tier,
                    ActionDisposition::AutoApplied,
                );
            }
            WorkflowAction::Notify { title, message } => {
                match (
                    interpolate_template(title, ctx.event),
                    interpolate_template(message, ctx.event),
                ) {
                    (Ok(title), Ok(message)) => {
                        ctx.report.notifications.push(Notification {
                            rule_id: rule_id.clone(),
                            title,
                            message,
                        });
                        ctx.push_outcome(
                            rule_id,
                            action.clone(),
                            policy_tier,
                            ActionDisposition::AutoApplied,
                        );
                    }
                    (Err(err), _) | (_, Err(err)) => {
                        ctx.push_outcome(
                            rule_id,
                            action.clone(),
                            policy_tier,
                            ActionDisposition::Failed {
                                reason: err.to_string(),
                            },
                        );
                    }
                }
            }
            WorkflowAction::SwitchMode { mode_id } => {
                apply_mode_switch(ctx, rule_id, mode_id, action.clone());
            }
            WorkflowAction::Escalate { reason } => match interpolate_template(reason, ctx.event) {
                Ok(rendered) => {
                    let request = ctx.request(EscalationDraft {
                        rule_id: rule_id.clone(),
                        action: "workflow.escalate".to_string(),
                        tier: policy_tier,
                        reason: rendered,
                        extra: BTreeMap::new(),
                    });
                    ctx.report.escalations.push(request.clone());
                    ctx.push_outcome(
                        rule_id,
                        action.clone(),
                        policy_tier,
                        ActionDisposition::EscalationRequested(request),
                    );
                }
                Err(err) => {
                    ctx.push_outcome(
                        rule_id,
                        action.clone(),
                        policy_tier,
                        ActionDisposition::Failed {
                            reason: err.to_string(),
                        },
                    );
                }
            },
            WorkflowAction::RunShim { .. } => {
                // Handled before policy evaluation; kept for exhaustiveness.
            }
        }
        Ok(())
    }

    async fn run_shim_action(
        &self,
        ctx: &mut DispatchContext<'_>,
        rule_id: Option<String>,
        shim_id: String,
        action: WorkflowAction,
    ) -> CoreResult<()> {
        const L3_TIER: CapabilityTier = CapabilityTier::L3Shim;
        let manifest = ctx.manifest;
        if manifest.capability_tier != L3_TIER {
            ctx.report.blocked_l3 += 1;
            ctx.push_outcome(
                rule_id,
                action,
                L3_TIER,
                ActionDisposition::Blocked {
                    reason: format!(
                        "L3 shim '{shim_id}' is blocked: workflow '{}' does not declare capability_tier = L3_SHIM",
                        manifest.id
                    ),
                },
            );
            return Ok(());
        }
        let Some(shim) = manifest.shims.iter().find(|shim| shim.id == shim_id) else {
            ctx.report.blocked_l3 += 1;
            ctx.push_outcome(
                rule_id,
                action,
                L3_TIER,
                ActionDisposition::Blocked {
                    reason: format!(
                        "L3 shim '{shim_id}' is blocked: shim is not declared in workflow '{}'",
                        manifest.id
                    ),
                },
            );
            return Ok(());
        };
        if !shim.opt_in_required {
            ctx.report.blocked_l3 += 1;
            ctx.push_outcome(
                rule_id,
                action,
                L3_TIER,
                ActionDisposition::Blocked {
                    reason: format!(
                        "L3 shim '{shim_id}' is blocked: shim does not require explicit opt-in"
                    ),
                },
            );
            return Ok(());
        }
        let Some(trust) = &self.trust else {
            ctx.report.blocked_l3 += 1;
            ctx.push_outcome(
                rule_id,
                action,
                L3_TIER,
                ActionDisposition::Blocked {
                    reason: format!(
                        "L3 shim '{shim_id}' is blocked: no approval in the trust store"
                    ),
                },
            );
            return Ok(());
        };
        let check = trust.check(shim)?;
        if !check.approved {
            ctx.report.blocked_l3 += 1;
            ctx.push_outcome(
                rule_id,
                action,
                L3_TIER,
                ActionDisposition::Blocked {
                    reason: format!("L3 shim '{shim_id}' is blocked: {}", check.reason()),
                },
            );
            return Ok(());
        }
        let shim_id = shim.id.clone();
        let digest = check.digest.clone();
        let action_name = format!("shim.run:{shim_id}");

        if let Some(decision) = self
            .evaluate_policy(&action_name, manifest, L3_TIER)
            .await?
        {
            match decision.effect {
                PolicyEffect::Allow => {}
                PolicyEffect::Deny => {
                    ctx.report.blocked_l3 += 1;
                    ctx.push_outcome(
                        rule_id,
                        action,
                        L3_TIER,
                        ActionDisposition::Blocked {
                            reason: format!(
                                "L3 shim '{shim_id}' is blocked by policy: {}",
                                decision.reason
                            ),
                        },
                    );
                    return Ok(());
                }
                PolicyEffect::Escalate => {
                    let mut extra = BTreeMap::new();
                    extra.insert("shim_id".to_string(), json!(shim_id));
                    extra.insert("shim_sha256".to_string(), json!(digest));
                    if let Some(policy_id) = decision.policy_id.clone() {
                        extra.insert("policy_id".to_string(), json!(policy_id));
                    }
                    let request = ctx.request(EscalationDraft {
                        rule_id: rule_id.clone(),
                        action: action_name,
                        tier: L3_TIER,
                        reason: format!(
                            "HOOTL approval required for L3 shim '{shim_id}': {}",
                            decision.reason
                        ),
                        extra,
                    });
                    ctx.report.escalations.push(request.clone());
                    ctx.push_outcome(
                        rule_id,
                        action,
                        L3_TIER,
                        ActionDisposition::EscalationRequested(request),
                    );
                    return Ok(());
                }
            }
        }

        ctx.report.approved_shims.push(ApprovedShim {
            rule_id: rule_id.clone(),
            shim_id: shim_id.clone(),
            digest: digest.clone(),
        });
        ctx.push_outcome(
            rule_id,
            action,
            L3_TIER,
            ActionDisposition::ShimApproved { shim_id, digest },
        );
        Ok(())
    }
}

fn action_policy_name(action: &WorkflowAction, tier: CapabilityTier) -> (String, CapabilityTier) {
    match action {
        WorkflowAction::ApplyTheme { .. } => ("theme.apply".to_string(), tier),
        WorkflowAction::SetAvatarState { .. } => ("avatar.set_state".to_string(), tier),
        WorkflowAction::SwitchMode { .. } => ("mode.switch".to_string(), tier),
        WorkflowAction::Notify { .. } => ("notify".to_string(), tier),
        WorkflowAction::RunShim { shim_id } => {
            (format!("shim.run:{shim_id}"), CapabilityTier::L3Shim)
        }
        WorkflowAction::Escalate { .. } => ("workflow.escalate".to_string(), tier),
    }
}

fn inherent_tier(action: &WorkflowAction) -> CapabilityTier {
    match action {
        WorkflowAction::ApplyTheme { .. } => CapabilityTier::L1Theme,
        WorkflowAction::SetAvatarState { .. }
        | WorkflowAction::SwitchMode { .. }
        | WorkflowAction::Notify { .. }
        | WorkflowAction::Escalate { .. } => CapabilityTier::L2Workflow,
        WorkflowAction::RunShim { .. } => CapabilityTier::L3Shim,
    }
}

fn apply_mode_switch(
    ctx: &mut DispatchContext<'_>,
    rule_id: Option<String>,
    mode_id: &str,
    action: WorkflowAction,
) {
    let manifest = ctx.manifest;
    let Some(target) = manifest.modes.iter().find(|mode| mode.id == mode_id) else {
        ctx.push_outcome(
            rule_id,
            action,
            CapabilityTier::L2Workflow,
            ActionDisposition::Failed {
                reason: format!(
                    "mode '{mode_id}' is not defined in workflow '{}'",
                    manifest.id
                ),
            },
        );
        return;
    };
    if ctx.state.active_mode_id.as_deref() == Some(mode_id) {
        ctx.push_outcome(
            rule_id,
            action,
            CapabilityTier::L2Workflow,
            ActionDisposition::AutoApplied,
        );
        return;
    }

    let mut transition_actions: Vec<WorkflowAction> = Vec::new();
    if let Some(previous_id) = ctx.state.active_mode_id.as_deref() {
        if let Some(previous) = manifest.modes.iter().find(|mode| mode.id == previous_id) {
            transition_actions.extend(previous.exit_actions.iter().cloned());
        }
    }
    transition_actions.extend(target.enter_actions.iter().cloned());
    if transition_actions
        .iter()
        .any(|queued| matches!(queued, WorkflowAction::SwitchMode { .. }))
    {
        ctx.push_outcome(
            rule_id,
            action,
            CapabilityTier::L2Workflow,
            ActionDisposition::Failed {
                reason: format!("mode '{mode_id}' enter/exit actions must not contain switch_mode"),
            },
        );
        return;
    }

    ctx.state.active_mode_id = Some(mode_id.to_string());
    if let Some(theme_id) = &target.theme_id {
        ctx.state.active_theme_id = Some(theme_id.clone());
    }
    for queued_action in transition_actions.into_iter().rev() {
        let queued_tier = inherent_tier(&queued_action).max(CapabilityTier::L2Workflow);
        ctx.queue.push_front(PendingAction {
            rule_id: None,
            action: queued_action,
            tier: queued_tier,
        });
    }
    ctx.push_outcome(
        rule_id,
        action,
        CapabilityTier::L2Workflow,
        ActionDisposition::AutoApplied,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uiflow_core::testing::{sample_event, sample_workflow};
    use uiflow_core::{
        AvatarState, BoxFuture, EventSeverity, OssDefaultPolicyEvaluator, RiskLevel, WorkflowRule,
    };

    struct FixedPolicy {
        effect: PolicyEffect,
        action_prefix: &'static str,
    }

    impl PolicyEvaluator for FixedPolicy {
        fn evaluate(
            &self,
            action: &str,
            target: &str,
            tier: CapabilityTier,
        ) -> BoxFuture<'_, CoreResult<PolicyDecision>> {
            let effect = if action.starts_with(self.action_prefix) {
                self.effect
            } else {
                PolicyEffect::Allow
            };
            let action = action.to_string();
            let target = target.to_string();
            Box::pin(async move {
                Ok(PolicyDecision {
                    effect,
                    policy_id: Some("test-policy".into()),
                    rule_id: None,
                    reason: format!("test policy {effect:?} for {action} on {target}"),
                    capability_tier: tier,
                })
            })
        }
    }

    fn l3_shim_workflow() -> WorkflowManifest {
        let mut workflow = sample_workflow();
        workflow.rules[0].requires_tier = CapabilityTier::L3Shim;
        workflow.rules[0].actions.push(WorkflowAction::RunShim {
            shim_id: "run-tests".into(),
        });
        workflow
    }

    #[tokio::test]
    async fn applies_l1_l2_actions_and_returns_action_count() {
        let runner = WorkflowRunner::new();
        let count = runner
            .dispatch(&sample_workflow(), &sample_event())
            .await
            .expect("dispatch");
        assert_eq!(count, 2);

        runner.rule_engine().reset_cooldowns();
        let report = runner
            .dispatch_at(&sample_workflow(), &sample_event(), 1_000)
            .await
            .expect("dispatch detailed");
        assert_eq!(report.matched_rules, vec!["on-build-error"]);
        assert_eq!(report.actions_executed(), 2);
        assert_eq!(report.state.avatar_state, AvatarState::Error);
        assert_eq!(report.notifications.len(), 1);
        assert_eq!(report.notifications[0].title, "Build Failed");
        assert!(report.escalations.is_empty());
        assert!(!report.has_blocked_l3());

        // Second dispatch inside the 2000 ms cooldown matches nothing.
        let cooling = runner
            .dispatch_at(&sample_workflow(), &sample_event(), 1_500)
            .await
            .expect("dispatch cooling");
        assert!(cooling.matched_rules.is_empty());
        assert_eq!(cooling.actions_executed(), 0);

        let later = runner
            .dispatch_at(&sample_workflow(), &sample_event(), 3_001)
            .await
            .expect("dispatch later");
        assert_eq!(later.matched_rules, vec!["on-build-error"]);
        assert_eq!(
            runner.snapshot_state().expect("state").avatar_state,
            AvatarState::Error
        );
    }

    #[tokio::test]
    async fn interpolates_notifications_and_escalates_with_hootl_request() {
        let mut workflow = sample_workflow();
        workflow.rules[0].when = Some("event.payload.exit_code != 0".into());
        workflow.rules[0].cooldown_ms = 0;
        workflow.rules[0].actions = vec![
            WorkflowAction::Notify {
                title: "Build failed: {{event.payload.crate}}".into(),
                message: "Exit {{event.payload.exit_code}} from {{event.source}}".into(),
            },
            WorkflowAction::Escalate {
                reason: "Build {{event.kind}} needs a human".into(),
            },
        ];
        let runner = WorkflowRunner::new();
        let report = runner
            .dispatch_at(&workflow, &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.actions_executed(), 1);
        assert_eq!(report.notifications[0].title, "Build failed: uiflow-app");
        assert_eq!(report.notifications[0].message, "Exit 101 from cargo");
        assert_eq!(report.escalations.len(), 1);
        let request = &report.escalations[0];
        assert_eq!(request.action, "workflow.escalate");
        assert_eq!(request.reason, "Build build.failed needs a human");
        assert_eq!(request.capability_tier, CapabilityTier::L2Workflow);
        assert_eq!(request.severity, EventSeverity::Error);
        assert_eq!(request.timeout_secs, DEFAULT_ESCALATION_TIMEOUT_SECS);
        assert_eq!(
            request.metadata.get("rule_id"),
            Some(&json!("on-build-error"))
        );
        assert!(matches!(
            report.outcomes[1].disposition,
            ActionDisposition::EscalationRequested(_)
        ));
    }

    #[tokio::test]
    async fn failed_interpolation_does_not_abort_other_actions() {
        let mut workflow = sample_workflow();
        workflow.rules[0].actions = vec![
            WorkflowAction::Notify {
                title: "Missing {{event.payload.nope}}".into(),
                message: "x".into(),
            },
            WorkflowAction::SetAvatarState {
                state: AvatarState::Warning,
            },
        ];
        let runner = WorkflowRunner::new();
        let report = runner
            .dispatch_at(&workflow, &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.matched_rules.len(), 1);
        assert!(matches!(
            report.outcomes[0].disposition,
            ActionDisposition::Failed { .. }
        ));
        assert!(matches!(
            report.outcomes[1].disposition,
            ActionDisposition::AutoApplied
        ));
        assert_eq!(report.state.avatar_state, AvatarState::Warning);
    }

    #[tokio::test]
    async fn mode_switch_applies_theme_and_enter_actions() {
        let mut workflow = sample_workflow();
        workflow.rules[0].on.event_kind = "session.started".into();
        workflow.rules[0].on.source = None;
        workflow.rules[0].on.severity_min = None;
        workflow.rules[0].cooldown_ms = 0;
        workflow.rules[0].actions = vec![WorkflowAction::SwitchMode {
            mode_id: "deep-work".into(),
        }];

        let mut event = sample_event();
        event.kind = "session.started".into();
        event.source = "cli".into();
        event.severity = EventSeverity::Info;
        event.payload = json!({});

        let runner = WorkflowRunner::new();
        let report = runner
            .dispatch_at(&workflow, &event, 10)
            .await
            .expect("dispatch");
        assert_eq!(report.state.active_mode_id.as_deref(), Some("deep-work"));
        assert_eq!(
            report.state.active_theme_id.as_deref(),
            Some("obsidian-slate")
        );
        assert_eq!(report.state.avatar_state, AvatarState::Working);
        assert_eq!(report.actions_executed(), 2);
        assert_eq!(
            report.outcomes[0].rule_id.as_deref(),
            Some("on-build-error")
        );
        assert_eq!(
            report.outcomes[1].rule_id, None,
            "mode action has no rule id"
        );
    }

    #[tokio::test]
    async fn unapproved_l3_shim_is_blocked_and_never_silently_run() {
        let workflow = l3_shim_workflow();
        let runner = WorkflowRunner::new();
        let report = runner
            .dispatch_at(&workflow, &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.blocked_l3, 1);
        assert!(report.approved_shims.is_empty());
        assert_eq!(report.actions_executed(), 2, "L1/L2 actions still run");
        let shim_outcome = report
            .outcomes
            .iter()
            .find(|o| matches!(o.action, WorkflowAction::RunShim { .. }))
            .expect("shim outcome");
        assert!(matches!(
            shim_outcome.disposition,
            ActionDisposition::Blocked { .. }
        ));
        assert_eq!(shim_outcome.tier, CapabilityTier::L3Shim);
    }

    #[tokio::test]
    async fn approved_l3_shim_is_handed_to_host_and_revoked_on_command_change() {
        let workflow = l3_shim_workflow();
        let shim = workflow.shims[0].clone();
        let trust = TrustStore::in_memory();
        trust
            .approve_at(&shim, "2026-12-25T16:00:00Z")
            .expect("approve");

        let runner = WorkflowRunner::new().with_trust_store(trust.clone());
        let report = runner
            .dispatch_at(&workflow, &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.blocked_l3, 0);
        assert_eq!(report.approved_shims.len(), 1);
        assert_eq!(report.approved_shims[0].shim_id, "run-tests");
        assert_eq!(
            report.approved_shims[0].digest,
            crate::skills::shim_command_digest(&shim)
        );
        assert!(matches!(
            report.outcomes.last().expect("outcome").disposition,
            ActionDisposition::ShimApproved { .. }
        ));

        // Changing the command invalidates the approval and blocks the shim.
        let mut changed = l3_shim_workflow();
        changed.shims[0].args.push("--all-features".into());
        runner.rule_engine().reset_cooldowns();
        let report = runner
            .dispatch_at(&changed, &sample_event(), 10)
            .await
            .expect("dispatch changed");
        assert_eq!(report.blocked_l3, 1);
        assert!(report.approved_shims.is_empty());
        assert!(!trust
            .entry("run-tests")
            .expect("entry")
            .expect("present")
            .revoked
            .eq(&false));
    }

    #[tokio::test]
    async fn policy_denies_and_escalates_and_oss_default_escalates_approved_l3() {
        let runner = WorkflowRunner::new().with_policy(Arc::new(OssDefaultPolicyEvaluator));
        // L2 notify is allowed by the OSS default policy.
        let mut workflow = sample_workflow();
        workflow.rules[0].actions = vec![WorkflowAction::Notify {
            title: "hi".into(),
            message: "there".into(),
        }];
        let report = runner
            .dispatch_at(&workflow, &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.actions_executed(), 1);

        // Approved L3 shim still requires HOOTL approval under the OSS default policy.
        let l3 = l3_shim_workflow();
        let trust = TrustStore::in_memory();
        trust.approve(&l3.shims[0]).expect("approve");
        let runner = WorkflowRunner::new()
            .with_trust_store(trust)
            .with_policy(Arc::new(OssDefaultPolicyEvaluator));
        let report = runner
            .dispatch_at(&l3, &sample_event(), 1)
            .await
            .expect("dispatch l3");
        assert_eq!(report.approved_shims.len(), 0);
        assert_eq!(report.escalations.len(), 1);
        assert_eq!(report.escalations[0].action, "shim.run:run-tests");
        assert_eq!(
            report.escalations[0].capability_tier,
            CapabilityTier::L3Shim
        );

        // A deny policy blocks L1 theme application.
        let mut theme_workflow = sample_workflow();
        theme_workflow.rules[0].actions = vec![WorkflowAction::ApplyTheme {
            theme_id: "obsidian-slate".into(),
        }];
        let deny = WorkflowRunner::new().with_policy(Arc::new(FixedPolicy {
            effect: PolicyEffect::Deny,
            action_prefix: "theme.apply",
        }));
        let report = deny
            .dispatch_at(&theme_workflow, &sample_event(), 1)
            .await
            .expect("dispatch denied");
        assert_eq!(report.actions_executed(), 0);
        assert_eq!(report.state.active_theme_id, None);
        assert!(matches!(
            report.outcomes[0].disposition,
            ActionDisposition::Blocked { .. }
        ));
    }

    #[tokio::test]
    async fn l2_rule_with_run_shim_is_rejected_at_dispatch() {
        let mut workflow = sample_workflow();
        workflow.rules[0].actions.push(WorkflowAction::RunShim {
            shim_id: "run-tests".into(),
        });
        workflow.rules[0].requires_tier = CapabilityTier::L2Workflow;
        let runner = WorkflowRunner::new();
        assert!(runner.dispatch(&workflow, &sample_event()).await.is_err());
    }

    #[test]
    fn sample_shim_risk_level_is_medium_for_fixture_sanity() {
        let workflow = sample_workflow();
        let shim: uiflow_core::ShimCommand = workflow.shims[0].clone();
        assert_eq!(shim.risk_level, RiskLevel::Medium);
        let rule: &WorkflowRule = &workflow.rules[0];
        assert_eq!(rule.requires_tier, CapabilityTier::L2Workflow);
    }
}
