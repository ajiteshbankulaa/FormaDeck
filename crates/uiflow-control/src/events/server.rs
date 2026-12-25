//! Authenticated loopback HTTP event server (`axum`, default `127.0.0.1:17777`).
//!
//! The 256-bit bearer token is stored in `~/.uiflow/state/token` (mode 0600 on
//! Unix). Event bodies are capped at 64 KiB. Routes: `POST /v1/event`,
//! `POST /petdex/event`, plus an unauthenticated `GET /health`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinHandle;
use uiflow_core::{CoreError, CoreResult, Event, EventSeverity};

use crate::util::{
    constant_time_eq, default_token_path, now_rfc3339, parse_rfc3339, parse_severity, random_hex,
};

/// Default loopback listen address for the control-plane API.
pub const DEFAULT_EVENT_ADDR: &str = "127.0.0.1:17777";
/// Maximum accepted event body size (64 KiB).
pub const MAX_EVENT_BODY_BYTES: usize = 64 * 1024;

/// Broadcast bus of normalized events accepted by the server.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Event>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx }
    }

    /// Publish an event to all current subscribers; returns the receiver count.
    pub fn publish(&self, event: Event) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

/// Configuration for [`EventServer`].
#[derive(Debug, Clone)]
pub struct EventServerConfig {
    pub bind_addr: SocketAddr,
    /// Explicit bearer token (tests / injected secrets). When `None`, the
    /// token is loaded or created at `token_path`.
    pub token: Option<String>,
    /// Token file location; defaults to `~/.uiflow/state/token`.
    pub token_path: Option<PathBuf>,
    pub max_body_bytes: usize,
    pub bus_capacity: usize,
}

impl Default for EventServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 17_777)),
            token: None,
            token_path: None,
            max_body_bytes: MAX_EVENT_BODY_BYTES,
            bus_capacity: 256,
        }
    }
}

#[derive(Clone)]
struct EventRouterState {
    bus: EventBus,
    token: Arc<String>,
    max_body_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventRoute {
    V1,
    Petdex,
}

/// Check a lowercase 64-character hex token (256 bits).
pub fn is_valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Load the bearer token from `path`, or generate and store a fresh 256-bit token.
pub fn load_or_create_token(path: &Path) -> CoreResult<String> {
    if let Ok(raw) = std::fs::read_to_string(path) {
        let token = raw.trim().to_string();
        if is_valid_token(&token) {
            return Ok(token);
        }
    }
    let token = random_hex(32);
    write_private_file(path, &format!("{token}\n"))?;
    Ok(token)
}

fn write_private_file(path: &Path, content: &str) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(content.as_bytes())?;
        file.flush()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, content)?;
    }
    Ok(())
}

/// Verify an `Authorization: Bearer <token>` header in constant time.
///
/// An empty expected token never authorizes a request, so routers built with a
/// missing token fail closed instead of accepting `Authorization: Bearer `.
pub fn bearer_authorized(headers: &HeaderMap, expected: &str) -> bool {
    let expected = expected.trim();
    if expected.is_empty() {
        return false;
    }
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(token) = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
    else {
        return false;
    };
    let token = token.trim();
    if token.is_empty() {
        return false;
    }
    constant_time_eq(token.as_bytes(), expected.as_bytes())
}

/// True when a `Host` header value names a loopback authority.
pub(crate) fn is_loopback_host(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.contains(['/', '\\', '@', ' ', '\t']) {
        return false;
    }
    if value == "::1" {
        return true;
    }
    let host = if let Some(rest) = value.strip_prefix('[') {
        let Some((inside, tail)) = rest.split_once(']') else {
            return false;
        };
        if !tail.is_empty() {
            let Some(port) = tail.strip_prefix(':') else {
                return false;
            };
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
        }
        inside
    } else if let Some((host, port)) = value.rsplit_once(':') {
        if host.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        host
    } else {
        value
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// Reject requests whose `Host` header is not a loopback authority (DNS-rebinding
/// defense for the loopback control plane). Missing `Host` headers are left to the
/// HTTP layer to reject on HTTP/1.1.
pub(crate) async fn require_loopback_host(
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if let Some(host) = request.headers().get(header::HOST) {
        let allowed = host.to_str().map(is_loopback_host).unwrap_or(false);
        if !allowed {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "forbidden_host",
                    "message": "Host header must name a loopback address"
                })),
            )
                .into_response();
        }
    }
    next.run(request).await
}

/// Standard 401 JSON response for missing/invalid bearer tokens.
pub fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error": "unauthorized",
            "message": "missing or invalid bearer token"
        })),
    )
        .into_response()
}

/// Health payload shared by the event server and the control API.
pub async fn health_handler() -> Json<Value> {
    Json(json!({
        "service": "formadeck-control",
        "status": "ok",
        "schema_version": uiflow_core::SCHEMA_VERSION_V1
    }))
}

async fn require_event_auth(
    State(state): State<EventRouterState>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if bearer_authorized(request.headers(), &state.token) {
        next.run(request).await
    } else {
        unauthorized_response()
    }
}

/// Build the event-ingestion router (protected event routes + public `/health`).
pub fn build_event_router(bus: EventBus, token: &str, max_body_bytes: usize) -> Router {
    let state = EventRouterState {
        bus,
        token: Arc::new(token.to_string()),
        max_body_bytes,
    };
    let protected = Router::new()
        .route("/v1/event", post(v1_event_handler))
        .route("/petdex/event", post(petdex_event_handler))
        .layer(DefaultBodyLimit::max(max_body_bytes))
        .layer(middleware::from_fn_with_state(state.clone(), require_event_auth))
        .with_state(state);
    Router::new()
        .route("/health", get(health_handler))
        .merge(protected)
        .layer(middleware::from_fn(require_loopback_host))
}

async fn v1_event_handler(State(state): State<EventRouterState>, body: Bytes) -> Response {
    handle_event(&state, EventRoute::V1, body).await
}

async fn petdex_event_handler(State(state): State<EventRouterState>, body: Bytes) -> Response {
    handle_event(&state, EventRoute::Petdex, body).await
}

async fn handle_event(state: &EventRouterState, route: EventRoute, body: Bytes) -> Response {
    if body.len() > state.max_body_bytes {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({
                "error": "payload_too_large",
                "max_bytes": state.max_body_bytes
            })),
        )
            .into_response();
    }
    match normalize_event(&body, route) {
        Ok(event) => {
            let subscribers = state.bus.publish(event.clone());
            (
                StatusCode::ACCEPTED,
                Json(json!({
                    "accepted": true,
                    "id": event.id,
                    "kind": event.kind,
                    "source": event.source,
                    "subscribers": subscribers
                })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "invalid_event",
                "message": err.to_string()
            })),
        )
            .into_response(),
    }
}

fn normalize_event(body: &[u8], route: EventRoute) -> CoreResult<Event> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|err| CoreError::Validation(format!("invalid JSON body: {err}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| CoreError::Validation("event body must be a JSON object".into()))?;

    let first_str = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|key| {
            object
                .get(*key)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
    };

    let kind = match route {
        EventRoute::V1 => first_str(&["kind", "event", "type"])
            .ok_or_else(|| CoreError::Validation("event requires a non-empty 'kind' field".into()))?,
        EventRoute::Petdex => first_str(&["kind", "event", "type"])
            .or_else(|| {
                first_str(&["state"]).map(|state| format!("petdex.{}", state.to_ascii_lowercase()))
            })
            .unwrap_or_else(|| "petdex.event".to_string()),
    };
    if kind.len() > 128 {
        return Err(CoreError::Validation("event kind exceeds 128 characters".into()));
    }

    let default_source = match route {
        EventRoute::V1 => "external",
        EventRoute::Petdex => "petdex",
    };
    let source = first_str(&["source"]).unwrap_or_else(|| default_source.to_string());
    if source.len() > 128 {
        return Err(CoreError::Validation("event source exceeds 128 characters".into()));
    }

    let severity = match first_str(&["severity"]) {
        Some(raw) => parse_severity(&raw)
            .ok_or_else(|| CoreError::Validation(format!("invalid severity '{raw}'")))?,
        None => match route {
            EventRoute::V1 => EventSeverity::Info,
            EventRoute::Petdex => petdex_severity(first_str(&["state"]).as_deref(), &kind),
        },
    };

    let payload = object
        .get("payload")
        .cloned()
        .unwrap_or_else(|| value.clone());
    let id = first_str(&["id"]).unwrap_or_else(|| format!("evt-{}", random_hex(8)));
    let timestamp_rfc3339 = first_str(&["timestamp_rfc3339", "timestamp"])
        .filter(|candidate| parse_rfc3339(candidate).is_some())
        .unwrap_or_else(now_rfc3339);

    Ok(Event {
        id,
        kind,
        source,
        severity,
        timestamp_rfc3339,
        payload,
    })
}

fn petdex_severity(state: Option<&str>, kind: &str) -> EventSeverity {
    let probe = format!(
        "{} {}",
        state.unwrap_or_default().to_ascii_lowercase(),
        kind.to_ascii_lowercase()
    );
    if probe.contains("error") || probe.contains("fail") {
        EventSeverity::Error
    } else if probe.contains("waiting") || probe.contains("approval") || probe.contains("warn") {
        EventSeverity::Warn
    } else {
        EventSeverity::Info
    }
}

/// Standalone authenticated loopback event server.
pub struct EventServer {
    bus: EventBus,
    token: String,
    token_path: PathBuf,
    bind_addr: SocketAddr,
    max_body_bytes: usize,
    router: Router,
}

impl EventServer {
    /// Create the server. Rejects non-loopback bind addresses.
    pub fn new(config: EventServerConfig) -> CoreResult<Self> {
        if !config.bind_addr.ip().is_loopback() {
            return Err(CoreError::Validation(format!(
                "event server must bind to a loopback address, got {}",
                config.bind_addr
            )));
        }
        if config.max_body_bytes == 0 || config.max_body_bytes > MAX_EVENT_BODY_BYTES {
            return Err(CoreError::Validation(format!(
                "max_body_bytes must be between 1 and {MAX_EVENT_BODY_BYTES}"
            )));
        }
        let token_path = match config.token_path {
            Some(path) => path,
            None => default_token_path()?,
        };
        let token = match config.token {
            Some(token) => {
                if token.trim().len() < 32 {
                    return Err(CoreError::Validation(
                        "explicit bearer token must be at least 32 characters".into(),
                    ));
                }
                token
            }
            None => load_or_create_token(&token_path)?,
        };
        let bus = EventBus::new(config.bus_capacity);
        let router = build_event_router(bus.clone(), &token, config.max_body_bytes);
        Ok(Self {
            bus,
            token,
            token_path,
            bind_addr: config.bind_addr,
            max_body_bytes: config.max_body_bytes,
            router,
        })
    }

    pub fn bus(&self) -> &EventBus {
        &self.bus
    }

    /// The bearer token accepted by this server (also stored in `token_path`).
    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// Bind the configured address and serve in a background task.
    pub async fn bind(&self) -> CoreResult<EventServerHandle> {
        let listener = TcpListener::bind(self.bind_addr).await?;
        let addr = listener.local_addr()?;
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let router = self.router.clone();
        let join = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        Ok(EventServerHandle {
            addr,
            bus: self.bus.clone(),
            token: self.token.clone(),
            shutdown: Some(shutdown_tx),
            join: Some(join),
        })
    }
}

/// Running [`EventServer`] handle.
pub struct EventServerHandle {
    pub addr: SocketAddr,
    bus: EventBus,
    token: String,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl EventServerHandle {
    pub fn bus(&self) -> &EventBus {
        &self.bus
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn event_url(&self) -> String {
        format!("http://{}/v1/event", self.addr)
    }

    pub fn petdex_url(&self) -> String {
        format!("http://{}/petdex/event", self.addr)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn bearer_authorized_rejects_empty_tokens_and_empty_expected() {
        let mut empty_bearer = HeaderMap::new();
        empty_bearer.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer "));
        assert!(!bearer_authorized(&empty_bearer, ""));
        assert!(!bearer_authorized(&empty_bearer, "   "));
        assert!(!bearer_authorized(&empty_bearer, "secret-token"));

        let mut valid = HeaderMap::new();
        valid.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer secret-token"));
        assert!(bearer_authorized(&valid, "secret-token"));
        assert!(!bearer_authorized(&valid, ""));
        assert!(!bearer_authorized(&valid, "   "));
        assert!(!bearer_authorized(&valid, "other-token"));
    }

    #[test]
    fn loopback_host_validation_allows_only_local_authorities() {
        for ok in [
            "127.0.0.1:17777",
            "localhost:17777",
            "LOCALHOST",
            "[::1]:17777",
            "[::1]",
            "127.0.0.1",
        ] {
            assert!(is_loopback_host(ok), "{ok} should be allowed");
        }
        for bad in [
            "evil.example",
            "evil.example:17777",
            "127.0.0.1.evil.example",
            "localhost.evil.example:80",
            "evil.example@localhost",
            "localhost:abc",
            "localhost:",
            "[::2]:17777",
            "",
        ] {
            assert!(!is_loopback_host(bad), "{bad} should be rejected");
        }
    }
}
