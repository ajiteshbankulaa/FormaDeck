use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::crypto::sha256_hex;
use crate::error::{CoreError, CoreResult};
use crate::types::CapabilityTier;
use crate::SCHEMA_VERSION_V1;

/// Genesis `prev_hash` for sequence 0 in a SHA-256 hash-chained audit ledger.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditActorKind {
    User,
    Agent,
    Workflow,
    PolicyEngine,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditActor {
    pub kind: AuditActorKind,
    pub id: String,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDecision {
    Allow,
    Deny,
    Escalated,
    Error,
}

/// Complete frozen SHA-256 hash-chained `audit-entry.v1.json` record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub schema_version: String,
    pub seq: u64,
    pub timestamp_rfc3339: String,
    pub actor: AuditActor,
    pub action: String,
    pub target: String,
    pub capability_tier: CapabilityTier,
    pub decision: AuditDecision,
    pub policy_id: Option<String>,
    pub reason: String,
    pub metadata: Map<String, Value>,
    pub prev_hash: String,
    pub entry_hash: String,
    pub signature_ed25519: Option<String>,
}

#[derive(Serialize)]
struct HashableAuditEntry<'a> {
    schema_version: &'a str,
    seq: u64,
    timestamp_rfc3339: &'a str,
    actor: &'a AuditActor,
    action: &'a str,
    target: &'a str,
    capability_tier: CapabilityTier,
    decision: AuditDecision,
    policy_id: &'a Option<String>,
    reason: &'a str,
    metadata: &'a Map<String, Value>,
    prev_hash: &'a str,
}

impl AuditEntry {
    /// Compute the deterministic SHA-256 hash for this entry excluding `entry_hash` and signature.
    pub fn compute_hash(&self) -> CoreResult<String> {
        let hashable = HashableAuditEntry {
            schema_version: &self.schema_version,
            seq: self.seq,
            timestamp_rfc3339: &self.timestamp_rfc3339,
            actor: &self.actor,
            action: &self.action,
            target: &self.target,
            capability_tier: self.capability_tier,
            decision: self.decision,
            policy_id: &self.policy_id,
            reason: &self.reason,
            metadata: &self.metadata,
            prev_hash: &self.prev_hash,
        };
        let bytes = serde_json::to_vec(&hashable).map_err(CoreError::from)?;
        Ok(sha256_hex(&bytes))
    }

    /// Assign sequence number, previous hash, schema version, and compute `entry_hash`.
    pub fn finalize(&mut self, seq: u64, prev_hash: impl Into<String>) -> CoreResult<()> {
        self.schema_version = SCHEMA_VERSION_V1.to_string();
        self.seq = seq;
        self.prev_hash = prev_hash.into();
        self.entry_hash = self.compute_hash()?;
        Ok(())
    }
}

/// Verify an entire ordered slice of hash-chained audit entries starting at genesis.
pub fn verify_audit_chain(entries: &[AuditEntry]) -> CoreResult<()> {
    let mut expected_prev = GENESIS_HASH.to_string();
    for (idx, entry) in entries.iter().enumerate() {
        let expected_seq = idx as u64;
        if entry.seq != expected_seq {
            return Err(CoreError::AuditChainBroken(format!(
                "sequence mismatch at index {idx}: expected {expected_seq}, got {}",
                entry.seq
            )));
        }
        if entry.prev_hash != expected_prev {
            return Err(CoreError::AuditChainBroken(format!(
                "prev_hash mismatch at seq {}: expected {expected_prev}, got {}",
                entry.seq, entry.prev_hash
            )));
        }
        let recomputed = entry.compute_hash()?;
        if recomputed != entry.entry_hash {
            return Err(CoreError::AuditChainBroken(format!(
                "entry_hash tamper detected at seq {}: expected {}, got {recomputed}",
                entry.seq, entry.entry_hash
            )));
        }
        expected_prev = entry.entry_hash.clone();
    }
    Ok(())
}
