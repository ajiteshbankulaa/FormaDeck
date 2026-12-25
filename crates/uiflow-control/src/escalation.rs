//! Escalation transports:
//! - [`EscalationBroker`] + [`LocalIpcEscalationTransport`]: local trusted
//!   resolution queue (resolved by the human via the authenticated loopback
//!   control API, never by an MCP agent).
//! - [`WebhookEscalationTransport`]: HMAC-SHA256 signed webhook delivery with
//!   provider-specific payloads for Slack, Discord, Microsoft Teams, PagerDuty,
//!   and generic webhooks.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::oneshot;
use uiflow_core::{
    BoxFuture, CoreError, CoreResult, EscalationChannel, EscalationChannelKind, EscalationRequest,
    EscalationResponse, EscalationTransport, EventSeverity, OrgPolicy, PolicyEffect,
};

use crate::util::{
    constant_time_eq, hmac_sha256_hex, now_rfc3339, now_unix, severity_str, HttpPoster,
    TcpHttpPoster,
};

// ---------------------------------------------------------------------------
// Local escalation broker (trusted local resolution + timeout fallback)
// ---------------------------------------------------------------------------

struct PendingEscalation {
    request: EscalationRequest,
    created_at_rfc3339: String,
    deadline: Instant,
    responder_tx: oneshot::Sender<EscalationResponse>,
}

/// View of a pending escalation, used by the local control API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingEscalationView {
    pub request: EscalationRequest,
    pub created_at_rfc3339: String,
    pub seconds_remaining: u64,
}

/// Shared pending-escalation broker. Resolution is only reachable through
/// [`EscalationBroker::resolve`], which the MCP layer never calls.
#[derive(Clone, Default)]
pub struct EscalationBroker {
    pending: Arc<Mutex<HashMap<String, PendingEscalation>>>,
}

impl std::fmt::Debug for EscalationBroker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EscalationBroker")
            .field("pending_count", &self.pending_count())
            .finish()
    }
}

impl EscalationBroker {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, PendingEscalation>> {
        self.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Register an escalation and await a human decision. On timeout (or a
    /// cancelled waiter) the policy-defined fallback is returned.
    pub async fn wait_for_resolution(
        &self,
        request: EscalationRequest,
        fallback_approved: bool,
        responder_label: &str,
    ) -> EscalationResponse {
        let timeout_secs = request.timeout_secs.max(1);
        let request_id = request.request_id.clone();
        let created_at_rfc3339 = now_rfc3339();
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.lock();
            if let Some(replaced) = guard.insert(
                request_id.clone(),
                PendingEscalation {
                    request: request.clone(),
                    created_at_rfc3339,
                    deadline: Instant::now() + Duration::from_secs(timeout_secs),
                    responder_tx: tx,
                },
            ) {
                drop(replaced);
            }
        }

        match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(response)) => response,
            Ok(Err(_canceled)) => fallback_response(
                &request_id,
                fallback_approved,
                responder_label,
                "escalation waiter was cancelled before a human responded",
            ),
            Err(_elapsed) => {
                self.lock().remove(&request_id);
                fallback_response(
                    &request_id,
                    fallback_approved,
                    responder_label,
                    &format!("escalation timed out after {timeout_secs}s without human response"),
                )
            }
        }
    }

    /// Resolve a pending escalation. Only the trusted local human control
    /// surface (authenticated loopback API) or tests call this.
    pub fn resolve(
        &self,
        request_id: &str,
        approved: bool,
        responder: impl Into<String>,
        note: Option<String>,
    ) -> CoreResult<EscalationResponse> {
        let entry = self
            .lock()
            .remove(request_id)
            .ok_or_else(|| CoreError::NotFound(format!("escalation '{request_id}' is not pending")))?;
        let response = EscalationResponse {
            request_id: request_id.to_string(),
            approved,
            responder: responder.into(),
            note,
            responded_at_rfc3339: now_rfc3339(),
        };
        entry.responder_tx.send(response.clone()).map_err(|_| {
            CoreError::NotFound(format!(
                "escalation '{request_id}' expired before it could be resolved"
            ))
        })?;
        Ok(response)
    }

    /// Pending escalations ordered by request id.
    pub fn pending(&self) -> Vec<PendingEscalationView> {
        let now = Instant::now();
        let guard = self.lock();
        let mut views: Vec<PendingEscalationView> = guard
            .values()
            .map(|entry| PendingEscalationView {
                request: entry.request.clone(),
                created_at_rfc3339: entry.created_at_rfc3339.clone(),
                seconds_remaining: entry.deadline.saturating_duration_since(now).as_secs(),
            })
            .collect();
        views.sort_by(|a, b| a.request.request_id.cmp(&b.request.request_id));
        views
    }

    /// Number of currently pending escalations.
    pub fn pending_count(&self) -> usize {
        self.lock().len()
    }
}

fn fallback_response(
    request_id: &str,
    fallback_approved: bool,
    responder_label: &str,
    note: &str,
) -> EscalationResponse {
    EscalationResponse {
        request_id: request_id.to_string(),
        approved: fallback_approved,
        responder: format!("timeout-fallback:{responder_label}"),
        note: Some(note.to_string()),
        responded_at_rfc3339: now_rfc3339(),
    }
}

/// Local IPC escalation transport backed by an [`EscalationBroker`].
#[derive(Debug, Clone)]
pub struct LocalIpcEscalationTransport {
    channel_id: String,
    broker: EscalationBroker,
    fallback_approved: bool,
}

impl Default for LocalIpcEscalationTransport {
    fn default() -> Self {
        Self::new("local-prompt", EscalationBroker::new())
    }
}

impl LocalIpcEscalationTransport {
    pub fn new(channel_id: impl Into<String>, broker: EscalationBroker) -> Self {
        Self {
            channel_id: channel_id.into(),
            broker,
            fallback_approved: false,
        }
    }

    /// Whether a timeout without any human response approves the action.
    /// Defaults to `false` (fail-closed).
    pub fn with_fallback_approved(mut self, allow: bool) -> Self {
        self.fallback_approved = allow;
        self
    }

    pub fn broker(&self) -> &EscalationBroker {
        &self.broker
    }
}

impl EscalationTransport for LocalIpcEscalationTransport {
    fn channel_id(&self) -> &str {
        &self.channel_id
    }

    fn send_escalation(
        &self,
        request: &EscalationRequest,
    ) -> BoxFuture<'_, CoreResult<EscalationResponse>> {
        let broker = self.broker.clone();
        let fallback_approved = self.fallback_approved;
        let channel_id = self.channel_id.clone();
        let request = request.clone();
        Box::pin(async move {
            Ok(broker
                .wait_for_resolution(request, fallback_approved, &channel_id)
                .await)
        })
    }
}

/// Backwards-compatible alias for [`LocalIpcEscalationTransport`].
pub type LocalEscalationStub = LocalIpcEscalationTransport;

// ---------------------------------------------------------------------------
// Signed webhook transport (Slack / Discord / Teams / PagerDuty / generic)
// ---------------------------------------------------------------------------

/// Provider-specific payload renderer selected by the policy channel kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookProvider {
    Slack,
    Discord,
    Teams,
    PagerDuty,
    Generic,
}

impl WebhookProvider {
    /// Map an `org-policy.v1.json` escalation channel kind to a provider.
    pub fn from_channel_kind(kind: EscalationChannelKind) -> Option<Self> {
        match kind {
            EscalationChannelKind::Slack => Some(Self::Slack),
            EscalationChannelKind::Webhook => Some(Self::Generic),
            EscalationChannelKind::Pagerduty => Some(Self::PagerDuty),
            EscalationChannelKind::Email | EscalationChannelKind::LocalPrompt => None,
        }
    }
}

/// Sign `timestamp.body` with HMAC-SHA256, returning `sha256=<hex>`.
pub fn sign_webhook_body(secret: &[u8], timestamp: u64, body: &[u8]) -> String {
    let mut signed = format!("{timestamp}.").into_bytes();
    signed.extend_from_slice(body);
    format!("sha256={}", hmac_sha256_hex(secret, &signed))
}

/// Build the signed request headers used for webhook deliveries.
pub fn build_signed_headers(
    secret: &[u8],
    channel_id: &str,
    request_id: &str,
    body: &[u8],
    timestamp: u64,
) -> Vec<(String, String)> {
    vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("User-Agent".to_string(), "FormaDeck/0.1".to_string()),
        (
            "X-FormaDeck-Signature".to_string(),
            sign_webhook_body(secret, timestamp, body),
        ),
        ("X-FormaDeck-Timestamp".to_string(), timestamp.to_string()),
        ("X-FormaDeck-Request-Id".to_string(), request_id.to_string()),
        ("X-FormaDeck-Channel-Id".to_string(), channel_id.to_string()),
    ]
}

/// Verify a `X-FormaDeck-Signature` header with a timestamp-skew check.
pub fn verify_webhook_signature(
    secret: &[u8],
    timestamp: u64,
    body: &[u8],
    signature_header: &str,
    max_skew_secs: u64,
) -> bool {
    if now_unix().abs_diff(timestamp) > max_skew_secs {
        return false;
    }
    let expected = sign_webhook_body(secret, timestamp, body);
    constant_time_eq(expected.as_bytes(), signature_header.trim().as_bytes())
}

/// Render a provider-specific notification payload for an escalation.
pub fn render_webhook_payload(
    provider: WebhookProvider,
    request: &EscalationRequest,
    routing_key: Option<&str>,
    timestamp: u64,
) -> Value {
    let summary = format!(
        "FormaDeck approval required: '{}' on '{}' ({})",
        request.action,
        request.target,
        request.capability_tier.as_str()
    );
    match provider {
        WebhookProvider::Slack => json!({
            "text": format!("{summary}\n{}", request.reason),
            "blocks": [
                {
                    "type": "header",
                    "text": { "type": "plain_text", "text": "FormaDeck approval required" }
                },
                {
                    "type": "section",
                    "fields": [
                        { "type": "mrkdwn", "text": format!("*Action:*\n{}", request.action) },
                        { "type": "mrkdwn", "text": format!("*Target:*\n{}", request.target) },
                        { "type": "mrkdwn", "text": format!("*Tier:*\n{}", request.capability_tier.as_str()) },
                        { "type": "mrkdwn", "text": format!("*Request:*\n{}", request.request_id) }
                    ]
                },
                {
                    "type": "section",
                    "text": { "type": "mrkdwn", "text": format!("*Reason:* {}", request.reason) }
                }
            ],
            "metadata": {
                "event_type": "formadeck_escalation",
                "event_payload": {
                    "request_id": request.request_id,
                    "action": request.action,
                    "target": request.target,
                    "capability_tier": request.capability_tier.as_str(),
                    "severity": severity_str(request.severity),
                    "reason": request.reason,
                    "timeout_secs": request.timeout_secs
                }
            }
        }),
        WebhookProvider::Discord => json!({
            "content": format!("**FormaDeck approval required** — `{}` on `{}`", request.action, request.target),
            "embeds": [{
                "title": "HOOTL escalation",
                "description": request.reason,
                "color": 15_844_367u32,
                "fields": [
                    { "name": "Action", "value": request.action, "inline": true },
                    { "name": "Target", "value": request.target, "inline": true },
                    { "name": "Tier", "value": request.capability_tier.as_str(), "inline": true },
                    { "name": "Request", "value": request.request_id, "inline": false }
                ],
                "footer": { "text": format!("FormaDeck • {}", request.request_id) }
            }]
        }),
        WebhookProvider::Teams => json!({
            "type": "message",
            "attachments": [{
                "contentType": "application/vnd.microsoft.card.adaptive",
                "content": {
                    "type": "AdaptiveCard",
                    "version": "1.4",
                    "body": [
                        {
                            "type": "TextBlock",
                            "size": "Large",
                            "weight": "Bolder",
                            "text": "FormaDeck approval required"
                        },
                        {
                            "type": "FactSet",
                            "facts": [
                                { "title": "Action", "value": request.action },
                                { "title": "Target", "value": request.target },
                                { "title": "Tier", "value": request.capability_tier.as_str() },
                                { "title": "Request", "value": request.request_id },
                                { "title": "Severity", "value": severity_str(request.severity) }
                            ]
                        },
                        {
                            "type": "TextBlock",
                            "wrap": true,
                            "text": request.reason
                        }
                    ]
                }
            }]
        }),
        WebhookProvider::PagerDuty => {
            let pagerduty_severity = match request.severity {
                EventSeverity::Debug | EventSeverity::Info => "info",
                EventSeverity::Warn => "warning",
                EventSeverity::Error => "error",
                EventSeverity::Critical => "critical",
            };
            let resolved_routing_key = routing_key
                .map(str::to_string)
                .or_else(|| {
                    request
                        .metadata
                        .get("routing_key")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| {
                    if request.target.starts_with("http") {
                        "formadeck-approvals".to_string()
                    } else {
                        request.target.clone()
                    }
                });
            json!({
                "routing_key": resolved_routing_key,
                "event_action": "trigger",
                "dedup_key": request.request_id,
                "payload": {
                    "summary": summary,
                    "source": "formadeck",
                    "severity": pagerduty_severity,
                    "timestamp": crate::util::unix_to_rfc3339(timestamp),
                    "custom_details": {
                        "request_id": request.request_id,
                        "action": request.action,
                        "target": request.target,
                        "capability_tier": request.capability_tier.as_str(),
                        "reason": request.reason,
                        "timeout_secs": request.timeout_secs
                    }
                }
            })
        }
        WebhookProvider::Generic => json!({
            "event": "formadeck.escalation.requested",
            "sent_at_rfc3339": crate::util::unix_to_rfc3339(timestamp),
            "request": request
        }),
    }
}

#[derive(Debug, Deserialize)]
struct WebhookDecision {
    approved: bool,
    #[serde(default)]
    responder: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// HMAC-signed webhook escalation transport.
#[derive(Clone)]
pub struct WebhookEscalationTransport {
    channel_id: String,
    provider: WebhookProvider,
    url: String,
    secret: Arc<Vec<u8>>,
    routing_key: Option<String>,
    broker: Option<EscalationBroker>,
    poster: Arc<dyn HttpPoster>,
    http_timeout: Duration,
    fallback_approved: bool,
}

impl WebhookEscalationTransport {
    pub fn new(
        channel_id: impl Into<String>,
        provider: WebhookProvider,
        url: impl Into<String>,
        secret: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            channel_id: channel_id.into(),
            provider,
            url: url.into(),
            secret: Arc::new(secret.into()),
            routing_key: None,
            broker: None,
            poster: Arc::new(TcpHttpPoster),
            http_timeout: Duration::from_secs(10),
            fallback_approved: false,
        }
    }

    /// Inject a TLS-capable poster for `https://` endpoints or tests.
    pub fn with_poster(mut self, poster: Arc<dyn HttpPoster>) -> Self {
        self.poster = poster;
        self
    }

    /// Await human resolution through the shared broker after delivering the webhook.
    pub fn with_broker(mut self, broker: EscalationBroker) -> Self {
        self.broker = Some(broker);
        self
    }

    pub fn with_routing_key(mut self, routing_key: impl Into<String>) -> Self {
        self.routing_key = Some(routing_key.into());
        self
    }

    pub fn with_http_timeout(mut self, timeout: Duration) -> Self {
        self.http_timeout = timeout;
        self
    }

    pub fn with_fallback_approved(mut self, allow: bool) -> Self {
        self.fallback_approved = allow;
        self
    }

    pub fn provider(&self) -> WebhookProvider {
        self.provider
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Build signed request headers for `body` at `timestamp`.
    pub fn signed_headers(
        &self,
        request_id: &str,
        body: &[u8],
        timestamp: u64,
    ) -> Vec<(String, String)> {
        build_signed_headers(&self.secret, &self.channel_id, request_id, body, timestamp)
    }
}

impl EscalationTransport for WebhookEscalationTransport {
    fn channel_id(&self) -> &str {
        &self.channel_id
    }

    fn send_escalation(
        &self,
        request: &EscalationRequest,
    ) -> BoxFuture<'_, CoreResult<EscalationResponse>> {
        let request = request.clone();
        let provider = self.provider;
        let url = self.url.clone();
        let secret = self.secret.clone();
        let routing_key = self.routing_key.clone();
        let broker = self.broker.clone();
        let poster = self.poster.clone();
        let http_timeout = self.http_timeout;
        let fallback_approved = self.fallback_approved;
        let channel_id = self.channel_id.clone();
        Box::pin(async move {
            let timestamp = now_unix();
            let payload = render_webhook_payload(
                provider,
                &request,
                routing_key.as_deref(),
                timestamp,
            );
            let body = serde_json::to_vec(&payload)?;
            let headers = build_signed_headers(
                &secret,
                &channel_id,
                &request.request_id,
                &body,
                timestamp,
            );
            let delivered = poster.post(&url, &headers, &body, http_timeout).await;

            match delivered {
                Ok(response) if (200..300).contains(&response.status) => {
                    if let Some(broker) = &broker {
                        return Ok(broker
                            .wait_for_resolution(request.clone(), fallback_approved, &channel_id)
                            .await);
                    }
                    match serde_json::from_slice::<WebhookDecision>(&response.body) {
                        Ok(decision) => Ok(EscalationResponse {
                            request_id: request.request_id.clone(),
                            approved: decision.approved,
                            responder: decision.responder.unwrap_or_else(|| channel_id.clone()),
                            note: decision.note,
                            responded_at_rfc3339: now_rfc3339(),
                        }),
                        Err(_) => Ok(fallback_response(
                            &request.request_id,
                            fallback_approved,
                            &channel_id,
                            "webhook accepted the escalation but returned no decision",
                        )),
                    }
                }
                Ok(response) => {
                    if let Some(broker) = &broker {
                        tracing::warn!(
                            channel_id = %channel_id,
                            status = response.status,
                            "escalation webhook delivery failed; awaiting local resolution"
                        );
                        return Ok(broker
                            .wait_for_resolution(request.clone(), fallback_approved, &channel_id)
                            .await);
                    }
                    Ok(fallback_response(
                        &request.request_id,
                        fallback_approved,
                        &channel_id,
                        &format!("webhook delivery failed with HTTP {}", response.status),
                    ))
                }
                Err(err) => {
                    if let Some(broker) = &broker {
                        tracing::warn!(
                            channel_id = %channel_id,
                            error = %err,
                            "escalation webhook delivery failed; awaiting local resolution"
                        );
                        return Ok(broker
                            .wait_for_resolution(request.clone(), fallback_approved, &channel_id)
                            .await);
                    }
                    Ok(fallback_response(
                        &request.request_id,
                        fallback_approved,
                        &channel_id,
                        &format!("webhook delivery error: {err}"),
                    ))
                }
            }
        })
    }
}

/// Select the policy escalation channel that applies to `severity`.
///
/// A channel matches when `severity_min <= severity`; among matching channels
/// the one with the highest `severity_min` wins (first in policy order on a
/// tie), so channel order in the policy does not affect routing.
pub fn select_escalation_channel(
    policy: Option<&OrgPolicy>,
    severity: EventSeverity,
) -> Option<&EscalationChannel> {
    let policy = policy?;
    let mut selected: Option<&EscalationChannel> = None;
    for channel in &policy.escalation_channels {
        if channel.severity_min <= severity {
            match selected {
                Some(current) if current.severity_min >= channel.severity_min => {}
                _ => selected = Some(channel),
            }
        }
    }
    selected
}

/// Environment variable name for a channel-specific webhook signing secret,
/// e.g. `local-ui` becomes `UIFLOW_ESCALATION_SECRET_LOCAL_UI`.
pub fn escalation_secret_env_name(channel_id: &str) -> String {
    let normalized: String = channel_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("UIFLOW_ESCALATION_SECRET_{normalized}")
}

/// Resolve the HMAC signing secret for a policy webhook channel.
///
/// Checks `UIFLOW_ESCALATION_SECRET_<CHANNEL_ID>` first, then the shared
/// `UIFLOW_ESCALATION_SECRET`. Signed org policies carry no secrets, so the
/// webhook secret stays in the environment (injected by a secret manager).
pub fn webhook_secret_for_channel(channel_id: &str) -> Option<Vec<u8>> {
    std::env::var_os(escalation_secret_env_name(channel_id))
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var_os("UIFLOW_ESCALATION_SECRET").filter(|value| !value.is_empty())
        })
        .map(|value| value.to_string_lossy().into_owned().into_bytes())
}

/// Routes an escalation to the transport selected by the active org policy's
/// escalation channel.
///
/// - `slack` / `webhook` / `pagerduty` channels: deliver an HMAC-signed
///   webhook, then await the human decision in the shared [`EscalationBroker`]
///   (local pending UI / Studio resolve). If no signing secret is configured,
///   only local resolution is awaited.
/// - `local_prompt` / `email` channels (or no matching channel): await the
///   shared broker directly.
///
/// `request.timeout_secs` must already be the policy-selected effective
/// timeout; agents cannot shorten it.
#[derive(Clone)]
pub struct EscalationDispatcher {
    broker: EscalationBroker,
    poster: Option<Arc<dyn HttpPoster>>,
    http_timeout: Duration,
}

impl std::fmt::Debug for EscalationDispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EscalationDispatcher")
            .field("broker", &self.broker)
            .field("custom_poster", &self.poster.is_some())
            .field("http_timeout", &self.http_timeout)
            .finish()
    }
}

impl EscalationDispatcher {
    pub fn new(broker: EscalationBroker) -> Self {
        Self {
            broker,
            poster: None,
            http_timeout: Duration::from_secs(10),
        }
    }

    /// Inject a TLS-capable poster for `https://` webhook targets.
    pub fn with_poster(mut self, poster: Arc<dyn HttpPoster>) -> Self {
        self.poster = Some(poster);
        self
    }

    pub fn with_http_timeout(mut self, timeout: Duration) -> Self {
        self.http_timeout = timeout;
        self
    }

    pub fn broker(&self) -> &EscalationBroker {
        &self.broker
    }

    /// Route and await one escalation, returning the decision or the matched
    /// channel's timeout fallback.
    pub async fn dispatch(
        &self,
        policy: Option<&OrgPolicy>,
        request: EscalationRequest,
        default_responder_label: &str,
    ) -> EscalationResponse {
        let channel = select_escalation_channel(policy, request.severity);
        let fallback_approved = channel
            .map(|channel| channel.fallback_effect == PolicyEffect::Allow)
            .unwrap_or(false);
        let label = channel
            .map(|channel| channel.id.clone())
            .unwrap_or_else(|| default_responder_label.to_string());
        let Some(channel) = channel else {
            return self
                .broker
                .wait_for_resolution(request, fallback_approved, &label)
                .await;
        };
        let Some(provider) = WebhookProvider::from_channel_kind(channel.kind) else {
            return self
                .broker
                .wait_for_resolution(request, fallback_approved, &label)
                .await;
        };
        let target = channel.target.trim();
        let Some(secret) = webhook_secret_for_channel(&channel.id) else {
            tracing::warn!(
                channel_id = %channel.id,
                env = %escalation_secret_env_name(&channel.id),
                "escalation webhook channel has no signing secret configured; awaiting local resolution only"
            );
            return self
                .broker
                .wait_for_resolution(request, fallback_approved, &label)
                .await;
        };
        if target.is_empty() {
            return self
                .broker
                .wait_for_resolution(request, fallback_approved, &label)
                .await;
        }
        let (url, routing_key) = if provider == WebhookProvider::PagerDuty
            && !target.starts_with("http://")
            && !target.starts_with("https://")
        {
            (
                "https://events.pagerduty.com/v2/enqueue".to_string(),
                Some(target.to_string()),
            )
        } else {
            (target.to_string(), None)
        };
        let mut transport =
            WebhookEscalationTransport::new(channel.id.clone(), provider, url, secret)
                .with_broker(self.broker.clone())
                .with_fallback_approved(fallback_approved)
                .with_http_timeout(self.http_timeout);
        if let Some(routing_key) = routing_key {
            transport = transport.with_routing_key(routing_key);
        }
        if let Some(poster) = &self.poster {
            transport = transport.with_poster(poster.clone());
        }
        match transport.send_escalation(&request).await {
            Ok(response) => response,
            Err(err) => fallback_response(
                &request.request_id,
                fallback_approved,
                &label,
                &format!("webhook escalation dispatch failed: {err}"),
            ),
        }
    }
}

/// Convenience constructor for a default-deny local escalation request body.
pub fn demo_escalation_request(request_id: impl Into<String>) -> EscalationRequest {
    EscalationRequest {
        request_id: request_id.into(),
        action: "shim.run".to_string(),
        target: "workspace".to_string(),
        capability_tier: uiflow_core::CapabilityTier::L3Shim,
        severity: EventSeverity::Warn,
        reason: "L3_SHIM requires human approval".to_string(),
        metadata: BTreeMap::new(),
        timeout_secs: 30,
    }
}
