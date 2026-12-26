//! Local JSON-RPC 2.0 IPC over Unix domain sockets or Windows named pipes.
//!
//! One request per connection, newline-delimited JSON. The server accepts
//! concurrent connections; each connection reads one request line (capped at
//! [`MAX_MESSAGE_BYTES`]), dispatches it through the [`RpcHandlerFn`], writes
//! one response line (notifications produce none), and closes.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uiflow_core::{BoxFuture, CoreError, CoreResult};

pub const JSONRPC_VERSION: &str = "2.0";
/// Maximum size of a single IPC request or response line.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
/// Default client timeout for one IPC call.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(5);

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// Policy denied or escalation required (application error).
pub const POLICY_DENIED: i64 = -32003;
/// Requested resource (pack, transaction, mode) not found.
pub const NOT_FOUND: i64 = -32004;
/// A required service (daemon, overlay, studio) is unavailable.
pub const UNAVAILABLE: i64 = -32005;

/// JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(METHOD_NOT_FOUND, format!("unknown method '{method}'"))
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(UNAVAILABLE, message)
    }

    /// Map a core error to a stable JSON-RPC error.
    pub fn from_core(err: &CoreError) -> Self {
        match err {
            CoreError::PolicyDenied(message) => Self::new(POLICY_DENIED, message.clone()),
            CoreError::EscalationRequired(message) => {
                Self::new(POLICY_DENIED, format!("escalation required: {message}"))
            }
            CoreError::NotFound(message) => Self::new(NOT_FOUND, message.clone()),
            CoreError::Validation(message) => Self::new(INVALID_PARAMS, message.clone()),
            other => Self::new(INTERNAL_ERROR, other.to_string()),
        }
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self)
            .unwrap_or_else(|_| json!({ "code": self.code, "message": self.message }))
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "RPC error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

impl From<CoreError> for RpcError {
    fn from(err: CoreError) -> Self {
        Self::from_core(&err)
    }
}

impl From<serde_json::Error> for RpcError {
    fn from(err: serde_json::Error) -> Self {
        Self::new(INTERNAL_ERROR, format!("serialization error: {err}"))
    }
}

/// Result type of an RPC method handler.
pub type RpcResult = Result<Value, RpcError>;

/// Asynchronous RPC method dispatcher: `(method, params) -> result`.
pub type RpcHandlerFn =
    Arc<dyn Fn(String, Value) -> BoxFuture<'static, RpcResult> + Send + Sync>;

/// Client-side IPC failure.
#[derive(Debug, Clone, PartialEq)]
pub enum IpcError {
    /// The daemon is not reachable (missing socket/pipe, refused, or timed out).
    Unavailable(String),
    /// The daemon answered with a JSON-RPC error.
    Remote(RpcError),
    /// The response was malformed or the connection broke mid-call.
    Protocol(String),
}

impl fmt::Display for IpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => write!(formatter, "daemon unavailable: {message}"),
            Self::Remote(error) => write!(formatter, "{error}"),
            Self::Protocol(message) => write!(formatter, "IPC protocol error: {message}"),
        }
    }
}

impl std::error::Error for IpcError {}

/// Cloneable shutdown signal backed by a `watch` channel (no lost wakeups).
#[derive(Clone, Debug)]
pub struct ShutdownSignal {
    sender: Arc<watch::Sender<bool>>,
}

impl Default for ShutdownSignal {
    fn default() -> Self {
        Self::new()
    }
}

impl ShutdownSignal {
    pub fn new() -> Self {
        let (sender, _receiver) = watch::channel(false);
        Self {
            sender: Arc::new(sender),
        }
    }

    /// Request shutdown. Idempotent.
    pub fn shutdown(&self) {
        let _ = self.sender.send(true);
    }

    pub fn is_shutdown(&self) -> bool {
        *self.sender.borrow()
    }

    /// A receiver usable with `tokio::select!`.
    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.sender.subscribe()
    }

    /// Resolve once shutdown has been requested.
    pub async fn wait(&self) {
        let mut receiver = self.subscribe();
        wait_shutdown(&mut receiver).await;
    }
}

/// Wait until `receiver` carries `true` or its sender is dropped.
pub(crate) async fn wait_shutdown(receiver: &mut watch::Receiver<bool>) {
    loop {
        if *receiver.borrow() {
            return;
        }
        if receiver.changed().await.is_err() {
            return;
        }
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": JSONRPC_VERSION, "id": id, "result": result })
}

fn failure(id: Value, error: &RpcError) -> Value {
    json!({ "jsonrpc": JSONRPC_VERSION, "id": id, "error": error.to_value() })
}

async fn handle_single(item: Value, handler: &RpcHandlerFn) -> Option<Value> {
    let Some(object) = item.as_object() else {
        return Some(failure(
            Value::Null,
            &RpcError::new(INVALID_REQUEST, "request must be a JSON object"),
        ));
    };
    let id_present = object.contains_key("id");
    let id = object.get("id").cloned().unwrap_or(Value::Null);

    let reject = |error: RpcError| -> Option<Value> {
        if id_present {
            Some(failure(id.clone(), &error))
        } else {
            None
        }
    };

    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return reject(RpcError::new(INVALID_REQUEST, "request is missing a string 'method'"));
    };
    if method.is_empty() {
        return reject(RpcError::new(INVALID_REQUEST, "'method' must not be empty"));
    }
    if let Some(version) = object.get("jsonrpc").and_then(Value::as_str) {
        if version != JSONRPC_VERSION {
            return reject(RpcError::new(INVALID_REQUEST, "jsonrpc must be \"2.0\""));
        }
    }
    let params = match object.get("params") {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::Array(_)) => object.get("params").cloned().unwrap_or_else(|| json!([])),
        Some(_) => {
            return reject(RpcError::new(
                INVALID_PARAMS,
                "'params' must be an object or array",
            ));
        }
    };

    let result = handler(method.to_string(), params).await;
    if !id_present {
        // Notification: execute, produce no response.
        return None;
    }
    Some(match result {
        Ok(value) => success(id, value),
        Err(error) => failure(id, &error),
    })
}

/// Handle one decoded JSON-RPC request, batch, or notification.
pub async fn handle_rpc_value(value: Value, handler: &RpcHandlerFn) -> Option<Value> {
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                return Some(failure(
                    Value::Null,
                    &RpcError::new(INVALID_REQUEST, "empty batch request"),
                ));
            }
            let mut responses = Vec::new();
            for item in items {
                if let Some(response) = handle_single(item, handler).await {
                    responses.push(response);
                }
            }
            if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            }
        }
        other => handle_single(other, handler).await,
    }
}

/// Parse and dispatch one raw request line. Returns the serialized response line, if any.
pub async fn handle_raw_line(raw: &str, handler: &RpcHandlerFn) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(err) => {
            return Some(
                failure(Value::Null, &RpcError::new(PARSE_ERROR, format!("parse error: {err}")))
                    .to_string(),
            );
        }
    };
    let response = handle_rpc_value(value, handler).await?;
    Some(response.to_string())
}

async fn serve_connection<S>(stream: S, handler: RpcHandlerFn)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut limited = BufReader::new(reader).take((MAX_MESSAGE_BYTES + 1) as u64);
    let mut buffer = Vec::new();
    match limited.read_until(b'\n', &mut buffer).await {
        Ok(0) => return,
        Ok(_) => {}
        Err(err) => {
            tracing::debug!("IPC connection read failed: {err}");
            return;
        }
    }
    if buffer.len() > MAX_MESSAGE_BYTES {
        let response = failure(
            Value::Null,
            &RpcError::new(INVALID_REQUEST, "request exceeds the 1 MiB IPC message limit"),
        );
        let _ = writer.write_all(response.to_string().as_bytes()).await;
        let _ = writer.write_all(b"\n").await;
        let _ = writer.flush().await;
        return;
    }
    let raw = match String::from_utf8(buffer) {
        Ok(text) => text,
        Err(_) => {
            let response = failure(
                Value::Null,
                &RpcError::new(PARSE_ERROR, "request is not valid UTF-8"),
            );
            let _ = writer.write_all(response.to_string().as_bytes()).await;
            let _ = writer.write_all(b"\n").await;
            let _ = writer.flush().await;
            return;
        }
    };
    if let Some(response) = handle_raw_line(&raw, &handler).await {
        let _ = writer.write_all(response.as_bytes()).await;
        let _ = writer.write_all(b"\n").await;
        let _ = writer.flush().await;
    }
}

/// Handle returned by [`start_ipc_server`]. Dropping it also stops the accept loop.
pub struct IpcServer {
    endpoint: String,
    stop: Option<watch::Sender<bool>>,
    join: Option<JoinHandle<()>>,
}

impl IpcServer {
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Stop accepting connections, release the socket/pipe, and wait for the accept task.
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
    }
}

/// Bind the platform IPC endpoint and start accepting connections.
pub async fn start_ipc_server(
    endpoint: &str,
    handler: RpcHandlerFn,
    shutdown: watch::Receiver<bool>,
) -> CoreResult<IpcServer> {
    let endpoint = endpoint.trim().to_string();
    if endpoint.is_empty() {
        return Err(CoreError::Validation("IPC endpoint must not be empty".into()));
    }
    let (stop_tx, stop_rx) = watch::channel(false);
    let join = spawn_server(endpoint.clone(), handler, stop_rx, shutdown).await?;
    Ok(IpcServer {
        endpoint,
        stop: Some(stop_tx),
        join: Some(join),
    })
}

#[cfg(unix)]
async fn spawn_server(
    endpoint: String,
    handler: RpcHandlerFn,
    stop: watch::Receiver<bool>,
    shutdown: watch::Receiver<bool>,
) -> CoreResult<JoinHandle<()>> {
    unix::spawn_server(endpoint, handler, stop, shutdown).await
}

#[cfg(windows)]
async fn spawn_server(
    endpoint: String,
    handler: RpcHandlerFn,
    stop: watch::Receiver<bool>,
    shutdown: watch::Receiver<bool>,
) -> CoreResult<JoinHandle<()>> {
    windows::spawn_server(endpoint, handler, stop, shutdown).await
}

#[cfg(not(any(unix, windows)))]
async fn spawn_server(
    _endpoint: String,
    _handler: RpcHandlerFn,
    _stop: watch::Receiver<bool>,
    _shutdown: watch::Receiver<bool>,
) -> CoreResult<JoinHandle<()>> {
    Err(CoreError::Unsupported(
        "local IPC is only supported on Unix and Windows".into(),
    ))
}

#[cfg(unix)]
async fn connect_stream(endpoint: &str) -> std::io::Result<unix::ClientStream> {
    unix::connect(endpoint).await
}

#[cfg(windows)]
async fn connect_stream(endpoint: &str) -> std::io::Result<windows::ClientStream> {
    windows::connect(endpoint).await
}

async fn exchange<S>(stream: S, request_line: &str) -> Result<Value, IpcError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (reader, mut writer) = tokio::io::split(stream);
    writer
        .write_all(request_line.as_bytes())
        .await
        .map_err(|err| IpcError::Unavailable(format!("write failed: {err}")))?;
    writer
        .write_all(b"\n")
        .await
        .map_err(|err| IpcError::Unavailable(format!("write failed: {err}")))?;
    writer
        .flush()
        .await
        .map_err(|err| IpcError::Unavailable(format!("flush failed: {err}")))?;

    let mut limited = BufReader::new(reader).take((MAX_MESSAGE_BYTES + 1) as u64);
    let mut buffer = Vec::new();
    let read = limited
        .read_until(b'\n', &mut buffer)
        .await
        .map_err(|err| IpcError::Protocol(format!("response read failed: {err}")))?;
    if read == 0 {
        return Err(IpcError::Protocol(
            "daemon closed the connection without a response".into(),
        ));
    }
    if buffer.len() > MAX_MESSAGE_BYTES {
        return Err(IpcError::Protocol(
            "response exceeds the 1 MiB IPC message limit".into(),
        ));
    }
    let text = String::from_utf8(buffer)
        .map_err(|_| IpcError::Protocol("response is not valid UTF-8".into()))?;
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|err| IpcError::Protocol(format!("invalid JSON response: {err}")))?;
    if let Some(error) = value.get("error") {
        let rpc_error: RpcError = serde_json::from_value(error.clone())
            .map_err(|err| IpcError::Protocol(format!("malformed error object: {err}")))?;
        return Err(IpcError::Remote(rpc_error));
    }
    if value.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
        return Err(IpcError::Protocol(
            "response is missing jsonrpc \"2.0\"".into(),
        ));
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| IpcError::Protocol("response is missing 'result'".into()))
}

/// Call one IPC method with a timeout.
pub async fn ipc_call(
    endpoint: &str,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, IpcError> {
    let endpoint = endpoint.trim().to_string();
    if endpoint.is_empty() {
        return Err(IpcError::Unavailable("IPC endpoint is empty".into()));
    }
    let request_line = json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": 1,
        "method": method,
        "params": params,
    })
    .to_string();
    let method_owned = method.to_string();
    let endpoint_owned = endpoint.clone();
    let call = async move {
        let stream = connect_stream(&endpoint_owned).await.map_err(|err| {
            IpcError::Unavailable(format!("cannot connect to {endpoint_owned}: {err}"))
        })?;
        exchange(stream, &request_line).await
    };
    match tokio::time::timeout(timeout, call).await {
        Ok(result) => result,
        Err(_) => Err(IpcError::Unavailable(format!(
            "IPC call '{method_owned}' to {endpoint} timed out after {timeout:?}"
        ))),
    }
}

/// Retry [`ipc_call`] until the daemon answers or `wait` elapses.
///
/// Non-availability errors (remote errors, protocol errors) return immediately.
pub async fn ipc_call_wait(
    endpoint: &str,
    method: &str,
    params: Value,
    wait: Duration,
    call_timeout: Duration,
) -> Result<Value, IpcError> {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let attempt_timeout = call_timeout.min(remaining.max(Duration::from_millis(250)));
        match ipc_call(endpoint, method, params.clone(), attempt_timeout).await {
            Ok(value) => return Ok(value),
            Err(IpcError::Unavailable(message)) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(IpcError::Unavailable(message));
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            Err(other) => return Err(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_endpoint(label: &str) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        #[cfg(unix)]
        {
            let dir = std::env::temp_dir().join(format!(
                "uiflow-ipc-test-{label}-{}-{nanos}",
                std::process::id()
            ));
            dir.join("uiflowd.sock").to_string_lossy().into_owned()
        }
        #[cfg(windows)]
        {
            format!(
                r"\\.\pipe\formadeck-uiflow-test-{label}-{}-{nanos}",
                std::process::id()
            )
        }
        #[cfg(not(any(unix, windows)))]
        {
            format!("/tmp/uiflow-ipc-test-{label}-{nanos}.sock")
        }
    }

    fn echo_handler() -> RpcHandlerFn {
        Arc::new(|method: String, params: Value| {
            Box::pin(async move {
                match method.as_str() {
                    "ipc.ping" => Ok(json!({ "pong": params.get("value").cloned().unwrap_or(Value::Null) })),
                    "ipc.denied" => Err(RpcError::from_core(&CoreError::PolicyDenied(
                        "blocked by test policy".into(),
                    ))),
                    other => Err(RpcError::method_not_found(other)),
                }
            })
        })
    }

    #[tokio::test]
    async fn server_and_client_round_trip() {
        #[cfg(not(any(unix, windows)))]
        return;

        #[cfg(any(unix, windows))]
        {
            let endpoint = test_endpoint("roundtrip");
            let shutdown = ShutdownSignal::new();
            let server = start_ipc_server(&endpoint, echo_handler(), shutdown.subscribe())
                .await
                .expect("start server");

            let result = ipc_call(
                &endpoint,
                "ipc.ping",
                json!({ "value": 42 }),
                Duration::from_secs(3),
            )
            .await
            .expect("ping");
            assert_eq!(result, json!({ "pong": 42 }));

            // Unknown method and policy errors map to stable codes.
            let err = ipc_call(&endpoint, "nope.method", json!({}), Duration::from_secs(3))
                .await
                .expect_err("unknown method must fail");
            match err {
                IpcError::Remote(rpc) => assert_eq!(rpc.code, METHOD_NOT_FOUND),
                other => panic!("expected remote error, got {other:?}"),
            }
            let err = ipc_call(&endpoint, "ipc.denied", json!({}), Duration::from_secs(3))
                .await
                .expect_err("policy error must fail");
            match err {
                IpcError::Remote(rpc) => {
                    assert_eq!(rpc.code, POLICY_DENIED);
                    assert!(rpc.message.contains("blocked by test policy"));
                }
                other => panic!("expected remote error, got {other:?}"),
            }

            server.shutdown().await;
            // After shutdown the endpoint is unavailable.
            let err = ipc_call(&endpoint, "ipc.ping", json!({}), Duration::from_millis(400))
                .await
                .expect_err("server stopped");
            assert!(matches!(err, IpcError::Unavailable(_)), "got {err:?}");
        }
    }

    #[tokio::test]
    async fn wait_for_server_succeeds_once_listening() {
        #[cfg(not(any(unix, windows)))]
        return;

        #[cfg(any(unix, windows))]
        {
            let endpoint = test_endpoint("wait");
            let shutdown = ShutdownSignal::new();
            let early = ipc_call_wait(
                &endpoint,
                "ipc.ping",
                json!({}),
                Duration::from_millis(150),
                Duration::from_millis(200),
            )
            .await;
            assert!(matches!(early, Err(IpcError::Unavailable(_))));

            let endpoint_for_task = endpoint.clone();
            let shutdown_for_task = shutdown.clone();
            let server_task = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(120)).await;
                let handler = echo_handler();
                start_ipc_server(&endpoint_for_task, handler, shutdown_for_task.subscribe())
                    .await
                    .expect("start delayed server")
            });
            let result = ipc_call_wait(
                &endpoint,
                "ipc.ping",
                json!({ "value": "late" }),
                Duration::from_secs(4),
                Duration::from_millis(300),
            )
            .await
            .expect("eventually reachable");
            assert_eq!(result, json!({ "pong": "late" }));
            let server = server_task.await.expect("server task");
            server.shutdown().await;
            shutdown.shutdown();
        }
    }

    #[tokio::test]
    async fn raw_line_dispatch_handles_parse_errors_batches_and_notifications() {
        let handler = echo_handler();

        let parse_error = handle_raw_line("{not json", &handler)
            .await
            .expect("parse error response");
        let value: Value = serde_json::from_str(&parse_error).expect("json");
        assert_eq!(value["error"]["code"], PARSE_ERROR);
        assert_eq!(value["id"], Value::Null);

        let notification = handle_raw_line(
            r#"{"jsonrpc":"2.0","method":"ipc.ping","params":{"value":1}}"#,
            &handler,
        )
        .await;
        assert!(notification.is_none());

        let batch = handle_raw_line(
            r#"[{"jsonrpc":"2.0","id":1,"method":"ipc.ping","params":{"value":"a"}},{"jsonrpc":"2.0","method":"ipc.ping"},{"jsonrpc":"2.0","id":2,"method":"missing"}]"#,
            &handler,
        )
        .await
        .expect("batch response");
        let value: Value = serde_json::from_str(&batch).expect("json");
        let responses = value.as_array().expect("batch array");
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["result"], json!({ "pong": "a" }));
        assert_eq!(responses[1]["error"]["code"], METHOD_NOT_FOUND);

        let invalid = handle_raw_line(r#"{"jsonrpc":"2.0","id":1}"#, &handler)
            .await
            .expect("invalid request response");
        let value: Value = serde_json::from_str(&invalid).expect("json");
        assert_eq!(value["error"]["code"], INVALID_REQUEST);
    }
}
