//! Shared local helpers (time formatting, glob matching, HMAC-SHA256, random
//! tokens, and a minimal loopback-capable HTTP/1.1 client).

use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::{header, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chacha20poly1305::aead::{KeyInit, OsRng};
use chacha20poly1305::ChaCha20Poly1305;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uiflow_core::{hex_encode, BoxFuture, CapabilityTier, CoreError, CoreResult, EventSeverity};

// ---------------------------------------------------------------------------
// Time helpers (dependency-free RFC 3339 UTC formatting/parsing)
// ---------------------------------------------------------------------------

/// Seconds since the Unix epoch, or `0` if the system clock is before 1970.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Format Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn unix_to_rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Current UTC time as an RFC 3339 string.
pub fn now_rfc3339() -> String {
    unix_to_rfc3339(now_unix())
}

/// Parse an RFC 3339 timestamp (UTC or numeric offset, optional fraction) to Unix seconds.
pub fn parse_rfc3339(input: &str) -> Option<u64> {
    let bytes = input.trim().as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year: i64 = parse_ascii_digits(&bytes[0..4])? as i64;
    let month: u32 = parse_ascii_digits(&bytes[5..7])? as u32;
    let day: u32 = parse_ascii_digits(&bytes[8..10])? as u32;
    let hour: u64 = parse_ascii_digits(&bytes[11..13])?;
    let minute: u64 = parse_ascii_digits(&bytes[14..16])?;
    let second: u64 = parse_ascii_digits(&bytes[17..19])?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut idx = 19;
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        let start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == start {
            return None;
        }
    }
    let offset_secs: i64 = match bytes.get(idx)? {
        b'Z' | b'z' => {
            if idx + 1 != bytes.len() {
                return None;
            }
            0
        }
        sign @ (b'+' | b'-') => {
            if idx + 6 != bytes.len() || bytes[idx + 3] != b':' {
                return None;
            }
            let oh: i64 = parse_ascii_digits(&bytes[idx + 1..idx + 3])? as i64;
            let om: i64 = parse_ascii_digits(&bytes[idx + 4..idx + 6])? as i64;
            if oh > 23 || om > 59 {
                return None;
            }
            let magnitude = oh * 3_600 + om * 60;
            if *sign == b'+' {
                magnitude
            } else {
                -magnitude
            }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    let base = days * 86_400 + (hour * 3_600 + minute * 60 + second) as i64 - offset_secs;
    u64::try_from(base).ok()
}

fn parse_ascii_digits(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut value = 0u64;
    for &b in bytes {
        value = value.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(value)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

// ---------------------------------------------------------------------------
// Randomness and constant-time comparison
// ---------------------------------------------------------------------------

/// Generate 32 cryptographically random bytes (256 bits) using the OS RNG.
pub fn random_bytes_32() -> [u8; 32] {
    let key = ChaCha20Poly1305::generate_key(&mut OsRng);
    key.into()
}

/// Generate `n_bytes` random bytes as lowercase hex.
pub fn random_hex(n_bytes: usize) -> String {
    let mut out = Vec::with_capacity(n_bytes);
    while out.len() < n_bytes {
        let block = random_bytes_32();
        let take = (n_bytes - out.len()).min(block.len());
        out.extend_from_slice(&block[..take]);
    }
    hex_encode(&out)
}

/// Length-checked constant-time byte comparison.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ---------------------------------------------------------------------------
// HMAC-SHA256 (RFC 2104) built on `sha2`
// ---------------------------------------------------------------------------

/// Compute HMAC-SHA256 over `data` with `key`.
pub fn hmac_sha256_bytes(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        normalized[..digest.len()].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0u8; BLOCK];
    let mut opad = [0u8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] = normalized[i] ^ 0x36;
        opad[i] = normalized[i] ^ 0x5c;
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let out = outer.finalize();

    let mut result = [0u8; 32];
    result.copy_from_slice(&out);
    result
}

/// Lowercase hex HMAC-SHA256.
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    hex_encode(&hmac_sha256_bytes(key, data))
}

// ---------------------------------------------------------------------------
// Glob and enum parsing helpers
// ---------------------------------------------------------------------------

/// Match a glob pattern supporting `*` and `?` against `text`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Parse capability tier names case-insensitively (`L3_SHIM`, `l3`, `shim`).
pub fn parse_tier(input: &str) -> Option<CapabilityTier> {
    match input.trim().to_ascii_lowercase().as_str() {
        "l1_theme" | "l1" | "theme" => Some(CapabilityTier::L1Theme),
        "l2_workflow" | "l2" | "workflow" => Some(CapabilityTier::L2Workflow),
        "l3_shim" | "l3" | "shim" => Some(CapabilityTier::L3Shim),
        _ => None,
    }
}

/// Parse event severity names case-insensitively.
pub fn parse_severity(input: &str) -> Option<EventSeverity> {
    match input.trim().to_ascii_lowercase().as_str() {
        "debug" => Some(EventSeverity::Debug),
        "info" => Some(EventSeverity::Info),
        "warn" | "warning" => Some(EventSeverity::Warn),
        "error" => Some(EventSeverity::Error),
        "critical" | "crit" => Some(EventSeverity::Critical),
        _ => None,
    }
}

/// Snake-case JSON name of an event severity.
pub fn severity_str(severity: EventSeverity) -> &'static str {
    match severity {
        EventSeverity::Debug => "debug",
        EventSeverity::Info => "info",
        EventSeverity::Warn => "warn",
        EventSeverity::Error => "error",
        EventSeverity::Critical => "critical",
    }
}

// ---------------------------------------------------------------------------
// Home directory paths
// ---------------------------------------------------------------------------

/// Resolve the FormaDeck home (`$UIFLOW_HOME` or `~/.uiflow`).
pub fn uiflow_home() -> CoreResult<PathBuf> {
    if let Some(value) = std::env::var_os("UIFLOW_HOME") {
        if !value.is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .ok_or_else(|| CoreError::Internal("cannot determine home directory".into()))?;
    Ok(PathBuf::from(home).join(".uiflow"))
}

/// Default bearer-token location: `~/.uiflow/state/token`.
pub fn default_token_path() -> CoreResult<PathBuf> {
    Ok(uiflow_home()?.join("state").join("token"))
}

/// Admin bearer-token location: `~/.uiflow/state/admin-token`.
///
/// Used only by the trusted local control surface to list/resolve escalations
/// and read policy/audit state. Never distribute this token to MCP clients.
pub fn default_admin_token_path() -> CoreResult<PathBuf> {
    Ok(uiflow_home()?.join("state").join("admin-token"))
}

// ---------------------------------------------------------------------------
// Minimal HTTP/1.1 client (plain HTTP; inject `HttpPoster` for TLS)
// ---------------------------------------------------------------------------

/// HTTP response from [`http_request`] or an [`HttpPoster`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Look up a response header value (case-insensitive name).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Pluggable HTTP POST transport. Implement this with a TLS-capable client to
/// deliver webhooks/OTLP to `https://` endpoints.
pub trait HttpPoster: Send + Sync {
    fn post<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, CoreResult<HttpResponse>>;
}

/// Default poster: plain HTTP/1.1 over a TCP socket (`http://` URLs only).
#[derive(Debug, Default, Clone, Copy)]
pub struct TcpHttpPoster;

impl HttpPoster for TcpHttpPoster {
    fn post<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, CoreResult<HttpResponse>> {
        Box::pin(async move { http_request("POST", url, headers, body, timeout).await })
    }
}

struct ParsedUrl {
    authority: String,
    host: String,
    port: u16,
    path: String,
}

fn parse_http_url(url: &str) -> CoreResult<ParsedUrl> {
    let rest = match url.strip_prefix("http://") {
        Some(rest) => rest,
        None if url.starts_with("https://") => {
            return Err(CoreError::Unsupported(
                "https requires an injected TLS-capable HttpPoster; the frozen dependency set has no TLS crate"
                    .into(),
            ))
        }
        None => return Err(CoreError::Validation(format!("unsupported URL (expected http://): {url}"))),
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return Err(CoreError::Validation("URL host is empty".into()));
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped
            .find(']')
            .ok_or_else(|| CoreError::Validation("invalid IPv6 host".into()))?;
        let host = stripped[..end].to_string();
        let tail = &stripped[end + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| CoreError::Validation("invalid URL port".into()))?,
            None => 80,
        };
        (host, port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        let port = port.parse::<u16>().map_err(|_| CoreError::Validation("invalid URL port".into()))?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };
    Ok(ParsedUrl {
        authority: authority.to_string(),
        host,
        port,
        path,
    })
}

fn parse_http_response(raw: &[u8]) -> CoreResult<HttpResponse> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| CoreError::Internal("malformed HTTP response: missing header terminator".into()))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| CoreError::Internal("malformed HTTP response: bad status line".into()))?;
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((
                name.trim().to_ascii_lowercase(),
                value.trim().to_string(),
            ));
        }
    }
    Ok(HttpResponse {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    })
}

/// True when a `Host` header value names a loopback authority.
///
/// Accepts `localhost` and any loopback IP address (`127.0.0.0/8`, `[::1]`), with an
/// optional numeric port.
pub(crate) fn is_loopback_host(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.ends_with(':') || value.contains(['/', '\\', '@', ' ', '\t']) {
        return false;
    }
    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let Some((inside, tail)) = rest.split_once(']') else {
            return false;
        };
        let port = if tail.is_empty() {
            None
        } else {
            let Some(port) = tail.strip_prefix(':') else {
                return false;
            };
            Some(port)
        };
        (inside, port)
    } else if let Some((host, port)) = value.rsplit_once(':') {
        if host.contains(':') {
            return false;
        }
        (host, Some(port))
    } else {
        (value, None)
    };
    if let Some(port) = port {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    if value.parse::<axum::http::uri::Authority>().is_err() {
        return false;
    }
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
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
                Json(serde_json::json!({
                    "error": "forbidden_host",
                    "message": "Host header must name a loopback address"
                })),
            )
                .into_response();
        }
    }
    next.run(request).await
}

/// Send a plain-HTTP request to a `http://` URL with a hard timeout.
pub async fn http_request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout: Duration,
) -> CoreResult<HttpResponse> {
    let parsed = parse_http_url(url)?;
    let fut = async {
        let mut stream = TcpStream::connect((parsed.host.as_str(), parsed.port)).await?;
        let mut request = String::new();
        request.push_str(&format!("{method} {} HTTP/1.1\r\n", parsed.path));
        request.push_str(&format!("Host: {}\r\n", parsed.authority));
        request.push_str("User-Agent: FormaDeck/0.1\r\n");
        request.push_str("Connection: close\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).await?;
        stream.write_all(body).await?;
        stream.flush().await?;
        let mut raw = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() > 2 * 1024 * 1024 {
                return Err(CoreError::Internal("HTTP response exceeded 2 MiB cap".into()));
            }
        }
        parse_http_response(&raw)
    };
    match tokio::time::timeout(timeout.max(Duration::from_millis(1)), fut).await {
        Ok(result) => result,
        Err(_) => Err(CoreError::Internal(format!("HTTP request to {url} timed out"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_host_validation_accepts_full_loopback_range() {
        for ok in [
            "127.0.0.1:17777",
            "127.0.0.2:17777",
            "127.255.255.254",
            "localhost:17777",
            "LOCALHOST",
            "[::1]:17777",
            "[::1]",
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
            "10.0.0.1:17777",
            "",
        ] {
            assert!(!is_loopback_host(bad), "{bad} should be rejected");
        }
    }
}
