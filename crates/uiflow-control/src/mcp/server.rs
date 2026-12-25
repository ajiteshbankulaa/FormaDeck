//! MCP server: JSON-RPC 2.0 dispatch for stdio and Streamable HTTP transports.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use uiflow_core::CoreResult;

use crate::api::require_bearer_auth;
use crate::events::server::require_loopback_host;
use crate::mcp::protocol::{
    error_response, parse_request, success_response, RpcError, INTERNAL_ERROR, INVALID_REQUEST,
    LATEST_PROTOCOL_VERSION, PARSE_ERROR, RESOURCE_NOT_FOUND, SUPPORTED_PROTOCOL_VERSIONS,
};
use crate::mcp::resources::{
    resource_definitions, RESOURCE_POLICY_ACTIVE, RESOURCE_SKILLS_INSTALLED,
    RESOURCE_SWARM_TOPOLOGY, RESOURCE_URIS, RESOURCE_WORKSPACE_CONTEXT,
};
use crate::mcp::state::ControlPlane;
use crate::mcp::tools::{call_tool, tool_definitions};
use crate::util::random_hex;

/// Streamable HTTP endpoint path.
pub const MCP_HTTP_PATH: &str = "/mcp";
/// Session header required after `initialize` on the HTTP transport.
pub const MCP_SESSION_HEADER: &str = "mcp-session-id";
/// Maximum MCP HTTP request body size (256 KiB).
pub const MCP_MAX_BODY_BYTES: usize = 256 * 1024;

/// Agent-first MCP server bound to a [`ControlPlane`].
pub struct McpServer {
    plane: Arc<ControlPlane>,
}

impl McpServer {
    pub fn new(plane: Arc<ControlPlane>) -> Self {
        Self { plane }
    }

    pub fn plane(&self) -> &Arc<ControlPlane> {
        &self.plane
    }

    /// Handle one JSON-RPC message or a batch. Returns `None` when there is
    /// nothing to send back (notifications only).
    pub async fn handle_value(&self, value: Value) -> Option<Value> {
        match value {
            Value::Array(items) => {
                if items.is_empty() {
                    return Some(error_response(
                        Value::Null,
                        &RpcError::new(INVALID_REQUEST, "empty JSON-RPC batch"),
                    ));
                }
                let mut responses = Vec::new();
                for item in items {
                    if let Some(response) = self.handle_single(item).await {
                        responses.push(response);
                    }
                }
                if responses.is_empty() {
                    None
                } else {
                    Some(Value::Array(responses))
                }
            }
            other => self.handle_single(other).await,
        }
    }

    async fn handle_single(&self, value: Value) -> Option<Value> {
        let request = match parse_request(&value) {
            Ok(request) => request,
            Err((id, error)) => return Some(error_response(id, &error)),
        };
        let id = request.id.clone();
        let is_notification = request.is_notification();
        let outcome = self.dispatch(&request.method, request.params).await;
        if is_notification {
            return None;
        }
        let response_id = id.unwrap_or(Value::Null);
        match outcome {
            Ok(result) => Some(success_response(response_id, result)),
            Err(error) => Some(error_response(response_id, &error)),
        }
    }

    async fn dispatch(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(LATEST_PROTOCOL_VERSION);
                let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
                    requested
                } else {
                    LATEST_PROTOCOL_VERSION
                };
                Ok(json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "resources": { "subscribe": false, "listChanged": false },
                        "tools": { "listChanged": false },
                        "logging": {}
                    },
                    "serverInfo": {
                        "name": "uiflow-control",
                        "title": "FormaDeck Control Plane",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "FormaDeck control-plane MCP server. Resources expose workspace context, swarm topology, installed skills, and the active org policy. Tools let agents register, heartbeat, lease paths, equip skills, request human escalation for L3_SHIM actions, and set a visual signal. Agents can never approve their own escalations or modify org policy."
                }))
            }
            "ping" => Ok(json!({})),
            "resources/list" => Ok(json!({ "resources": resource_definitions() })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "resources/read" => {
                let uri = params
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or_else(|| RpcError::invalid_params("'uri' is required and must be a string"))?;
                let value = self.read_resource(uri).await?;
                let text = serde_json::to_string_pretty(&value)
                    .unwrap_or_else(|_| value.to_string());
                Ok(json!({
                    "contents": [{
                        "uri": uri,
                        "mimeType": "application/json",
                        "text": text
                    }]
                }))
            }
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| RpcError::invalid_params("'name' is required and must be a string"))?;
                let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                Ok(self.call_tool(name, arguments).await)
            }
            "notifications/initialized"
            | "notifications/cancelled"
            | "notifications/roots/list_changed" => Ok(json!({})),
            other => Err(RpcError::method_not_found(other)),
        }
    }

    /// Read one of the four `uiflow://` resources.
    pub async fn read_resource(&self, uri: &str) -> Result<Value, RpcError> {
        match uri {
            RESOURCE_WORKSPACE_CONTEXT => Ok(self.plane.workspace_context().await),
            RESOURCE_SWARM_TOPOLOGY => serde_json::to_value(self.plane.swarm.topology())
                .map_err(|err| RpcError::new(INTERNAL_ERROR, err.to_string())),
            RESOURCE_SKILLS_INSTALLED => {
                let skills = self.plane.skills.list();
                Ok(json!({
                    "total": skills.len(),
                    "skills": skills
                }))
            }
            RESOURCE_POLICY_ACTIVE => Ok(self.plane.active_policy_view()),
            other => Err(RpcError::with_data(
                RESOURCE_NOT_FOUND,
                format!("Resource not found: {other}"),
                json!({ "available": RESOURCE_URIS }),
            )),
        }
    }

    /// Call a tool and return an MCP `CallToolResult` object.
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Value {
        let result = call_tool(&self.plane, name, arguments).await;
        let text = if result.is_error {
            result
                .value
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| result.value.to_string())
        } else {
            serde_json::to_string_pretty(&result.value)
                .unwrap_or_else(|_| result.value.to_string())
        };
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": result.value,
            "isError": result.is_error
        })
    }

    /// Serve newline-delimited JSON-RPC over stdin/stdout.
    pub async fn serve_stdio(self: Arc<Self>) -> CoreResult<()> {
        let reader = tokio::io::stdin();
        let writer: Box<dyn AsyncWrite + Unpin + Send> = Box::new(tokio::io::stdout());
        self.serve_io(reader, writer).await
    }

    /// Serve newline-delimited JSON-RPC on arbitrary async streams (tests and
    /// embedded transports). Requests are handled concurrently so a long
    /// `request_escalation` does not block other messages.
    pub async fn serve_io<R>(
        self: Arc<Self>,
        reader: R,
        writer: Box<dyn AsyncWrite + Unpin + Send>,
    ) -> CoreResult<()>
    where
        R: AsyncRead + Unpin + Send + 'static,
    {
        let mut reader = BufReader::new(reader);
        let writer = Arc::new(tokio::sync::Mutex::new(writer));
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line).await?;
            if read == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let server = self.clone();
            let writer = writer.clone();
            let payload = trimmed.to_string();
            tokio::spawn(async move {
                let response = match serde_json::from_str::<Value>(&payload) {
                    Ok(value) => server.handle_value(value).await,
                    Err(err) => Some(error_response(
                        Value::Null,
                        &RpcError::new(PARSE_ERROR, format!("Parse error: {err}")),
                    )),
                };
                if let Some(response) = response {
                    let Ok(serialized) = serde_json::to_string(&response) else {
                        return;
                    };
                    let mut guard = writer.lock().await;
                    let _ = guard.write_all(serialized.as_bytes()).await;
                    let _ = guard.write_all(b"\n").await;
                    let _ = guard.flush().await;
                }
            });
        }
        Ok(())
    }
}

#[derive(Clone)]
struct McpHttpState {
    server: Arc<McpServer>,
    sessions: Arc<Mutex<HashSet<String>>>,
}

/// Streamable HTTP transport: `POST /mcp` (JSON responses), `DELETE /mcp`
/// (terminate session), `GET /mcp` (405; no server-initiated SSE stream).
/// All routes require the control-plane bearer token.
pub fn http_router(server: Arc<McpServer>, token: &str) -> Router {
    let state = McpHttpState {
        server,
        sessions: Arc::new(Mutex::new(HashSet::new())),
    };
    Router::new()
        .route(
            MCP_HTTP_PATH,
            post(http_post_mcp)
                .delete(http_delete_mcp)
                .get(http_get_mcp),
        )
        .layer(DefaultBodyLimit::max(MCP_MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            token.to_string(),
            require_bearer_auth,
        ))
        .with_state(state)
        .layer(middleware::from_fn(require_loopback_host))
}

fn contains_initialize(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| {
            item.get("method").and_then(Value::as_str) == Some("initialize")
        }),
        Value::Object(_) => value.get("method").and_then(Value::as_str) == Some("initialize"),
        _ => false,
    }
}

fn with_session_header(mut response: Response, session_id: Option<String>) -> Response {
    if let Some(session_id) = session_id {
        if let Ok(header_value) = HeaderValue::from_str(&session_id) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(MCP_SESSION_HEADER), header_value);
        }
    }
    response
}

async fn http_post_mcp(
    State(state): State<McpHttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if body.len() > MCP_MAX_BODY_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": "payload_too_large", "max_bytes": MCP_MAX_BODY_BYTES })),
        )
            .into_response();
    }
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(error_response(
                    Value::Null,
                    &RpcError::new(PARSE_ERROR, format!("Parse error: {err}")),
                )),
            )
                .into_response()
        }
    };
    let provided_session = headers
        .get(MCP_SESSION_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let initialize = contains_initialize(&value);

    let session_id = if let Some(session_id) = provided_session {
        let known = state
            .sessions
            .lock()
            .map(|sessions| sessions.contains(&session_id))
            .unwrap_or(false);
        if !known {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "error": "session_not_found",
                    "message": "unknown or terminated Mcp-Session-Id"
                })),
            )
                .into_response();
        }
        Some(session_id)
    } else if initialize {
        let session_id = format!("mcp-{}", random_hex(16));
        if let Ok(mut sessions) = state.sessions.lock() {
            sessions.insert(session_id.clone());
        }
        Some(session_id)
    } else {
        let has_sessions = state
            .sessions
            .lock()
            .map(|sessions| !sessions.is_empty())
            .unwrap_or(false);
        if has_sessions {
            return (
                StatusCode::BAD_REQUEST,
                Json(error_response(
                    Value::Null,
                    &RpcError::new(INVALID_REQUEST, "Mcp-Session-Id header is required"),
                )),
            )
                .into_response();
        }
        None
    };

    let outcome = state.server.handle_value(value).await;
    let response = match outcome {
        None => StatusCode::ACCEPTED.into_response(),
        Some(payload) => (StatusCode::OK, Json(payload)).into_response(),
    };
    with_session_header(response, session_id)
}

async fn http_delete_mcp(State(state): State<McpHttpState>, headers: HeaderMap) -> Response {
    let Some(session_id) = headers
        .get(MCP_SESSION_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "missing_session",
                "message": "Mcp-Session-Id header is required"
            })),
        )
            .into_response();
    };
    let removed = state
        .sessions
        .lock()
        .map(|mut sessions| sessions.remove(&session_id))
        .unwrap_or(false);
    if removed {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "session_not_found" })),
        )
            .into_response()
    }
}

async fn http_get_mcp() -> Response {
    let mut response = (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({
            "error": "method_not_allowed",
            "message": "use POST /mcp for JSON-RPC requests; server-initiated SSE streams are not offered"
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST, DELETE"));
    response
}
