#![allow(dead_code)]

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use uiflow_control::util::{http_request, random_hex, HttpResponse};

pub const TEST_TOKEN: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Distinct admin token for trusted local routes (never handed to MCP clients).
pub const TEST_ADMIN_TOKEN: &str =
    "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uiflow-control-{label}-{}-{}",
            std::process::id(),
            random_hex(6)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct TestServer {
    pub addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl TestServer {
    pub async fn start(router: Router) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind test listener");
        let addr = listener.local_addr().expect("listener addr");
        let (tx, rx) = oneshot::channel();
        let join = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await;
        });
        Self {
            addr,
            shutdown_tx: Some(tx),
            join: Some(join),
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

pub async fn request_with_headers(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> HttpResponse {
    http_request(method, url, headers, body, Duration::from_secs(15))
        .await
        .expect("HTTP request")
}

pub async fn request(method: &str, url: &str, token: Option<&str>, body: &[u8]) -> HttpResponse {
    let mut headers = Vec::new();
    if let Some(token) = token {
        headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    if !body.is_empty() {
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    request_with_headers(method, url, &headers, body).await
}

pub async fn post_json(url: &str, token: Option<&str>, body: &Value) -> HttpResponse {
    let serialized = serde_json::to_string(body).expect("serialize JSON body");
    request("POST", url, token, serialized.as_bytes()).await
}

pub async fn get_json(url: &str, token: Option<&str>) -> HttpResponse {
    request("GET", url, token, &[]).await
}

pub fn json_body(response: &HttpResponse) -> Value {
    serde_json::from_slice(&response.body).unwrap_or_else(|err| {
        panic!(
            "invalid JSON response (status {}): {err}; body={}",
            response.status,
            String::from_utf8_lossy(&response.body)
        )
    })
}

pub async fn mcp_request(
    url: &str,
    token: &str,
    session: Option<&str>,
    payload: &Value,
) -> HttpResponse {
    let mut headers = vec![
        ("Authorization".to_string(), format!("Bearer {token}")),
        ("Content-Type".to_string(), "application/json".to_string()),
    ];
    if let Some(session) = session {
        headers.push(("Mcp-Session-Id".to_string(), session.to_string()));
    }
    let serialized = serde_json::to_string(payload).expect("serialize MCP payload");
    request_with_headers("POST", url, &headers, serialized.as_bytes()).await
}
