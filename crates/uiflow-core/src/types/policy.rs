use serde::{Deserialize, Serialize};

use crate::crypto::{hex_encode, sha256_hex, sign_ed25519, verify_ed25519};
use crate::error::{CoreError, CoreResult};
use crate::types::{CapabilityTier, EventSeverity};
use crate::SCHEMA_VERSION_V1;
use ed25519_dalek::SigningKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HootlMode {
    ObserveOnly,
    ApproveL3,
    BoundedAutonomous,
    FullLockdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyEffect {
    Allow,
    Deny,
    Escalate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscalationChannelKind {
    Webhook,
    Slack,
    Pagerduty,
    Email,
    LocalPrompt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutonomyCeiling {
    pub max_capability_tier: CapabilityTier,
    pub hootl_mode: HootlMode,
    pub allowed_targets: Vec<String>,
    pub denied_targets: Vec<String>,
    pub allowed_registries: Vec<String>,
    pub require_signed_packages: bool,
    pub allow_unsigned_local_dev: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRule {
    pub id: String,
    pub effect: PolicyEffect,
    pub capability_tier: CapabilityTier,
    pub action_pattern: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscalationChannel {
    pub id: String,
    pub kind: EscalationChannelKind,
    pub target: String,
    pub severity_min: EventSeverity,
    pub timeout_secs: u64,
    pub fallback_effect: PolicyEffect,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditPolicyConfig {
    pub required: bool,
    pub retention_days: u32,
    pub hash_algorithm: String,
    pub remote_sink_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySignature {
    pub key_id: String,
    pub algorithm: String,
    pub public_key_hex: String,
    pub signature_hex: String,
    pub signed_payload_sha256: String,
}

/// Complete frozen Ed25519-signed `org-policy.v1.json` contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgPolicy {
    pub schema_version: String,
    pub policy_id: String,
    pub org_id: String,
    pub version: u64,
    pub issued_at: String,
    pub expires_at: Option<String>,
    pub autonomy_ceiling: AutonomyCeiling,
    pub rules: Vec<PolicyRule>,
    pub escalation_channels: Vec<EscalationChannel>,
    pub audit: AuditPolicyConfig,
    pub signature: PolicySignature,
}

#[derive(Serialize)]
struct UnsignedPolicyPayload<'a> {
    schema_version: &'a str,
    policy_id: &'a str,
    org_id: &'a str,
    version: u64,
    issued_at: &'a str,
    expires_at: &'a Option<String>,
    autonomy_ceiling: &'a AutonomyCeiling,
    rules: &'a [PolicyRule],
    escalation_channels: &'a [EscalationChannel],
    audit: &'a AuditPolicyConfig,
}

impl OrgPolicy {
    /// Deterministic JSON bytes covered by the Ed25519 signature.
    pub fn canonical_signing_bytes(&self) -> CoreResult<Vec<u8>> {
        let payload = UnsignedPolicyPayload {
            schema_version: &self.schema_version,
            policy_id: &self.policy_id,
            org_id: &self.org_id,
            version: self.version,
            issued_at: &self.issued_at,
            expires_at: &self.expires_at,
            autonomy_ceiling: &self.autonomy_ceiling,
            rules: &self.rules,
            escalation_channels: &self.escalation_channels,
            audit: &self.audit,
        };
        serde_json::to_vec(&payload).map_err(CoreError::from)
    }

    /// Sign this policy in-place with an Ed25519 secret key.
    pub fn sign_with_key(&mut self, key_id: impl Into<String>, secret_key: &[u8; 32]) -> CoreResult<()> {
        let bytes = self.canonical_signing_bytes()?;
        let digest = sha256_hex(&bytes);
        let sig_hex = sign_ed25519(secret_key, &bytes);
        let pk_hex = hex_encode(&SigningKey::from_bytes(secret_key).verifying_key().to_bytes());
        self.signature = PolicySignature {
            key_id: key_id.into(),
            algorithm: "ed25519".to_string(),
            public_key_hex: pk_hex,
            signature_hex: sig_hex,
            signed_payload_sha256: digest,
        };
        Ok(())
    }

    /// Validate structural invariants, SHA-256 payload digest, and Ed25519 signature.
    pub fn verify_signature(&self) -> CoreResult<()> {
        if self.schema_version != SCHEMA_VERSION_V1 {
            return Err(CoreError::Validation(format!(
                "unsupported org-policy schema_version: {}",
                self.schema_version
            )));
        }
        if self.audit.hash_algorithm != "sha256" {
            return Err(CoreError::Validation("audit.hash_algorithm must be sha256".into()));
        }
        if self.signature.algorithm != "ed25519" {
            return Err(CoreError::InvalidSignature(
                "signature.algorithm must be ed25519".into(),
            ));
        }
        let bytes = self.canonical_signing_bytes()?;
        let actual_digest = sha256_hex(&bytes);
        if actual_digest != self.signature.signed_payload_sha256 {
            return Err(CoreError::DigestMismatch {
                expected: self.signature.signed_payload_sha256.clone(),
                actual: actual_digest,
            });
        }
        verify_ed25519(
            &self.signature.public_key_hex,
            &bytes,
            &self.signature.signature_hex,
        )
    }
}
