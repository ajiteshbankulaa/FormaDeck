//! Thin loopback client for `uiflowd` used by the Tauri host.
//!
//! The Studio webview never talks to the daemon directly. This module:
//! - pings the local JSON-RPC IPC endpoint (`ipc.ping`, newline-delimited JSON,
//!   one request per connection) for liveness,
//! - reads a snapshot from the loopback control API using the admin bearer
//!   token in `<UIFLOW_HOME>/state/admin-token` (the token never leaves Rust
//!   and is never returned to the webview),
//! - resolves HOOTL escalations through `POST /v1/escalations/{id}/resolve`.
//!
//! Only plain-HTTP loopback targets are accepted. No TLS, proxies, redirects,
//! or shell commands are involved. All waits are bounded.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Default loopback control API address (`uiflowd` / `formadeck-control`).
pub const DEFAULT_CONTROL_URL: &str = "http://127.0.0.1:17777";
/// Deadline for one `ipc.ping` exchange.
pub const IPC_TIMEOUT: Duration = Duration::from_millis(700);
/// Connect/read/write deadline for one control API request.
pub const HTTP_TIMEOUT: Duration = Duration::from_millis(1500);

const MAX_HTTP_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_IPC_RESPONSE_BYTES: usize = 1024 * 1024;
const PIPE_NAME_PREFIX: &str = r"\\.\pipe\formadeck-uiflowd-";
#[cfg(not(windows))]
const IPC_SOCKET_FILE: &str = "uiflowd.sock";

/// Snapshot returned to the webview as `uiflow_ipc_snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonSnapshot {
    pub connected: bool,
    pub base_url: String,
    pub checked_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_signal: Option<Value>,
}

/// Subset of `<UIFLOW_HOME>/state/daemon.json` written by `uiflowd`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct DaemonStateFile {
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default)]
    control_api: Option<String>,
}

/// Resolved connection settings. `admin_token` must never be serialized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConfig {
    pub ipc_endpoint: String,
    pub control_url: String,
    pub admin_token_path: PathBuf,
    pub admin_token: Option<String>,
}

/// Resolve `UIFLOW_HOME` or `~/.uiflow`, matching `uiflow-app`'s path rules.
pub fn uiflow_home() -> Option<PathBuf> {
    if let Some(value) = env::var_os("UIFLOW_HOME").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        return Some(absolutize(path));
    }
    user_home().map(|home| home.join(".uiflow"))
}

fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        match env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path,
        }
    }
}

fn user_home() -> Option<PathBuf> {
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(home));
    }
    if let Some(profile) = env::var_os("USERPROFILE").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(profile));
    }
    let drive = env::var_os("HOMEDRIVE").filter(|value| !value.is_empty());
    let tail = env::var_os("HOMEPATH").filter(|value| !value.is_empty());
    match (drive, tail) {
        (Some(drive), Some(tail)) => {
            let mut joined = PathBuf::from(drive);
            joined.push(PathBuf::from(tail));
            Some(joined)
        }
        _ => None,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Default IPC endpoint for this platform, mirroring `crates/uiflow-app/src/paths.rs`.
pub fn default_ipc_endpoint(home: &Path) -> String {
    #[cfg(windows)]
    {
        let digest = sha256_hex(home.to_string_lossy().as_bytes());
        format!("{PIPE_NAME_PREFIX}{}", &digest[..16])
    }
    #[cfg(not(windows))]
    {
        home.join("state").join(IPC_SOCKET_FILE).to_string_lossy().into_owned()
    }
}

/// Normalize an IPC endpoint override (bare Windows pipe names get the prefix).
pub fn normalize_endpoint(raw: &str) -> String {
    let trimmed = raw.trim();
    #[cfg(windows)]
    {
        if trimmed.starts_with(r"\\.\pipe\") {
            trimmed.to_string()
        } else {
            format!(r"\\.\pipe\{trimmed}")
        }
    }
    #[cfg(not(windows))]
    {
        trimmed.to_string()
    }
}

fn resolve_endpoints(
    home: &Path,
    endpoint_override: Option<&str>,
    control_override: Option<&str>,
    daemon_state: Option<&DaemonStateFile>,
) -> (String, String) {
    let endpoint = endpoint_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(normalize_endpoint)
        .or_else(|| {
            daemon_state
                .and_then(|state| state.endpoint.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(normalize_endpoint)
        })
        .unwrap_or_else(|| default_ipc_endpoint(home));
    let control = control_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            daemon_state
                .and_then(|state| state.control_api.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| DEFAULT_CONTROL_URL.to_string());
    (endpoint, control)
}

/// Read environment, `state/daemon.json`, and `state/admin-token` from disk.
pub fn load_config() -> Result<BridgeConfig, String> {
    let home = uiflow_home().ok_or_else(|| "cannot resolve UIFLOW_HOME or the user home directory".to_string())?;
    let state_dir = home.join("state");
    let daemon_state: Option<DaemonStateFile> = fs::read(state_dir.join("daemon.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let env_endpoint = env::var("UIFLOW_IPC_ENDPOINT").ok();
    let env_control = env::var("UIFLOW_CONTROL_URL").ok();
    let (ipc_endpoint, control_url) = resolve_endpoints(
        &home,
        env_endpoint.as_deref(),
        env_control.as_deref(),
        daemon_state.as_ref(),
    );
    let admin_token_path = state_dir.join("admin-token");
    let admin_token = fs::read_to_string(&admin_token_path)
        .ok()
        .map(|raw| raw.trim().to_string())
        .filter(|token| !token.is_empty());
    Ok(BridgeConfig {
        ipc_endpoint,
        control_url,
        admin_token_path,
        admin_token,
    })
}

/// UTC timestamp without pulling in a date-time crate.
pub fn now_rfc3339() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format_unix_seconds(seconds as i64)
}

fn format_unix_seconds(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let remainder = seconds.rem_euclid(86_400);
    let hour = remainder / 3600;
    let minute = (remainder % 3600) / 60;
    let second = remainder % 60;
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year_base = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year_base + 1 } else { year_base };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Snapshot for a bridge that cannot reach the daemon.
pub fn disconnected_snapshot(message: impl Into<String>) -> DaemonSnapshot {
    DaemonSnapshot {
        connected: false,
        base_url: DEFAULT_CONTROL_URL.to_string(),
        checked_at: now_rfc3339(),
        error: Some(message.into()),
        health: None,
        pending: None,
        policy: None,
        audit: None,
        visual_signal: None,
    }
}

/* --------------------------------- IPC ---------------------------------- */

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

fn open_ipc(endpoint: &str) -> Result<Box<dyn ReadWrite>, String> {
    if endpoint.trim().is_empty() {
        return Err("IPC endpoint is empty".to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let stream = UnixStream::connect(endpoint).map_err(|err| err.to_string())?;
        let _ = stream.set_read_timeout(Some(IPC_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IPC_TIMEOUT));
        Ok(Box::new(stream))
    }
    #[cfg(windows)]
    {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint)
            .map_err(|err| err.to_string())?;
        Ok(Box::new(file))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = endpoint;
        Err("local IPC is only supported on Unix and Windows".to_string())
    }
}

fn parse_rpc_response(line: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(line).map_err(|err| format!("invalid IPC JSON from uiflowd: {err}"))?;
    if let Some(error) = value.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("ipc.ping failed ({code}): {message}"));
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| "IPC response is missing 'result'".to_string())
}

fn ipc_exchange(endpoint: &str, request_line: &str) -> Result<Value, String> {
    let mut stream = open_ipc(endpoint).map_err(|err| format!("cannot connect to uiflowd IPC at '{endpoint}': {err}"))?;
    stream
        .write_all(request_line.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|err| format!("IPC write failed: {err}"))?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk).map_err(|err| format!("IPC read failed: {err}"))?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > MAX_IPC_RESPONSE_BYTES {
            return Err("IPC response exceeded the 1 MiB limit".to_string());
        }
        if buffer.contains(&b'\n') {
            break;
        }
    }
    if buffer.is_empty() {
        return Err("uiflowd closed the IPC connection without a response".to_string());
    }
    let text = String::from_utf8(buffer).map_err(|_| "IPC response was not valid UTF-8".to_string())?;
    parse_rpc_response(text.trim())
}

/// Call `ipc.ping` on the daemon IPC endpoint with a hard timeout.
pub fn ipc_ping(endpoint: &str) -> Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "ipc.ping",
        "params": {},
    })
    .to_string();
    let endpoint = endpoint.to_string();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(ipc_exchange(&endpoint, &request));
    });
    match receiver.recv_timeout(IPC_TIMEOUT) {
        Ok(result) => result,
        Err(_) => Err(format!("ipc.ping timed out after {} ms", IPC_TIMEOUT.as_millis())),
    }
}

/* --------------------------------- HTTP --------------------------------- */

#[derive(Debug, Clone, PartialEq, Eq)]
struct LoopbackTarget {
    host: String,
    port: u16,
    authority: String,
}

fn parse_loopback_http(url: &str) -> Result<LoopbackTarget, String> {
    let trimmed = url.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| format!("control API URL must be plain http:// loopback, got '{url}'"))?;
    if rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return Err(format!("control API URL must be an origin without path or credentials, got '{url}'"));
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, raw_port)) => {
            if host.contains(':') || host.starts_with('[') {
                return Err(format!("control API URL host is not supported: '{url}'"));
            }
            let port: u16 = raw_port
                .parse()
                .map_err(|_| format!("control API URL has an invalid port: '{url}'"))?;
            (host.to_string(), port)
        }
        None => (rest.to_string(), 80u16),
    };
    if host.is_empty() || port == 0 {
        return Err(format!("control API URL is incomplete: '{url}'"));
    }
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false);
    if !is_loopback {
        return Err(format!("control API host '{host}' is not a loopback address"));
    }
    let authority = format!("{host}:{port}");
    Ok(LoopbackTarget { host, port, authority })
}

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HttpFailure {
    Transport(String),
    Status {
        method: String,
        path: String,
        status: u16,
        message: String,
    },
}

impl HttpFailure {
    fn is_auth(&self) -> bool {
        matches!(self, HttpFailure::Status { status, .. } if *status == 401 || *status == 403)
    }

    fn message(&self) -> String {
        match self {
            HttpFailure::Transport(message) => message.clone(),
            HttpFailure::Status {
                method,
                path,
                status,
                message,
            } => format!("{method} {path} failed with HTTP {status}: {message}"),
        }
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn decode_chunked(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    loop {
        let window = raw
            .get(cursor..)
            .ok_or_else(|| "truncated chunked response from uiflowd".to_string())?;
        let line_end = find_subsequence(window, b"\r\n")
            .ok_or_else(|| "truncated chunked response from uiflowd".to_string())?;
        let size_line = std::str::from_utf8(&window[..line_end])
            .map_err(|_| "invalid chunk size line from uiflowd".to_string())?;
        let size_hex = size_line.split(';').next().map(str::trim).unwrap_or("");
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("invalid chunk size '{size_hex}' from uiflowd"))?;
        cursor += line_end + 2;
        if size == 0 {
            break;
        }
        let end = cursor
            .checked_add(size)
            .ok_or_else(|| "chunk size overflow from uiflowd".to_string())?;
        if end + 2 > raw.len() {
            return Err("truncated chunk body from uiflowd".to_string());
        }
        out.extend_from_slice(&raw[cursor..end]);
        cursor = end + 2;
    }
    Ok(out)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, String> {
    let split = find_subsequence(raw, b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response from uiflowd (missing header terminator)".to_string())?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "malformed HTTP response from uiflowd (missing status line)".to_string())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("malformed HTTP status line from uiflowd: '{status_line}'"))?;
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "content-length" {
                content_length = value.parse::<usize>().ok();
            }
            if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }
    let raw_body = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(raw_body)?
    } else if let Some(length) = content_length {
        if raw_body.len() < length {
            return Err("truncated HTTP response body from uiflowd".to_string());
        }
        raw_body[..length].to_vec()
    } else {
        raw_body.to_vec()
    };
    Ok(HttpResponse { status, body })
}

fn connect_loopback(target: &LoopbackTarget) -> Result<TcpStream, String> {
    let addrs: Vec<SocketAddr> = (target.host.as_str(), target.port)
        .to_socket_addrs()
        .map_err(|err| format!("cannot resolve loopback host '{}': {err}", target.host))?
        .collect();
    let mut last_error = format!("no loopback address for '{}'", target.host);
    for addr in addrs {
        if !addr.ip().is_loopback() {
            continue;
        }
        match TcpStream::connect_timeout(&addr, HTTP_TIMEOUT) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(HTTP_TIMEOUT));
                let _ = stream.set_write_timeout(Some(HTTP_TIMEOUT));
                return Ok(stream);
            }
            Err(err) => last_error = err.to_string(),
        }
    }
    Err(last_error)
}

fn http_request(
    method: &str,
    target: &LoopbackTarget,
    path: &str,
    bearer: Option<&str>,
    content_type: Option<&str>,
    body: &[u8],
) -> Result<HttpResponse, String> {
    let mut stream = connect_loopback(target)
        .map_err(|err| format!("cannot connect to {method} {path}: {err}"))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: FormaDeck-Studio/0.1\r\nAccept: application/json\r\nConnection: close\r\n",
        target.authority
    );
    if let Some(token) = bearer {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(value) = content_type {
        head.push_str(&format!("Content-Type: {value}\r\n"));
    }
    if !body.is_empty() || method == "POST" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| format!("{method} {path} write failed: {err}"))?;
    if !body.is_empty() {
        stream
            .write_all(body)
            .map_err(|err| format!("{method} {path} write failed: {err}"))?;
    }
    stream
        .flush()
        .map_err(|err| format!("{method} {path} flush failed: {err}"))?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream
            .read(&mut chunk)
            .map_err(|err| format!("{method} {path} read failed: {err}"))?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
        if raw.len() > MAX_HTTP_RESPONSE_BYTES {
            return Err(format!("{method} {path} response exceeded the 2 MiB limit"));
        }
    }
    parse_http_response(&raw)
}

fn status_failure(method: &str, path: &str, response: &HttpResponse) -> HttpFailure {
    let detail = serde_json::from_slice::<Value>(&response.body)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .or_else(|| value.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            String::from_utf8_lossy(&response.body)
                .chars()
                .take(160)
                .collect::<String>()
        });
    let trimmed = detail.trim();
    let message = if trimmed.is_empty() {
        "empty response".to_string()
    } else {
        trimmed.to_string()
    };
    HttpFailure::Status {
        method: method.to_string(),
        path: path.to_string(),
        status: response.status,
        message,
    }
}

fn get_json(target: &LoopbackTarget, path: &str, bearer: Option<&str>) -> Result<Value, HttpFailure> {
    let response = http_request("GET", target, path, bearer, None, &[]).map_err(HttpFailure::Transport)?;
    if !(200..300).contains(&response.status) {
        return Err(status_failure("GET", path, &response));
    }
    serde_json::from_slice(&response.body)
        .map_err(|err| HttpFailure::Transport(format!("GET {path} returned invalid JSON from uiflowd: {err}")))
}

/* ------------------------------- Snapshot -------------------------------- */

fn ipc_note(ipc: &Result<Value, String>) -> String {
    match ipc {
        Ok(_) => "uiflowd IPC is reachable".to_string(),
        Err(err) => format!("uiflowd IPC unavailable ({err})"),
    }
}

/// Build a snapshot from explicit connection settings (no environment access).
pub fn snapshot_with(config: &BridgeConfig) -> DaemonSnapshot {
    let base_url = config.control_url.trim().trim_end_matches('/').to_string();
    let mut snapshot = DaemonSnapshot {
        connected: false,
        base_url: base_url.clone(),
        checked_at: now_rfc3339(),
        error: None,
        health: None,
        pending: None,
        policy: None,
        audit: None,
        visual_signal: None,
    };
    let target = match parse_loopback_http(&base_url) {
        Ok(target) => target,
        Err(err) => {
            snapshot.error = Some(err);
            return snapshot;
        }
    };

    let ipc = ipc_ping(&config.ipc_endpoint);
    let note = ipc_note(&ipc);

    let health = match get_json(&target, "/health", None) {
        Ok(value) => value,
        Err(err) => {
            snapshot.error = Some(format!(
                "uiflowd control API at {base_url} is unreachable ({}); {note}",
                err.message()
            ));
            return snapshot;
        }
    };
    snapshot.health = Some(health);

    let token = match config.admin_token.as_deref() {
        Some(token) => token,
        None => {
            snapshot.error = Some(format!(
                "{note}; admin token not found at {} — start uiflowd to create it",
                config.admin_token_path.display()
            ));
            return snapshot;
        }
    };

    match get_json(&target, "/v1/escalations/pending", Some(token)) {
        Ok(value) => snapshot.pending = Some(value),
        Err(err) if err.is_auth() => {
            snapshot.error = Some(format!("{}; {note}", err.message()));
            return snapshot;
        }
        Err(_) => {}
    }
    snapshot.policy = get_json(&target, "/v1/policy/active", Some(token)).ok();
    snapshot.audit = get_json(&target, "/v1/audit/head", Some(token)).ok();
    snapshot.visual_signal = get_json(&target, "/v1/visual-signal", Some(token)).ok();
    snapshot.connected = true;
    snapshot
}

/// Entrypoint for the `uiflow_ipc_snapshot` Tauri command.
pub fn snapshot() -> DaemonSnapshot {
    match load_config() {
        Ok(config) => snapshot_with(&config),
        Err(err) => disconnected_snapshot(err),
    }
}

/* ------------------------------- Resolve --------------------------------- */

fn is_valid_request_id(request_id: &str) -> bool {
    let trimmed = request_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed != request_id {
        return false;
    }
    if trimmed.starts_with('.') || trimmed.contains("..") {
        return false;
    }
    trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
}

/// Resolve one pending escalation through the admin control API.
pub fn resolve_escalation_with(
    config: &BridgeConfig,
    request_id: &str,
    approved: bool,
    note: Option<&str>,
) -> Result<Value, String> {
    if !is_valid_request_id(request_id) {
        return Err(format!("invalid escalation request id '{request_id}'"));
    }
    let target = parse_loopback_http(&config.control_url)?;
    let token = config.admin_token.as_deref().ok_or_else(|| {
        format!(
            "uiflowd admin token not found at {} — start uiflowd to enable HOOTL decisions",
            config.admin_token_path.display()
        )
    })?;
    let mut payload = json!({
        "approved": approved,
        "responder": "studio@local",
    });
    if let Some(trimmed) = note.map(str::trim).filter(|value| !value.is_empty()) {
        payload["note"] = json!(trimmed);
    }
    let body = serde_json::to_vec(&payload).map_err(|err| format!("could not encode resolve request: {err}"))?;
    let path = format!("/v1/escalations/{request_id}/resolve");
    let response = http_request("POST", &target, &path, Some(token), Some("application/json"), &body)
        .map_err(|err| format!("{err}"))?;
    if !(200..300).contains(&response.status) {
        return Err(status_failure("POST", &path, &response).message());
    }
    serde_json::from_slice::<Value>(&response.body)
        .map_err(|err| format!("POST {path} returned invalid JSON from uiflowd: {err}"))
}

/// Entrypoint for the `uiflow_resolve_escalation` Tauri command.
pub fn resolve_escalation(request_id: &str, approved: bool, note: Option<&str>) -> Result<Value, String> {
    let config = load_config()?;
    resolve_escalation_with(&config, request_id, approved, note)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn test_config(control_url: &str, token: Option<&str>) -> BridgeConfig {
        BridgeConfig {
            ipc_endpoint: "ipc-test-endpoint-not-present".to_string(),
            control_url: control_url.to_string(),
            admin_token_path: PathBuf::from("/tmp/uiflow-test/admin-token"),
            admin_token: token.map(str::to_string),
        }
    }

    fn header_content_length(head: &[u8]) -> usize {
        let text = String::from_utf8_lossy(head);
        text.split("\r\n")
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.trim().eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0)
    }

    fn spawn_http_mock(responses: Vec<(u16, String)>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("mock listener addr");
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
                let mut raw = Vec::new();
                let mut chunk = [0u8; 2048];
                let mut header_end: Option<usize> = None;
                let mut content_length = 0usize;
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(read) => {
                            raw.extend_from_slice(&chunk[..read]);
                            if header_end.is_none() {
                                if let Some(position) = find_subsequence(&raw, b"\r\n\r\n") {
                                    header_end = Some(position);
                                    content_length = header_content_length(&raw[..position]);
                                }
                            }
                            if let Some(position) = header_end {
                                if raw.len() >= position + 4 + content_length {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                seen.push(String::from_utf8_lossy(&raw).into_owned());
                let reason = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    404 => "Not Found",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
            seen
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn formats_unix_timestamps_as_rfc3339_utc() {
        assert_eq!(format_unix_seconds(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_seconds(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_unix_seconds(1_798_156_800), "2026-12-25T00:00:00Z");
        assert!(now_rfc3339().ends_with('Z'));
        assert_eq!(now_rfc3339().len(), 20);
    }

    #[test]
    fn parses_loopback_targets_and_rejects_everything_else() {
        let target = parse_loopback_http("http://127.0.0.1:17777/").expect("loopback ok");
        assert_eq!(target.host, "127.0.0.1");
        assert_eq!(target.port, 17777);
        assert_eq!(target.authority, "127.0.0.1:17777");
        assert_eq!(parse_loopback_http("http://localhost:8080").expect("localhost ok").port, 8080);
        assert_eq!(parse_loopback_http("http://127.0.0.2:17777").expect("loopback ip ok").port, 17777);
        assert_eq!(parse_loopback_http("http://127.0.0.1").expect("default port").port, 80);
        for bad in [
            "https://127.0.0.1:17777",
            "http://example.com:17777",
            "http://10.0.0.5:17777",
            "http://127.0.0.1:17777/v1/health",
            "http://user@127.0.0.1:17777",
            "http://127.0.0.1:0",
            "http://127.0.0.1:notaport",
            "http://[::1]:17777",
            "not a url",
        ] {
            assert!(parse_loopback_http(bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn validates_escalation_request_ids() {
        assert!(is_valid_request_id("esc-7f3a91c2"));
        assert!(is_valid_request_id("req_01:abc.9"));
        for bad in ["", " esc-1", "esc-1 ", "../etc", "esc/1", "esc 1", ".hidden", &"a".repeat(129)] {
            assert!(!is_valid_request_id(bad), "should reject '{bad}'");
        }
    }

    #[test]
    fn parses_http_responses_with_content_length_and_chunked_encoding() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let parsed = parse_http_response(plain).expect("parsed");
        assert_eq!(parsed.status, 200);
        assert_eq!(String::from_utf8(parsed.body).expect("utf8"), "{\"ok\":true}");

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"a\":1}\r\n1\r\n,\r\n1\r\n2\r\n0\r\n\r\n";
        let parsed = parse_http_response(chunked).expect("chunked parsed");
        assert_eq!(String::from_utf8(parsed.body).expect("utf8"), "{\"a\":1},2");

        assert!(parse_http_response(b"garbage").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort").is_err());
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab").is_err());
    }

    #[test]
    fn parses_json_rpc_responses() {
        let result = parse_rpc_response(r#"{"jsonrpc":"2.0","id":1,"result":{"ok":true,"pong":1}}"#).expect("result");
        assert_eq!(result["ok"], json!(true));
        let error = parse_rpc_response(r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"unknown method 'ipc.ping'"}}"#)
            .expect_err("rpc error");
        assert!(error.contains("ipc.ping failed (-32601)"));
        assert!(parse_rpc_response("not json").is_err());
        assert!(parse_rpc_response(r#"{"jsonrpc":"2.0","id":1}"#).is_err());
    }

    #[test]
    fn resolves_endpoints_from_defaults_daemon_state_and_overrides() {
        let home = Path::new("/home/studio/.uiflow");
        let state = DaemonStateFile {
            endpoint: Some("custom-endpoint".to_string()),
            control_api: Some("http://127.0.0.1:19999".to_string()),
        };
        let (endpoint, control) = resolve_endpoints(home, None, None, None);
        assert_eq!(endpoint, default_ipc_endpoint(home));
        assert_eq!(control, DEFAULT_CONTROL_URL);

        let (endpoint, control) = resolve_endpoints(home, None, None, Some(&state));
        assert_eq!(endpoint, normalize_endpoint("custom-endpoint"));
        assert_eq!(control, "http://127.0.0.1:19999");

        let (endpoint, control) = resolve_endpoints(home, Some("env-endpoint"), Some("http://127.0.0.1:18888"), Some(&state));
        assert_eq!(endpoint, normalize_endpoint("env-endpoint"));
        assert_eq!(control, "http://127.0.0.1:18888");

        let (endpoint, control) = resolve_endpoints(home, Some("  "), Some(""), Some(&DaemonStateFile::default()));
        assert_eq!(endpoint, default_ipc_endpoint(home));
        assert_eq!(control, DEFAULT_CONTROL_URL);
    }

    #[cfg(windows)]
    #[test]
    fn default_endpoint_matches_the_named_pipe_contract() {
        let home = Path::new(r"C:\Users\studio\.uiflow");
        let endpoint = default_ipc_endpoint(home);
        let digest = sha256_hex(home.to_string_lossy().as_bytes());
        assert_eq!(endpoint, format!(r"\\.\pipe\formadeck-uiflowd-{}", &digest[..16]));
        assert_eq!(normalize_endpoint("formadeck-test"), r"\\.\pipe\formadeck-test");
        assert_eq!(normalize_endpoint(r"\\.\pipe\formadeck-test"), r"\\.\pipe\formadeck-test");
    }

    #[cfg(unix)]
    #[test]
    fn default_endpoint_matches_the_unix_socket_contract() {
        let home = Path::new("/home/studio/.uiflow");
        assert_eq!(default_ipc_endpoint(home), "/home/studio/.uiflow/state/uiflowd.sock");
        assert_eq!(normalize_endpoint(" /tmp/custom.sock "), "/tmp/custom.sock");
    }

    #[cfg(unix)]
    #[test]
    fn ipc_ping_round_trips_one_json_rpc_line() {
        use std::os::unix::net::UnixListener;

        let socket = env::temp_dir().join(format!("uiflow-studio-ipc-test-{}.sock", std::process::id()));
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("bind unix socket");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 512];
            loop {
                let read = stream.read(&mut chunk).expect("read request");
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.contains(&b'\n') {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&buffer).into_owned();
            stream
                .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true,\"service\":\"uiflowd\"}}\n")
                .expect("write response");
            stream.flush().expect("flush");
            request
        });
        let endpoint = socket.to_string_lossy().into_owned();
        let result = ipc_ping(&endpoint).expect("ping ok");
        assert_eq!(result["ok"], json!(true));
        assert_eq!(result["service"], json!("uiflowd"));
        let request = server.join().expect("server thread");
        let parsed: Value = serde_json::from_str(request.trim()).expect("request json");
        assert_eq!(parsed["jsonrpc"], json!("2.0"));
        assert_eq!(parsed["method"], json!("ipc.ping"));
        assert_eq!(parsed["id"], json!(1));
        let _ = fs::remove_file(&socket);
    }

    #[test]
    fn snapshot_fetches_health_and_admin_routes_with_the_admin_token() {
        let (url, server) = spawn_http_mock(vec![
            (
                200,
                json!({"service":"formadeck-control","status":"ok","schema_version":"1.0.0"}).to_string(),
            ),
            (
                200,
                json!({"count":1,"pending":[{"request":{"request_id":"esc-live-1"}}]}).to_string(),
            ),
            (200, json!({"policy_id":"oss-default"}).to_string()),
            (200, json!({"latest_hash":"abc123","verified":true}).to_string()),
            (200, json!({"state":"working","source":"uiflowd"}).to_string()),
        ]);
        let config = test_config(&url, Some("admin-secret-token"));
        let snapshot = snapshot_with(&config);
        assert!(snapshot.connected);
        assert_eq!(snapshot.base_url, url);
        assert!(snapshot.error.is_none());
        assert_eq!(
            snapshot.health.as_ref().and_then(|value| value.get("service")).and_then(Value::as_str),
            Some("formadeck-control")
        );
        assert_eq!(snapshot.pending.as_ref().and_then(|value| value.get("count")).and_then(Value::as_u64), Some(1));
        assert_eq!(
            snapshot.policy.as_ref().and_then(|value| value.get("policy_id")).and_then(Value::as_str),
            Some("oss-default")
        );
        assert_eq!(snapshot.audit.as_ref().and_then(|value| value.get("verified")).and_then(Value::as_bool), Some(true));
        assert_eq!(snapshot.visual_signal.as_ref().and_then(|value| value.get("state")).and_then(Value::as_str), Some("working"));

        let serialized = serde_json::to_value(&snapshot).expect("serialize snapshot");
        assert_eq!(serialized["connected"], json!(true));
        assert_eq!(serialized["baseUrl"], json!(url));
        assert!(serialized.get("checkedAt").is_some());
        assert!(serialized.get("visualSignal").is_some());
        assert!(serialized.get("error").is_none());
        assert!(!serialized.to_string().contains("admin-secret-token"));

        let requests = server.join().expect("mock server");
        assert_eq!(requests.len(), 5);
        assert!(requests[0].starts_with("GET /health HTTP/1.1\r\n"));
        assert!(requests[0].contains(&format!("Host: {}", url.trim_start_matches("http://"))));
        assert!(!requests[0].contains("Authorization"));
        assert!(requests[1].starts_with("GET /v1/escalations/pending HTTP/1.1\r\n"));
        assert!(requests[2].starts_with("GET /v1/policy/active HTTP/1.1\r\n"));
        assert!(requests[3].starts_with("GET /v1/audit/head HTTP/1.1\r\n"));
        assert!(requests[4].starts_with("GET /v1/visual-signal HTTP/1.1\r\n"));
        for request in &requests[1..] {
            assert!(request.contains("Authorization: Bearer admin-secret-token"));
        }
    }

    #[test]
    fn snapshot_reports_missing_admin_token_after_health_succeeds() {
        let (url, server) = spawn_http_mock(vec![(
            200,
            json!({"service":"formadeck-control","status":"ok","schema_version":"1.0.0"}).to_string(),
        )]);
        let snapshot = snapshot_with(&test_config(&url, None));
        assert!(!snapshot.connected);
        let error = snapshot.error.clone().unwrap_or_default();
        assert!(error.contains("admin token not found"), "unexpected error: {error}");
        assert!(!error.contains("admin-secret"));
        assert_eq!(server.join().expect("mock server").len(), 1);
    }

    #[test]
    fn snapshot_treats_an_auth_rejection_as_disconnected() {
        let (url, server) = spawn_http_mock(vec![
            (
                200,
                json!({"service":"formadeck-control","status":"ok","schema_version":"1.0.0"}).to_string(),
            ),
            (401, json!({"error":"unauthorized","message":"invalid admin bearer token"}).to_string()),
        ]);
        let snapshot = snapshot_with(&test_config(&url, Some("wrong-token")));
        assert!(!snapshot.connected);
        assert!(snapshot.health.is_some());
        assert!(snapshot.pending.is_none());
        let error = snapshot.error.clone().unwrap_or_default();
        assert!(error.contains("HTTP 401"), "unexpected error: {error}");
        assert!(error.contains("invalid admin bearer token"));
        assert_eq!(server.join().expect("mock server").len(), 2);
    }

    #[test]
    fn snapshot_reports_unreachable_and_non_loopback_control_urls() {
        let url = {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe");
            let addr = listener.local_addr().expect("probe addr");
            format!("http://{addr}")
        };
        let snapshot = snapshot_with(&test_config(&url, Some("token")));
        assert!(!snapshot.connected);
        let error = snapshot.error.clone().unwrap_or_default();
        assert!(error.contains("unreachable"), "unexpected error: {error}");

        let snapshot = snapshot_with(&test_config("http://10.0.0.5:17777", Some("token")));
        assert!(!snapshot.connected);
        let error = snapshot.error.clone().unwrap_or_default();
        assert!(error.contains("not a loopback"), "unexpected error: {error}");

        let snapshot = snapshot_with(&test_config("https://127.0.0.1:17777", Some("token")));
        assert!(!snapshot.connected);
    }

    #[test]
    fn resolve_posts_escalation_decision_with_responder_and_note() {
        let (url, server) = spawn_http_mock(vec![(
            200,
            json!({"resolved":true,"response":{"approved":true,"responder":"studio@local"}}).to_string(),
        )]);
        let config = test_config(&url, Some("admin-secret-token"));
        let result = resolve_escalation_with(&config, "esc-7f3a91c2", true, Some("  in scope  ")).expect("resolved");
        assert_eq!(result["resolved"], json!(true));
        assert_eq!(result["response"]["approved"], json!(true));

        let requests = server.join().expect("mock server");
        assert_eq!(requests.len(), 1);
        let raw = &requests[0];
        assert!(raw.starts_with("POST /v1/escalations/esc-7f3a91c2/resolve HTTP/1.1\r\n"));
        assert!(raw.contains("Authorization: Bearer admin-secret-token"));
        assert!(raw.contains("Content-Type: application/json"));
        let body_start = raw.find("\r\n\r\n").expect("header end") + 4;
        let body: Value = serde_json::from_str(raw[body_start..].trim()).expect("body json");
        assert_eq!(body["approved"], json!(true));
        assert_eq!(body["responder"], json!("studio@local"));
        assert_eq!(body["note"], json!("in scope"));
    }

    #[test]
    fn resolve_surfaces_http_errors_and_rejects_bad_inputs_without_network() {
        let (url, server) = spawn_http_mock(vec![(
            404,
            json!({"error":"not_found","message":"escalation 'esc-gone' is not pending"}).to_string(),
        )]);
        let config = test_config(&url, Some("token"));
        let error = resolve_escalation_with(&config, "esc-gone", false, None).expect_err("404 error");
        assert!(error.contains("HTTP 404"), "unexpected error: {error}");
        assert!(error.contains("is not pending"));
        let requests = server.join().expect("mock server");
        let body_start = requests[0].find("\r\n\r\n").expect("header end") + 4;
        let body: Value = serde_json::from_str(requests[0][body_start..].trim()).expect("body json");
        assert_eq!(body["approved"], json!(false));
        assert!(body.get("note").is_none());

        let invalid = resolve_escalation_with(&config, "../etc/passwd", true, None).expect_err("invalid id");
        assert!(invalid.contains("invalid escalation request id"));
        let missing_token = resolve_escalation_with(&test_config("http://127.0.0.1:17777", None), "esc-1", true, None)
            .expect_err("missing token");
        assert!(missing_token.contains("admin token not found"));
        let remote = resolve_escalation_with(&test_config("http://10.0.0.5:17777", Some("token")), "esc-1", true, None)
            .expect_err("remote host");
        assert!(remote.contains("loopback"));
    }
}
