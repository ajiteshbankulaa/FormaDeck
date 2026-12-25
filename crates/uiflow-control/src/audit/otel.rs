//! Non-blocking bounded-ring-buffer OpenTelemetry (OTLP/HTTP JSON) exporter.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::Notify;
use uiflow_core::{AuditDecision, AuditEntry, CoreError, CoreResult};

use crate::util::{now_unix, parse_rfc3339, HttpPoster, TcpHttpPoster};

/// Configuration for the OTLP/HTTP logs exporter.
#[derive(Debug, Clone)]
pub struct OtelConfig {
    /// Collector base URL, e.g. `http://127.0.0.1:4318`.
    pub endpoint: String,
    /// Logs signal path appended to `endpoint`.
    pub logs_path: String,
    /// `service.name` resource attribute.
    pub service_name: String,
    /// Maximum entries kept in the in-memory ring buffer.
    pub max_queue_size: usize,
    /// Maximum entries per OTLP request.
    pub batch_size: usize,
    /// Background flush interval.
    pub flush_interval: Duration,
    /// Per-request HTTP timeout.
    pub request_timeout: Duration,
}

impl Default for OtelConfig {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:4318".to_string(),
            logs_path: "/v1/logs".to_string(),
            service_name: "formadeck-control".to_string(),
            max_queue_size: 512,
            batch_size: 64,
            flush_interval: Duration::from_millis(250),
            request_timeout: Duration::from_secs(5),
        }
    }
}

/// Exporter counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OtelStats {
    pub enqueued: u64,
    pub dropped: u64,
    pub exported: u64,
    pub failed_batches: u64,
}

/// Bounded, non-blocking OTLP/HTTP exporter. Enqueue never awaits I/O; when
/// the ring buffer is full the oldest entry is dropped.
pub struct OtelExporter {
    config: OtelConfig,
    queue: Mutex<VecDeque<AuditEntry>>,
    notify: Notify,
    poster: Arc<dyn HttpPoster>,
    enqueued: AtomicU64,
    dropped: AtomicU64,
    exported: AtomicU64,
    failed_batches: AtomicU64,
}

impl std::fmt::Debug for OtelExporter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtelExporter")
            .field("endpoint", &self.config.endpoint)
            .field("max_queue_size", &self.config.max_queue_size)
            .finish_non_exhaustive()
    }
}

impl OtelExporter {
    pub fn new(config: OtelConfig) -> Self {
        Self::with_poster(config, Arc::new(TcpHttpPoster))
    }

    /// Construct with an injected HTTP poster (tests or TLS-capable clients).
    pub fn with_poster(config: OtelConfig, poster: Arc<dyn HttpPoster>) -> Self {
        Self {
            config,
            queue: Mutex::new(VecDeque::new()),
            notify: Notify::new(),
            poster,
            enqueued: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            exported: AtomicU64::new(0),
            failed_batches: AtomicU64::new(0),
        }
    }

    pub fn config(&self) -> &OtelConfig {
        &self.config
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<AuditEntry>> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Push an entry into the ring buffer without blocking. Returns `true` if
    /// the entry was stored without dropping an older one.
    pub fn try_enqueue(&self, entry: AuditEntry) -> bool {
        let max = self.config.max_queue_size.max(1);
        let mut dropped_oldest = false;
        {
            let mut queue = self.queue();
            while queue.len() >= max {
                queue.pop_front();
                dropped_oldest = true;
            }
            queue.push_back(entry);
        }
        self.enqueued.fetch_add(1, Ordering::Relaxed);
        if dropped_oldest {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        self.notify.notify_one();
        !dropped_oldest
    }

    pub fn pending_len(&self) -> usize {
        self.queue().len()
    }

    pub fn stats(&self) -> OtelStats {
        OtelStats {
            enqueued: self.enqueued.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            exported: self.exported.load(Ordering::Relaxed),
            failed_batches: self.failed_batches.load(Ordering::Relaxed),
        }
    }

    /// Remove up to `max` entries from the front of the ring buffer.
    pub fn drain_batch(&self, max: usize) -> Vec<AuditEntry> {
        let mut queue = self.queue();
        let take = max.min(queue.len());
        queue.drain(..take).collect()
    }

    /// Build an OTLP/HTTP JSON `ExportLogsServiceRequest` for `entries`.
    pub fn build_otlp_payload(&self, entries: &[AuditEntry]) -> Value {
        let records: Vec<Value> = entries.iter().map(audit_entry_to_log_record).collect();
        json!({
            "resourceLogs": [{
                "resource": {
                    "attributes": [
                        { "key": "service.name", "value": { "stringValue": self.config.service_name } },
                        { "key": "telemetry.sdk.name", "value": { "stringValue": "formadeck-otel-http" } },
                        { "key": "telemetry.sdk.language", "value": { "stringValue": "rust" } }
                    ]
                },
                "scopeLogs": [{
                    "scope": { "name": "uiflow-control", "version": env!("CARGO_PKG_VERSION") },
                    "logRecords": records
                }]
            }]
        })
    }

    /// Export one batch synchronously (used by the background loop and tests).
    pub async fn flush_once(&self) -> CoreResult<usize> {
        let batch = self.drain_batch(self.config.batch_size.max(1));
        if batch.is_empty() {
            return Ok(0);
        }
        let payload = self.build_otlp_payload(&batch);
        let body = serde_json::to_vec(&payload)?;
        let url = format!(
            "{}{}",
            self.config.endpoint.trim_end_matches('/'),
            self.config.logs_path
        );
        let headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        let result = self
            .poster
            .post(&url, &headers, &body, self.config.request_timeout)
            .await;
        match result {
            Ok(response) if (200..300).contains(&response.status) => {
                self.exported.fetch_add(batch.len() as u64, Ordering::Relaxed);
                Ok(batch.len())
            }
            Ok(response) => {
                self.failed_batches.fetch_add(1, Ordering::Relaxed);
                Err(CoreError::Internal(format!(
                    "OTLP collector returned HTTP {}",
                    response.status
                )))
            }
            Err(err) => {
                self.failed_batches.fetch_add(1, Ordering::Relaxed);
                Err(err)
            }
        }
    }

    /// Drain every queued entry in batches. Stops on the first export failure.
    pub async fn flush_all(&self) -> CoreResult<usize> {
        let mut total = 0usize;
        loop {
            let exported = self.flush_once().await?;
            if exported == 0 {
                return Ok(total);
            }
            total += exported;
        }
    }

    /// Spawn the background export loop. The loop never blocks enqueue and
    /// drops failed batches instead of retrying unboundedly.
    pub fn start(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let interval = self.config.flush_interval.max(Duration::from_millis(10));
            loop {
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(interval) => {}
                }
                let _ = self.flush_all().await;
            }
        })
    }
}

fn audit_entry_to_log_record(entry: &AuditEntry) -> Value {
    let time_secs = parse_rfc3339(&entry.timestamp_rfc3339).unwrap_or_else(now_unix);
    let time_unix_nano = time_secs.saturating_mul(1_000_000_000).to_string();
    let (severity_number, severity_text) = match entry.decision {
        AuditDecision::Allow => (9, "INFO"),
        AuditDecision::Deny | AuditDecision::Escalated => (13, "WARN"),
        AuditDecision::Error => (17, "ERROR"),
    };
    let decision = match entry.decision {
        AuditDecision::Allow => "allow",
        AuditDecision::Deny => "deny",
        AuditDecision::Escalated => "escalated",
        AuditDecision::Error => "error",
    };
    let body_text = format!(
        "{} {} -> {} ({})",
        decision, entry.action, entry.target, entry.reason
    );
    json!({
        "timeUnixNano": time_unix_nano,
        "observedTimeUnixNano": time_unix_nano,
        "severityNumber": severity_number,
        "severityText": severity_text,
        "body": { "stringValue": body_text },
        "attributes": [
            { "key": "formadeck.seq", "value": { "intValue": entry.seq.to_string() } },
            { "key": "formadeck.actor.kind", "value": { "stringValue": actor_kind_str(entry) } },
            { "key": "formadeck.actor.id", "value": { "stringValue": entry.actor.id } },
            { "key": "formadeck.action", "value": { "stringValue": entry.action } },
            { "key": "formadeck.target", "value": { "stringValue": entry.target } },
            { "key": "formadeck.capability_tier", "value": { "stringValue": entry.capability_tier.as_str() } },
            { "key": "formadeck.decision", "value": { "stringValue": decision } },
            { "key": "formadeck.policy_id", "value": { "stringValue": entry.policy_id.clone().unwrap_or_default() } },
            { "key": "formadeck.reason", "value": { "stringValue": entry.reason } },
            { "key": "formadeck.prev_hash", "value": { "stringValue": entry.prev_hash } },
            { "key": "formadeck.entry_hash", "value": { "stringValue": entry.entry_hash } }
        ]
    })
}

fn actor_kind_str(entry: &AuditEntry) -> &'static str {
    use uiflow_core::AuditActorKind;
    match entry.actor.kind {
        AuditActorKind::User => "user",
        AuditActorKind::Agent => "agent",
        AuditActorKind::Workflow => "workflow",
        AuditActorKind::PolicyEngine => "policy_engine",
        AuditActorKind::System => "system",
    }
}
