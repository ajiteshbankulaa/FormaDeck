//! Org-policy resolution and fail-closed gating for the CLI and daemon.
//!
//! Policy sources are resolved in this order: explicit `--policy <url|path>`,
//! `UIFLOW_POLICY`, `UIFLOW_POLICY_URL`, then `<uiflow_home>/policy/org-policy.json`.
//! Whenever a source is configured it must be fetched, parsed, and pass Ed25519
//! verification (plus optional public-key pinning via `UIFLOW_POLICY_PUBLIC_KEY`).
//! Any failure puts the gate into a fail-closed state that denies every action.
//! With no source configured, the documented OSS default applies (L1/L2 allow,
//! L3 escalation).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};
use uiflow_control::policy::{PolicyEvaluation, PolicyVerdict, SignedPolicyEvaluator};
use uiflow_control::util::now_rfc3339;
use uiflow_core::{
    hex_decode, BoxFuture, CapabilityTier, CoreError, CoreResult, OrgPolicy, PolicyDecision,
    PolicyEffect, PolicyEvaluator,
};

use crate::paths::AppPaths;

pub const ENV_POLICY: &str = "UIFLOW_POLICY";
pub const ENV_POLICY_URL: &str = "UIFLOW_POLICY_URL";
pub const ENV_POLICY_PUBLIC_KEY: &str = "UIFLOW_POLICY_PUBLIC_KEY";
pub const MAX_POLICY_BYTES: usize = 256 * 1024;

/// Where an org policy document comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicySource {
    File(PathBuf),
    Url(String),
}

impl PolicySource {
    /// Parse a raw `--policy` value or environment entry into a URL or file path.
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            Self::Url(trimmed.to_string())
        } else {
            Self::File(PathBuf::from(trimmed))
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Url(url) => url.clone(),
        }
    }

    /// Fetch the signed policy JSON text.
    pub fn load(&self) -> CoreResult<String> {
        match self {
            Self::File(path) => {
                let metadata = fs::metadata(path).map_err(|err| {
                    CoreError::Validation(format!(
                        "cannot read org policy at '{}': {err}",
                        path.display()
                    ))
                })?;
                if !metadata.is_file() {
                    return Err(CoreError::Validation(format!(
                        "org policy at '{}' is not a regular file",
                        path.display()
                    )));
                }
                if metadata.len() > MAX_POLICY_BYTES as u64 {
                    return Err(CoreError::Validation(format!(
                        "org policy at '{}' is {} bytes, above the {} byte limit",
                        path.display(),
                        metadata.len(),
                        MAX_POLICY_BYTES
                    )));
                }
                let bytes = fs::read(path).map_err(|err| {
                    CoreError::Validation(format!(
                        "cannot read org policy at '{}': {err}",
                        path.display()
                    ))
                })?;
                if bytes.len() > MAX_POLICY_BYTES {
                    return Err(CoreError::Validation(format!(
                        "org policy at '{}' grew above the {} byte limit",
                        path.display(),
                        MAX_POLICY_BYTES
                    )));
                }
                String::from_utf8(bytes).map_err(|err| {
                    CoreError::Validation(format!(
                        "org policy at '{}' is not valid UTF-8: {err}",
                        path.display()
                    ))
                })
            }
            Self::Url(url) => fetch_policy_url(url),
        }
    }
}

fn fetch_policy_url(url: &str) -> CoreResult<String> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(concat!(
            "FormaDeck/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/ajiteshbankulaa/FormaDeck)"
        ))
        .build();
    let agent = config.new_agent();
    let mut response = agent.get(url).call().map_err(|err| {
        CoreError::Validation(format!("failed to fetch org policy from {url}: {err}"))
    })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(CoreError::Validation(format!(
            "failed to fetch org policy from {url}: HTTP {status}"
        )));
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_POLICY_BYTES as u64)
        .read_to_vec()
        .map_err(|err| {
            CoreError::Validation(format!("failed to read org policy from {url}: {err}"))
        })?;
    String::from_utf8(bytes).map_err(|err| {
        CoreError::Validation(format!("org policy from {url} is not valid UTF-8: {err}"))
    })
}

/// Resolve which policy source (if any) applies for a command/daemon start.
pub fn resolve_policy_source(explicit: Option<&str>, paths: &AppPaths) -> Option<PolicySource> {
    if let Some(raw) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        return Some(PolicySource::parse(raw));
    }
    for name in [ENV_POLICY, ENV_POLICY_URL] {
        if let Ok(raw) = env::var(name) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(PolicySource::parse(trimmed));
            }
        }
    }
    let default_file = paths.policy_file();
    if default_file.is_file() {
        return Some(PolicySource::File(default_file));
    }
    None
}

/// Parse the optional pinned Ed25519 public key (64 hex characters = 32 bytes).
pub fn pinned_key_from_env() -> CoreResult<Option<String>> {
    let raw = match env::var(ENV_POLICY_PUBLIC_KEY) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let bytes = hex_decode(trimmed).map_err(|_| {
        CoreError::Validation(format!(
            "{ENV_POLICY_PUBLIC_KEY} must be 64 hex characters (an Ed25519 public key)"
        ))
    })?;
    if bytes.len() != 32 {
        return Err(CoreError::Validation(format!(
            "{ENV_POLICY_PUBLIC_KEY} must decode to 32 bytes, got {}",
            bytes.len()
        )));
    }
    Ok(Some(trimmed.to_ascii_lowercase()))
}

fn denied_evaluation(
    action: &str,
    tier: CapabilityTier,
    policy_id: Option<String>,
    reason: String,
) -> PolicyEvaluation {
    PolicyEvaluation {
        verdict: PolicyVerdict::Deny,
        effect: PolicyEffect::Deny,
        policy_id,
        org_id: None,
        policy_version: None,
        rule_id: None,
        reason: format!("{action} on this target denied: {reason}"),
        capability_tier: tier,
        evaluated_at_rfc3339: now_rfc3339(),
    }
}

/// Fail-closed policy gate wrapping [`SignedPolicyEvaluator`].
#[derive(Debug, Clone)]
pub struct PolicyGate {
    evaluator: SignedPolicyEvaluator,
    source: Option<PolicySource>,
    pinned_key: bool,
    load_error: Option<String>,
}

impl Default for PolicyGate {
    fn default() -> Self {
        Self::oss_default()
    }
}

impl PolicyGate {
    /// OSS standalone mode: no org policy configured (L1/L2 allow, L3 escalate).
    pub fn oss_default() -> Self {
        Self {
            evaluator: SignedPolicyEvaluator::default(),
            source: None,
            pinned_key: false,
            load_error: None,
        }
    }

    /// Wrap an already verified evaluator.
    pub fn from_evaluator(evaluator: SignedPolicyEvaluator) -> Self {
        Self {
            evaluator,
            source: None,
            pinned_key: false,
            load_error: None,
        }
    }

    /// Verify policy JSON text. Invalid policy text produces a fail-closed gate.
    pub fn from_text(text: &str, label: &str, pinned_key: Option<&str>) -> Self {
        match SignedPolicyEvaluator::from_signed_json(text, pinned_key) {
            Ok(evaluator) => Self {
                evaluator,
                source: None,
                pinned_key: pinned_key.is_some(),
                load_error: None,
            },
            Err(err) => Self {
                evaluator: SignedPolicyEvaluator::default(),
                source: None,
                pinned_key: pinned_key.is_some(),
                load_error: Some(format!("policy from {label} was rejected: {err}")),
            },
        }
    }

    /// Load and verify a policy source. Any failure is recorded as a fail-closed error.
    pub fn load(source: Option<PolicySource>, pinned_key: Option<String>) -> Self {
        let Some(source) = source else {
            return Self::oss_default();
        };
        let label = source.label();
        match source.load() {
            Ok(text) => {
                let mut gate = Self::from_text(&text, &label, pinned_key.as_deref());
                gate.source = Some(source);
                gate
            }
            Err(err) => Self {
                evaluator: SignedPolicyEvaluator::default(),
                source: Some(source),
                pinned_key: pinned_key.is_some(),
                load_error: Some(err.to_string()),
            },
        }
    }

    /// Resolve and load the policy for a CLI command or daemon start.
    pub fn load_resolved(explicit: Option<&str>, paths: &AppPaths) -> Self {
        let source = resolve_policy_source(explicit, paths);
        let pinned = match pinned_key_from_env() {
            Ok(key) => key,
            Err(err) => {
                return Self {
                    evaluator: SignedPolicyEvaluator::default(),
                    source,
                    pinned_key: false,
                    load_error: Some(err.to_string()),
                };
            }
        };
        Self::load(source, pinned)
    }

    /// True when an org policy source is configured (including failed loads).
    pub fn is_configured(&self) -> bool {
        self.source.is_some() || self.load_error.is_some() || !self.evaluator.is_unconfigured()
    }

    pub fn source_label(&self) -> Option<String> {
        self.source.as_ref().map(PolicySource::label)
    }

    /// Load failure that forces fail-closed denial.
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// The active verified policy, if any.
    pub fn active_policy(&self) -> Option<&OrgPolicy> {
        self.evaluator.active_policy()
    }

    /// Whether the active policy requires audit logging.
    pub fn audit_required(&self) -> bool {
        self.active_policy()
            .map(|policy| policy.audit.required)
            .unwrap_or(false)
    }

    /// Underlying verified evaluator for the control plane / workflow runner.
    pub fn evaluator(&self) -> SignedPolicyEvaluator {
        self.evaluator.clone()
    }

    /// Evaluate an action, fail-closed when the configured policy could not be loaded.
    pub fn evaluate_action(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> PolicyEvaluation {
        if let Some(err) = &self.load_error {
            return denied_evaluation(
                action,
                tier,
                Some("policy-load-failed".to_string()),
                format!("active org policy could not be loaded: {err}"),
            );
        }
        let evaluation = self.evaluator.evaluate_action(action, target, tier);
        // Defense in depth: a rejected evaluator must never allow anything.
        if let Some(reason) = self.evaluator.rejection_reason() {
            if evaluation.verdict != PolicyVerdict::Deny {
                return denied_evaluation(
                    action,
                    tier,
                    None,
                    format!("active org policy was rejected: {reason}"),
                );
            }
        }
        evaluation
    }

    /// Require an explicit `Allow`; escalation and denial become errors.
    pub fn require_allow(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> CoreResult<PolicyEvaluation> {
        let evaluation = self.evaluate_action(action, target, tier);
        match evaluation.verdict {
            PolicyVerdict::Allow => Ok(evaluation),
            PolicyVerdict::RequireEscalation => Err(CoreError::EscalationRequired(format!(
                "{action} on {target}: {}",
                evaluation.reason
            ))),
            PolicyVerdict::Deny => Err(CoreError::PolicyDenied(format!(
                "{action} on {target}: {}",
                evaluation.reason
            ))),
        }
    }

    /// Machine-readable policy status for `daemon.status`, `policy.status`, and reports.
    pub fn summary(&self) -> Value {
        let active = self.active_policy();
        let state = if self.load_error.is_some() {
            "load_failed"
        } else if active.is_some() {
            "active"
        } else if self.evaluator.rejection_reason().is_some() {
            "rejected"
        } else {
            "unconfigured"
        };
        let error = self
            .load_error
            .clone()
            .or_else(|| self.evaluator.rejection_reason().map(str::to_string));
        json!({
            "configured": self.is_configured(),
            "state": state,
            "source": self.source_label(),
            "pinned_key": self.pinned_key,
            "policy_id": active.map(|policy| policy.policy_id.clone()),
            "org_id": active.map(|policy| policy.org_id.clone()),
            "policy_version": active.map(|policy| policy.version),
            "expires_at": active.and_then(|policy| policy.expires_at.clone()),
            "max_capability_tier": active.map(|policy| policy.autonomy_ceiling.max_capability_tier.as_str()),
            "hootl_mode": active.and_then(|policy| serde_json::to_value(policy.autonomy_ceiling.hootl_mode).ok()),
            "audit_required": self.audit_required(),
            "error": error,
        })
    }
}

impl PolicyEvaluator for PolicyGate {
    fn evaluate(
        &self,
        action: &str,
        target: &str,
        capability_tier: CapabilityTier,
    ) -> BoxFuture<'_, CoreResult<PolicyDecision>> {
        let evaluation = self.evaluate_action(action, target, capability_tier);
        Box::pin(async move { Ok(evaluation.to_decision()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiflow_core::testing::sample_signed_org_policy;

    fn signed_policy_json() -> (String, [u8; 32], String) {
        let (policy, secret) = sample_signed_org_policy();
        let public_key = policy.signature.public_key_hex.clone();
        let json = serde_json::to_string(&policy).expect("serialize policy");
        (json, secret, public_key)
    }

    #[test]
    fn source_parsing_distinguishes_urls_and_files() {
        assert_eq!(PolicySource::parse("https://example.com/p.json"), PolicySource::Url("https://example.com/p.json".into()));
        assert_eq!(PolicySource::parse("http://127.0.0.1:8080/p.json"), PolicySource::Url("http://127.0.0.1:8080/p.json".into()));
        assert_eq!(PolicySource::parse(" ./policy.json "), PolicySource::File(PathBuf::from("./policy.json")));
    }

    #[test]
    fn verified_policy_allows_theme_targets_and_denies_other_targets() {
        let (json, _secret, public_key) = signed_policy_json();
        let gate = PolicyGate::from_text(&json, "test-policy", Some(&public_key));
        assert!(gate.is_configured());
        assert_eq!(gate.load_error(), None);
        assert_eq!(
            gate.active_policy().map(|policy| policy.policy_id.as_str()),
            Some("acme-hootl-2026")
        );

        let allowed = gate.evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme);
        assert_eq!(allowed.verdict, PolicyVerdict::Allow, "{}", allowed.reason);
        assert_eq!(allowed.policy_id.as_deref(), Some("acme-hootl-2026"));
        assert!(gate.require_allow("theme.apply", "editor", CapabilityTier::L1Theme).is_ok());

        let denied = gate.evaluate_action("theme.apply", "production-ssh", CapabilityTier::L1Theme);
        assert_eq!(denied.verdict, PolicyVerdict::Deny);
        assert!(matches!(
            gate.require_allow("theme.apply", "production-ssh", CapabilityTier::L1Theme),
            Err(CoreError::PolicyDenied(_))
        ));

        let summary = gate.summary();
        assert_eq!(summary["state"], "active");
        assert_eq!(summary["policy_id"], "acme-hootl-2026");
        assert_eq!(summary["audit_required"], true);
    }

    #[test]
    fn invalid_tampered_or_mispinned_policy_fails_closed() {
        let (json, _secret, _public_key) = signed_policy_json();

        let tampered = json.replace("acme-hootl-2026", "acme-hootl-2027");
        let gate = PolicyGate::from_text(&tampered, "tampered", None);
        assert!(gate.load_error().is_some());
        let evaluation = gate.evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme);
        assert_eq!(evaluation.verdict, PolicyVerdict::Deny);
        assert!(gate.require_allow("daemon.ping", "daemon", CapabilityTier::L1Theme).is_err());

        let wrong_key = "11".repeat(32);
        let gate = PolicyGate::from_text(&json, "mispinned", Some(&wrong_key));
        assert!(gate.load_error().is_some());
        assert_eq!(
            gate.evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme).verdict,
            PolicyVerdict::Deny
        );

        // Missing source file -> fail closed, not OSS default.
        let gate = PolicyGate::load(
            Some(PolicySource::File(PathBuf::from("/definitely/missing/org-policy.json"))),
            None,
        );
        assert_eq!(gate.summary()["state"], "load_failed");
        assert_eq!(
            gate.evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme).verdict,
            PolicyVerdict::Deny
        );
    }

    #[test]
    fn oss_default_matches_unconfigured_semantics() {
        let gate = PolicyGate::oss_default();
        assert!(!gate.is_configured());
        assert_eq!(gate.summary()["state"], "unconfigured");
        assert_eq!(
            gate.evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme).verdict,
            PolicyVerdict::Allow
        );
        assert_eq!(
            gate.evaluate_action("mode.switch", "workflow:demo", CapabilityTier::L2Workflow).verdict,
            PolicyVerdict::Allow
        );
        assert_eq!(
            gate.evaluate_action("shim:run", "shim:demo", CapabilityTier::L3Shim).verdict,
            PolicyVerdict::RequireEscalation
        );
    }
}
