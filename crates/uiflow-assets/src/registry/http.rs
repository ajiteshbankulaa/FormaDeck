//! Pluggable async HTTP transport with a hardened blocking `ureq` + rustls default.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use crate::error::{AssetsError, AssetsResult};
use uiflow_core::BoxFuture;

/// Outbound GET request handed to an [`HttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    /// Additional request headers (for example `If-None-Match` or `Authorization`).
    pub headers: BTreeMap<String, String>,
    /// Hard cap on response body bytes; larger bodies fail with an HTTP error.
    pub max_body_bytes: u64,
}

/// Response returned by an [`HttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Response headers with lowercase names.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn etag(&self) -> Option<&str> {
        self.header("etag")
    }

    pub fn is_not_modified(&self) -> bool {
        self.status == 304
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Async HTTP transport abstraction so tests and hosts can plug in their own client.
pub trait HttpTransport: Send + Sync + fmt::Debug {
    fn get(&self, request: HttpRequest) -> BoxFuture<'_, AssetsResult<HttpResponse>>;
}

/// Default transport backed by `ureq` 3 with rustls and bundled webpki roots.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl fmt::Debug for UreqTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UreqTransport").finish_non_exhaustive()
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    /// Build a transport with 30 second global timeout and HTTPS-only enforcement left to callers.
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent("FormaDeck/0.1 (+https://github.com/ajiteshbankulaa/FormaDeck)")
            .build();
        Self {
            agent: config.new_agent(),
        }
    }
}

impl HttpTransport for UreqTransport {
    fn get(&self, request: HttpRequest) -> BoxFuture<'_, AssetsResult<HttpResponse>> {
        let agent = self.agent.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || blocking_get(&agent, request))
                .await
                .map_err(|e| AssetsError::Http(format!("HTTP worker task failed: {e}")))?
        })
    }
}

fn blocking_get(agent: &ureq::Agent, request: HttpRequest) -> AssetsResult<HttpResponse> {
    if !(request.url.starts_with("https://") || request.url.starts_with("http://")) {
        return Err(AssetsError::Http(format!(
            "unsupported URL scheme for '{}'",
            request.url
        )));
    }
    let mut builder = agent.get(&request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let mut response = builder.call().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(limit) => AssetsError::LimitExceeded(format!(
            "response body exceeded the {limit} byte limit"
        )),
        other => AssetsError::Http(format!("GET {} failed: {other}", request.url)),
    })?;
    let status = response.status().as_u16();
    let headers: BTreeMap<String, String> = response
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|text| (name.as_str().to_ascii_lowercase(), text.to_string()))
        })
        .collect();
    let body = if status == 304 || status == 204 {
        Vec::new()
    } else {
        response
            .body_mut()
            .with_config()
            .limit(request.max_body_bytes)
            .read_to_vec()
            .map_err(|e| match e {
                ureq::Error::BodyExceedsLimit(limit) => AssetsError::LimitExceeded(format!(
                    "response body exceeded the {limit} byte limit"
                )),
                other => AssetsError::Http(format!("reading body of {} failed: {other}", request.url)),
            })?
    };
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}
