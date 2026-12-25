//! Ed25519-verified `org-policy.v1.json` evaluator.
//!
//! Evaluation is fail-closed: a tampered, rejected, or expired policy denies
//! every action. An agent can never write, replace, or override the active
//! policy through this module (policy installation requires a verified Ed25519
//! signature and optional pinned public key).

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uiflow_core::{
    BoxFuture, CapabilityTier, CoreError, CoreResult, HootlMode, OrgPolicy, PolicyDecision,
    PolicyEffect, PolicyEvaluator,
};

use crate::util::{constant_time_eq, glob_match, now_unix, parse_rfc3339, unix_to_rfc3339};

/// Policy evaluation outcome. `RequireEscalation` means a human must approve
/// before the action may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyVerdict {
    Allow,
    RequireEscalation,
    Deny,
}

impl PolicyVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::RequireEscalation => "require_escalation",
            Self::Deny => "deny",
        }
    }

    pub fn to_effect(self) -> PolicyEffect {
        match self {
            Self::Allow => PolicyEffect::Allow,
            Self::RequireEscalation => PolicyEffect::Escalate,
            Self::Deny => PolicyEffect::Deny,
        }
    }
}

/// Rich evaluation result returned by [`SignedPolicyEvaluator`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEvaluation {
    pub verdict: PolicyVerdict,
    pub effect: PolicyEffect,
    pub policy_id: Option<String>,
    pub org_id: Option<String>,
    pub policy_version: Option<u64>,
    pub rule_id: Option<String>,
    pub reason: String,
    pub capability_tier: CapabilityTier,
    pub evaluated_at_rfc3339: String,
}

impl PolicyEvaluation {
    /// Convert to the frozen `uiflow-core` [`PolicyDecision`].
    pub fn to_decision(&self) -> PolicyDecision {
        PolicyDecision {
            effect: self.effect,
            policy_id: self.policy_id.clone(),
            rule_id: self.rule_id.clone(),
            reason: self.reason.clone(),
            capability_tier: self.capability_tier,
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({ "verdict": self.verdict.as_str() }))
    }
}

#[derive(Debug, Clone)]
enum PolicyState {
    Unconfigured,
    Active(Box<OrgPolicy>),
    Rejected { reason: String },
}

/// Ed25519-verified evaluator for a signed `org-policy.v1.json`.
#[derive(Debug, Clone)]
pub struct SignedPolicyEvaluator {
    state: PolicyState,
}

impl Default for SignedPolicyEvaluator {
    fn default() -> Self {
        Self {
            state: PolicyState::Unconfigured,
        }
    }
}

impl SignedPolicyEvaluator {
    /// Build from an optional policy. `Some(policy)` is signature-checked;
    /// an invalid policy is stored as rejected and denies every action.
    pub fn new(active_policy: Option<OrgPolicy>) -> Self {
        match active_policy {
            Some(policy) => match Self::verify_candidate(&policy, None) {
                Ok(()) => Self {
                    state: PolicyState::Active(Box::new(policy)),
                },
                Err(err) => Self {
                    state: PolicyState::Rejected {
                        reason: err.to_string(),
                    },
                },
            },
            None => Self::default(),
        }
    }

    /// Build from a policy, signature-checking and optionally pinning the
    /// Ed25519 public key. Returns a rejected evaluator on failure.
    pub fn from_policy(policy: OrgPolicy, trusted_public_key_hex: Option<&str>) -> Self {
        match Self::verify_candidate(&policy, trusted_public_key_hex) {
            Ok(()) => Self {
                state: PolicyState::Active(Box::new(policy)),
            },
            Err(err) => Self {
                state: PolicyState::Rejected {
                    reason: err.to_string(),
                },
            },
        }
    }

    /// Parse and strictly verify a signed policy JSON document.
    pub fn from_signed_json(
        json_text: &str,
        trusted_public_key_hex: Option<&str>,
    ) -> CoreResult<Self> {
        let policy: OrgPolicy = serde_json::from_str(json_text)?;
        Self::verify_candidate(&policy, trusted_public_key_hex)?;
        Ok(Self {
            state: PolicyState::Active(Box::new(policy)),
        })
    }

    /// Load and strictly verify a signed policy file (for example `org-policy.v1.json`).
    pub fn load_file(
        path: impl AsRef<Path>,
        trusted_public_key_hex: Option<&str>,
    ) -> CoreResult<Self> {
        let raw = fs::read_to_string(path)?;
        Self::from_signed_json(&raw, trusted_public_key_hex)
    }

    /// Verify and install a new policy. On failure the evaluator becomes
    /// fail-closed (rejected) and the error is returned.
    pub fn install(
        &mut self,
        policy: OrgPolicy,
        trusted_public_key_hex: Option<&str>,
    ) -> CoreResult<()> {
        match Self::verify_candidate(&policy, trusted_public_key_hex) {
            Ok(()) => {
                self.state = PolicyState::Active(Box::new(policy));
                Ok(())
            }
            Err(err) => {
                self.state = PolicyState::Rejected {
                    reason: err.to_string(),
                };
                Err(err)
            }
        }
    }

    fn verify_candidate(policy: &OrgPolicy, trusted_public_key_hex: Option<&str>) -> CoreResult<()> {
        if policy.policy_id.trim().is_empty() {
            return Err(CoreError::Validation("policy_id must not be empty".into()));
        }
        if policy.org_id.trim().is_empty() {
            return Err(CoreError::Validation("org_id must not be empty".into()));
        }
        policy.verify_signature()?;
        if let Some(expected) = trusted_public_key_hex {
            let expected = expected.trim().to_ascii_lowercase();
            if !constant_time_eq(expected.as_bytes(), policy.signature.public_key_hex.as_bytes()) {
                return Err(CoreError::InvalidSignature(
                    "policy public key does not match the pinned trusted key".into(),
                ));
            }
        }
        Ok(())
    }

    /// The active, verified policy if one is installed.
    pub fn active_policy(&self) -> Option<&OrgPolicy> {
        match &self.state {
            PolicyState::Active(policy) => Some(policy),
            _ => None,
        }
    }

    /// Reason the installed policy was rejected, if any.
    pub fn rejection_reason(&self) -> Option<&str> {
        match &self.state {
            PolicyState::Rejected { reason } => Some(reason),
            _ => None,
        }
    }

    /// True when no signed policy is installed (OSS standalone mode).
    pub fn is_unconfigured(&self) -> bool {
        matches!(self.state, PolicyState::Unconfigured)
    }

    /// Evaluate using the current system clock.
    pub fn evaluate_action(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> PolicyEvaluation {
        self.evaluate_at(action, target, tier, now_unix())
    }

    /// Deterministic evaluation at `now_unix` (seconds since the Unix epoch).
    pub fn evaluate_at(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
        now: u64,
    ) -> PolicyEvaluation {
        let evaluated_at = unix_to_rfc3339(now);
        match &self.state {
            PolicyState::Unconfigured => oss_default(action, target, tier, evaluated_at),
            PolicyState::Rejected { reason } => PolicyEvaluation {
                verdict: PolicyVerdict::Deny,
                effect: PolicyEffect::Deny,
                policy_id: None,
                org_id: None,
                policy_version: None,
                rule_id: None,
                reason: format!("active org policy rejected: {reason}"),
                capability_tier: tier,
                evaluated_at_rfc3339: evaluated_at,
            },
            PolicyState::Active(policy) => evaluate_policy(policy, action, target, tier, now, evaluated_at),
        }
    }
}

fn oss_default(
    action: &str,
    target: &str,
    tier: CapabilityTier,
    evaluated_at_rfc3339: String,
) -> PolicyEvaluation {
    let (verdict, reason) = match tier {
        CapabilityTier::L1Theme | CapabilityTier::L2Workflow => (
            PolicyVerdict::Allow,
            format!("OSS default allows {} on {target} for {action}", tier.as_str()),
        ),
        CapabilityTier::L3Shim => (
            PolicyVerdict::RequireEscalation,
            format!("OSS default requires explicit human opt-in for L3_SHIM action '{action}'"),
        ),
    };
    PolicyEvaluation {
        verdict,
        effect: verdict.to_effect(),
        policy_id: Some("oss-default".to_string()),
        org_id: None,
        policy_version: None,
        rule_id: None,
        reason,
        capability_tier: tier,
        evaluated_at_rfc3339,
    }
}

fn evaluate_policy(
    policy: &OrgPolicy,
    action: &str,
    target: &str,
    tier: CapabilityTier,
    now: u64,
    evaluated_at_rfc3339: String,
) -> PolicyEvaluation {
    let base = |verdict: PolicyVerdict, rule_id: Option<String>, reason: String| PolicyEvaluation {
        verdict,
        effect: verdict.to_effect(),
        policy_id: Some(policy.policy_id.clone()),
        org_id: Some(policy.org_id.clone()),
        policy_version: Some(policy.version),
        rule_id,
        reason,
        capability_tier: tier,
        evaluated_at_rfc3339: evaluated_at_rfc3339.clone(),
    };

    if let Some(expires_at) = &policy.expires_at {
        match parse_rfc3339(expires_at) {
            Some(expiry) if now > expiry => {
                return base(
                    PolicyVerdict::Deny,
                    None,
                    format!("policy expired at {expires_at}"),
                );
            }
            Some(_) => {}
            None => {
                return base(
                    PolicyVerdict::Deny,
                    None,
                    format!("policy expires_at is not a valid RFC 3339 timestamp: {expires_at}"),
                );
            }
        }
    }

    let ceiling = &policy.autonomy_ceiling;
    if ceiling.hootl_mode == HootlMode::FullLockdown {
        return base(
            PolicyVerdict::Deny,
            None,
            "hootl_mode full_lockdown denies all actions".to_string(),
        );
    }
    if tier > ceiling.max_capability_tier {
        return base(
            PolicyVerdict::Deny,
            None,
            format!(
                "capability tier {} exceeds autonomy ceiling {}",
                tier.as_str(),
                ceiling.max_capability_tier.as_str()
            ),
        );
    }
    if let Some(pattern) = ceiling
        .denied_targets
        .iter()
        .find(|pattern| glob_match(pattern, target))
    {
        return base(
            PolicyVerdict::Deny,
            None,
            format!("target '{target}' matches denied_targets pattern '{pattern}'"),
        );
    }
    if !ceiling.allowed_targets.is_empty()
        && !ceiling
            .allowed_targets
            .iter()
            .any(|pattern| glob_match(pattern, target))
    {
        return base(
            PolicyVerdict::Deny,
            None,
            format!("target '{target}' is not in allowed_targets"),
        );
    }

    let qualified = format!("{target}:{action}");
    let mut matched_deny: Option<&uiflow_core::PolicyRule> = None;
    let mut matched_escalate: Option<&uiflow_core::PolicyRule> = None;
    let mut matched_allow: Option<&uiflow_core::PolicyRule> = None;
    for rule in &policy.rules {
        if rule.capability_tier != tier {
            continue;
        }
        if !(glob_match(&rule.action_pattern, action) || glob_match(&rule.action_pattern, &qualified)) {
            continue;
        }
        match rule.effect {
            PolicyEffect::Deny => {
                if matched_deny.is_none() {
                    matched_deny = Some(rule);
                }
            }
            PolicyEffect::Escalate => {
                if matched_escalate.is_none() {
                    matched_escalate = Some(rule);
                }
            }
            PolicyEffect::Allow => {
                if matched_allow.is_none() {
                    matched_allow = Some(rule);
                }
            }
        }
    }

    if let Some(rule) = matched_deny {
        return base(PolicyVerdict::Deny, Some(rule.id.clone()), rule.reason.clone());
    }
    if let Some(rule) = matched_escalate {
        return base(
            PolicyVerdict::RequireEscalation,
            Some(rule.id.clone()),
            rule.reason.clone(),
        );
    }

    match tier {
        CapabilityTier::L3Shim => {
            // L3_SHIM can never be self-approved by an agent. ApproveL3 and
            // ObserveOnly always require a human, even if a rule allows L3.
            if matches!(ceiling.hootl_mode, HootlMode::ApproveL3 | HootlMode::ObserveOnly) {
                return base(
                    PolicyVerdict::RequireEscalation,
                    None,
                    match ceiling.hootl_mode {
                        HootlMode::ApproveL3 => {
                            "hootl_mode approve_l3 requires human approval for every L3_SHIM action".to_string()
                        }
                        _ => "hootl_mode observe_only requires human approval for L3_SHIM actions".to_string(),
                    },
                );
            }
            match matched_allow {
                Some(rule) => base(PolicyVerdict::Allow, Some(rule.id.clone()), rule.reason.clone()),
                None => base(
                    PolicyVerdict::RequireEscalation,
                    None,
                    "L3_SHIM requires explicit escalation and human approval".to_string(),
                ),
            }
        }
        CapabilityTier::L2Workflow => {
            if ceiling.hootl_mode == HootlMode::ObserveOnly {
                return base(
                    PolicyVerdict::RequireEscalation,
                    None,
                    "hootl_mode observe_only requires human approval for L2_WORKFLOW actions".to_string(),
                );
            }
            match matched_allow {
                Some(rule) => base(PolicyVerdict::Allow, Some(rule.id.clone()), rule.reason.clone()),
                None => base(
                    PolicyVerdict::Allow,
                    None,
                    format!("no rule matched {action} on {target}; allowed within autonomy ceiling"),
                ),
            }
        }
        CapabilityTier::L1Theme => match matched_allow {
            Some(rule) => base(PolicyVerdict::Allow, Some(rule.id.clone()), rule.reason.clone()),
            None => base(
                PolicyVerdict::Allow,
                None,
                format!("L1_THEME action {action} on {target} allowed within autonomy ceiling"),
            ),
        },
    }
}

impl PolicyEvaluator for SignedPolicyEvaluator {
    fn evaluate(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> BoxFuture<'_, CoreResult<PolicyDecision>> {
        let decision = self.evaluate_action(action, target, tier).to_decision();
        Box::pin(async move { Ok(decision) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_roundtrip() {
        let secs = 1_797_630_000;
        let text = unix_to_rfc3339(secs);
        assert_eq!(parse_rfc3339(&text), Some(secs));
        assert_eq!(parse_rfc3339("2026-12-25T16:00:00Z"), Some(1_798_214_400));
        assert_eq!(parse_rfc3339("2026-12-25T18:00:00+02:00"), Some(1_798_214_400));
        assert!(parse_rfc3339("not-a-timestamp").is_none());
    }
}
