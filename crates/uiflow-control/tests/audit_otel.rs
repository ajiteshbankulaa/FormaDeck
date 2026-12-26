mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uiflow_control::audit::{
    pending_entry, verify_chain, AuditService, HashChainedLedger, OtelConfig, OtelExporter,
};
use uiflow_control::util::{HttpPoster, HttpResponse};
use uiflow_core::{
    AuditActor, AuditActorKind, AuditDecision, AuditEntry, AuditSink, BoxFuture, CapabilityTier,
    CoreError, CoreResult, InMemoryAuditSink,
};

fn test_entry(action: &str, decision: AuditDecision) -> AuditEntry {
    pending_entry(
        AuditActor {
            kind: AuditActorKind::Agent,
            id: "agent-a".into(),
            session_id: Some("sess-1".into()),
        },
        action,
        "workspace",
        CapabilityTier::L2Workflow,
        decision,
        Some("oss-default".into()),
        "test reason",
        serde_json::Map::new(),
    )
}

#[tokio::test]
async fn ledger_is_hash_chained_and_detects_tampering() {
    let dir = common::TempDir::new("ledger");
    let path = dir.file("state/ledger.jsonl");
    let ledger = HashChainedLedger::open(&path).expect("open ledger");
    assert_eq!(
        ledger.latest_hash().expect("latest hash"),
        uiflow_core::GENESIS_HASH
    );

    let first = ledger
        .append_entry(test_entry("mcp.tool.swarm_register", AuditDecision::Allow))
        .expect("append first");
    assert_eq!(first.seq, 0);
    assert_eq!(first.prev_hash, uiflow_core::GENESIS_HASH);
    assert_eq!(first.entry_hash, first.compute_hash().expect("compute hash"));
    assert_eq!(first.schema_version, "1.0.0");

    let second = AuditSink::append(
        &ledger,
        test_entry("mcp.tool.lease_paths", AuditDecision::Allow),
    )
    .await
    .expect("append second");
    assert_eq!(second.seq, 1);
    assert_eq!(second.prev_hash, first.entry_hash);
    assert_eq!(ledger.latest_hash().expect("latest hash"), second.entry_hash);

    let status = verify_chain(&path).expect("verify chain");
    assert_eq!(status.entries, 2);
    assert_eq!(status.head_hash, second.entry_hash);
    ledger.verify_integrity().await.expect("integrity");

    // Reopening continues the chain from genesis.
    let reopened = HashChainedLedger::open(&path).expect("reopen");
    let third = reopened
        .append_entry(test_entry("mcp.tool.equip_skills", AuditDecision::Allow))
        .expect("append third");
    assert_eq!(third.seq, 2);
    assert_eq!(third.prev_hash, second.entry_hash);
    assert_eq!(verify_chain(&path).expect("verify").entries, 3);

    // Tampering with any stored field is detected and blocks further appends.
    let raw = std::fs::read_to_string(&path).expect("read ledger");
    let tampered = raw.replacen("\"test reason\"", "\"tampered reason\"", 1);
    assert_ne!(raw, tampered);
    let tampered_path = dir.file("tampered.jsonl");
    std::fs::write(&tampered_path, &tampered).expect("write tampered");
    let err = verify_chain(&tampered_path).expect_err("tamper must be detected");
    assert!(
        matches!(err, CoreError::AuditChainBroken(_)),
        "unexpected error: {err}"
    );
    assert!(HashChainedLedger::open(&tampered_path).is_err());

    // Corrupt JSON is detected as a broken chain.
    let corrupt_path = dir.file("corrupt.jsonl");
    std::fs::write(&corrupt_path, "{not json}\n").expect("write corrupt");
    assert!(matches!(
        verify_chain(&corrupt_path),
        Err(CoreError::AuditChainBroken(_))
    ));

    // Deleting a middle record breaks sequence continuity.
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 3);
    let truncated_path = dir.file("truncated.jsonl");
    std::fs::write(&truncated_path, format!("{}\n{}\n", lines[0], lines[2])).expect("write");
    assert!(verify_chain(&truncated_path).is_err());

    // A missing ledger is a valid empty chain.
    let empty = verify_chain(dir.file("missing.jsonl")).expect("empty chain");
    assert_eq!(empty.entries, 0);

    // Two concurrently open handles to the same ledger file stay chain-valid.
    let shared_path = dir.file("shared.jsonl");
    let handle_a = HashChainedLedger::open(&shared_path).expect("open A");
    let handle_b = HashChainedLedger::open(&shared_path).expect("open B");
    let e0 = handle_a
        .append_entry(test_entry("theme.apply", AuditDecision::Allow))
        .expect("append A");
    let e1 = handle_b
        .append_entry(test_entry("theme.apply", AuditDecision::Allow))
        .expect("append B");
    assert_eq!(e0.seq, 0);
    assert_eq!(e1.seq, 1);
    assert_eq!(e1.prev_hash, e0.entry_hash);
    assert_eq!(verify_chain(&shared_path).expect("verify shared").entries, 2);
    assert_eq!(empty.head_hash, uiflow_core::GENESIS_HASH);
}

#[tokio::test]
async fn audit_service_records_into_ledger_and_in_memory_sink() {
    let dir = common::TempDir::new("audit-service");
    let path = dir.file("ledger.jsonl");
    let service = AuditService::with_ledger(&path).expect("open service");
    let stored = service
        .record(test_entry("mcp.tool.swarm_heartbeat", AuditDecision::Allow))
        .await
        .expect("record");
    assert_eq!(stored.seq, 0);
    let stored_second = AuditSink::append(
        &service,
        test_entry("mcp.tool.request_escalation", AuditDecision::Escalated),
    )
    .await
    .expect("append via AuditSink");
    assert_eq!(stored_second.seq, 1);
    assert_eq!(stored_second.prev_hash, stored.entry_hash);
    service.verify().await.expect("verify sink");
    assert_eq!(
        service.latest_hash().await.expect("latest hash"),
        stored_second.entry_hash
    );
    assert_eq!(verify_chain(&path).expect("verify file").entries, 2);

    let default_service = AuditService::default();
    default_service
        .record(test_entry("x", AuditDecision::Allow))
        .await
        .expect("record in memory");
    default_service.verify().await.expect("in-memory verify");
    let snapshot = InMemoryAuditSink::new();
    let sink_entry = snapshot
        .append(test_entry("y", AuditDecision::Deny))
        .await
        .expect("in-memory sink append");
    assert_eq!(sink_entry.seq, 0);
}

#[derive(Clone, Default)]
struct Collector {
    received: Arc<Mutex<Vec<Value>>>,
    status: Arc<Mutex<u16>>,
}

async fn collect_handler(
    State(state): State<Collector>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    state.received.lock().await.push(parsed);
    let status = *state.status.lock().await;
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
        Json(json!({})),
    )
}

fn log_records(request: &Value) -> Vec<Value> {
    request["resourceLogs"][0]["scopeLogs"][0]["logRecords"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn record_action(record: &Value) -> String {
    record["attributes"]
        .as_array()
        .and_then(|attrs| {
            attrs
                .iter()
                .find(|attr| attr["key"] == "formadeck.action")
                .and_then(|attr| attr["value"]["stringValue"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn otlp_exporter_is_bounded_and_exports_batches() {
    let collector = Collector::default();
    *collector.status.lock().await = 200;
    let router = Router::new()
        .route("/v1/logs", post(collect_handler))
        .with_state(collector.clone());
    let server = common::TestServer::start(router).await;

    let config = OtelConfig {
        endpoint: server.url(""),
        max_queue_size: 3,
        batch_size: 2,
        flush_interval: Duration::from_millis(20),
        request_timeout: Duration::from_secs(5),
        ..OtelConfig::default()
    };
    let exporter = OtelExporter::new(config);
    let mut previous = uiflow_core::GENESIS_HASH.to_string();
    for index in 0..5u64 {
        let mut item = test_entry(&format!("action.{index}"), AuditDecision::Allow);
        item.finalize(index, previous.clone()).expect("finalize entry");
        previous = item.entry_hash.clone();
        let accepted = exporter.try_enqueue(item);
        assert_eq!(accepted, index < 3, "entry {index} should evict the oldest once full");
    }
    assert_eq!(exporter.pending_len(), 3);
    let stats = exporter.stats();
    assert_eq!(stats.enqueued, 5);
    assert_eq!(stats.dropped, 2);
    assert_eq!(stats.exported, 0);

    let exported = exporter.flush_all().await.expect("flush all");
    assert_eq!(exported, 3);
    assert_eq!(exporter.stats().exported, 3);
    assert_eq!(exporter.pending_len(), 0);
    assert_eq!(exporter.flush_all().await.expect("empty flush"), 0);

    let received = collector.received.lock().await.clone();
    assert_eq!(received.len(), 2);
    assert_eq!(log_records(&received[0]).len(), 2);
    assert_eq!(log_records(&received[1]).len(), 1);

    let resource_attrs = received[0]["resourceLogs"][0]["resource"]["attributes"]
        .as_array()
        .expect("resource attributes");
    assert!(resource_attrs
        .iter()
        .any(|attr| attr["key"] == "service.name" && attr["value"]["stringValue"] == "formadeck-control"));
    assert_eq!(
        received[0]["resourceLogs"][0]["scopeLogs"][0]["scope"]["name"],
        "uiflow-control"
    );

    let actions: Vec<String> = received
        .iter()
        .flat_map(log_records)
        .map(|record| record_action(&record))
        .collect();
    assert_eq!(actions, vec!["action.2", "action.3", "action.4"]);

    let record = &log_records(&received[0])[0];
    assert!(record["timeUnixNano"].as_str().is_some());
    assert_eq!(record["severityText"], "INFO");
    assert!(record["body"]["stringValue"].as_str().is_some());
    let attrs = record["attributes"].as_array().expect("record attributes");
    assert!(attrs.iter().any(|attr| attr["key"] == "formadeck.entry_hash"));
    assert!(attrs.iter().any(|attr| attr["key"] == "formadeck.actor.id" && attr["value"]["stringValue"] == "agent-a"));
    assert!(attrs.iter().any(|attr| attr["key"] == "formadeck.seq" && attr["value"]["intValue"] == "2"));
    server.shutdown().await;
}

#[tokio::test]
async fn otlp_background_loop_and_failure_accounting() {
    let collector = Collector::default();
    *collector.status.lock().await = 200;
    let router = Router::new()
        .route("/v1/logs", post(collect_handler))
        .with_state(collector.clone());
    let server = common::TestServer::start(router).await;

    let exporter = Arc::new(OtelExporter::new(OtelConfig {
        endpoint: server.url(""),
        max_queue_size: 8,
        batch_size: 4,
        flush_interval: Duration::from_millis(10),
        request_timeout: Duration::from_secs(2),
        ..OtelConfig::default()
    }));
    let background = exporter.clone().start();
    let in_memory = Arc::new(InMemoryAuditSink::new());
    let service = AuditService::with_otel(in_memory, exporter.clone());
    let stored = service
        .record(test_entry("action.bg", AuditDecision::Deny))
        .await
        .expect("record");
    assert_eq!(service.latest_hash().await.expect("hash"), stored.entry_hash);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while exporter.stats().exported < 1 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(exporter.stats().exported, 1);
    let received = collector.received.lock().await.clone();
    assert_eq!(received.len(), 1);
    let records = log_records(&received[0]);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["severityText"], "WARN");
    background.abort();

    *collector.status.lock().await = 500;
    let failing = OtelExporter::new(OtelConfig {
        endpoint: server.url(""),
        batch_size: 1,
        ..OtelConfig::default()
    });
    failing.try_enqueue(test_entry("action.fail", AuditDecision::Error));
    assert!(failing.flush_once().await.is_err());
    assert_eq!(failing.stats().failed_batches, 1);
    assert_eq!(failing.stats().exported, 0);
    assert_eq!(failing.pending_len(), 0);

    service.verify().await.expect("sink integrity");
    server.shutdown().await;
}

struct StatusPoster(u16);

impl HttpPoster for StatusPoster {
    fn post<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(String, String)],
        _body: &'a [u8],
        _timeout: Duration,
    ) -> BoxFuture<'a, CoreResult<HttpResponse>> {
        let status = self.0;
        Box::pin(async move {
            Ok(HttpResponse {
                status,
                headers: Vec::new(),
                body: Vec::new(),
            })
        })
    }
}

struct ErrorPoster;

impl HttpPoster for ErrorPoster {
    fn post<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(String, String)],
        _body: &'a [u8],
        _timeout: Duration,
    ) -> BoxFuture<'a, CoreResult<HttpResponse>> {
        Box::pin(async move { Err(CoreError::Internal("collector unreachable".into())) })
    }
}

#[tokio::test]
async fn otlp_exporter_counts_failures_with_injected_posters() {
    let ok_poster = Arc::new(StatusPoster(503));
    let exporter = OtelExporter::with_poster(
        OtelConfig {
            batch_size: 1,
            ..OtelConfig::default()
        },
        ok_poster,
    );
    exporter.try_enqueue(test_entry("action.503", AuditDecision::Allow));
    let err = exporter.flush_once().await.expect_err("503 must fail");
    assert!(err.to_string().contains("HTTP 503"));
    assert_eq!(exporter.stats().failed_batches, 1);

    let unreachable = OtelExporter::with_poster(
        OtelConfig {
            batch_size: 1,
            ..OtelConfig::default()
        },
        Arc::new(ErrorPoster),
    );
    unreachable.try_enqueue(test_entry("action.err", AuditDecision::Allow));
    assert!(unreachable.flush_once().await.is_err());
    assert_eq!(unreachable.stats().failed_batches, 1);
    assert_eq!(unreachable.stats().exported, 0);
}
