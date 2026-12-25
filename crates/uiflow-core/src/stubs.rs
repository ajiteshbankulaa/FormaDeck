use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::error::{CoreError, CoreResult};
use crate::traits::{AuditSink, PolicyEvaluator, SyncProvider};
use crate::types::{
    verify_audit_chain, AuditEntry, CapabilityTier, PolicyDecision, PolicyEffect, SyncEnvelope,
    GENESIS_HASH,
};
use crate::BoxFuture;

/// Standalone OSS no-op implementation of [`SyncProvider`].
/// Allows the open-source workspace to build and run cleanly without cloud sync.
#[derive(Debug, Default, Clone)]
pub struct NoopSyncProvider;

impl SyncProvider for NoopSyncProvider {
    fn provider_name(&self) -> &str {
        "oss-noop"
    }

    fn push(&self, _envelope: &SyncEnvelope) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async { Ok(()) })
    }

    fn pull(&self, _namespace: &str) -> BoxFuture<'_, CoreResult<Option<SyncEnvelope>>> {
        Box::pin(async { Ok(None) })
    }
}

/// In-memory SHA-256 hash-chained [`AuditSink`] suitable for OSS dev and tests.
#[derive(Debug, Default, Clone)]
pub struct InMemoryAuditSink {
    entries: Arc<Mutex<Vec<AuditEntry>>>,
}

impl InMemoryAuditSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> CoreResult<Vec<AuditEntry>> {
        self.entries
            .lock()
            .map(|g| g.clone())
            .map_err(|_| CoreError::Internal("audit mutex poisoned".into()))
    }
}

impl AuditSink for InMemoryAuditSink {
    fn append(&self, mut entry: AuditEntry) -> BoxFuture<'_, CoreResult<AuditEntry>> {
        let entries = self.entries.clone();
        Box::pin(async move {
            let mut guard = entries
                .lock()
                .map_err(|_| CoreError::Internal("audit mutex poisoned".into()))?;
            let seq = guard.len() as u64;
            let prev = guard
                .last()
                .map(|e| e.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string());
            entry.finalize(seq, prev)?;
            guard.push(entry.clone());
            Ok(entry)
        })
    }

    fn latest_hash(&self) -> BoxFuture<'_, CoreResult<String>> {
        let entries = self.entries.clone();
        Box::pin(async move {
            let guard = entries
                .lock()
                .map_err(|_| CoreError::Internal("audit mutex poisoned".into()))?;
            Ok(guard
                .last()
                .map(|e| e.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string()))
        })
    }

    fn verify_integrity(&self) -> BoxFuture<'_, CoreResult<()>> {
        let entries = self.entries.clone();
        Box::pin(async move {
            let guard = entries
                .lock()
                .map_err(|_| CoreError::Internal("audit mutex poisoned".into()))?;
            verify_audit_chain(&guard)
        })
    }
}

/// Append-only local JSONL file implementation of [`AuditSink`].
#[derive(Debug, Clone)]
pub struct LocalJsonlAuditSink {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl LocalJsonlAuditSink {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    fn load_entries(&self) -> CoreResult<Vec<AuditEntry>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.path)?;
        let reader = BufReader::new(file);
        let mut out = Vec::new();
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let entry: AuditEntry = serde_json::from_str(&line)?;
            out.push(entry);
        }
        Ok(out)
    }
}

impl AuditSink for LocalJsonlAuditSink {
    fn append(&self, mut entry: AuditEntry) -> BoxFuture<'_, CoreResult<AuditEntry>> {
        let sink = self.clone();
        Box::pin(async move {
            let _guard = sink
                .lock
                .lock()
                .map_err(|_| CoreError::Internal("audit file mutex poisoned".into()))?;
            if let Some(parent) = sink.path.parent() {
                fs::create_dir_all(parent)?;
            }
            let existing = sink.load_entries()?;
            let seq = existing.len() as u64;
            let prev = existing
                .last()
                .map(|e| e.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string());
            entry.finalize(seq, prev)?;

            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&sink.path)?;
            let line = serde_json::to_string(&entry)?;
            writeln!(file, "{line}")?;
            Ok(entry)
        })
    }

    fn latest_hash(&self) -> BoxFuture<'_, CoreResult<String>> {
        let sink = self.clone();
        Box::pin(async move {
            let _guard = sink
                .lock
                .lock()
                .map_err(|_| CoreError::Internal("audit file mutex poisoned".into()))?;
            let existing = sink.load_entries()?;
            Ok(existing
                .last()
                .map(|e| e.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string()))
        })
    }

    fn verify_integrity(&self) -> BoxFuture<'_, CoreResult<()>> {
        let sink = self.clone();
        Box::pin(async move {
            let _guard = sink
                .lock
                .lock()
                .map_err(|_| CoreError::Internal("audit file mutex poisoned".into()))?;
            let existing = sink.load_entries()?;
            verify_audit_chain(&existing)
        })
    }
}

/// Default standalone OSS [`PolicyEvaluator`]: allows `L1_THEME` and `L2_WORKFLOW`,
/// and escalates `L3_SHIM` actions for explicit user opt-in.
#[derive(Debug, Default, Clone)]
pub struct OssDefaultPolicyEvaluator;

impl PolicyEvaluator for OssDefaultPolicyEvaluator {
    fn evaluate(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> BoxFuture<'_, CoreResult<PolicyDecision>> {
        let (effect, reason) = match tier {
            CapabilityTier::L1Theme | CapabilityTier::L2Workflow => (
                PolicyEffect::Allow,
                format!("OSS default allows {} on {target} for {action}", tier.as_str()),
            ),
            CapabilityTier::L3Shim => (
                PolicyEffect::Escalate,
                format!("OSS default requires explicit opt-in for L3_SHIM action '{action}'"),
            ),
        };
        Box::pin(async move {
            Ok(PolicyDecision {
                effect,
                policy_id: Some("oss-default".to_string()),
                rule_id: None,
                reason,
                capability_tier: tier,
            })
        })
    }
}
