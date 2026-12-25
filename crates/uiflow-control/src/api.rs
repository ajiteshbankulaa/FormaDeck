//! Local loopback control API: authenticated event ingestion, Streamable HTTP
//! MCP, and trusted local admin routes (escalation resolution, policy view,
//! audit head, visual signal).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, State};
use axum::http::{Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use uiflow_core::{CoreError, CoreResult};

use crate::events::server::{
    bearer_authorized, build_event_router, load_or_create_token, unauthorized_response,
    MAX_EVENT_BODY_BYTES,
};
use crate::mcp::server::{http_router as mcp_http_router, McpServer};
use crate::mcp::state::ControlPlane;
use crate::util::{default_admin_token_path, default_token_path, require_loopback_host};

/// Default loopback listen address for the control-plane API.
pub const DEFAULT_CONTROL_ADDR: &str = "127.0.0.1:17777";

/// Bearer auth middleware for control-plane routes (`State<String>` = token).
pub async fn require_bearer_auth(
    State(expected): State<String>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if bearer_authorized(request.headers(), &expected) {
        next.run(request).await
    } else {
        unauthorized_response()
    }
}

#[derive(Clone)]
struct LocalAdminState {
    plane: Arc<ControlPlane>,
}

/// Build the full control-plane router:
/// - `GET /health` (public)
/// - `POST /v1/event`, `POST /petdex/event` (MCP/event bearer token, 64 KiB cap)
/// - `POST|DELETE|GET /mcp` (MCP/event bearer token, Streamable HTTP MCP)
/// - Admin routes (separate `admin_token`, never given to MCP clients):
///   `GET /v1/escalations/pending`, `POST /v1/escalations/{id}/resolve`,
///   `GET /v1/policy/active`, `GET /v1/audit/head`, `GET /v1/visual-signal`
pub fn build_control_router(
    plane: Arc<ControlPlane>,
    token: &str,
    admin_token: &str,
) -> Router {
    let event_router = build_event_router(plane.event_bus.clone(), token, MAX_EVENT_BODY_BYTES);
    let mcp_router = mcp_http_router(Arc::new(McpServer::new(plane.clone())), token);
    let local_state = LocalAdminState { plane };
    let local = Router::new()
        .route("/v1/escalations/pending", get(list_pending_handler))
        .route(
            "/v1/escalations/{id}/resolve",
            post(resolve_escalation_handler),
        )
        .route("/v1/policy/active", get(active_policy_handler))
        .route("/v1/audit/head", get(audit_head_handler))
        .route("/v1/visual-signal", get(visual_signal_handler))
        .layer(DefaultBodyLimit::max(MAX_EVENT_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            admin_token.to_string(),
            require_bearer_auth,
        ))
        .layer(middleware::from_fn(require_loopback_host))
        .with_state(local_state);
    Router::new()
        .merge(event_router)
        .merge(mcp_router)
        .merge(local)
}

fn bad_request(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": "bad_request", "message": message })),
    )
        .into_response()
}

async fn list_pending_handler(State(state): State<LocalAdminState>) -> Json<Value> {
    let pending = state.plane.broker.pending();
    Json(json!({
        "count": pending.len(),
        "pending": pending
    }))
}

async fn resolve_escalation_handler(
    State(state): State<LocalAdminState>,
    AxumPath(request_id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(err) => return bad_request(format!("invalid JSON body: {err}")),
    };
    let Some(approved) = value.get("approved").and_then(Value::as_bool) else {
        return bad_request("'approved' boolean is required".into());
    };
    let responder = value
        .get("responder")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("local-human")
        .to_string();
    let note = value.get("note").and_then(Value::as_str).map(str::to_string);
    match state
        .plane
        .broker
        .resolve(&request_id, approved, responder, note)
    {
        Ok(response) => (
            StatusCode::OK,
            Json(json!({ "resolved": true, "response": response })),
        )
            .into_response(),
        Err(CoreError::NotFound(message)) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "not_found", "message": message })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "internal", "message": err.to_string() })),
        )
            .into_response(),
    }
}

async fn active_policy_handler(State(state): State<LocalAdminState>) -> Json<Value> {
    Json(state.plane.active_policy_view())
}

async fn audit_head_handler(State(state): State<LocalAdminState>) -> Json<Value> {
    let latest_hash = state.plane.audit.latest_hash().await.ok();
    let verified = state.plane.audit.verify().await.is_ok();
    Json(json!({
        "latest_hash": latest_hash,
        "verified": verified
    }))
}

async fn visual_signal_handler(State(state): State<LocalAdminState>) -> Json<Value> {
    Json(json!({ "visual_signal": state.plane.visual.current() }))
}

/// Handle to a running control-plane API server.
pub struct ControlApiHandle {
    pub addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl ControlApiHandle {
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn mcp_url(&self) -> String {
        format!("http://{}/mcp", self.addr)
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

/// Bind and serve the control API on a loopback address.
///
/// `token` authenticates event ingestion and MCP HTTP clients; `admin_token`
/// authenticates the trusted local admin routes (escalation pending/resolve,
/// policy view, audit head, visual signal). The two tokens must be distinct so
/// an agent holding the MCP token can never resolve its own escalations.
pub async fn serve_control_api(
    plane: Arc<ControlPlane>,
    token: &str,
    admin_token: &str,
    bind_addr: SocketAddr,
) -> CoreResult<ControlApiHandle> {
    if !bind_addr.ip().is_loopback() {
        return Err(CoreError::Validation(format!(
            "control API must bind to a loopback address, got {bind_addr}"
        )));
    }
    if token.trim().len() < 32 {
        return Err(CoreError::Validation(
            "control API token must be at least 32 characters".into(),
        ));
    }
    if admin_token.trim().len() < 32 {
        return Err(CoreError::Validation(
            "admin token must be at least 32 characters".into(),
        ));
    }
    if admin_token == token {
        return Err(CoreError::Validation(
            "admin token must differ from the MCP/event token".into(),
        ));
    }
    let listener = TcpListener::bind(bind_addr).await?;
    let addr = listener.local_addr()?;
    let router = build_control_router(plane, token, admin_token);
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let join = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });
    Ok(ControlApiHandle {
        addr,
        shutdown: Some(shutdown_tx),
        join: Some(join),
    })
}

/// Bind the default control API (`127.0.0.1:17777`) using the MCP/event token
/// stored in `~/.uiflow/state/token` and the separate admin token stored in
/// `~/.uiflow/state/admin-token` (read only by the trusted local UI/IPC).
pub async fn serve_default_control_api(plane: Arc<ControlPlane>) -> CoreResult<ControlApiHandle> {
    let token_path = default_token_path()?;
    let token = load_or_create_token(&token_path)?;
    let admin_token_path = default_admin_token_path()?;
    let admin_token = load_or_create_token(&admin_token_path)?;
    let bind_addr: SocketAddr = DEFAULT_CONTROL_ADDR
        .parse()
        .map_err(|_| CoreError::Internal("invalid default control address".into()))?;
    serve_control_api(plane, &token, &admin_token, bind_addr).await
}
