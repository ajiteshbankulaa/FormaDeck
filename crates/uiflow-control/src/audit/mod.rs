//! Append-only SHA-256 hash-chained audit ledger, tamper detection, and
//! non-blocking OpenTelemetry (OTLP/HTTP) export.

pub mod ledger;
pub mod otel;

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value};
use uiflow_core::{
    AuditActor, AuditDecision, AuditEntry, AuditSink, BoxFuture, CapabilityTier, CoreResult,
    InMemoryAuditSink, SCHEMA_VERSION_V1, GENESIS_HASH,
};

pub use ledger::{verify_chain, ChainStatus, HashChainedLedger};
pub use otel::{OtelConfig, OtelExporter, OtelStats};

use crate::util::now_rfc3339;

/// Build an unfinalized audit entry. The sink assigns `seq`, `prev_hash`, and
/// `entry_hash` when it appends the entry.
#[allow(clippy::too_many_arguments)]
pub fn pending_entry(
    actor: AuditActor,
    action: impl Into<String>,
    target: impl Into<String>,
    capability_tier: CapabilityTier,
    decision: AuditDecision,
    policy_id: Option<String>,
    reason: impl Into<String>,
    metadata: Map<String, Value>,
) -> AuditEntry {
    AuditEntry {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        seq: 0,
        timestamp_rfc3339: now_rfc3339(),
        actor,
        action: action.into(),
        target: target.into(),
        capability_tier,
        decision,
        policy_id,
        reason: reason.into(),
        metadata,
        prev_hash: GENESIS_HASH.to_string(),
        entry_hash: String::new(),
        signature_ed25519: None,
    }
}

/// Audit facade combining an [`AuditSink`] with an optional non-blocking
/// [`OtelExporter`].
#[derive(Clone)]
pub struct AuditService {
    pub sink: Arc<dyn AuditSink>,
    pub otel: Option<Arc<OtelExporter>>,
}

impl Default for AuditService {
    fn default() -> Self {
        Self {
            sink: Arc::new(InMemoryAuditSink::new()),
            otel: None,
        }
    }
}

impl AuditService {
    /// Wrap an existing sink (no telemetry export).
    pub fn new(sink: Arc<dyn AuditSink>) -> Self {
        Self { sink, otel: None }
    }

    /// Wrap an existing sink and enable non-blocking OTLP export.
    pub fn with_otel(sink: Arc<dyn AuditSink>, otel: Arc<OtelExporter>) -> Self {
        Self {
            sink,
            otel: Some(otel),
        }
    }

    /// Open a hash-chained `ledger.jsonl` file as the backing sink.
    pub fn with_ledger(path: impl Into<PathBuf>) -> CoreResult<Self> {
        let ledger = HashChainedLedger::open(path)?;
        Ok(Self::new(Arc::new(ledger)))
    }

    /// Append an entry to the ledger and offer it to the OTLP exporter
    /// without blocking on network I/O.
    pub async fn record(&self, entry: AuditEntry) -> CoreResult<AuditEntry> {
        let stored = self.sink.append(entry).await?;
        if let Some(otel) = &self.otel {
            otel.try_enqueue(stored.clone());
        }
        Ok(stored)
    }

    pub async fn verify(&self) -> CoreResult<()> {
        self.sink.verify_integrity().await
    }

    pub async fn latest_hash(&self) -> CoreResult<String> {
        self.sink.latest_hash().await
    }
}

impl AuditSink for AuditService {
    fn append(&self, entry: AuditEntry) -> BoxFuture<'_, CoreResult<AuditEntry>> {
        Box::pin(async move { self.record(entry).await })
    }

    fn latest_hash(&self) -> BoxFuture<'_, CoreResult<String>> {
        self.sink.latest_hash()
    }

    fn verify_integrity(&self) -> BoxFuture<'_, CoreResult<()>> {
        self.sink.verify_integrity()
    }
}
