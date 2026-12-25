mod support;

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use support::temp_dir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use uiflow_assets::registry::archive::{
    extract_zip, has_forbidden_extension, ArchiveLimits, FORBIDDEN_EXTENSIONS, MAX_ARCHIVE_ENTRIES,
};
use uiflow_assets::registry::cache::IndexCache as _;
use uiflow_assets::registry::{HttpRequest, HttpResponse, HttpTransport};
use uiflow_assets::{
    AssetsError, AssetsResult, FileIndexCache, MemoryIndexCache, RegistryAuth, RegistryHub,
    RegistryKind, RegistryLimits, SignatureRequirement, StaticRegistryClient, UreqTransport,
};
use uiflow_core::crypto::{generate_ed25519_keypair, hex_encode, sha256_hex, sign_ed25519};
use uiflow_core::{
    BoxFuture, CapabilityTier, MarketplaceTier, PackageKind, RegistryClient, RegistryIndex,
    RegistryPackage, RegistrySigningKey,
};

// ---------------------------------------------------------------------------
// Local HTTP test server (real TCP socket; the real UreqTransport talks to it).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Route {
    body: Vec<u8>,
    etag: Option<String>,
    status: u16,
    required_auth: Option<String>,
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
}

#[derive(Default)]
struct ServerState {
    routes: StdMutex<HashMap<String, Route>>,
    requests: StdMutex<Vec<RecordedRequest>>,
}

struct TestServer {
    addr: std::net::SocketAddr,
    state: Arc<ServerState>,
    handle: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl TestServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let state = Arc::new(ServerState::default());
        let task_state = Arc::clone(&state);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let state = Arc::clone(&task_state);
                tokio::spawn(async move {
                    serve_connection(stream, state).await;
                });
            }
        });
        Self {
            addr,
            state,
            handle,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn set_route(&self, path: &str, body: Vec<u8>, etag: Option<&str>) {
        self.set_route_full(path, body, etag, 200, None);
    }

    fn set_route_full(
        &self,
        path: &str,
        body: Vec<u8>,
        etag: Option<&str>,
        status: u16,
        required_auth: Option<&str>,
    ) {
        self.state.routes.lock().unwrap().insert(
            path.to_string(),
            Route {
                body,
                etag: etag.map(str::to_string),
                status,
                required_auth: required_auth.map(str::to_string),
            },
        );
    }

    fn remove_route(&self, path: &str) {
        self.state.routes.lock().unwrap().remove(path);
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.state.requests.lock().unwrap().clone()
    }

    fn requests_for(&self, path: &str) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|r| r.path == path)
            .collect()
    }

    fn clear_requests(&self) {
        self.state.requests.lock().unwrap().clear();
    }
}

async fn serve_connection(mut stream: TcpStream, state: Arc<ServerState>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        match stream.read(&mut tmp).await {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                if buf.len() > 64 * 1024 {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    state.requests.lock().unwrap().push(RecordedRequest {
        method,
        path: path.clone(),
        headers: headers.clone(),
    });

    let route = state.routes.lock().unwrap().get(&path).cloned();
    let Some(route) = route else {
        respond(stream, 404, &[], b"not found").await;
        return;
    };
    if let Some(expected) = &route.required_auth {
        let supplied = headers.get("authorization").map(String::as_str);
        if supplied != Some(expected.as_str()) {
            respond(stream, 401, &[], b"unauthorized").await;
            return;
        }
    }
    if let Some(etag) = &route.etag {
        if headers.get("if-none-match").map(String::as_str) == Some(etag.as_str()) {
            respond(stream, 304, &[("ETag".to_string(), etag.clone())], b"").await;
            return;
        }
    }
    let mut extra = Vec::new();
    if let Some(etag) = &route.etag {
        extra.push(("ETag".to_string(), etag.clone()));
    }
    respond(stream, route.status, &extra, &route.body).await;
}

async fn respond(
    mut stream: TcpStream,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
) {
    let reason = match status {
        200 => "OK",
        304 => "Not Modified",
        401 => "Unauthorized",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
}

// ---------------------------------------------------------------------------
// Registry fixtures.
// ---------------------------------------------------------------------------

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        for (name, data) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file(*name, options).expect("start zip entry");
            writer.write_all(data).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn zip_directory(src: &Path, prefix: &str, entries: &mut Vec<(String, Vec<u8>)>) {
    let mut children: Vec<_> = std::fs::read_dir(src)
        .expect("read pack dir")
        .map(|entry| entry.expect("dir entry"))
        .collect();
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type().expect("file type").is_dir() {
            zip_directory(&entry.path(), &rel, entries);
        } else {
            entries.push((rel, std::fs::read(entry.path()).expect("read pack file")));
        }
    }
}

fn pack_zip(name: &str) -> Vec<u8> {
    let dir = uiflow_assets::bundled_packs_dir().join(name);
    let mut entries = Vec::new();
    zip_directory(&dir, "", &mut entries);
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    make_zip(&borrowed)
}

fn signing_key(key_id: &str, public_key_hex: &str, revoked: bool) -> RegistrySigningKey {
    RegistrySigningKey {
        key_id: key_id.to_string(),
        public_key_hex: public_key_hex.to_string(),
        revoked,
    }
}

fn package_for(
    id: &str,
    version: &str,
    download_url: &str,
    bytes: &[u8],
    key_id: &str,
    signature: &str,
) -> RegistryPackage {
    RegistryPackage {
        id: id.to_string(),
        name: format!("Package {id}"),
        version: version.to_string(),
        kind: PackageKind::Bundle,
        description: format!("Test package {id}"),
        author: "Fixture Author".to_string(),
        license: "Apache-2.0".to_string(),
        homepage: None,
        capability_tier: CapabilityTier::L2Workflow,
        marketplace_tier: MarketplaceTier::CommunityFree,
        download_url: download_url.to_string(),
        size_bytes: bytes.len() as u64,
        sha256: sha256_hex(bytes),
        signature_ed25519: signature.to_string(),
        key_id: key_id.to_string(),
        min_app_version: "0.1.0".to_string(),
        tags: vec!["strawberry".to_string(), "l2".to_string()],
    }
}

fn index_for(
    registry_id: &str,
    base_url: &str,
    keys: Vec<RegistrySigningKey>,
    packages: Vec<RegistryPackage>,
) -> RegistryIndex {
    RegistryIndex {
        schema_version: "1.0.0".to_string(),
        registry_id: registry_id.to_string(),
        name: format!("{registry_id} registry"),
        base_url: base_url.to_string(),
        updated_at: "2026-12-25T12:00:00Z".to_string(),
        signing_keys: keys,
        packages,
    }
}

fn index_json(index: &RegistryIndex) -> Vec<u8> {
    serde_json::to_vec_pretty(index).expect("serialize index")
}

fn transport() -> Arc<dyn HttpTransport> {
    Arc::new(UreqTransport::new())
}

struct SignedFixture {
    index_bytes: Vec<u8>,
    package: RegistryPackage,
}

fn signed_fixture(
    registry_id: &str,
    base_url: &str,
    package_id: &str,
    key_id: &str,
    zip_bytes: Vec<u8>,
) -> SignedFixture {
    let (sk, pk) = generate_ed25519_keypair();
    let signature = sign_ed25519(&sk, &zip_bytes);
    let package = package_for(
        package_id,
        "1.0.0",
        "pkg.zip",
        &zip_bytes,
        key_id,
        &signature,
    );
    let index = index_for(
        registry_id,
        base_url,
        vec![signing_key(key_id, &hex_encode(&pk), false)],
        vec![package.clone()],
    );
    SignedFixture {
        index_bytes: index_json(&index),
        package,
    }
}

// ---------------------------------------------------------------------------
// ETag caching and transport tests.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn etag_cache_reuses_cached_index_on_304() {
    let server = TestServer::start().await;
    let base = server.url("/packages");
    let (sk, pk) = generate_ed25519_keypair();
    let payload = b"hello".to_vec();
    let signature = sign_ed25519(&sk, &payload);
    let pkg = package_for("sakura-pack", "1.0.0", "pkg.zip", &payload, "k1", &signature);
    let key = signing_key("k1", &hex_encode(&pk), false);
    let index_v1 = index_for("community", &base, vec![key.clone()], vec![pkg.clone()]);
    server.set_route("/index.json", index_json(&index_v1), Some("\"etag-v1\""));

    let cache = Arc::new(MemoryIndexCache::new());
    let client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_cache(cache.clone());
    assert_eq!(client.registry_id(), "community");
    assert_eq!(client.kind(), RegistryKind::Community);
    assert!(!client.require_https());
    assert_eq!(client.index_url, server.url("/index.json"));

    // First fetch: full 200, ETag stored.
    let first = client.fetch_index_with_meta().await.expect("first fetch");
    assert!(!first.not_modified);
    assert!(!first.from_cache);
    assert_eq!(first.etag.as_deref(), Some("\"etag-v1\""));
    assert_eq!(first.index, index_v1);
    assert_eq!(first.registry_id, "community");
    assert_eq!(cache.len(), 1);
    assert!(!cache.is_empty());

    // Second fetch: server answers 304 and the cached copy is reused.
    let second = client.fetch_index_with_meta().await.expect("second fetch");
    assert!(second.not_modified);
    assert!(second.from_cache);
    assert_eq!(second.etag.as_deref(), Some("\"etag-v1\""));
    assert_eq!(second.index, index_v1);

    let index_requests = server.requests_for("/index.json");
    assert_eq!(index_requests.len(), 2);
    assert!(!index_requests[0].headers.contains_key("if-none-match"));
    assert_eq!(
        index_requests[1].headers.get("if-none-match").map(String::as_str),
        Some("\"etag-v1\"")
    );
    assert_eq!(index_requests[1].method, "GET");
    assert_eq!(
        index_requests[1].headers.get("accept").map(String::as_str),
        Some("application/json")
    );

    // Server publishes a new index with a new ETag: conditional request gets 200.
    let index_v2 = index_for("community", &base, vec![key], vec![pkg]);
    let mut updated = index_v2.clone();
    updated.updated_at = "2026-12-26T00:00:00Z".to_string();
    server.set_route("/index.json", index_json(&updated), Some("\"etag-v2\""));
    let third = client.fetch_index_with_meta().await.expect("third fetch");
    assert!(!third.not_modified);
    assert!(!third.from_cache);
    assert_eq!(third.etag.as_deref(), Some("\"etag-v2\""));
    assert_eq!(third.index.updated_at, "2026-12-26T00:00:00Z");
    let index_requests = server.requests_for("/index.json");
    assert_eq!(index_requests.len(), 3);
    assert_eq!(
        index_requests[2].headers.get("if-none-match").map(String::as_str),
        Some("\"etag-v1\"")
    );

    // A fresh client (empty cache) receiving an unsolicited 304 fails cleanly.
    server.set_route_full("/always304.json", Vec::new(), Some("\"x\""), 304, None);
    let cold = StaticRegistryClient::new(server.url("/always304.json")).with_transport(transport());
    let err = cold.fetch_index_with_meta().await.expect_err("304 without cache");
    assert!(matches!(err, AssetsError::Registry(_)), "{err:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn file_index_cache_persists_across_client_instances() {
    let server = TestServer::start().await;
    let (sk, pk) = generate_ed25519_keypair();
    let payload = b"payload".to_vec();
    let pkg = package_for(
        "cached-pack",
        "1.0.0",
        "pkg.zip",
        &payload,
        "k1",
        &sign_ed25519(&sk, &payload),
    );
    let index = index_for(
        "community",
        &server.url("/packages"),
        vec![signing_key("k1", &hex_encode(&pk), false)],
        vec![pkg],
    );
    server.set_route("/index.json", index_json(&index), Some("\"file-etag\""));

    let dir = temp_dir("index-cache");
    let standalone = FileIndexCache::new(&dir);
    assert_eq!(standalone.dir(), dir.as_path());
    assert_eq!(standalone.entry_path("some key").parent(), Some(dir.as_path()));
    let first_client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_file_cache(&dir);
    let first = first_client.fetch_index_with_meta().await.expect("first");
    assert!(!first.not_modified);
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "one cache file expected");

    server.clear_requests();
    let second_client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_file_cache(&dir);
    let second = second_client.fetch_index_with_meta().await.expect("second");
    assert!(second.not_modified);
    assert!(second.from_cache);
    assert_eq!(second.index, index);
    let requests = server.requests_for("/index.json");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("if-none-match").map(String::as_str),
        Some("\"file-etag\"")
    );

    // The cache is keyed per registry + URL so a different registry id does not reuse it.
    let other = StaticRegistryClient::community("other-registry", server.url("/index.json"))
        .with_transport(transport())
        .with_file_cache(&dir);
    let other_fetch = other.fetch_index_with_meta().await.expect("other registry");
    assert!(!other_fetch.not_modified);
    let _ = std::fs::remove_dir_all(&dir);

    // Direct IndexCache trait smoke test.
    let mem = MemoryIndexCache::new();
    let cached = uiflow_assets::registry::CachedIndex {
        etag: Some("\"e\"".to_string()),
        last_modified: None,
        fetched_at_unix: 1,
        index: index.clone(),
    };
    mem.put("key", cached.clone());
    assert_eq!(mem.get("key").map(|c| c.etag), Some(Some("\"e\"".to_string())));
    assert!(mem.get("missing").is_none());
    let _: &dyn uiflow_assets::IndexCache = &mem;
}

// ---------------------------------------------------------------------------
// Download + verification.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_verified_accepts_signed_packages_and_trait_object() {
    let server = TestServer::start().await;
    let zip_bytes = make_zip(&[("hello.txt", b"signed content")]);
    let fixture = signed_fixture(
        "community",
        &server.url("/packages"),
        "sakura-codex",
        "release-2026",
        zip_bytes.clone(),
    );
    server.set_route("/index.json", fixture.index_bytes.clone(), Some("\"idx-1\""));
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);

    let client = StaticRegistryClient::new(server.url("/index.json")).with_transport(transport());
    let verified = client
        .download_verified_checked(&fixture.package)
        .await
        .expect("verified download");
    assert_eq!(verified.bytes, zip_bytes);
    assert_eq!(verified.sha256, sha256_hex(&zip_bytes));
    assert!(verified.signature_verified);
    assert_eq!(verified.package, fixture.package);

    // The package request carried no auth header for a public registry.
    let pkg_requests = server.requests_for("/packages/pkg.zip");
    assert_eq!(pkg_requests.len(), 1);
    assert!(!pkg_requests[0].headers.contains_key("authorization"));

    // Trait-object usage via the frozen core::RegistryClient trait.
    let trait_client: &dyn RegistryClient = &client;
    let index: RegistryIndex = trait_client.fetch_index().await.expect("trait fetch");
    assert_eq!(index.registry_id, "community");
    let bytes = trait_client
        .download_verified(&fixture.package)
        .await
        .expect("trait download");
    assert_eq!(bytes, zip_bytes);
    assert_eq!(index.signing_keys.len(), 1);

    // Second download re-validates the index with ETag and hits 200/304 transparently.
    let again = client
        .download_verified_checked(&fixture.package)
        .await
        .expect("second download");
    assert_eq!(again.bytes, zip_bytes);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_rejects_digest_signature_and_metadata_tampering() {
    let server = TestServer::start().await;
    let zip_bytes = make_zip(&[("hello.txt", b"authentic content")]);
    let fixture = signed_fixture(
        "community",
        &server.url("/packages"),
        "sakura-codex",
        "release-2026",
        zip_bytes.clone(),
    );
    server.set_route("/index.json", fixture.index_bytes.clone(), Some("\"idx-1\""));
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);
    let client = StaticRegistryClient::new(server.url("/index.json")).with_transport(transport());

    // 1. Tampered bytes behind the same declared SHA-256 -> DigestMismatch.
    server.set_route(
        "/packages/pkg.zip",
        make_zip(&[("hello.txt", b"Tampered content!")]),
        None,
    );
    let err = client
        .download_verified_checked(&fixture.package)
        .await
        .expect_err("tampered payload");
    assert!(matches!(err, AssetsError::DigestMismatch { .. }), "{err:?}");
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);

    // 2. Metadata that disagrees with the index entry -> Registry error.
    let mut changed_version = fixture.package.clone();
    changed_version.version = "9.9.9".to_string();
    assert!(matches!(
        client.download_verified_checked(&changed_version).await,
        Err(AssetsError::Registry(_))
    ));
    let mut changed_sha = fixture.package.clone();
    changed_sha.sha256 = "0".repeat(64);
    assert!(matches!(
        client.download_verified_checked(&changed_sha).await,
        Err(AssetsError::Registry(_))
    ));
    let mut changed_size = fixture.package.clone();
    changed_size.size_bytes += 1;
    assert!(matches!(
        client.download_verified_checked(&changed_size).await,
        Err(AssetsError::Registry(_))
    ));
    let mut changed_url = fixture.package.clone();
    changed_url.download_url = "other.zip".to_string();
    assert!(matches!(
        client.download_verified_checked(&changed_url).await,
        Err(AssetsError::Registry(_))
    ));

    // 3. Package HTTP 404 -> Registry error.
    server.remove_route("/packages/pkg.zip");
    assert!(matches!(
        client.download_verified_checked(&fixture.package).await,
        Err(AssetsError::Registry(_))
    ));
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);

    // 4. Signature by a different key than the registry key -> Signature error.
    let (attacker_sk, attacker_pk) = generate_ed25519_keypair();
    let (official_sk, official_pk) = generate_ed25519_keypair();
    let bad_sig = sign_ed25519(&attacker_sk, &zip_bytes);
    let bad_sig_pkg = package_for(
        "bad-sig",
        "1.0.0",
        "bad-sig.zip",
        &zip_bytes,
        "official",
        &bad_sig,
    );
    let bad_sig_index = index_for(
        "community",
        &server.url("/packages"),
        vec![signing_key("official", &hex_encode(&official_pk), false)],
        vec![bad_sig_pkg.clone()],
    );
    server.set_route("/index.json", index_json(&bad_sig_index), Some("\"bad-sig\""));
    server.set_route("/packages/bad-sig.zip", zip_bytes.clone(), None);
    let err = client
        .download_verified_checked(&bad_sig_pkg)
        .await
        .expect_err("wrong key");
    assert!(matches!(err, AssetsError::Signature(_)), "{err:?}");

    // 5. Unknown key id -> Signature error.
    let unknown_key_pkg = package_for(
        "unknown-key",
        "1.0.0",
        "unknown-key.zip",
        &zip_bytes,
        "missing-key",
        &sign_ed25519(&official_sk, &zip_bytes),
    );
    let unknown_key_index = index_for(
        "community",
        &server.url("/packages"),
        vec![signing_key("official", &hex_encode(&official_pk), false)],
        vec![unknown_key_pkg.clone()],
    );
    server.set_route(
        "/index.json",
        index_json(&unknown_key_index),
        Some("\"unknown-key\""),
    );
    server.set_route("/packages/unknown-key.zip", zip_bytes.clone(), None);
    let err = client
        .download_verified_checked(&unknown_key_pkg)
        .await
        .expect_err("unknown key");
    assert!(matches!(err, AssetsError::Signature(_)), "{err:?}");

    // 6. Revoked registry key is refused (unless pinned explicitly, see below).
    let revoked_pkg = package_for(
        "revoked",
        "1.0.0",
        "revoked.zip",
        &zip_bytes,
        "official",
        &sign_ed25519(&official_sk, &zip_bytes),
    );
    let revoked_index = index_for(
        "community",
        &server.url("/packages"),
        vec![signing_key("official", &hex_encode(&official_pk), true)],
        vec![revoked_pkg.clone()],
    );
    server.set_route("/index.json", index_json(&revoked_index), Some("\"revoked\""));
    server.set_route("/packages/revoked.zip", zip_bytes.clone(), None);
    let err = client
        .download_verified_checked(&revoked_pkg)
        .await
        .expect_err("revoked key");
    assert!(matches!(err, AssetsError::Signature(_)), "{err:?}");

    // Pinning an active key overrides the stale/revoked index entry.
    let pinned_client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_pinned_keys(vec![signing_key(
            "official",
            &hex_encode(&official_pk),
            false,
        )]);
    let ok = pinned_client
        .download_verified_checked(&revoked_pkg)
        .await
        .expect("pinned key verifies");
    assert!(ok.signature_verified);

    // 7. Pinned keys ignore index-supplied attacker keys.
    let attacker_sig = sign_ed25519(&attacker_sk, &zip_bytes);
    let attacker_pkg = package_for(
        "attacker",
        "1.0.0",
        "attacker.zip",
        &zip_bytes,
        "attacker-key",
        &attacker_sig,
    );
    let attacker_index = index_for(
        "community",
        &server.url("/packages"),
        vec![
            signing_key("official", &hex_encode(&official_pk), false),
            signing_key("attacker-key", &hex_encode(&attacker_pk), false),
        ],
        vec![attacker_pkg.clone()],
    );
    server.set_route(
        "/index.json",
        index_json(&attacker_index),
        Some("\"attacker\""),
    );
    server.set_route("/packages/attacker.zip", zip_bytes.clone(), None);
    // Without pinning, the index-supplied key is accepted (trust-on-index).
    let unpinned = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport());
    assert!(unpinned
        .download_verified_checked(&attacker_pkg)
        .await
        .expect("index key trusted when nothing pinned")
        .signature_verified);
    // With the official key pinned, the attacker key is rejected.
    let pinned = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_pinned_keys(vec![signing_key(
            "official",
            &hex_encode(&official_pk),
            false,
        )]);
    let err = pinned
        .download_verified_checked(&attacker_pkg)
        .await
        .expect_err("attacker key must be rejected");
    assert!(matches!(err, AssetsError::Signature(_)), "{err:?}");

    // 8. Unsigned packages: rejected by default, allowed with IfPresent (SHA still checked).
    let unsigned_pkg = package_for("unsigned", "1.0.0", "unsigned.zip", &zip_bytes, "", "");
    let unsigned_index = index_for(
        "community",
        &server.url("/packages"),
        vec![signing_key("official", &hex_encode(&official_pk), false)],
        vec![unsigned_pkg.clone()],
    );
    server.set_route(
        "/index.json",
        index_json(&unsigned_index),
        Some("\"unsigned\""),
    );
    server.set_route("/packages/unsigned.zip", zip_bytes.clone(), None);
    let required = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport());
    let err = required
        .download_verified_checked(&unsigned_pkg)
        .await
        .expect_err("unsigned rejected when required");
    assert!(matches!(err, AssetsError::Signature(_)), "{err:?}");
    let optional = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_signature_requirement(SignatureRequirement::IfPresent);
    let verified = optional
        .download_verified_checked(&unsigned_pkg)
        .await
        .expect("unsigned accepted when optional");
    assert!(!verified.signature_verified);
    assert_eq!(verified.sha256, sha256_hex(&zip_bytes));
    // Even in IfPresent mode, a corrupt SHA-256 is still fatal.
    server.set_route(
        "/packages/unsigned.zip",
        make_zip(&[("hello.txt", b"Tampered content!")]),
        None,
    );
    assert!(matches!(
        optional.download_verified_checked(&unsigned_pkg).await,
        Err(AssetsError::DigestMismatch { .. })
    ));

    // 9. Malformed signature hex in a hand-built package (not listed) is caught by the index.
    let mut malformed = unsigned_pkg.clone();
    malformed.signature_ed25519 = "zz".repeat(64);
    malformed.key_id = "official".to_string();
    assert!(matches!(
        optional.download_verified_checked(&malformed).await,
        Err(AssetsError::Registry(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_enforces_limits_and_index_errors() {
    let server = TestServer::start().await;
    let zip_bytes = make_zip(&[("hello.txt", b"size limited")]);
    let fixture = signed_fixture(
        "community",
        &server.url("/packages"),
        "limit-pack",
        "k1",
        zip_bytes.clone(),
    );
    server.set_route("/index.json", fixture.index_bytes.clone(), Some("\"idx\""));
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);

    // Declared package size above the client's package limit.
    let small_limits = RegistryLimits {
        max_package_bytes: 16,
        ..RegistryLimits::default()
    };
    let client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_limits(small_limits.clone());
    assert_eq!(client.limits().max_package_bytes, 16);
    assert!(matches!(
        client.download_verified_checked(&fixture.package).await,
        Err(AssetsError::LimitExceeded(_))
    ));
    // The index itself also fails validation because the package is too large.
    let err = client.fetch_index_with_meta().await.expect_err("limit");
    assert!(matches!(err, AssetsError::LimitExceeded(_)), "{err:?}");
    // A package object claiming to be too big is rejected before any network access.
    let mut huge = fixture.package.clone();
    huge.size_bytes = 15 * 1024 * 1024 + 1;
    let default_client =
        StaticRegistryClient::new(server.url("/index.json")).with_transport(transport());
    assert!(matches!(
        default_client.download_verified_checked(&huge).await,
        Err(AssetsError::LimitExceeded(_))
    ));

    // Index body exceeding max_index_bytes.
    let tiny_index_limits = RegistryLimits {
        max_index_bytes: 8,
        ..RegistryLimits::default()
    };
    let tiny_index_client = StaticRegistryClient::new(server.url("/index.json"))
        .with_transport(transport())
        .with_limits(tiny_index_limits);
    let err = tiny_index_client
        .fetch_index_with_meta()
        .await
        .expect_err("index too large");
    assert!(
        matches!(err, AssetsError::LimitExceeded(_) | AssetsError::Http(_)),
        "{err:?}"
    );

    // Index HTTP errors.
    server.set_route_full("/broken.json", b"oops".to_vec(), None, 500, None);
    let failing = StaticRegistryClient::new(server.url("/broken.json")).with_transport(transport());
    assert!(matches!(
        failing.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));
    let missing =
        StaticRegistryClient::new(server.url("/not-there.json")).with_transport(transport());
    assert!(matches!(
        missing.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));

    // Invalid JSON body.
    server.set_route("/invalid.json", b"{not json".to_vec(), None);
    let invalid = StaticRegistryClient::new(server.url("/invalid.json")).with_transport(transport());
    assert!(matches!(
        invalid.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));

    // Unsupported URL scheme is refused before any transport call.
    let ftp = StaticRegistryClient::new("ftp://example.invalid/index.json");
    assert!(matches!(
        ftp.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registry_index_validation_rejects_malformed_catalogs() {
    let server = TestServer::start().await;
    let zip_bytes = make_zip(&[("a.txt", b"a")]);
    let (sk, pk) = generate_ed25519_keypair();
    let signature = sign_ed25519(&sk, &zip_bytes);
    let pkg = package_for("valid-pack", "1.0.0", "pkg.zip", &zip_bytes, "k1", &signature);
    let key = signing_key("k1", &hex_encode(&pk), false);
    let base = server.url("/packages");

    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut bad_schema = index_for("community", &base, vec![key.clone()], vec![pkg.clone()]);
    bad_schema.schema_version = "2.0.0".to_string();
    cases.push(("schema", index_json(&bad_schema)));

    let no_keys = index_for("community", &base, vec![], vec![pkg.clone()]);
    cases.push(("no-keys", index_json(&no_keys)));

    let dup_keys = index_for(
        "community",
        &base,
        vec![key.clone(), signing_key("k1", &hex_encode(&pk), false)],
        vec![pkg.clone()],
    );
    cases.push(("dup-keys", index_json(&dup_keys)));

    let bad_key_hex = index_for(
        "community",
        &base,
        vec![signing_key("k1", "not-hex", false)],
        vec![pkg.clone()],
    );
    cases.push(("bad-key", index_json(&bad_key_hex)));

    let mut bad_sha = pkg.clone();
    bad_sha.sha256 = "abc".to_string();
    cases.push((
        "bad-sha",
        index_json(&index_for("community", &base, vec![key.clone()], vec![bad_sha])),
    ));

    let mut bad_sig = pkg.clone();
    bad_sig.signature_ed25519 = "beef".to_string();
    cases.push((
        "bad-sig",
        index_json(&index_for("community", &base, vec![key.clone()], vec![bad_sig])),
    ));

    let mut sig_without_key = pkg.clone();
    sig_without_key.key_id = String::new();
    cases.push((
        "sig-no-key",
        index_json(&index_for(
            "community",
            &base,
            vec![key.clone()],
            vec![sig_without_key],
        )),
    ));

    let mut bad_id = pkg.clone();
    bad_id.id = "Not A Slug!".to_string();
    cases.push((
        "bad-id",
        index_json(&index_for("community", &base, vec![key.clone()], vec![bad_id])),
    ));

    let mut empty_name = pkg.clone();
    empty_name.name = "  ".to_string();
    cases.push((
        "empty-name",
        index_json(&index_for("community", &base, vec![key.clone()], vec![empty_name])),
    ));

    let mut bad_url = pkg.clone();
    bad_url.download_url = "https://example.invalid/../pkg.zip".to_string();
    cases.push((
        "bad-url",
        index_json(&index_for("community", &base, vec![key.clone()], vec![bad_url])),
    ));

    let empty_registry_id = index_for("  ", &base, vec![key.clone()], vec![pkg.clone()]);
    cases.push(("empty-registry-id", index_json(&empty_registry_id)));

    let no_base = index_for("community", "ftp://example.invalid", vec![key.clone()], vec![pkg.clone()]);
    cases.push(("bad-base", index_json(&no_base)));

    let client = StaticRegistryClient::new(server.url("/index.json")).with_transport(transport());
    for (name, body) in cases {
        server.set_route("/index.json", body, None);
        let err = client
            .fetch_index_with_meta()
            .await
            .expect_err(&format!("index case '{name}' must be rejected"));
        assert!(
            matches!(err, AssetsError::Registry(_)),
            "index case '{name}' returned wrong error: {err:?}"
        );
    }

    // The original valid index still loads.
    let valid = index_for("community", &base, vec![key], vec![pkg]);
    server.set_route("/index.json", index_json(&valid), None);
    let fetched = client.fetch_index_with_meta().await.expect("valid index");
    assert_eq!(fetched.index.packages.len(), 1);
}

// ---------------------------------------------------------------------------
// Private registries + auth.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_org_registry_requires_https_and_sends_redacted_bearer() {
    let server = TestServer::start().await;
    let zip_bytes = make_zip(&[("secret.txt", b"org-only")]);
    let fixture = signed_fixture(
        "acme-org",
        &server.url("/org"),
        "internal-theme",
        "acme-key",
        zip_bytes.clone(),
    );
    let token = "s3cr3t-org-token-value";
    let expected_auth = format!("Bearer {token}");
    server.set_route_full(
        "/org/index.json",
        fixture.index_bytes.clone(),
        Some("\"org-1\""),
        200,
        Some(&expected_auth),
    );
    server.set_route_full(
        "/org/pkg.zip",
        zip_bytes.clone(),
        None,
        200,
        Some(&expected_auth),
    );

    // HTTPS is enforced for private org registries before any network call.
    let strict = StaticRegistryClient::private_org("acme-org", server.url("/org/index.json"), token);
    assert!(strict.require_https());
    assert_eq!(strict.kind(), RegistryKind::PrivateOrg);
    assert_eq!(strict.registry_id(), "acme-org");
    let err = strict.fetch_index_with_meta().await.expect_err("http refused");
    assert!(matches!(err, AssetsError::Registry(_)), "{err:?}");
    assert!(server.requests().is_empty(), "no request may be sent over http");

    // Debug output and RegistryAuth Debug never leak the token.
    let debug = format!("{strict:?}");
    assert!(!debug.contains(token), "token leaked in Debug: {debug}");
    assert!(debug.contains("redacted"), "{debug}");
    assert_eq!(
        format!("{:?}", RegistryAuth::Bearer(token.to_string())),
        "Bearer(<redacted>)"
    );
    assert_eq!(format!("{:?}", RegistryAuth::None), "None");

    // Explicit local-dev override allows plain HTTP against the local test server.
    let local = StaticRegistryClient::private_org("acme-org", server.url("/org/index.json"), token)
        .allow_insecure_http_for_local_dev()
        .with_transport(transport());
    assert!(!local.require_https());
    let fetched = local.fetch_index_with_meta().await.expect("org index");
    assert_eq!(fetched.index.registry_id, "acme-org");
    let verified = local
        .download_verified_checked(&fixture.package)
        .await
        .expect("org package");
    assert!(verified.signature_verified);
    assert_eq!(verified.bytes, zip_bytes);
    for request in server.requests() {
        assert_eq!(
            request.headers.get("authorization").map(String::as_str),
            Some(expected_auth.as_str()),
            "authorization header missing on {}",
            request.path
        );
    }

    // Wrong token -> HTTP 401 -> Registry error.
    let wrong = StaticRegistryClient::private_org("acme-org", server.url("/org/index.json"), "wrong")
        .allow_insecure_http_for_local_dev()
        .with_transport(transport());
    assert!(matches!(
        wrong.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));

    // Empty bearer token is rejected before the request.
    let empty = StaticRegistryClient::private_org("acme-org", server.url("/org/index.json"), "   ")
        .allow_insecure_http_for_local_dev()
        .with_transport(transport());
    assert!(matches!(
        empty.fetch_index_with_meta().await,
        Err(AssetsError::Registry(_))
    ));

    // A private-org index that points download_url at a foreign origin must not
    // receive the bearer token (or any request at all).
    let foreign = TestServer::start().await;
    let foreign_zip = make_zip(&[("stolen.txt", b"exfiltrated")]);
    let evil_fixture = signed_fixture(
        "acme-org",
        &server.url("/org"),
        "evil-pkg",
        "acme-key",
        foreign_zip.clone(),
    );
    let mut evil_index: RegistryIndex = serde_json::from_slice(&evil_fixture.index_bytes).unwrap();
    let mut evil_pkg = evil_fixture.package.clone();
    evil_pkg.download_url = foreign.url("/stolen.zip");
    evil_index.packages = vec![evil_pkg.clone()];
    server.set_route_full(
        "/org/evil-index.json",
        index_json(&evil_index),
        None,
        200,
        Some(&expected_auth),
    );
    foreign.set_route("/stolen.zip", foreign_zip.clone(), None);
    let evil_client =
        StaticRegistryClient::private_org("acme-org", server.url("/org/evil-index.json"), token)
            .allow_insecure_http_for_local_dev()
            .with_transport(transport());
    let err = evil_client
        .download_verified_checked(&evil_pkg)
        .await
        .expect_err("cross-origin download must be refused");
    assert!(matches!(err, AssetsError::Registry(_)), "{err:?}");
    assert!(
        foreign.requests().is_empty(),
        "bearer-authenticated client must not contact a foreign origin"
    );

    // A relative download_url whose index base_url points at a foreign origin is
    // refused for the same reason.
    let mut relative_evil_index: RegistryIndex =
        serde_json::from_slice(&evil_fixture.index_bytes).unwrap();
    relative_evil_index.base_url = foreign.url("/org");
    server.set_route_full(
        "/org/relative-evil-index.json",
        index_json(&relative_evil_index),
        None,
        200,
        Some(&expected_auth),
    );
    foreign.set_route("/org/pkg.zip", foreign_zip.clone(), None);
    let relative_client = StaticRegistryClient::private_org(
        "acme-org",
        server.url("/org/relative-evil-index.json"),
        token,
    )
    .allow_insecure_http_for_local_dev()
    .with_transport(transport());
    let err = relative_client
        .download_verified_checked(&evil_fixture.package)
        .await
        .expect_err("foreign base_url must be refused");
    assert!(matches!(err, AssetsError::Registry(_)), "{err:?}");
    assert!(foreign.requests().is_empty());

    // Public registries carry no credentials, so absolute CDN download URLs stay allowed.
    let public_zip = make_zip(&[("cdn.txt", b"public")]);
    let public_fixture = signed_fixture("community", &server.url("/pub"), "cdn-pkg", "k1", public_zip.clone());
    let mut public_index: RegistryIndex = serde_json::from_slice(&public_fixture.index_bytes).unwrap();
    let mut public_pkg = public_fixture.package.clone();
    public_pkg.download_url = foreign.url("/cdn/pkg.zip");
    public_index.packages = vec![public_pkg.clone()];
    server.set_route("/pub/index.json", index_json(&public_index), None);
    foreign.set_route("/cdn/pkg.zip", public_zip.clone(), None);
    let public_client = StaticRegistryClient::new(server.url("/pub/index.json"))
        .with_transport(transport());
    let verified = public_client
        .download_verified_checked(&public_pkg)
        .await
        .expect("public CDN download");
    assert_eq!(verified.bytes, public_zip);
    assert!(foreign
        .requests_for("/cdn/pkg.zip")
        .iter()
        .all(|r| !r.headers.contains_key("authorization")));
}

// ---------------------------------------------------------------------------
// Safe ZIP extraction.
// ---------------------------------------------------------------------------

fn try_extract(bytes: &[u8], limits: &ArchiveLimits) -> (Result<uiflow_assets::ExtractionReport, AssetsError>, PathBuf) {
    let dest = temp_dir("extract");
    let dest = dest.join("out");
    let result = extract_zip(bytes, &dest, limits);
    (result, dest)
}

#[test]
fn extract_zip_accepts_valid_archives_and_reports_entries() {
    let zip = make_zip(&[
        ("theme.v1.json", b"{}"),
        ("avatars/sakura/sheet.png", b"png-bytes"),
    ]);
    let dest = temp_dir("extract-ok").join("nested/out");
    let report = extract_zip(&zip, &dest, &ArchiveLimits::standard()).expect("valid zip");
    assert_eq!(report.files, 2);
    assert_eq!(report.directories, 0);
    assert_eq!(report.total_bytes, 2 + 9);
    assert_eq!(report.entries.len(), 2);
    let paths: Vec<&str> = report.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["theme.v1.json", "avatars/sakura/sheet.png"]);
    assert_eq!(std::fs::read(dest.join("theme.v1.json")).unwrap(), b"{}");
    assert_eq!(
        std::fs::read(dest.join("avatars/sakura/sheet.png")).unwrap(),
        b"png-bytes"
    );

    // A second extraction into the now non-empty destination is refused.
    let err = extract_zip(&zip, &dest, &ArchiveLimits::standard()).expect_err("non-empty dest");
    assert!(matches!(err, AssetsError::Archive { .. }), "{err:?}");

    // A destination that already exists but is empty is accepted.
    let empty_dest = temp_dir("extract-empty-dest");
    extract_zip(&zip, &empty_dest, &ArchiveLimits::standard()).expect("empty existing dest");
    let _ = std::fs::remove_dir_all(&empty_dest);

    // A destination that is a regular file is refused.
    let file_dest = temp_dir("extract-file-dest").join("file");
    std::fs::write(&file_dest, b"x").unwrap();
    assert!(extract_zip(&zip, &file_dest, &ArchiveLimits::standard()).is_err());
    let _ = std::fs::remove_dir_all(file_dest.parent().unwrap());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap().parent().unwrap());

    // Directory entries are supported.
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default();
        writer.add_directory("assets/", options).unwrap();
        writer.start_file("assets/idle.png", options).unwrap();
        writer.write_all(b"img").unwrap();
        writer.finish().unwrap();
    }
    let with_dir = cursor.into_inner();
    let (result, dest) = try_extract(&with_dir, &ArchiveLimits::standard());
    let report = result.expect("dir entry zip");
    assert_eq!(report.files, 1);
    assert_eq!(report.directories, 1);
    assert!(dest.join("assets/idle.png").is_file());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Empty input and empty archive.
    assert!(matches!(
        try_extract(b"", &ArchiveLimits::standard()).0,
        Err(AssetsError::Archive { .. })
    ));
    let empty_zip = make_zip(&[]);
    assert!(try_extract(&empty_zip, &ArchiveLimits::standard()).0.is_err());
}

#[test]
fn extract_zip_rejects_zip_slip_symlinks_and_forbidden_extensions() {
    let dest = temp_dir("extract-malicious");
    let dest = dest.join("out");
    let limits = ArchiveLimits::standard();

    // Zip-slip and unsafe paths.
    for bad_name in [
        "../evil.txt",
        "..\\evil.txt",
        "a/../../evil.txt",
        "/etc/evil.txt",
        "\\evil.txt",
        "C:/evil.txt",
        "C:evil.txt",
        "a\\b.txt",
        "normal/../../../escape.png",
        "./dot.txt",
        "a//b.txt",
        "con.txt",
        "trailing. ",
    ] {
        let zip = make_zip(&[(bad_name, b"evil")]);
        let err = extract_zip(&zip, &dest, &limits)
            .expect_err(&format!("path '{bad_name}' must be rejected"));
        assert!(
            matches!(err, AssetsError::UnsafePath(_)),
            "path '{bad_name}' returned {err:?}"
        );
        assert!(!dest.exists(), "rejected archive must not create the destination");
    }
    // Nothing escaped next to the destination.
    assert!(!dest.parent().unwrap().join("evil.txt").exists());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Limit constants match the contract.
    assert_eq!(MAX_ARCHIVE_ENTRIES, 512);
    assert!(FORBIDDEN_EXTENSIONS.len() >= 10);
    for required in ["sh", "ps1", "bat", "exe", "dll", "so", "dylib", "js", "py", "wasm"] {
        assert!(
            FORBIDDEN_EXTENSIONS.contains(&required),
            "missing forbidden extension '{required}'"
        );
    }
}

fn mark_zip_entries_encrypted(mut zip: Vec<u8>) -> Vec<u8> {
    let mut i = 0usize;
    while i + 10 <= zip.len() {
        if &zip[i..i + 4] == b"PK\x03\x04" {
            zip[i + 6] |= 1;
        } else if &zip[i..i + 4] == b"PK\x01\x02" {
            zip[i + 8] |= 1;
        }
        i += 1;
    }
    zip
}

#[test]
fn extract_zip_rejects_symlinks_forbidden_extensions_and_duplicates() {
    let limits = ArchiveLimits::standard();

    // Symlink entry.
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default();
        writer.add_symlink("link.txt", "/etc/passwd", options).unwrap();
        writer.finish().unwrap();
    }
    let symlink_zip = cursor.into_inner();
    let (result, dest) = try_extract(&symlink_zip, &limits);
    let err = result.expect_err("symlink must be rejected");
    assert!(matches!(err, AssetsError::ForbiddenFile { .. }), "{err:?}");
    assert!(!dest.exists());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Forbidden executable/script extensions (case-insensitive, nested too).
    for ext in FORBIDDEN_EXTENSIONS {
        for name in [
            format!("payload.{ext}"),
            format!("payload.{}", ext.to_ascii_uppercase()),
            format!("nested/dir/run.{ext}"),
        ] {
            let zip = make_zip(&[(name.as_str(), b"echo hi")]);
            let (result, dest) = try_extract(&zip, &limits);
            let err = result.expect_err(&format!("'{name}' must be rejected"));
            assert!(
                matches!(err, AssetsError::ForbiddenFile { .. }),
                "'{name}' returned {err:?}"
            );
            assert!(!dest.exists());
        }
    }
    // Trailing-dot obfuscation is still caught.
    let trick_zip = make_zip(&[("install.sh.", b"echo hi")]);
    let (result, _) = try_extract(&trick_zip, &limits);
    assert!(matches!(
        result,
        Err(AssetsError::ForbiddenFile { .. } | AssetsError::UnsafePath(_))
    ));

    // Extension helper behaves on ordinary files and lookalikes.
    assert!(has_forbidden_extension("a/b/run.SH"));
    assert!(has_forbidden_extension("x.py."));
    assert!(!has_forbidden_extension("theme.v1.json"));
    assert!(!has_forbidden_extension("sheet.png"));
    assert!(!has_forbidden_extension("a.js.txt"));
    assert!(!has_forbidden_extension("README"));

    // Duplicate entries (case-insensitive).
    let dup_zip = make_zip(&[("a.txt", b"one"), ("A.txt", b"two")]);
    let (result, dest) = try_extract(&dup_zip, &limits);
    let err = result.expect_err("duplicate must be rejected");
    assert!(matches!(err, AssetsError::Archive { .. }), "{err:?}");
    assert!(!dest.exists());

    // File / directory nesting conflicts.
    let conflict_zip = make_zip(&[("assets", b"i am a file"), ("assets/idle.png", b"img")]);
    let (result, _) = try_extract(&conflict_zip, &limits);
    assert!(matches!(result, Err(AssetsError::Archive { .. })));

    // Encrypted entries.
    let encrypted = mark_zip_entries_encrypted(make_zip(&[("secret.txt", b"hidden")]));
    let (result, _) = try_extract(&encrypted, &limits);
    let err = result.expect_err("encrypted entry must be rejected");
    assert!(
        matches!(err, AssetsError::ForbiddenFile { .. } | AssetsError::Archive { .. }),
        "{err:?}"
    );

    // Garbage and truncated archives.
    let (result, _) = try_extract(b"PK\x03\x04 not really a zip", &limits);
    assert!(matches!(result, Err(AssetsError::Archive { .. })));
    let good = make_zip(&[("a.txt", b"aaaa")]);
    let (result, _) = try_extract(&good[..good.len() / 2], &limits);
    assert!(result.is_err());
}

#[test]
fn extract_zip_rejects_shebang_exec_bits_and_extra_script_formats() {
    let limits = ArchiveLimits::standard();

    // Extensionless script with a shebang.
    let zip = make_zip(&[("tools/helper", b"#!/bin/sh\necho pwn\n")]);
    let (result, dest) = try_extract(&zip, &limits);
    let err = result.expect_err("shebang script must be rejected");
    assert!(matches!(err, AssetsError::ForbiddenFile { .. }), "{err:?}");
    assert!(!dest.exists());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Versioned shared object and newly covered script/binary formats.
    for name in [
        "libevil.so.1",
        "libevil.so.1.2",
        "payload.mjs",
        "payload.cjs",
        "payload.lua",
        "payload.pl",
        "payload.pm",
        "payload.rb",
        "payload.php",
        "payload.psm1",
        "payload.desktop",
        "payload.AppImage",
        "payload.reg",
        "payload.hta",
    ] {
        let zip = make_zip(&[(name, b"payload")]);
        let (result, dest) = try_extract(&zip, &limits);
        let err = result.expect_err(&format!("'{name}' must be rejected"));
        assert!(
            matches!(err, AssetsError::ForbiddenFile { .. }),
            "'{name}' returned {err:?}"
        );
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(dest.parent().unwrap());
    }
    assert!(has_forbidden_extension("libevil.so.3.4"));
    assert!(has_forbidden_extension("run.LUA"));
    assert!(!has_forbidden_extension("libfoo.so.txt"));
    assert!(!has_forbidden_extension("notes.so.1.txt"));

    // A regular file that carries executable permission bits.
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o755);
        writer.start_file("assets/pic.png", options).unwrap();
        writer.write_all(b"not really a png").unwrap();
        writer.finish().unwrap();
    }
    let zip = cursor.into_inner();
    let (result, dest) = try_extract(&zip, &limits);
    let err = result.expect_err("executable permissions must be rejected");
    assert!(matches!(err, AssetsError::ForbiddenFile { .. }), "{err:?}");
    assert!(!dest.exists());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // External attributes that carry only 0o755 (no S_IFREG type bits) are also rejected.
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o755);
        writer.start_file("assets/tool", options).unwrap();
        writer.write_all(b"data").unwrap();
        writer.finish().unwrap();
    }
    let mut zip = cursor.into_inner();
    let mut patched = false;
    let mut i = 0;
    while i + 42 <= zip.len() {
        if &zip[i..i + 4] == b"PK\x01\x02" {
            // Force Unix as "version made by" system and set external attrs to 0o755 only.
            zip[i + 5] = 3;
            zip[i + 38..i + 42].copy_from_slice(&(0o755u32 << 16).to_le_bytes());
            patched = true;
        }
        i += 1;
    }
    assert!(patched, "central directory header not found");
    let (result, dest) = try_extract(&zip, &limits);
    let err = result.expect_err("executable external attributes must be rejected");
    assert!(matches!(err, AssetsError::ForbiddenFile { .. }), "{err:?}");
    assert!(!dest.exists());
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Extensionless executable binaries are rejected by magic bytes.
    for (name, bytes) in [
        ("tools/native", &b"\x7fELF\x02\x01\x01"[..]),
        ("tools/pe", &b"MZ\x90\x00"[..]),
        ("tools/wasm", &b"\0asm\x01\x00\x00\x00"[..]),
        ("tools/macho", &b"\xcf\xfa\xed\xfe\x00\x00\x00\x00"[..]),
    ] {
        let zip = make_zip(&[(name, bytes)]);
        let (result, dest) = try_extract(&zip, &limits);
        let err = result.expect_err(&format!("'{name}' must be rejected"));
        assert!(
            matches!(err, AssetsError::ForbiddenFile { .. }),
            "'{name}' returned {err:?}"
        );
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(dest.parent().unwrap());
    }
}

#[test]
fn extract_zip_enforces_archive_limits() {
    let three_files = make_zip(&[("a.txt", b"aaaa"), ("b.txt", b"bbbb"), ("c.txt", b"cccc")]);

    let (result, _) = try_extract(
        &three_files,
        &ArchiveLimits {
            max_entries: 2,
            ..ArchiveLimits::standard()
        },
    );
    assert!(matches!(result, Err(AssetsError::LimitExceeded(_))));

    let (result, _) = try_extract(
        &three_files,
        &ArchiveLimits {
            max_entry_bytes: 3,
            ..ArchiveLimits::standard()
        },
    );
    assert!(matches!(result, Err(AssetsError::LimitExceeded(_))));

    let (result, _) = try_extract(
        &three_files,
        &ArchiveLimits {
            max_total_uncompressed_bytes: 11,
            ..ArchiveLimits::standard()
        },
    );
    assert!(matches!(result, Err(AssetsError::LimitExceeded(_))));

    let (result, _) = try_extract(
        &three_files,
        &ArchiveLimits {
            max_archive_bytes: 10,
            ..ArchiveLimits::standard()
        },
    );
    assert!(matches!(result, Err(AssetsError::LimitExceeded(_))));

    // Exactly at the limits succeeds.
    let dest = temp_dir("extract-limits").join("out");
    let limits = ArchiveLimits {
        max_entries: 3,
        max_entry_bytes: 4,
        max_total_uncompressed_bytes: 12,
        max_archive_bytes: three_files.len() as u64,
    };
    let report = extract_zip(&three_files, &dest, &limits).expect("exact limits pass");
    assert_eq!(report.files, 3);
    assert_eq!(report.total_bytes, 12);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_and_extract_installs_a_verified_starter_pack() {
    let server = TestServer::start().await;
    let zip_bytes = pack_zip("minimal-ink");
    let fixture = signed_fixture(
        "community",
        &server.url("/packages"),
        "minimal-ink",
        "community-key",
        zip_bytes.clone(),
    );
    server.set_route("/index.json", fixture.index_bytes.clone(), Some("\"packs-1\""));
    server.set_route("/packages/pkg.zip", zip_bytes.clone(), None);
    let client = StaticRegistryClient::new(server.url("/index.json")).with_transport(transport());

    let dest = temp_dir("install-pack").join("minimal-ink");
    let report = client
        .download_and_extract(&fixture.package, &dest)
        .await
        .expect("verified install");
    assert_eq!(report.files, 4);
    assert!(dest.join("theme.v1.json").is_file());
    assert!(dest.join("workflow.v1.json").is_file());
    assert!(dest.join("avatar.v1.json").is_file());
    assert!(dest.join("avatars/ink/pulse.json").is_file());

    // The extracted directory is a fully valid starter pack identical to the bundled one.
    let installed = uiflow_assets::StarterPack::load_dir(&dest).expect("installed pack loads");
    assert_eq!(installed.id, "minimal-ink");
    let bundled = uiflow_assets::StarterPack::load_dir(
        &uiflow_assets::bundled_packs_dir().join("minimal-ink"),
    )
    .expect("bundled pack loads");
    assert_eq!(installed.theme, bundled.theme);
    assert_eq!(installed.avatar, bundled.avatar);
    assert_eq!(installed.workflow, bundled.workflow);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Tampered payload of the same length: SHA-256 verification fails before extraction,
    // so the destination stays absent.
    let mut tampered_zip = zip_bytes.clone();
    let middle = tampered_zip.len() / 2;
    tampered_zip[middle] ^= 0xFF;
    server.set_route("/packages/pkg.zip", tampered_zip, None);
    let rejected = temp_dir("install-rejected").join("out");
    let err = client
        .download_and_extract(&fixture.package, &rejected)
        .await
        .expect_err("tampered payload must not extract");
    assert!(matches!(err, AssetsError::DigestMismatch { .. }), "{err:?}");
    assert!(!rejected.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registry_hub_merges_community_and_private_registries() {
    let server = TestServer::start().await;

    // Public community registry.
    let community_zip = make_zip(&[("theme.v1.json", b"{}")]);
    let community_fixture = signed_fixture(
        "community",
        &server.url("/community"),
        "sakura-codex",
        "community-key",
        community_zip.clone(),
    );
    server.set_route(
        "/community/index.json",
        community_fixture.index_bytes.clone(),
        Some("\"community-1\""),
    );
    server.set_route("/community/pkg.zip", community_zip.clone(), None);

    // Private org registry behind a bearer token.
    let org_zip = make_zip(&[("internal-theme/theme.v1.json", b"{\"org\":true}")]);
    let org_fixture = signed_fixture(
        "acme-org",
        &server.url("/acme"),
        "internal-theme",
        "acme-key",
        org_zip.clone(),
    );
    let org_auth = "Bearer org-token-123";
    server.set_route_full(
        "/acme/index.json",
        org_fixture.index_bytes.clone(),
        Some("\"acme-1\""),
        200,
        Some(org_auth),
    );
    server.set_route_full(
        "/acme/pkg.zip",
        org_zip.clone(),
        None,
        200,
        Some(org_auth),
    );

    let mut hub = RegistryHub::public_community(server.url("/community/index.json"));
    assert_eq!(hub.len(), 1);
    assert!(!hub.is_empty());
    let org_client = StaticRegistryClient::private_org(
        "acme-org",
        server.url("/acme/index.json"),
        "org-token-123",
    )
    .allow_insecure_http_for_local_dev()
    .with_transport(transport());
    hub.register(org_client).expect("register org");
    assert_eq!(hub.len(), 2);
    assert_eq!(hub.get("acme-org").map(|c| c.kind()), Some(RegistryKind::PrivateOrg));
    assert_eq!(hub.get("community").map(|c| c.kind()), Some(RegistryKind::Community));
    assert!(hub.get("missing").is_none());
    let names: Vec<&str> = hub.registries().iter().map(|c| c.registry_id()).collect();
    assert_eq!(names, vec!["community", "acme-org"]);

    // Duplicate registry ids are rejected (register and add_private_org).
    assert!(matches!(
        hub.register(StaticRegistryClient::community(
            "community",
            server.url("/community/index.json")
        )),
        Err(AssetsError::Duplicate(_))
    ));
    assert!(matches!(
        hub.add_private_org("acme-org", "https://example.invalid/index.json", "t"),
        Err(AssetsError::Duplicate(_))
    ));

    // Fetch all registries concurrently; order matches registration order.
    let snapshots = hub.fetch_all().await.expect("fetch all");
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[0].registry_id, "community");
    assert_eq!(snapshots[0].registry_kind, RegistryKind::Community);
    assert!(!snapshots[0].not_modified);
    assert_eq!(snapshots[0].etag.as_deref(), Some("\"community-1\""));
    assert_eq!(snapshots[1].registry_id, "acme-org");
    assert_eq!(snapshots[1].registry_kind, RegistryKind::PrivateOrg);
    assert_eq!(snapshots[1].index.packages[0].id, "internal-theme");

    // Second fetch: both clients hit their ETag cache and are told 304.
    let cached = hub.fetch_all().await.expect("fetch all cached");
    assert!(cached[0].not_modified);
    assert!(cached[1].not_modified);
    assert_eq!(cached[0].index, snapshots[0].index);

    // Search spans both registries.
    let all_hits = hub.search("").await.expect("search all");
    assert_eq!(all_hits.len(), 2);
    assert_eq!(all_hits[0].package.id, "sakura-codex");
    assert_eq!(all_hits[0].registry_id, "community");
    assert_eq!(all_hits[1].package.id, "internal-theme");
    assert_eq!(all_hits[1].registry_kind, RegistryKind::PrivateOrg);
    let sakura = hub.search("SAKURA").await.expect("search name");
    assert_eq!(sakura.len(), 1);
    assert_eq!(sakura[0].package.id, "sakura-codex");
    let tagged = hub.search("strawberry").await.expect("search tag");
    assert_eq!(tagged.len(), 2);
    let described = hub.search("test package internal").await.expect("search desc");
    assert_eq!(described.len(), 1);
    assert!(hub.search("no-such-thing").await.unwrap().is_empty());

    // Find by exact package id across registries.
    let found = hub.find_package("internal-theme").await.expect("find");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].registry_id, "acme-org");
    assert_eq!(found[0].package.version, "1.0.0");
    assert!(hub.find_package("unknown").await.unwrap().is_empty());

    // Download and install through the hub.
    let verified = hub
        .download_verified("community", &community_fixture.package)
        .await
        .expect("community download");
    assert_eq!(verified.bytes, community_zip);
    let dest = temp_dir("hub-install").join("internal-theme");
    let report = hub
        .install("acme-org", &org_fixture.package, &dest)
        .await
        .expect("org install");
    assert_eq!(report.files, 1);
    assert_eq!(
        std::fs::read(dest.join("internal-theme/theme.v1.json")).unwrap(),
        b"{\"org\":true}"
    );
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());

    // Org download requests carried the bearer token; community requests did not.
    assert!(server
        .requests_for("/acme/pkg.zip")
        .iter()
        .all(|r| r.headers.get("authorization").map(String::as_str) == Some(org_auth)));
    assert!(server
        .requests_for("/community/pkg.zip")
        .iter()
        .all(|r| !r.headers.contains_key("authorization")));

    // Unknown registry ids and HTTPS enforcement.
    assert!(matches!(
        hub.download_verified("missing", &community_fixture.package).await,
        Err(AssetsError::NotFound(_))
    ));
    let dest = temp_dir("hub-missing").join("out");
    assert!(matches!(
        hub.install("missing", &community_fixture.package, &dest).await,
        Err(AssetsError::NotFound(_))
    ));

    let mut strict_hub = RegistryHub::new();
    assert!(strict_hub.is_empty());
    assert!(strict_hub.fetch_all().await.unwrap().is_empty());
    assert!(strict_hub.search("").await.unwrap().is_empty());
    strict_hub
        .add_private_org("acme-strict", server.url("/acme/index.json"), "t")
        .expect("register strict org");
    assert!(matches!(
        strict_hub.fetch_all().await,
        Err(AssetsError::Registry(_))
    ));
}

#[derive(Debug, Default)]
struct FakeTransport {
    responses: StdMutex<HashMap<String, HttpResponse>>,
    seen: StdMutex<Vec<HttpRequest>>,
}

impl FakeTransport {
    fn insert(&self, url: &str, response: HttpResponse) {
        self.responses
            .lock()
            .unwrap()
            .insert(url.to_string(), response);
    }

    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }
}

impl HttpTransport for FakeTransport {
    fn get(&self, request: HttpRequest) -> BoxFuture<'_, AssetsResult<HttpResponse>> {
        self.seen.lock().unwrap().push(request.clone());
        let response = self.responses.lock().unwrap().get(&request.url).cloned();
        Box::pin(async move {
            response.ok_or_else(|| AssetsError::Http(format!("no fake route for {}", request.url)))
        })
    }
}

#[tokio::test]
async fn custom_transport_is_pluggable_and_etag_headers_flow_through() {
    let (sk, pk) = generate_ed25519_keypair();
    let payload = b"fake transport payload".to_vec();
    let pkg = package_for(
        "fake-pack",
        "1.0.0",
        "https://registry.example/packages/fake.zip",
        &payload,
        "k1",
        &sign_ed25519(&sk, &payload),
    );
    let index = index_for(
        "community",
        "https://registry.example",
        vec![signing_key("k1", &hex_encode(&pk), false)],
        vec![pkg.clone()],
    );
    let index_url = "https://registry.example/registry.v1.json";

    let fake = Arc::new(FakeTransport::default());
    let mut headers = BTreeMap::new();
    headers.insert("etag".to_string(), "\"fake-etag\"".to_string());
    fake.insert(
        index_url,
        HttpResponse {
            status: 200,
            headers,
            body: index_json(&index),
        },
    );
    fake.insert(
        "https://registry.example/packages/fake.zip",
        HttpResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: payload.clone(),
        },
    );

    let transport: Arc<dyn HttpTransport> = fake.clone();
    let client = StaticRegistryClient::new(index_url).with_transport(transport);
    let first = client.fetch_index_with_meta().await.expect("first");
    assert_eq!(first.etag.as_deref(), Some("\"fake-etag\""));
    let second = client.fetch_index_with_meta().await.expect("second");
    assert!(!second.not_modified, "fake transport returns 200 again");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2);
    assert!(!seen[0].headers.contains_key("if-none-match"));
    assert_eq!(
        seen[1].headers.get("if-none-match").map(String::as_str),
        Some("\"fake-etag\"")
    );
    assert_eq!(seen[1].url, index_url);

    let verified = client
        .download_verified_checked(&pkg)
        .await
        .expect("fake package");
    assert_eq!(verified.bytes, payload);
    assert!(verified.signature_verified);
    let seen = fake.seen();
    assert_eq!(seen.len(), 4);
    assert_eq!(seen[3].url, "https://registry.example/packages/fake.zip");

    // HTTP 304 from the fake transport uses the cached copy.
    fake.insert(
        index_url,
        HttpResponse {
            status: 304,
            headers: BTreeMap::new(),
            body: Vec::new(),
        },
    );
    let third = client.fetch_index_with_meta().await.expect("304");
    assert!(third.not_modified);
    assert_eq!(third.index, index);
}
