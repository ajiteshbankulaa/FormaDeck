mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uiflow_control::escalation::{
    render_webhook_payload, verify_webhook_signature, EscalationBroker, LocalEscalationStub,
    LocalIpcEscalationTransport, WebhookEscalationTransport, WebhookProvider,
};
use uiflow_control::policy::{PolicyVerdict, SignedPolicyEvaluator};
use uiflow_control::util::{HttpPoster, HttpResponse};
use uiflow_core::testing;
use uiflow_core::{
    BoxFuture, CapabilityTier, CoreError, CoreResult, EscalationChannelKind, EscalationRequest,
    EscalationTransport, HootlMode, OrgPolicy, PolicyEffect, PolicyEvaluator, PolicyRule,
};

const VALID_NOW: u64 = 1_798_214_401;

fn escalation_request(id: &str, timeout_secs: u64) -> EscalationRequest {
    let mut request = uiflow_control::escalation::demo_escalation_request(id);
    request.timeout_secs = timeout_secs;
    request
}

#[test]
fn signed_policy_evaluates_allow_escalate_and_deny() {
    let (policy, _sk) = testing::sample_signed_org_policy();
    let pinned_key = policy.signature.public_key_hex.clone();
    let evaluator = SignedPolicyEvaluator::from_policy(policy.clone(), Some(&pinned_key));
    assert!(evaluator.active_policy().is_some());
    assert!(evaluator.rejection_reason().is_none());

    let l1 = evaluator.evaluate_at("theme.apply", "terminal", CapabilityTier::L1Theme, VALID_NOW);
    assert_eq!(l1.verdict, PolicyVerdict::Allow);
    assert_eq!(l1.effect, PolicyEffect::Allow);
    assert_eq!(l1.policy_id.as_deref(), Some("acme-hootl-2026"));
    assert_eq!(l1.org_id.as_deref(), Some("acme-corp"));
    assert_eq!(l1.policy_version, Some(1));

    let l2 = evaluator.evaluate_at("mode.switch", "editor", CapabilityTier::L2Workflow, VALID_NOW);
    assert_eq!(l2.verdict, PolicyVerdict::Allow);

    let l3 = evaluator.evaluate_at("shim:run-tests", "agent", CapabilityTier::L3Shim, VALID_NOW);
    assert_eq!(l3.verdict, PolicyVerdict::RequireEscalation);
    assert_eq!(l3.effect, PolicyEffect::Escalate);
    assert_eq!(l3.rule_id.as_deref(), Some("escalate-l3"));

    let denied_target =
        evaluator.evaluate_at("shim:run-tests", "production-ssh", CapabilityTier::L3Shim, VALID_NOW);
    assert_eq!(denied_target.verdict, PolicyVerdict::Deny);
    assert!(denied_target.reason.contains("denied_targets"));

    let not_allowed =
        evaluator.evaluate_at("theme.apply", "unknown-surface", CapabilityTier::L1Theme, VALID_NOW);
    assert_eq!(not_allowed.verdict, PolicyVerdict::Deny);
    assert!(not_allowed.reason.contains("allowed_targets"));

    let expired = evaluator.evaluate_at("theme.apply", "terminal", CapabilityTier::L1Theme, 1_850_000_000);
    assert_eq!(expired.verdict, PolicyVerdict::Deny);
    assert!(expired.reason.contains("expired"));

    let wrong_pin = SignedPolicyEvaluator::from_policy(policy, Some(&"f".repeat(64)));
    assert!(wrong_pin.rejection_reason().is_some());
    assert!(wrong_pin.active_policy().is_none());
    assert_eq!(
        wrong_pin
            .evaluate_at("theme.apply", "terminal", CapabilityTier::L1Theme, VALID_NOW)
            .verdict,
        PolicyVerdict::Deny
    );
}

#[tokio::test]
async fn policy_evaluator_trait_and_tamper_fail_closed() {
    let (mut policy, _sk) = testing::sample_signed_org_policy();
    let evaluator = SignedPolicyEvaluator::new(Some(policy.clone()));
    let allow = PolicyEvaluator::evaluate(&evaluator, "theme.apply", "terminal", CapabilityTier::L1Theme)
        .await
        .expect("evaluate");
    assert_eq!(allow.effect, PolicyEffect::Allow);
    let l3 = PolicyEvaluator::evaluate(&evaluator, "shim:run-tests", "agent", CapabilityTier::L3Shim)
        .await
        .expect("evaluate");
    assert_eq!(l3.effect, PolicyEffect::Escalate);

    policy.rules[0].reason = "tampered rule".into();
    let rejected = SignedPolicyEvaluator::new(Some(policy.clone()));
    assert!(rejected.rejection_reason().is_some());
    assert!(rejected.active_policy().is_none());
    let decision =
        PolicyEvaluator::evaluate(&rejected, "theme.apply", "terminal", CapabilityTier::L1Theme)
            .await
            .expect("evaluate");
    assert_eq!(decision.effect, PolicyEffect::Deny);
    assert!(decision.reason.contains("rejected"));

    let tampered_json = serde_json::to_string(&policy).expect("serialize");
    assert!(SignedPolicyEvaluator::from_signed_json(&tampered_json, None).is_err());

    let (valid, _sk2) = testing::sample_signed_org_policy();
    let valid_json = serde_json::to_string(&valid).expect("serialize");
    let pk = valid.signature.public_key_hex.clone();
    let loaded = SignedPolicyEvaluator::from_signed_json(&valid_json, Some(&pk)).expect("verify");
    assert!(loaded.active_policy().is_some());
    assert!(SignedPolicyEvaluator::from_signed_json(&valid_json, Some(&"a".repeat(64))).is_err());
}

#[test]
fn install_rejects_bad_policy_and_unconfigured_uses_oss_default() {
    let unconfigured = SignedPolicyEvaluator::default();
    assert!(unconfigured.is_unconfigured());
    assert_eq!(
        unconfigured
            .evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme)
            .verdict,
        PolicyVerdict::Allow
    );
    assert_eq!(
        unconfigured
            .evaluate_action("shim.run", "workspace", CapabilityTier::L3Shim)
            .verdict,
        PolicyVerdict::RequireEscalation
    );

    let mut evaluator = SignedPolicyEvaluator::default();
    let (bad, _sk) = testing::sample_signed_org_policy();
    let mut tampered = bad.clone();
    tampered.policy_id = "tampered-policy".into();
    assert!(evaluator.install(tampered, None).is_err());
    assert!(evaluator.rejection_reason().is_some());
    assert_eq!(
        evaluator
            .evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme)
            .verdict,
        PolicyVerdict::Deny
    );

    let (mut resigned, sk) = testing::sample_signed_org_policy();
    resigned.policy_id = "acme-hootl-2027".into();
    resigned.version = 2;
    resigned.sign_with_key("acme-root-2027", &sk).expect("resign");
    evaluator.install(resigned, None).expect("install verified policy");
    assert_eq!(
        evaluator.active_policy().map(|policy| policy.policy_id.as_str()),
        Some("acme-hootl-2027")
    );
    assert_eq!(
        evaluator.active_policy().map(|policy| policy.version),
        Some(2)
    );
    assert_eq!(
        evaluator
            .evaluate_action("theme.apply", "terminal", CapabilityTier::L1Theme)
            .verdict,
        PolicyVerdict::Allow
    );
    assert!(bad.signature.signature_hex.len() == 128);
}

#[test]
fn hootl_modes_and_ceilings_are_enforced() {
    let (base, sk) = testing::sample_signed_org_policy();
    let resign = |mut policy: OrgPolicy| -> SignedPolicyEvaluator {
        policy.sign_with_key("test-key", &sk).expect("resign");
        SignedPolicyEvaluator::from_policy(policy, None)
    };

    let mut ceiling = base.clone();
    ceiling.autonomy_ceiling.max_capability_tier = CapabilityTier::L2Workflow;
    let eval = resign(ceiling);
    let l3 = eval.evaluate_at("theme.apply", "terminal", CapabilityTier::L3Shim, VALID_NOW);
    assert_eq!(l3.verdict, PolicyVerdict::Deny);
    assert!(l3.reason.contains("exceeds autonomy ceiling"));

    let mut lockdown = base.clone();
    lockdown.autonomy_ceiling.hootl_mode = HootlMode::FullLockdown;
    let eval = resign(lockdown);
    assert_eq!(
        eval.evaluate_at("theme.apply", "terminal", CapabilityTier::L1Theme, VALID_NOW)
            .verdict,
        PolicyVerdict::Deny
    );

    let mut observe = base.clone();
    observe.autonomy_ceiling.hootl_mode = HootlMode::ObserveOnly;
    observe.rules.clear();
    let eval = resign(observe);
    assert_eq!(
        eval.evaluate_at("theme.apply", "terminal", CapabilityTier::L1Theme, VALID_NOW)
            .verdict,
        PolicyVerdict::Allow
    );
    assert_eq!(
        eval.evaluate_at("mode.switch", "editor", CapabilityTier::L2Workflow, VALID_NOW)
            .verdict,
        PolicyVerdict::RequireEscalation
    );
    assert_eq!(
        eval.evaluate_at("shim:x", "agent", CapabilityTier::L3Shim, VALID_NOW)
            .verdict,
        PolicyVerdict::RequireEscalation
    );

    // ApproveL3: an explicit allow rule can never bypass human approval for L3.
    let mut approve = base.clone();
    approve.autonomy_ceiling.hootl_mode = HootlMode::ApproveL3;
    approve.rules = vec![PolicyRule {
        id: "allow-l3".into(),
        effect: PolicyEffect::Allow,
        capability_tier: CapabilityTier::L3Shim,
        action_pattern: "shim:*".into(),
        reason: "allowed".into(),
    }];
    let eval = resign(approve);
    assert_eq!(
        eval.evaluate_at("shim:anything", "agent", CapabilityTier::L3Shim, VALID_NOW)
            .verdict,
        PolicyVerdict::RequireEscalation
    );

    // BoundedAutonomous honours an explicit allow rule for L3.
    let mut bounded = base.clone();
    bounded.autonomy_ceiling.hootl_mode = HootlMode::BoundedAutonomous;
    bounded.rules = vec![PolicyRule {
        id: "allow-read-shim".into(),
        effect: PolicyEffect::Allow,
        capability_tier: CapabilityTier::L3Shim,
        action_pattern: "shim:read-*".into(),
        reason: "read-only shim allowed".into(),
    }];
    let eval = resign(bounded);
    assert_eq!(
        eval.evaluate_at("shim:read-status", "agent", CapabilityTier::L3Shim, VALID_NOW)
            .verdict,
        PolicyVerdict::Allow
    );
    assert_eq!(
        eval.evaluate_at("shim:write-anything", "agent", CapabilityTier::L3Shim, VALID_NOW)
            .verdict,
        PolicyVerdict::RequireEscalation
    );

    // Deny rules take priority over allow rules on the same tier.
    let mut conflict = base;
    conflict.autonomy_ceiling.hootl_mode = HootlMode::BoundedAutonomous;
    conflict.rules = vec![
        PolicyRule {
            id: "allow-mode".into(),
            effect: PolicyEffect::Allow,
            capability_tier: CapabilityTier::L2Workflow,
            action_pattern: "mode.*".into(),
            reason: "allow".into(),
        },
        PolicyRule {
            id: "deny-mode".into(),
            effect: PolicyEffect::Deny,
            capability_tier: CapabilityTier::L2Workflow,
            action_pattern: "mode.*".into(),
            reason: "deny wins".into(),
        },
    ];
    let eval = resign(conflict);
    let verdict = eval.evaluate_at("mode.switch", "editor", CapabilityTier::L2Workflow, VALID_NOW);
    assert_eq!(verdict.verdict, PolicyVerdict::Deny);
    assert_eq!(verdict.rule_id.as_deref(), Some("deny-mode"));
}

#[tokio::test]
async fn local_broker_awaits_human_resolution_and_times_out_denied() {
    let broker = EscalationBroker::new();
    let waiter = {
        let broker = broker.clone();
        tokio::spawn(async move {
            broker
                .wait_for_resolution(escalation_request("esc-1", 5), false, "local-ipc")
                .await
        })
    };
    for _ in 0..200 {
        if broker.pending_count() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(broker.pending_count(), 1);
    let pending = broker.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].request.request_id, "esc-1");
    assert!(pending[0].seconds_remaining <= 5);

    let resolved = broker
        .resolve("esc-1", true, "alice@local", Some("looks safe".into()))
        .expect("resolve");
    assert!(resolved.approved);
    let response = waiter.await.expect("join waiter");
    assert!(response.approved);
    assert_eq!(response.responder, "alice@local");
    assert_eq!(response.note.as_deref(), Some("looks safe"));
    assert_eq!(broker.pending_count(), 0);
    assert!(matches!(
        broker.resolve("esc-1", true, "alice", None),
        Err(CoreError::NotFound(_))
    ));

    let response = broker
        .wait_for_resolution(escalation_request("esc-timeout", 1), false, "local-ipc")
        .await;
    assert!(!response.approved);
    assert!(response.responder.starts_with("timeout-fallback:"));
    assert!(response.note.as_deref().unwrap_or("").contains("timed out"));
    assert_eq!(broker.pending_count(), 0);

    let response = broker
        .wait_for_resolution(escalation_request("esc-fallback-allow", 1), true, "webhook")
        .await;
    assert!(response.approved);
}

#[tokio::test]
async fn local_transport_resolves_through_broker() {
    let broker = EscalationBroker::new();
    let transport: LocalEscalationStub =
        LocalIpcEscalationTransport::new("local-ui", broker.clone());
    assert_eq!(transport.channel_id(), "local-ui");
    let sender = transport.clone();
    let handle = tokio::spawn(async move {
        sender
            .send_escalation(&escalation_request("esc-ipc", 5))
            .await
            .expect("send escalation")
    });
    for _ in 0..200 {
        if broker.pending_count() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    broker
        .resolve("esc-ipc", true, "studio-user", None)
        .expect("resolve");
    let response = handle.await.expect("join sender");
    assert!(response.approved);
    assert_eq!(response.responder, "studio-user");

    let fallback_transport = LocalEscalationStub::default();
    assert_eq!(fallback_transport.channel_id(), "local-prompt");
    assert_eq!(transport.broker().pending_count(), 0);
}

#[derive(Clone)]
struct CapturedRequest {
    headers: Vec<(String, String)>,
    raw: Vec<u8>,
    body: Value,
}

#[derive(Clone, Default)]
struct CaptureState {
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    status: Arc<Mutex<u16>>,
    response_body: Arc<Mutex<Value>>,
}

async fn capture_handler(
    State(state): State<CaptureState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let captured_headers: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    let raw = body.to_vec();
    let parsed = serde_json::from_slice::<Value>(&raw).unwrap_or(Value::Null);
    state.captured.lock().await.push(CapturedRequest {
        headers: captured_headers,
        raw,
        body: parsed,
    });
    let status = *state.status.lock().await;
    let response_body = state.response_body.lock().await.clone();
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
        Json(response_body),
    )
}

fn provider_label(provider: WebhookProvider) -> &'static str {
    match provider {
        WebhookProvider::Slack => "slack",
        WebhookProvider::Discord => "discord",
        WebhookProvider::Teams => "teams",
        WebhookProvider::PagerDuty => "pagerduty",
        WebhookProvider::Generic => "generic",
    }
}

#[tokio::test]
async fn webhook_transport_signs_and_formats_all_providers() {
    let state = CaptureState::default();
    *state.status.lock().await = 200;
    *state.response_body.lock().await =
        json!({"approved": true, "responder": "webhook-human", "note": "approved via webhook"});
    let router = Router::new()
        .route("/hook", post(capture_handler))
        .with_state(state.clone());
    let server = common::TestServer::start(router).await;
    let url = server.url("/hook");
    let secret = b"super-secret-signing-key".to_vec();

    let providers = [
        WebhookProvider::Slack,
        WebhookProvider::Discord,
        WebhookProvider::Teams,
        WebhookProvider::PagerDuty,
        WebhookProvider::Generic,
    ];
    for provider in providers {
        state.captured.lock().await.clear();
        let transport =
            WebhookEscalationTransport::new("chan-1", provider, &url, secret.clone())
                .with_routing_key("routing-abc")
                .with_http_timeout(Duration::from_secs(5));
        let request = escalation_request(&format!("esc-{}", provider_label(provider)), 5);
        let response = transport
            .send_escalation(&request)
            .await
            .expect("send webhook escalation");
        assert!(response.approved, "provider {provider:?}");
        assert_eq!(response.responder, "webhook-human");
        assert_eq!(response.note.as_deref(), Some("approved via webhook"));

        let captured = state
            .captured
            .lock()
            .await
            .last()
            .cloned()
            .expect("captured request");
        let header = |name: &str| -> Option<String> {
            captured
                .headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        let signature = header("x-formadeck-signature").expect("signature header");
        let timestamp: u64 = header("x-formadeck-timestamp")
            .expect("timestamp header")
            .parse()
            .expect("timestamp integer");
        assert_eq!(
            header("x-formadeck-request-id").as_deref(),
            Some(request.request_id.as_str())
        );
        assert_eq!(header("x-formadeck-channel-id").as_deref(), Some("chan-1"));
        assert_eq!(header("content-type").as_deref(), Some("application/json"));

        assert!(verify_webhook_signature(
            &secret,
            timestamp,
            &captured.raw,
            &signature,
            60
        ));
        assert!(!verify_webhook_signature(
            b"wrong-secret",
            timestamp,
            &captured.raw,
            &signature,
            60
        ));
        assert!(!verify_webhook_signature(
            &secret,
            timestamp + 3600,
            &captured.raw,
            &signature,
            60
        ));
        let mut tampered = captured.raw.clone();
        tampered.push(b' ');
        assert!(!verify_webhook_signature(
            &secret,
            timestamp,
            &tampered,
            &signature,
            60
        ));

        let body = &captured.body;
        match provider {
            WebhookProvider::Slack => {
                assert!(body["blocks"].is_array());
                assert_eq!(body["metadata"]["event_type"], "formadeck_escalation");
                assert_eq!(
                    body["metadata"]["event_payload"]["request_id"],
                    request.request_id
                );
                assert_eq!(body["metadata"]["event_payload"]["capability_tier"], "L3_SHIM");
            }
            WebhookProvider::Discord => {
                assert!(body["embeds"].is_array());
                assert_eq!(body["embeds"][0]["fields"][0]["value"], "shim.run");
                assert_eq!(body["embeds"][0]["fields"][3]["value"], request.request_id);
            }
            WebhookProvider::Teams => {
                assert_eq!(
                    body["attachments"][0]["contentType"],
                    "application/vnd.microsoft.card.adaptive"
                );
                assert_eq!(body["attachments"][0]["content"]["type"], "AdaptiveCard");
                let facts = body["attachments"][0]["content"]["body"][1]["facts"]
                    .as_array()
                    .expect("facts");
                assert_eq!(facts[3]["value"], request.request_id);
            }
            WebhookProvider::PagerDuty => {
                assert_eq!(body["event_action"], "trigger");
                assert_eq!(body["routing_key"], "routing-abc");
                assert_eq!(body["dedup_key"], request.request_id);
                assert_eq!(body["payload"]["severity"], "warning");
                assert_eq!(body["payload"]["source"], "formadeck");
            }
            WebhookProvider::Generic => {
                assert_eq!(body["event"], "formadeck.escalation.requested");
                assert_eq!(body["request"]["request_id"], request.request_id);
                assert!(body["sent_at_rfc3339"].as_str().is_some());
            }
        }
    }
    server.shutdown().await;
}

#[test]
fn webhook_provider_mapping_and_payload_helpers() {
    assert_eq!(
        WebhookProvider::from_channel_kind(EscalationChannelKind::Slack),
        Some(WebhookProvider::Slack)
    );
    assert_eq!(
        WebhookProvider::from_channel_kind(EscalationChannelKind::Webhook),
        Some(WebhookProvider::Generic)
    );
    assert_eq!(
        WebhookProvider::from_channel_kind(EscalationChannelKind::Pagerduty),
        Some(WebhookProvider::PagerDuty)
    );
    assert_eq!(
        WebhookProvider::from_channel_kind(EscalationChannelKind::LocalPrompt),
        None
    );
    assert_eq!(
        WebhookProvider::from_channel_kind(EscalationChannelKind::Email),
        None
    );

    let mut request = escalation_request("esc-route", 30);
    request.target = "P123ROUTING".into();
    let payload = render_webhook_payload(WebhookProvider::PagerDuty, &request, None, 1_798_214_400);
    assert_eq!(payload["routing_key"], "P123ROUTING");
    let payload = render_webhook_payload(WebhookProvider::Slack, &request, None, 1_798_214_400);
    assert_eq!(payload["metadata"]["event_payload"]["severity"], "warn");
    assert_eq!(payload["text"].as_str().map(|t| t.contains("shim.run")), Some(true));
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
                body: b"unavailable".to_vec(),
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
        Box::pin(async move { Err(CoreError::Internal("connection refused".into())) })
    }
}

#[tokio::test]
async fn webhook_failures_fall_back_to_deny_and_broker_flow_awaits_human() {
    let request = escalation_request("esc-fail", 5);
    let transport = WebhookEscalationTransport::new(
        "chan-1",
        WebhookProvider::Slack,
        "http://127.0.0.1:1/unused",
        b"secret".to_vec(),
    )
    .with_poster(Arc::new(StatusPoster(503)));
    let response = transport
        .send_escalation(&request)
        .await
        .expect("fallback response");
    assert!(!response.approved);
    assert!(response.responder.starts_with("timeout-fallback:"));
    assert!(response.note.as_deref().unwrap_or("").contains("HTTP 503"));

    let error_transport = WebhookEscalationTransport::new(
        "chan-2",
        WebhookProvider::Generic,
        "http://127.0.0.1:1/unused",
        b"secret".to_vec(),
    )
    .with_poster(Arc::new(ErrorPoster))
    .with_fallback_approved(true);
    let response = error_transport
        .send_escalation(&request)
        .await
        .expect("fallback response");
    assert!(response.approved, "policy-defined fallback allow is honoured");
    assert!(response.note.as_deref().unwrap_or("").contains("delivery error"));

    // With a broker attached, a 2xx webhook delivery awaits the human decision.
    let state = CaptureState::default();
    *state.status.lock().await = 202;
    *state.response_body.lock().await = json!({});
    let router = Router::new()
        .route("/hook", post(capture_handler))
        .with_state(state.clone());
    let server = common::TestServer::start(router).await;
    let broker = EscalationBroker::new();
    let transport = WebhookEscalationTransport::new(
        "slack-1",
        WebhookProvider::Slack,
        server.url("/hook"),
        b"secret".to_vec(),
    )
    .with_broker(broker.clone());
    let sender = transport.clone();
    let handle = tokio::spawn(async move {
        sender
            .send_escalation(&escalation_request("esc-broker", 5))
            .await
            .expect("send")
    });
    for _ in 0..400 {
        if broker.pending_count() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(broker.pending_count(), 1);
    broker
        .resolve("esc-broker", false, "bob@local", Some("denied".into()))
        .expect("resolve");
    let response = handle.await.expect("join");
    assert!(!response.approved);
    assert_eq!(response.responder, "bob@local");
    assert_eq!(response.note.as_deref(), Some("denied"));
    assert_eq!(state.captured.lock().await.len(), 1);
    server.shutdown().await;
}
