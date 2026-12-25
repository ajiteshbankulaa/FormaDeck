use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::types::{AvatarState, CapabilityTier, EventSeverity};
use crate::SCHEMA_VERSION_V1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMatcher {
    pub event_kind: String,
    pub source: Option<String>,
    pub severity_min: Option<EventSeverity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkflowAction {
    ApplyTheme { theme_id: String },
    SetAvatarState { state: AvatarState },
    SwitchMode { mode_id: String },
    Notify { title: String, message: String },
    RunShim { shim_id: String },
    Escalate { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceMode {
    pub id: String,
    pub label: String,
    pub theme_id: Option<String>,
    pub avatar_id: Option<String>,
    pub enter_actions: Vec<WorkflowAction>,
    pub exit_actions: Vec<WorkflowAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRule {
    pub id: String,
    pub on: EventMatcher,
    pub when: Option<String>,
    #[serde(rename = "do")]
    pub actions: Vec<WorkflowAction>,
    pub cooldown_ms: u64,
    pub requires_tier: CapabilityTier,
}

/// Opt-in `L3_SHIM` command definition. Always requires explicit user opt-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShimCommand {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub env_allowlist: Vec<String>,
    pub timeout_ms: u64,
    pub opt_in_required: bool,
    pub risk_level: RiskLevel,
    pub sandbox_profile: String,
}

/// Complete frozen `workflow.v1.json` manifest (`L2_WORKFLOW` / `L3_SHIM`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub capability_tier: CapabilityTier,
    pub modes: Vec<WorkspaceMode>,
    pub rules: Vec<WorkflowRule>,
    pub shims: Vec<ShimCommand>,
}

impl WorkflowManifest {
    pub fn validate(&self) -> CoreResult<()> {
        if self.schema_version != SCHEMA_VERSION_V1 {
            return Err(CoreError::Validation(format!(
                "unsupported workflow schema_version: {}",
                self.schema_version
            )));
        }
        if self.capability_tier == CapabilityTier::L1Theme {
            return Err(CoreError::Validation(
                "workflow manifests must declare L2_WORKFLOW or L3_SHIM".into(),
            ));
        }
        if !self.shims.is_empty() && self.capability_tier != CapabilityTier::L3Shim {
            return Err(CoreError::Validation(
                "workflows defining shims must declare capability_tier = L3_SHIM".into(),
            ));
        }
        for shim in &self.shims {
            if !shim.opt_in_required {
                return Err(CoreError::Validation(format!(
                    "shim '{}' must enforce opt_in_required = true",
                    shim.id
                )));
            }
            if shim.timeout_ms < 100 {
                return Err(CoreError::Validation(format!(
                    "shim '{}' timeout_ms must be >= 100",
                    shim.id
                )));
            }
        }
        for rule in &self.rules {
            if rule.actions.is_empty() {
                return Err(CoreError::Validation(format!(
                    "rule '{}' must declare at least one action",
                    rule.id
                )));
            }
            if rule.requires_tier > self.capability_tier {
                return Err(CoreError::Validation(format!(
                    "rule '{}' requires {} exceeding manifest tier {}",
                    rule.id,
                    rule.requires_tier.as_str(),
                    self.capability_tier.as_str()
                )));
            }
        }
        Ok(())
    }
}
