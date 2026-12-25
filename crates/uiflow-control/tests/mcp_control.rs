mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes as AxumBytes;
use axum::extract::State as AxumState;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::Router;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use uiflow_control::audit::AuditService;
use uiflow_control::escalation::EscalationBroker;
use uiflow_control::mcp::swarm::RegisterSpec;
use uiflow_control::{
    build_control_router, ControlPlane, McpServer, PathLeaseManager, PolicyVerdict,
    SignedPolicyEvaluator, SwarmRegistry,
};
use uiflow_core::testing;
use uiflow_core::{
    AuditDecision, CapabilityTier, EscalationChannel, EscalationChannelKind, EventSeverity,
    HootlMode, PolicyEffect,
};

const TOKEN: &str = common::TEST_TOKEN;
const ADMIN_TOKEN: &str = common::TEST_ADMIN_TOKEN;

type CapturedWebhook = (Vec<(String, String)>, Vec<u8>);
type WebhookCaptureTx = mpsc::UnboundedSender<CapturedWebhook>;

async fn capture_webhook(
    AxumState(tx): AxumState<WebhookCaptureTx>,
    headers: HeaderMap,
    body: AxumBytes,
) -> impl IntoResponse {
    let pairs = headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_string(), value.to_string()))
        })
        .collect();
    let _ = tx.send((pairs, body.to_vec()));
    (StatusCode::OK, "ok")
}

fn signed_plane(dir: &Path) -> Arc<ControlPlane> {
    let (policy, _sk) = testing::sample_signed_org_policy();
    let evaluator = SignedPolicyEvaluator::from_policy(policy, None);
    let audit = AuditService::with_ledger(dir.join("ledger.jsonl")).expect("open ledger");
    Arc::new(ControlPlane::new(
        dir,
        evaluator,
        audit,
        EscalationBroker::new(),
    ))
}

async fn rpc(server: &McpServer, id: u64, method: &str, params: Value) -> Value {
    server
        .handle_value(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }))
        .await
        .expect("JSON-RPC response")
}

async fn call_tool(server: &McpServer, id: u64, name: &str, arguments: Value) -> Value {
    let response = rpc(
        server,
        id,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await;
    assert!(
        response.get("error").is_none(),
        "unexpected JSON-RPC error: {response}"
    );
    response["result"].clone()
}

#[tokio::test]
async fn mcp_initialize_resources_and_tool_catalog() {
    let dir = common::TempDir::new("mcp-init");
    let plane = signed_plane(dir.path());
    let server = McpServer::new(plane.clone());

    let init = rpc(
        &server,
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "test-client", "version": "1.0.0"}
        }),
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "uiflow-control");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["capabilities"]["resources"].is_object());

    let fallback_init = rpc(&server, 2, "initialize", json!({"protocolVersion": "1999-01-01"})).await;
    assert_eq!(fallback_init["result"]["protocolVersion"], "2025-03-26");

    let notification = server
        .handle_value(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    assert!(notification.is_none());

    let ping = rpc(&server, 3, "ping", json!({})).await;
    assert_eq!(ping["result"], json!({}));

    let resources = rpc(&server, 4, "resources/list", json!({})).await;
    let uris: Vec<String> = resources["result"]["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .filter_map(|resource| resource["uri"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        uris,
        vec![
            "uiflow://workspace/context",
            "uiflow://swarm/topology",
            "uiflow://skills/installed",
            "uiflow://policy/active"
        ]
    );

    let context = rpc(
        &server,
        5,
        "resources/read",
        json!({"uri": "uiflow://workspace/context"}),
    )
    .await;
    assert_eq!(context["result"]["contents"][0]["mimeType"], "application/json");
    let context_json: Value =
        serde_json::from_str(context["result"]["contents"][0]["text"].as_str().expect("text"))
            .expect("context JSON");
    assert_eq!(context_json["policy"]["policy_id"], "acme-hootl-2026");
    assert_eq!(context_json["policy"]["verified"], true);
    assert_eq!(context_json["swarm"]["total"], 0);
    assert_eq!(
        context_json["audit"]["latest_hash"].as_str().map(str::len),
        Some(64)
    );

    let policy_resource = rpc(
        &server,
        6,
        "resources/read",
        json!({"uri": "uiflow://policy/active"}),
    )
    .await;
    let policy_json: Value = serde_json::from_str(
        policy_resource["result"]["contents"][0]["text"]
            .as_str()
            .expect("text"),
    )
    .expect("policy JSON");
    assert_eq!(policy_json["active"], true);
    assert_eq!(policy_json["verified"], true);
    assert_eq!(policy_json["read_only"], true);
    assert_eq!(policy_json["agents_can_modify"], false);
    assert_eq!(policy_json["policy"]["policy_id"], "acme-hootl-2026");
    assert!(policy_json["policy"]["signature"]["signature_hex"].as_str().is_some());

    let swarm = rpc(
        &server,
        7,
        "resources/read",
        json!({"uri": "uiflow://swarm/topology"}),
    )
    .await;
    let swarm_json: Value =
        serde_json::from_str(swarm["result"]["contents"][0]["text"].as_str().expect("text"))
            .expect("swarm JSON");
    assert_eq!(swarm_json["total"], 0);
    assert_eq!(swarm_json["agents"], json!([]));

    let skills = rpc(
        &server,
        8,
        "resources/read",
        json!({"uri": "uiflow://skills/installed"}),
    )
    .await;
    let skills_json: Value =
        serde_json::from_str(skills["result"]["contents"][0]["text"].as_str().expect("text"))
            .expect("skills JSON");
    assert_eq!(skills_json["total"], 0);

    let missing = rpc(
        &server,
        9,
        "resources/read",
        json!({"uri": "uiflow://nope"}),
    )
    .await;
    assert_eq!(missing["error"]["code"], -32002);

    let tools = rpc(&server, 10, "tools/list", json!({})).await;
    let tool_defs = tools["result"]["tools"].as_array().expect("tools");
    let names: Vec<String> = tool_defs
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        names,
        vec![
            "swarm_register",
            "swarm_heartbeat",
            "lease_paths",
            "release_paths",
            "equip_skills",
            "request_escalation",
            "set_visual_signal"
        ]
    );
    for tool in tool_defs {
        let name = tool["name"].as_str().expect("tool name");
        assert!(
            !name.contains("approve") && !name.contains("policy") && !name.contains("override"),
            "forbidden tool exposed: {name}"
        );
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }

    let unknown = rpc(&server, 11, "does/not/exist", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);

    let empty_batch = server.handle_value(json!([])).await.expect("batch error");
    assert_eq!(empty_batch["error"]["code"], -32600);

    let batch = server
        .handle_value(json!([
            {"jsonrpc": "2.0", "id": "a", "method": "ping"},
            {"jsonrpc": "2.0", "method": "notifications/initialized"}
        ]))
        .await
        .expect("batch response");
    let responses = batch.as_array().expect("batch array");
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0]["id"], "a");
    assert_eq!(responses[0]["result"], json!({}));
}

#[tokio::test]
async fn mcp_swarm_leases_skills_and_visual_signal() {
    let dir = common::TempDir::new("mcp-tools");
    let plane = signed_plane(dir.path());
    let server = McpServer::new(plane.clone());

    let register = call_tool(
        &server,
        1,
        "swarm_register",
        json!({
            "agent_id": "agent-a",
            "role": "coder",
            "capabilities": ["rust", "tests"],
            "pid": 4242
        }),
    )
    .await;
    assert_eq!(register["isError"], false);
    let registration = &register["structuredContent"]["registration"];
    assert!(registration["session_id"]
        .as_str()
        .expect("session id")
        .starts_with("swarm-"));
    assert_eq!(registration["agent_id"], "agent-a");
    assert_eq!(registration["heartbeat_interval_ms"], 10000);
    assert_eq!(registration["alive"], true);
    call_tool(
        &server,
        2,
        "swarm_register",
        json!({"agent_id": "agent-b", "role": "reviewer"}),
    )
    .await;

    let heartbeat = call_tool(&server, 3, "swarm_heartbeat", json!({"agent_id": "agent-a"})).await;
    assert_eq!(heartbeat["isError"], false);
    assert_eq!(heartbeat["structuredContent"]["registration"]["alive"], true);
    assert_eq!(heartbeat["structuredContent"]["swarm"]["total"], 2);
    assert_eq!(heartbeat["structuredContent"]["swarm"]["alive"], 2);
    let unknown_heartbeat =
        call_tool(&server, 4, "swarm_heartbeat", json!({"agent_id": "ghost"})).await;
    assert_eq!(unknown_heartbeat["isError"], true);
    assert!(unknown_heartbeat["structuredContent"]["error"]
        .as_str()
        .expect("error")
        .contains("not registered"));

    // Leases: prefix conflict detection and release.
    let lease = call_tool(
        &server,
        5,
        "lease_paths",
        json!({"agent_id": "agent-a", "paths": ["src\\"], "ttl_secs": 120, "reason": "refactor"}),
    )
    .await;
    assert_eq!(lease["isError"], false);
    let lease_content = &lease["structuredContent"];
    assert_eq!(lease_content["granted"], true);
    let lease_id = lease_content["lease"]["lease_id"]
        .as_str()
        .expect("lease id")
        .to_string();
    assert!(lease_id.starts_with("lease-"));
    assert_eq!(lease_content["lease"]["paths"], json!(["src"]));

    let conflict = call_tool(
        &server,
        6,
        "lease_paths",
        json!({"agent_id": "agent-b", "paths": ["src/main.rs"]}),
    )
    .await;
    assert_eq!(conflict["isError"], false);
    let conflict_content = &conflict["structuredContent"];
    assert_eq!(conflict_content["granted"], false);
    assert!(conflict_content["lease"].is_null());
    let conflicts = conflict_content["conflicts"].as_array().expect("conflicts");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["agent_id"], "agent-a");
    assert_eq!(conflicts[0]["conflicting_path"], "src");
    assert_eq!(conflicts[0]["requested_path"], "src/main.rs");
    assert_eq!(conflicts[0]["lease_id"], lease_id);

    let released = call_tool(
        &server,
        7,
        "release_paths",
        json!({"agent_id": "agent-a", "lease_id": lease_id}),
    )
    .await;
    assert_eq!(released["structuredContent"]["released"], 1);

    let file_lease = call_tool(
        &server,
        8,
        "lease_paths",
        json!({"agent_id": "agent-a", "paths": ["src/a.rs"]}),
    )
    .await;
    assert_eq!(file_lease["structuredContent"]["granted"], true);
    let parent_conflict = call_tool(
        &server,
        9,
        "lease_paths",
        json!({"agent_id": "agent-b", "paths": ["src"]}),
    )
    .await;
    assert_eq!(parent_conflict["structuredContent"]["granted"], false);
    assert_eq!(
        parent_conflict["structuredContent"]["conflicts"][0]["requested_path"],
        "src"
    );
    assert_eq!(
        parent_conflict["structuredContent"]["conflicts"][0]["conflicting_path"],
        "src/a.rs"
    );

    let release_all = call_tool(&server, 10, "release_paths", json!({"agent_id": "agent-a"})).await;
    assert_eq!(release_all["structuredContent"]["released"], 1);
    let granted = call_tool(
        &server,
        11,
        "lease_paths",
        json!({"agent_id": "agent-b", "paths": ["src"]}),
    )
    .await;
    assert_eq!(granted["structuredContent"]["granted"], true);
    let same_agent = call_tool(
        &server,
        12,
        "lease_paths",
        json!({"agent_id": "agent-b", "paths": ["src/lib.rs"]}),
    )
    .await;
    assert_eq!(same_agent["structuredContent"]["granted"], true);
    let release_by_paths = call_tool(
        &server,
        13,
        "release_paths",
        json!({"agent_id": "agent-b", "paths": ["src"]}),
    )
    .await;
    assert_eq!(release_by_paths["structuredContent"]["released"], 2);
    let traversal = call_tool(
        &server,
        14,
        "lease_paths",
        json!({"agent_id": "agent-a", "paths": ["../secrets"]}),
    )
    .await;
    assert_eq!(traversal["isError"], true);

    // Skills: metadata + digest only; L3 skills are never executable.
    let skills = call_tool(
        &server,
        15,
        "equip_skills",
        json!({
            "agent_id": "agent-a",
            "skills": [
                {"id": "rust-dev", "name": "Rust Dev", "version": "1.0.0", "capability_tier": "L2_WORKFLOW", "content": "use cargo fmt"},
                {"id": "shell-shim", "name": "Shell Shim", "capability_tier": "L3_SHIM", "content": "rm -rf"}
            ]
        }),
    )
    .await;
    assert_eq!(skills["isError"], false);
    let equipped = skills["structuredContent"]["equipped"]
        .as_array()
        .expect("equipped");
    assert_eq!(equipped.len(), 2);
    assert_eq!(equipped[0]["executable"], true);
    assert_eq!(equipped[0]["sha256"], uiflow_core::sha256_hex(b"use cargo fmt"));
    assert_eq!(equipped[0]["content_bytes"], 13);
    assert_eq!(equipped[1]["executable"], false);
    assert_eq!(equipped[1]["capability_tier"], "L3_SHIM");
    let skills_resource = server
        .read_resource("uiflow://skills/installed")
        .await
        .expect("skills resource");
    assert_eq!(skills_resource["total"], 2);

    // Visual signal updates state and broadcast channel.
    let mut watch = plane.visual.subscribe();
    let visual = call_tool(
        &server,
        16,
        "set_visual_signal",
        json!({"agent_id": "agent-a", "state": "waiting_approval", "label": "need review"}),
    )
    .await;
    assert_eq!(visual["isError"], false);
    assert_eq!(
        visual["structuredContent"]["visual_signal"]["state"],
        "waiting_approval"
    );
    assert_eq!(visual["structuredContent"]["visual_signal"]["label"], "need review");
    tokio::time::timeout(Duration::from_secs(1), watch.changed())
        .await
        .expect("watch change timeout")
        .expect("watch change ok");
    assert_eq!(
        watch.borrow().as_ref().map(|signal| signal.state),
        Some(uiflow_core::AvatarState::WaitingApproval)
    );
    let bad_state = call_tool(
        &server,
        17,
        "set_visual_signal",
        json!({"agent_id": "agent-a", "state": "explode"}),
    )
    .await;
    assert_eq!(bad_state["isError"], true);

    let topology = server
        .read_resource("uiflow://swarm/topology")
        .await
        .expect("topology");
    assert_eq!(topology["total"], 2);
    assert_eq!(topology["alive"], 2);

    plane.audit.verify().await.expect("audit chain stays valid");
}

#[tokio::test]
async fn mcp_agent_cannot_self_approve_l3_or_override_policy() {
    let dir = common::TempDir::new("mcp-invariant");
    let plane = signed_plane(dir.path());
    let server = Arc::new(McpServer::new(plane.clone()));

    for forbidden_tool in [
        "approve_escalation",
        "resolve_escalation",
        "override_policy",
        "set_policy",
    ] {
        let result = call_tool(
            &server,
            1,
            forbidden_tool,
            json!({"agent_id": "agent-x", "request_id": "esc-1", "approved": true}),
        )
        .await;
        assert_eq!(result["isError"], true, "{forbidden_tool} must be rejected");
        assert!(result["structuredContent"]["error"]
            .as_str()
            .expect("error")
            .contains("forbidden"));
    }

    let with_approved = call_tool(
        &server,
        2,
        "request_escalation",
        json!({
            "agent_id": "agent-x",
            "action": "shim:run-tests",
            "target": "agent",
            "reason": "run tests",
            "approved": true
        }),
    )
    .await;
    assert_eq!(with_approved["isError"], true);
    assert!(with_approved["structuredContent"]["error"]
        .as_str()
        .expect("error")
        .contains("approved"));

    let with_nested_resolution = call_tool(
        &server,
        3,
        "request_escalation",
        json!({
            "agent_id": "agent-x",
            "action": "shim:run-tests",
            "target": "agent",
            "reason": "run tests",
            "metadata": {"resolution": {"approved": true}}
        }),
    )
    .await;
    assert_eq!(with_nested_resolution["isError"], true);
    assert_eq!(plane.broker.pending_count(), 0);

    // Agents cannot shorten the policy channel timeout: the 1s hint is ignored
    // and the escalation stays pending while the trusted local human resolves it.
    let pending_server = server.clone();
    let pending_task = tokio::spawn(async move {
        call_tool(
            &pending_server,
            4,
            "request_escalation",
            json!({
                "agent_id": "agent-x",
                "action": "shim:run-tests",
                "target": "agent",
                "reason": "run workspace tests",
                "timeout_secs": 1
            }),
        )
        .await
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while plane.broker.pending_count() == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(plane.broker.pending_count(), 1);
    let pending = plane.broker.pending();
    assert_eq!(
        pending[0].request.timeout_secs, 300,
        "policy channel timeout must win over the agent hint"
    );
    assert_eq!(pending[0].request.metadata["agent_id"], "agent-x");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        plane.broker.pending_count(),
        1,
        "agent timeout hint must not expire the policy escalation"
    );
    let request_id = pending[0].request.request_id.clone();
    plane
        .broker
        .resolve(&request_id, false, "local-human", Some("not now".into()))
        .expect("resolve pending escalation");
    let resolved = pending_task.await.expect("escalation task join");
    assert_eq!(resolved["isError"], false);
    let content = &resolved["structuredContent"];
    assert_eq!(content["escalated"], true);
    assert_eq!(content["approved"], false);
    assert_eq!(content["effect"], "deny");
    assert_eq!(content["policy_verdict"], "require_escalation");
    assert_eq!(content["policy_id"], "acme-hootl-2026");
    assert_eq!(content["responder"], "local-human");
    assert_eq!(content["note"], "not now");
    assert_eq!(content["request_id"], request_id);
    assert_eq!(plane.broker.pending_count(), 0);

    // With a 1s policy channel timeout, an agent hint of 999s cannot lengthen
    // the wait: the call times out into the fail-closed deny fallback.
    let short_dir = common::TempDir::new("mcp-short-timeout");
    let (mut short_policy, short_sk) = testing::sample_signed_org_policy();
    short_policy.escalation_channels[0].timeout_secs = 1;
    short_policy
        .sign_with_key("test-key", &short_sk)
        .expect("resign short policy");
    let short_plane = Arc::new(ControlPlane::new(
        short_dir.path(),
        SignedPolicyEvaluator::from_policy(short_policy, None),
        AuditService::with_ledger(short_dir.file("ledger.jsonl")).expect("ledger"),
        EscalationBroker::new(),
    ));
    let short_server = McpServer::new(short_plane.clone());
    let timed_out = call_tool(
        &short_server,
        1,
        "request_escalation",
        json!({
            "agent_id": "agent-x",
            "action": "shim:run-tests",
            "target": "agent",
            "reason": "run workspace tests",
            "timeout_secs": 999
        }),
    )
    .await;
    assert_eq!(timed_out["isError"], false);
    let content = &timed_out["structuredContent"];
    assert_eq!(content["escalated"], true);
    assert_eq!(content["approved"], false);
    assert_eq!(content["effect"], "deny");
    assert_eq!(content["policy_verdict"], "require_escalation");
    assert_eq!(content["policy_id"], "acme-hootl-2026");
    assert!(content["responder"]
        .as_str()
        .expect("responder")
        .starts_with("timeout-fallback:"));
    assert!(content["note"]
        .as_str()
        .expect("note")
        .contains("timed out after 1s"));
    assert_eq!(short_plane.broker.pending_count(), 0);

    // Policy stayed read-only and unchanged throughout.
    let policy = server
        .read_resource("uiflow://policy/active")
        .await
        .expect("policy resource");
    assert_eq!(policy["policy"]["policy_id"], "acme-hootl-2026");
    assert_eq!(policy["agents_can_modify"], false);
    assert_eq!(
        plane.evaluator.active_policy().map(|p| p.policy_id.as_str()),
        Some("acme-hootl-2026")
    );
    assert_eq!(
        plane
            .evaluator
            .evaluate_action("shim:run-tests", "agent", CapabilityTier::L3Shim)
            .verdict,
        PolicyVerdict::RequireEscalation
    );

    // A policy that denies outright short-circuits escalation.
    let deny_dir = common::TempDir::new("mcp-deny");
    let (mut deny_policy, sk) = testing::sample_signed_org_policy();
    deny_policy.autonomy_ceiling.hootl_mode = HootlMode::FullLockdown;
    deny_policy.sign_with_key("test-key", &sk).expect("resign");
    let deny_audit = AuditService::with_ledger(deny_dir.file("ledger.jsonl")).expect("ledger");
    let deny_plane = Arc::new(ControlPlane::new(
        deny_dir.path(),
        SignedPolicyEvaluator::from_policy(deny_policy, None),
        deny_audit,
        EscalationBroker::new(),
    ));
    let deny_server = McpServer::new(deny_plane.clone());
    let denied = call_tool(
        &deny_server,
        5,
        "request_escalation",
        json!({
            "agent_id": "agent-x",
            "action": "shim:run-tests",
            "target": "agent",
            "reason": "nope",
            "timeout_secs": 1
        }),
    )
    .await;
    assert_eq!(denied["isError"], false);
    assert_eq!(denied["structuredContent"]["escalated"], false);
    assert_eq!(denied["structuredContent"]["approved"], false);
    assert_eq!(denied["structuredContent"]["outcome"], "denied_by_policy");
    assert_eq!(denied["structuredContent"]["policy_verdict"], "deny");
    assert_eq!(deny_plane.broker.pending_count(), 0);

    // Audit trail records denials and resolves and verifies as a chain.
    plane.audit.verify().await.expect("audit verify");
    let ledger_path = dir.file("ledger.jsonl");
    let ledger_text = std::fs::read_to_string(&ledger_path).expect("ledger file");
    let entries: Vec<uiflow_core::AuditEntry> = ledger_text
        .lines()
        .map(|line| serde_json::from_str(line).expect("audit entry"))
        .collect();
    assert!(entries
        .iter()
        .any(|entry| entry.action.starts_with("mcp.tool.approve_escalation")
            && entry.decision == AuditDecision::Deny));
    assert!(entries
        .iter()
        .any(|entry| entry.action == "escalation.requested"
            && entry.decision == AuditDecision::Escalated));
    assert!(entries
        .iter()
        .any(|entry| entry.action == "escalation.resolved"
            && entry.decision == AuditDecision::Deny));
    assert_eq!(
        uiflow_control::verify_chain(&ledger_path)
            .expect("verify chain")
            .entries as usize,
        entries.len()
    );
}

#[tokio::test]
async fn control_api_serves_mcp_http_events_and_escalation_resolution() {
    let dir = common::TempDir::new("control-api");
    let plane = signed_plane(dir.path());
    let router = build_control_router(plane.clone(), TOKEN, ADMIN_TOKEN);
    let server = common::TestServer::start(router).await;
    let mcp_url = server.url("/mcp");

    let health = common::get_json(&server.url("/health"), None).await;
    assert_eq!(health.status, 200);
    assert_eq!(common::json_body(&health)["status"], "ok");
    assert_eq!(common::request("POST", &mcp_url, None, b"{}").await.status, 401);
    assert_eq!(
        common::get_json(&server.url("/v1/policy/active"), None).await.status,
        401
    );
    assert_eq!(
        common::get_json(&server.url("/v1/escalations/pending"), Some("wrong-token"))
            .await
            .status,
        401
    );
    // The MCP/event token must never authorize admin routes, and the admin
    // token must never authorize MCP: an agent cannot resolve its own shim.
    assert_eq!(
        common::get_json(&server.url("/v1/escalations/pending"), Some(TOKEN))
            .await
            .status,
        401
    );
    assert_eq!(
        common::mcp_request(
            &mcp_url,
            ADMIN_TOKEN,
            None,
            &json!({"jsonrpc": "2.0", "id": 9, "method": "ping"})
        )
        .await
        .status,
        401
    );

    // Streamable HTTP MCP: initialize issues a session id.
    let init = common::mcp_request(
        &mcp_url,
        TOKEN,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "http-test", "version": "1.0.0"}
            }
        }),
    )
    .await;
    assert_eq!(init.status, 200);
    let session_id = init.header("mcp-session-id").expect("session header").to_string();
    assert!(session_id.starts_with("mcp-"));
    assert_eq!(common::json_body(&init)["result"]["protocolVersion"], "2025-03-26");

    // Session header enforcement.
    let no_session = common::mcp_request(
        &mcp_url,
        TOKEN,
        None,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(no_session.status, 400);
    let bogus_session = common::mcp_request(
        &mcp_url,
        TOKEN,
        Some("mcp-unknown"),
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(bogus_session.status, 404);
    let tools = common::mcp_request(
        &mcp_url,
        TOKEN,
        Some(&session_id),
        &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
    )
    .await;
    assert_eq!(tools.status, 200);
    assert_eq!(
        common::json_body(&tools)["result"]["tools"]
            .as_array()
            .expect("tools")
            .len(),
        7
    );

    let notification = common::mcp_request(
        &mcp_url,
        TOKEN,
        Some(&session_id),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )
    .await;
    assert_eq!(notification.status, 202);
    assert!(notification.body.is_empty());

    let get = common::request("GET", &mcp_url, Some(TOKEN), &[]).await;
    assert_eq!(get.status, 405);
    assert!(get.header("allow").unwrap_or_default().contains("POST"));

    // Event ingestion is merged into the same authenticated server.
    let mut events = plane.event_bus.subscribe();
    let event_response = common::post_json(
        &server.url("/v1/event"),
        Some(TOKEN),
        &json!({"kind": "agent.thinking", "source": "claude-code", "payload": {"state": "thinking"}}),
    )
    .await;
    assert_eq!(event_response.status, 202);
    let received = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(received.kind, "agent.thinking");

    // request_escalation over HTTP awaits human resolution via the local admin API.
    let call_payload = json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "request_escalation",
            "arguments": {
                "agent_id": "agent-http",
                "action": "shim:run-tests",
                "target": "agent",
                "reason": "run tests over http",
                "timeout_secs": 15
            }
        }
    });
    let mcp_url_task = mcp_url.clone();
    let session_for_task = session_id.clone();
    let escalation_task = tokio::spawn(async move {
        common::mcp_request(&mcp_url_task, TOKEN, Some(&session_for_task), &call_payload).await
    });

    let mut pending_request_id = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let pending_response =
            common::get_json(&server.url("/v1/escalations/pending"), Some(ADMIN_TOKEN)).await;
        if pending_response.status == 200 {
            let body = common::json_body(&pending_response);
            if body["count"].as_u64() == Some(1) {
                let pending = &body["pending"][0];
                assert_eq!(pending["request"]["action"], "shim:run-tests");
                assert_eq!(pending["request"]["target"], "agent");
                assert_eq!(pending["request"]["capability_tier"], "L3_SHIM");
                pending_request_id = pending["request"]["request_id"]
                    .as_str()
                    .expect("request id")
                    .to_string();
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!pending_request_id.is_empty(), "escalation must be pending while MCP awaits");
    assert!(pending_request_id.starts_with("esc-"));

    let bad_body = common::post_json(
        &server.url(&format!("/v1/escalations/{pending_request_id}/resolve")),
        Some(ADMIN_TOKEN),
        &json!({"responder": "human"}),
    )
    .await;
    assert_eq!(bad_body.status, 400);
    let unknown = common::post_json(
        &server.url("/v1/escalations/esc-missing/resolve"),
        Some(ADMIN_TOKEN),
        &json!({"approved": true}),
    )
    .await;
    assert_eq!(unknown.status, 404);
    let agent_self_approve = common::post_json(
        &server.url(&format!("/v1/escalations/{pending_request_id}/resolve")),
        Some(TOKEN),
        &json!({"approved": true, "responder": "agent-http"}),
    )
    .await;
    assert_eq!(agent_self_approve.status, 401);

    let resolve = common::post_json(
        &server.url(&format!("/v1/escalations/{pending_request_id}/resolve")),
        Some(ADMIN_TOKEN),
        &json!({"approved": true, "responder": "human@local", "note": "approved for test"}),
    )
    .await;
    assert_eq!(resolve.status, 200);
    let resolve_json = common::json_body(&resolve);
    assert_eq!(resolve_json["resolved"], true);
    assert_eq!(resolve_json["response"]["approved"], true);

    let mcp_response = tokio::time::timeout(Duration::from_secs(10), escalation_task)
        .await
        .expect("escalation task timeout")
        .expect("escalation task join");
    assert_eq!(mcp_response.status, 200);
    let mcp_json = common::json_body(&mcp_response);
    let tool_result = &mcp_json["result"];
    assert_eq!(tool_result["isError"], false);
    assert_eq!(tool_result["structuredContent"]["approved"], true);
    assert_eq!(tool_result["structuredContent"]["responder"], "human@local");
    assert_eq!(tool_result["structuredContent"]["effect"], "allow");
    assert_eq!(tool_result["structuredContent"]["request_id"], pending_request_id);
    assert_eq!(tool_result["structuredContent"]["note"], "approved for test");

    let policy = common::get_json(&server.url("/v1/policy/active"), Some(ADMIN_TOKEN)).await;
    let policy_json = common::json_body(&policy);
    assert_eq!(policy_json["active"], true);
    assert_eq!(policy_json["read_only"], true);
    let head = common::get_json(&server.url("/v1/audit/head"), Some(ADMIN_TOKEN)).await;
    let head_json = common::json_body(&head);
    assert_eq!(head_json["verified"], true);
    assert_eq!(head_json["latest_hash"].as_str().map(str::len), Some(64));
    let visual = common::get_json(&server.url("/v1/visual-signal"), Some(ADMIN_TOKEN)).await;
    assert!(common::json_body(&visual)["visual_signal"].is_null());

    // Forbidden self-approval over HTTP is a tool error, not a JSON-RPC error.
    let forbidden = common::mcp_request(
        &mcp_url,
        TOKEN,
        Some(&session_id),
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "approve_escalation",
                "arguments": {"agent_id": "agent-http", "request_id": pending_request_id, "approved": true}
            }
        }),
    )
    .await;
    assert_eq!(forbidden.status, 200);
    let forbidden_json = common::json_body(&forbidden);
    assert_eq!(forbidden_json["result"]["isError"], true);
    assert!(forbidden_json["result"]["structuredContent"]["error"]
        .as_str()
        .expect("error")
        .contains("forbidden"));

    // Terminate the MCP session.
    let delete_headers = vec![
        ("Authorization".to_string(), format!("Bearer {TOKEN}")),
        ("Mcp-Session-Id".to_string(), session_id.clone()),
    ];
    let delete = common::request_with_headers("DELETE", &mcp_url, &delete_headers, &[]).await;
    assert_eq!(delete.status, 204);
    let after_delete = common::mcp_request(
        &mcp_url,
        TOKEN,
        Some(&session_id),
        &json!({"jsonrpc": "2.0", "id": 6, "method": "ping"}),
    )
    .await;
    assert_eq!(after_delete.status, 404);

    plane.audit.verify().await.expect("audit chain verifies");
    server.shutdown().await;
}

#[tokio::test]
async fn mcp_escalation_dispatches_signed_webhook_for_highest_matching_channel() {
    const SECRET_ENV: &str = "UIFLOW_ESCALATION_SECRET_PAGER_WEBHOOK_TEST";
    const SECRET: &[u8] = b"shh-test-webhook-secret";
    std::env::set_var(SECRET_ENV, "shh-test-webhook-secret");

    let (tx, mut rx) = mpsc::unbounded_channel::<CapturedWebhook>();
    let router = Router::new()
        .route("/hook", post(capture_webhook))
        .with_state(tx);
    let webhook_server = common::TestServer::start(router).await;

    let dir = common::TempDir::new("mcp-webhook");
    let (mut policy, sk) = testing::sample_signed_org_policy();
    // `local-ui` (severity_min warn) stays first in the array; the higher
    // threshold pager channel must still win for an error-severity request.
    policy.escalation_channels.push(EscalationChannel {
        id: "pager-webhook-test".into(),
        kind: EscalationChannelKind::Slack,
        target: webhook_server.url("/hook"),
        severity_min: EventSeverity::Error,
        timeout_secs: 5,
        fallback_effect: PolicyEffect::Deny,
    });
    policy
        .sign_with_key("test-key", &sk)
        .expect("resign webhook policy");
    let plane = Arc::new(ControlPlane::new(
        dir.path(),
        SignedPolicyEvaluator::from_policy(policy, None),
        AuditService::with_ledger(dir.file("ledger.jsonl")).expect("ledger"),
        EscalationBroker::new(),
    ));
    let server = Arc::new(McpServer::new(plane.clone()));

    let call_server = server.clone();
    let escalation_task = tokio::spawn(async move {
        call_tool(
            &call_server,
            1,
            "request_escalation",
            json!({
                "agent_id": "agent-deploy",
                "action": "shim:deploy",
                "target": "terminal",
                "reason": "deploy needs human sign-off",
                "severity": "error",
                "timeout_secs": 1
            }),
        )
        .await
    });

    let (headers, body) = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("webhook delivery timeout")
        .expect("webhook delivery");
    let header = |name: &str| -> String {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("missing header {name}"))
    };
    assert_eq!(header("X-FormaDeck-Channel-Id"), "pager-webhook-test");
    let signature = header("X-FormaDeck-Signature");
    let timestamp: u64 = header("X-FormaDeck-Timestamp")
        .parse()
        .expect("webhook timestamp");
    assert!(
        uiflow_control::verify_webhook_signature(SECRET, timestamp, &body, &signature, 300),
        "webhook signature must verify with the channel's env secret"
    );
    let payload: Value = serde_json::from_slice(&body).expect("webhook JSON");
    let request_id = payload["metadata"]["event_payload"]["request_id"]
        .as_str()
        .expect("request id in Slack payload")
        .to_string();
    assert_eq!(header("X-FormaDeck-Request-Id"), request_id);
    assert!(payload["text"]
        .as_str()
        .expect("slack text")
        .contains("shim:deploy"));

    let deadline = Instant::now() + Duration::from_secs(3);
    while plane.broker.pending_count() == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pending = plane.broker.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].request.request_id, request_id);
    assert_eq!(
        pending[0].request.timeout_secs, 5,
        "policy channel timeout must win over the agent hint"
    );
    plane
        .broker
        .resolve(&request_id, true, "oncall@local", Some("approved".into()))
        .expect("resolve webhook escalation");

    let result = tokio::time::timeout(Duration::from_secs(3), escalation_task)
        .await
        .expect("escalation task timeout")
        .expect("escalation task join");
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["escalated"], true);
    assert_eq!(result["structuredContent"]["approved"], true);
    assert_eq!(result["structuredContent"]["effect"], "allow");
    assert_eq!(result["structuredContent"]["responder"], "oncall@local");
    assert_eq!(result["structuredContent"]["request_id"], request_id);
    assert_eq!(plane.broker.pending_count(), 0);

    webhook_server.shutdown().await;
    std::env::remove_var(SECRET_ENV);
}

#[tokio::test]
async fn mcp_stdio_transport_handles_concurrent_requests_and_parse_errors() {
    let dir = common::TempDir::new("mcp-stdio");
    let plane = Arc::new(ControlPlane::local_default(dir.path()));
    let server = Arc::new(McpServer::new(plane));
    let (client, server_io) = tokio::io::duplex(128 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let serve_task = tokio::spawn(async move {
        McpServer::serve_io(server, server_read, Box::new(server_write)).await
    });
    let (client_read, mut client_write) = tokio::io::split(client);
    let mut reader = BufReader::new(client_read);

    let requests = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    ];
    for request in &requests {
        client_write
            .write_all(serde_json::to_string(request).expect("serialize").as_bytes())
            .await
            .expect("write request");
        client_write.write_all(b"\n").await.expect("write newline");
    }
    client_write
        .write_all(b"{this is not json}\n")
        .await
        .expect("write invalid json");
    client_write.flush().await.expect("flush");

    let mut responses = Vec::new();
    for _ in 0..3 {
        let mut line = String::new();
        let read = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
            .await
            .expect("stdio read timeout")
            .expect("read line");
        assert!(read > 0, "stdio closed early");
        responses.push(serde_json::from_str::<Value>(line.trim()).expect("valid JSON response"));
    }
    let initialize = responses
        .iter()
        .find(|response| response["id"] == 1)
        .expect("initialize response");
    assert_eq!(initialize["result"]["serverInfo"]["name"], "uiflow-control");
    let tools = responses
        .iter()
        .find(|response| response["id"] == 2)
        .expect("tools response");
    assert_eq!(
        tools["result"]["tools"].as_array().expect("tools").len(),
        7
    );
    let parse_error = responses
        .iter()
        .find(|response| response.get("error").and_then(|error| error["code"].as_i64()) == Some(-32700))
        .expect("parse error response");
    assert!(parse_error["id"].is_null());

    client_write.shutdown().await.expect("shutdown client write half");
    drop(client_write);
    let serve_result = tokio::time::timeout(Duration::from_secs(5), serve_task)
        .await
        .expect("serve timeout")
        .expect("serve join");
    serve_result.expect("serve_io completed cleanly");
}

#[test]
fn swarm_liveness_and_lease_ttl_expire_deterministically() {
    let swarm = SwarmRegistry::with_heartbeat_ttl_ms(30_000);
    let registration = swarm
        .register(RegisterSpec {
            agent_id: "agent-ttl".into(),
            role: None,
            capabilities: vec![],
            parent_id: None,
            pid: None,
        })
        .expect("register agent");
    assert_eq!(registration.heartbeat_ttl_ms, 30_000);
    let now = Instant::now();
    assert!(swarm.get_at("agent-ttl", now).expect("agent").alive);
    let later = now + Duration::from_secs(31);
    assert!(!swarm.get_at("agent-ttl", later).expect("agent").alive);
    assert_eq!(swarm.topology_at(later).alive, 0);
    swarm.heartbeat_at("agent-ttl", later).expect("heartbeat");
    assert!(swarm
        .get_at("agent-ttl", later + Duration::from_secs(5))
        .expect("agent")
        .alive);

    let leases = PathLeaseManager::new();
    let base = Instant::now();
    let lease = leases
        .lease_paths_at("agent-a", &["crates/core".to_string()], 60, None, base)
        .expect("lease");
    assert!(lease.granted);
    assert_eq!(leases.active_leases_at(base + Duration::from_secs(30)).len(), 1);
    let conflict = leases
        .lease_paths_at(
            "agent-b",
            &["crates/core/src/lib.rs".to_string()],
            60,
            None,
            base + Duration::from_secs(30),
        )
        .expect("conflict outcome");
    assert!(!conflict.granted);
    assert_eq!(leases.active_leases_at(base + Duration::from_secs(61)).len(), 0);
    let after_expiry = leases
        .lease_paths_at(
            "agent-b",
            &["crates/core/src/lib.rs".to_string()],
            60,
            None,
            base + Duration::from_secs(61),
        )
        .expect("after expiry");
    assert!(after_expiry.granted);
    assert!(leases
        .lease_paths_at("agent-c", &["crates".to_string()], 0, None, base)
        .is_err());
}

async fn raw_http_status(addr: std::net::SocketAddr, request: &str) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect raw HTTP");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write raw HTTP request");
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .await
        .expect("read raw HTTP response");
    let head = String::from_utf8_lossy(&raw);
    head.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("HTTP status code")
}

#[tokio::test]
async fn control_router_fails_closed_for_empty_tokens_and_foreign_hosts() {
    let dir = common::TempDir::new("control-host");
    let plane = signed_plane(dir.path());
    let router = build_control_router(plane.clone(), "", "");
    let server = common::TestServer::start(router).await;

    // An empty configured token must never authenticate an empty "Bearer " header.
    let mcp = common::request("POST", &server.url("/mcp"), Some(""), b"{}").await;
    assert_eq!(mcp.status, 401);
    let admin = common::get_json(&server.url("/v1/escalations/pending"), Some("")).await;
    assert_eq!(admin.status, 401);

    // A loopback server must reject DNS-rebound requests with a non-loopback Host.
    let status = raw_http_status(
        server.addr,
        "GET /health HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 403);
    let status = raw_http_status(
        server.addr,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    // Any loopback address in 127.0.0.0/8 is a valid loopback Host.
    let status = raw_http_status(
        server.addr,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.2:17777\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    server.shutdown().await;
}
