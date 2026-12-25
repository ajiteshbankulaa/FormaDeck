//! GitHub-hosted static registry client with ETag caching, multi-registry support,
//! and SHA-256 + optional Ed25519 verification before safe ZIP extraction.

pub mod archive;
pub mod cache;
pub mod http;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uiflow_core::{
    sha256_hex, verify_ed25519, BoxFuture, CoreError, CoreResult, RegistryClient, RegistryIndex,
    RegistryPackage, RegistrySigningKey,
};

use crate::error::{AssetsError, AssetsResult};
use crate::importers::media::MAX_PACK_BYTES;
use crate::validate::{is_hex_digest, is_valid_slug};

pub use archive::{
    extract_zip, has_forbidden_extension, ArchiveLimits, ExtractedEntry, ExtractionReport,
    FORBIDDEN_EXTENSIONS, MAX_ARCHIVE_ENTRIES,
};
pub use cache::{CachedIndex, FileIndexCache, IndexCache, MemoryIndexCache};
pub use http::{HttpRequest, HttpResponse, HttpTransport, UreqTransport};

/// Default public community registry index URL (GitHub-hosted static file).
pub const DEFAULT_COMMUNITY_INDEX_URL: &str =
    "https://raw.githubusercontent.com/ajiteshbankulaa/FormaDeck/main/registry/registry.v1.json";

/// Maximum accepted `registry.v1.json` body size (2 MiB).
pub const MAX_INDEX_BYTES: u64 = 2 * 1024 * 1024;

/// Whether a registry is the public community catalog or a private org catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegistryKind {
    Community,
    PrivateOrg,
}

/// Authentication for private org registries. The bearer token is redacted in `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub enum RegistryAuth {
    None,
    Bearer(String),
}

impl fmt::Debug for RegistryAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Bearer(_) => f.write_str("Bearer(<redacted>)"),
        }
    }
}

impl RegistryAuth {
    fn header_value(&self) -> AssetsResult<Option<String>> {
        match self {
            Self::None => Ok(None),
            Self::Bearer(token) => {
                let token = token.trim();
                if token.is_empty() {
                    return Err(AssetsError::Registry(
                        "private registry bearer token is empty".to_string(),
                    ));
                }
                Ok(Some(format!("Bearer {token}")))
            }
        }
    }
}

/// How strictly Ed25519 creator signatures are enforced. SHA-256 is always verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignatureRequirement {
    /// Every package must carry a valid Ed25519 signature from an active signing key.
    #[default]
    Required,
    /// Verify the Ed25519 signature when present; allow unsigned packages (SHA-256 still enforced).
    IfPresent,
}

/// Network, index, and archive limits for a registry client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryLimits {
    pub max_index_bytes: u64,
    pub max_package_bytes: u64,
    pub archive: ArchiveLimits,
}

impl Default for RegistryLimits {
    fn default() -> Self {
        Self {
            max_index_bytes: MAX_INDEX_BYTES,
            max_package_bytes: MAX_PACK_BYTES,
            archive: ArchiveLimits::default(),
        }
    }
}

/// Result of an ETag-aware index fetch.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexFetch {
    pub registry_id: String,
    pub index: RegistryIndex,
    pub etag: Option<String>,
    /// True when the server answered `304 Not Modified` and the cached index was reused.
    pub not_modified: bool,
    /// True when the returned index came from the cache (implies `not_modified`).
    pub from_cache: bool,
}

/// A package whose bytes passed size, SHA-256, and (when applicable) Ed25519 checks.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedPackage {
    pub package: RegistryPackage,
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub signature_verified: bool,
}

/// Registry client for GitHub-hosted static `registry.v1.json` indices.
pub struct StaticRegistryClient {
    /// Registry index URL.
    pub index_url: String,
    registry_id: String,
    kind: RegistryKind,
    auth: RegistryAuth,
    transport: Arc<dyn HttpTransport>,
    cache: Arc<dyn IndexCache>,
    pinned_keys: Vec<RegistrySigningKey>,
    signature_requirement: SignatureRequirement,
    limits: RegistryLimits,
    require_https: bool,
}

impl fmt::Debug for StaticRegistryClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StaticRegistryClient")
            .field("registry_id", &self.registry_id)
            .field("index_url", &self.index_url)
            .field("kind", &self.kind)
            .field("auth", &self.auth)
            .field("signature_requirement", &self.signature_requirement)
            .field("require_https", &self.require_https)
            .field("pinned_keys", &self.pinned_keys.len())
            .finish_non_exhaustive()
    }
}

impl StaticRegistryClient {
    /// Create a public community registry client with default transport and memory ETag cache.
    pub fn new(index_url: impl Into<String>) -> Self {
        Self::community("community", index_url)
    }

    /// Create a public community registry client with an explicit local registry id.
    pub fn community(registry_id: impl Into<String>, index_url: impl Into<String>) -> Self {
        Self {
            index_url: index_url.into(),
            registry_id: registry_id.into(),
            kind: RegistryKind::Community,
            auth: RegistryAuth::None,
            transport: Arc::new(UreqTransport::new()),
            cache: Arc::new(MemoryIndexCache::new()),
            pinned_keys: Vec::new(),
            signature_requirement: SignatureRequirement::Required,
            limits: RegistryLimits::default(),
            require_https: false,
        }
    }

    /// Create a private org registry client. Requires HTTPS and sends a bearer token.
    pub fn private_org(
        registry_id: impl Into<String>,
        index_url: impl Into<String>,
        token: impl Into<String>,
    ) -> Self {
        let mut client = Self::community(registry_id, index_url);
        client.kind = RegistryKind::PrivateOrg;
        client.auth = RegistryAuth::Bearer(token.into());
        client.require_https = true;
        client
    }

    /// Pin the Ed25519 keys trusted for this registry. When non-empty, index-supplied
    /// keys are ignored for package verification and only these keys are trusted.
    pub fn with_pinned_keys(mut self, keys: Vec<RegistrySigningKey>) -> Self {
        self.pinned_keys = keys;
        self
    }

    /// Choose whether creator signatures are required or verified only when present.
    pub fn with_signature_requirement(mut self, requirement: SignatureRequirement) -> Self {
        self.signature_requirement = requirement;
        self
    }

    /// Override size and archive limits.
    pub fn with_limits(mut self, limits: RegistryLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Use a custom ETag cache implementation.
    pub fn with_cache(mut self, cache: Arc<dyn IndexCache>) -> Self {
        self.cache = cache;
        self
    }

    /// Persist ETag cache entries under `dir`.
    pub fn with_file_cache(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cache = Arc::new(FileIndexCache::new(dir));
        self
    }

    /// Use a custom HTTP transport (tests, enterprise proxies, offline mirrors).
    pub fn with_transport(mut self, transport: Arc<dyn HttpTransport>) -> Self {
        self.transport = transport;
        self
    }

    /// Allow plain HTTP for a private org registry (local development and tests only).
    pub fn allow_insecure_http_for_local_dev(mut self) -> Self {
        self.require_https = false;
        self
    }

    pub fn registry_id(&self) -> &str {
        &self.registry_id
    }

    pub fn kind(&self) -> RegistryKind {
        self.kind
    }

    pub fn require_https(&self) -> bool {
        self.require_https
    }

    pub fn limits(&self) -> &RegistryLimits {
        &self.limits
    }

    fn cache_key(&self) -> String {
        format!("{}|{}", self.registry_id, self.index_url)
    }

    fn check_url(&self, url: &str) -> AssetsResult<()> {
        let https = url.starts_with("https://");
        let http = url.starts_with("http://");
        if self.require_https && !https {
            return Err(AssetsError::Registry(format!(
                "registry '{}' requires HTTPS; refused URL '{url}'",
                self.registry_id
            )));
        }
        if !https && !http {
            return Err(AssetsError::Registry(format!(
                "unsupported URL scheme in registry URL '{url}'"
            )));
        }
        Ok(())
    }

    /// Fetch the registry index, sending conditional headers and reusing the cached
    /// copy on HTTP 304.
    pub async fn fetch_index_with_meta(&self) -> AssetsResult<IndexFetch> {
        self.check_url(&self.index_url)?;
        let key = self.cache_key();
        let cached = self.cache.get(&key);

        let mut headers = BTreeMap::new();
        headers.insert("accept".to_string(), "application/json".to_string());
        if let Some(entry) = &cached {
            if let Some(etag) = &entry.etag {
                headers.insert("if-none-match".to_string(), etag.clone());
            }
            if let Some(last_modified) = &entry.last_modified {
                headers.insert("if-modified-since".to_string(), last_modified.clone());
            }
        }
        if let Some(auth) = self.auth.header_value()? {
            headers.insert("authorization".to_string(), auth);
        }

        let response = self
            .transport
            .get(HttpRequest {
                url: self.index_url.clone(),
                headers,
                max_body_bytes: self.limits.max_index_bytes,
            })
            .await?;

        tracing::debug!(
            registry = %self.registry_id,
            url = %self.index_url,
            status = response.status,
            "registry index response received"
        );
        if response.is_not_modified() {
            let Some(entry) = cached else {
                return Err(AssetsError::Registry(format!(
                    "registry '{}' answered HTTP 304 but no cached index exists",
                    self.registry_id
                )));
            };
            return Ok(IndexFetch {
                registry_id: self.registry_id.clone(),
                index: entry.index,
                etag: entry.etag,
                not_modified: true,
                from_cache: true,
            });
        }
        if !response.is_success() {
            return Err(AssetsError::Registry(format!(
                "registry '{}' index fetch failed with HTTP {} for {}",
                self.registry_id, response.status, self.index_url
            )));
        }
        if response.body.len() as u64 > self.limits.max_index_bytes {
            return Err(AssetsError::LimitExceeded(format!(
                "registry '{}' index is {} bytes, above the {} byte limit",
                self.registry_id,
                response.body.len(),
                self.limits.max_index_bytes
            )));
        }
        let index: RegistryIndex = serde_json::from_slice(&response.body).map_err(|e| {
            AssetsError::Registry(format!(
                "registry '{}' returned an invalid registry.v1.json: {e}",
                self.registry_id
            ))
        })?;
        validate_registry_index(&index, &self.limits)?;

        let etag = response.etag().map(str::to_string);
        let last_modified = response.header("last-modified").map(str::to_string);
        self.cache.put(
            &key,
            CachedIndex {
                etag: etag.clone(),
                last_modified,
                fetched_at_unix: cache::now_unix(),
                index: index.clone(),
            },
        );
        Ok(IndexFetch {
            registry_id: self.registry_id.clone(),
            index,
            etag,
            not_modified: false,
            from_cache: false,
        })
    }

    /// Download a package, verify its size, SHA-256 digest, and Ed25519 signature
    /// (when required or present), and return the verified bytes.
    pub async fn download_verified_checked(
        &self,
        package: &RegistryPackage,
    ) -> AssetsResult<VerifiedPackage> {
        if package.size_bytes > self.limits.max_package_bytes {
            return Err(AssetsError::LimitExceeded(format!(
                "package '{}' declares {} bytes, above the {} byte (15 MB) limit",
                package.id, package.size_bytes, self.limits.max_package_bytes
            )));
        }
        let fetched = self.fetch_index_with_meta().await?;
        let index = &fetched.index;
        let Some(listed) = index
            .packages
            .iter()
            .find(|p| p.id == package.id && p.version == package.version)
        else {
            return Err(AssetsError::Registry(format!(
                "package '{}' version '{}' is not listed in registry '{}'",
                package.id, package.version, index.registry_id
            )));
        };
        let consistent = listed.sha256 == package.sha256
            && listed.signature_ed25519 == package.signature_ed25519
            && listed.key_id == package.key_id
            && listed.size_bytes == package.size_bytes
            && listed.download_url == package.download_url;
        if !consistent {
            return Err(AssetsError::Registry(format!(
                "package '{}' metadata does not match the registry index entry",
                package.id
            )));
        }

        let url = resolve_url(&index.base_url, &listed.download_url)?;
        self.check_url(&url)?;
        // Credentials are only ever sent to the origin of the configured index URL.
        // A registry index that points its download_url at another host must not be
        // able to exfiltrate a private-org bearer token.
        if matches!(self.auth, RegistryAuth::Bearer(_)) && !same_origin(&self.index_url, &url) {
            return Err(AssetsError::Registry(format!(
                "registry '{}' refuses to send credentials to a different origin ('{url}')",
                self.registry_id
            )));
        }
        let mut headers = BTreeMap::new();
        if let Some(auth) = self.auth.header_value()? {
            headers.insert("authorization".to_string(), auth);
        }
        let response = self
            .transport
            .get(HttpRequest {
                url,
                headers,
                max_body_bytes: self.limits.max_package_bytes,
            })
            .await?;
        if !response.is_success() {
            return Err(AssetsError::Registry(format!(
                "download of package '{}' failed with HTTP {}",
                listed.id, response.status
            )));
        }
        let bytes = response.body;
        if bytes.len() as u64 > self.limits.max_package_bytes {
            return Err(AssetsError::LimitExceeded(format!(
                "package '{}' is {} bytes, above the {} byte (15 MB) limit",
                listed.id,
                bytes.len(),
                self.limits.max_package_bytes
            )));
        }
        if bytes.len() as u64 != listed.size_bytes {
            return Err(AssetsError::Registry(format!(
                "package '{}' size mismatch: declared {} bytes, downloaded {} bytes",
                listed.id,
                listed.size_bytes,
                bytes.len()
            )));
        }

        // 1. SHA-256 is always verified before anything else touches the bytes.
        let actual = sha256_hex(&bytes);
        if actual != listed.sha256 {
            return Err(AssetsError::DigestMismatch {
                expected: listed.sha256.clone(),
                actual,
            });
        }

        // 2. Ed25519 creator signature: required or verified when present.
        let signature = listed.signature_ed25519.trim();
        let signature_verified = if signature.is_empty() {
            if self.signature_requirement == SignatureRequirement::Required {
                return Err(AssetsError::Signature(format!(
                    "package '{}' has no Ed25519 creator signature but signatures are required",
                    listed.id
                )));
            }
            false
        } else {
            if !is_hex_digest(signature, 128) {
                return Err(AssetsError::Signature(format!(
                    "package '{}' signature must be 128 lowercase hex characters",
                    listed.id
                )));
            }
            let key_id = listed.key_id.trim();
            if key_id.is_empty() {
                return Err(AssetsError::Signature(format!(
                    "package '{}' declares a signature but no key_id",
                    listed.id
                )));
            }
            let key = if self.pinned_keys.is_empty() {
                index.find_key(key_id)
            } else {
                self.pinned_keys
                    .iter()
                    .find(|key| key.key_id == key_id && !key.revoked)
            };
            let Some(key) = key else {
                return Err(AssetsError::Signature(format!(
                    "signing key '{}' for package '{}' is missing or revoked",
                    key_id, listed.id
                )));
            };
            verify_ed25519(&key.public_key_hex, &bytes, signature).map_err(|e| {
                AssetsError::Signature(format!(
                    "Ed25519 verification failed for package '{}': {e}",
                    listed.id
                ))
            })?;
            true
        };

        tracing::debug!(
            registry = %self.registry_id,
            package = %listed.id,
            version = %listed.version,
            signature_verified,
            "registry package verified"
        );
        Ok(VerifiedPackage {
            package: listed.clone(),
            bytes,
            sha256: actual,
            signature_verified,
        })
    }

    /// Download and verify a package, then safely extract it into `dest_dir`.
    pub async fn download_and_extract(
        &self,
        package: &RegistryPackage,
        dest_dir: &Path,
    ) -> AssetsResult<ExtractionReport> {
        let verified = self.download_verified_checked(package).await?;
        extract_zip(&verified.bytes, dest_dir, &self.limits.archive)
    }
}

impl RegistryClient for StaticRegistryClient {
    fn fetch_index(&self) -> BoxFuture<'_, CoreResult<RegistryIndex>> {
        Box::pin(async move { Ok(self.fetch_index_with_meta().await?.index) })
    }

    fn download_verified(&self, package: &RegistryPackage) -> BoxFuture<'_, CoreResult<Vec<u8>>> {
        // The trait ties the returned future to `&self`, so clone the small package
        // metadata before borrowing it inside the async block.
        let package = package.clone();
        Box::pin(async move {
            let verified = self
                .download_verified_checked(&package)
                .await
                .map_err(CoreError::from)?;
            Ok(verified.bytes)
        })
    }
}

fn registry_error(message: impl Into<String>) -> AssetsError {
    AssetsError::Registry(message.into())
}

/// Extract the lowercase `scheme://authority` origin of an http(s) URL.
fn origin_of(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    Some((scheme.to_ascii_lowercase(), authority.to_ascii_lowercase()))
}

/// True when both URLs share the same scheme, host, and port.
fn same_origin(a: &str, b: &str) -> bool {
    match (origin_of(a), origin_of(b)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// True when a URL path segment is a dot-segment or hides slashes/backslashes
/// behind percent-encoding (case-insensitive, for example `%2E%2E`, `.%2e`, `..%2f`).
fn segment_is_unsafe_dot(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    if lower == "." || lower == ".." || lower.contains("%2f") || lower.contains("%5c") {
        return true;
    }
    let decoded = lower.replace("%2e", ".");
    decoded == "." || decoded == ".."
}

/// Resolve an absolute or index-relative download URL against `base_url`.
pub(crate) fn resolve_url(base_url: &str, candidate: &str) -> AssetsResult<String> {
    let candidate = candidate.trim();
    if candidate.is_empty() {
        return Err(registry_error("download URL is empty"));
    }
    if candidate.contains('\\')
        || candidate.chars().any(char::is_control)
        || candidate.split('/').any(segment_is_unsafe_dot)
    {
        return Err(registry_error(format!(
            "unsafe download URL '{candidate}'"
        )));
    }
    if candidate.starts_with("https://") || candidate.starts_with("http://") {
        return Ok(candidate.to_string());
    }
    if candidate.contains("://") || candidate.starts_with("//") {
        return Err(registry_error(format!(
            "unsupported URL '{candidate}'"
        )));
    }
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(registry_error("registry base_url is empty"));
    }
    if candidate.starts_with('/') {
        Ok(format!("{base}{candidate}"))
    } else {
        if candidate.split('/').any(|part| part.is_empty()) {
            return Err(registry_error(format!(
                "unsafe relative URL '{candidate}'"
            )));
        }
        Ok(format!("{base}/{candidate}"))
    }
}

fn validate_registry_index(index: &RegistryIndex, limits: &RegistryLimits) -> AssetsResult<()> {
    index.validate().map_err(|e| registry_error(e.to_string()))?;
    if index.registry_id.trim().is_empty()
        || index.name.trim().is_empty()
        || index.base_url.trim().is_empty()
        || index.updated_at.trim().is_empty()
    {
        return Err(registry_error(
            "registry index registry_id, name, base_url, and updated_at must be non-empty",
        ));
    }
    let mut key_ids = std::collections::BTreeSet::new();
    for key in &index.signing_keys {
        if key.key_id.trim().is_empty() {
            return Err(registry_error("registry signing key_id must be non-empty"));
        }
        if !is_hex_digest(&key.public_key_hex, 64) {
            return Err(registry_error(format!(
                "signing key '{}' public_key_hex must be 64 lowercase hex characters",
                key.key_id
            )));
        }
        if !key_ids.insert(key.key_id.as_str()) {
            return Err(registry_error(format!(
                "duplicate signing key_id '{}' in registry index",
                key.key_id
            )));
        }
    }
    let base = index.base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err(registry_error(format!(
            "registry base_url '{base}' must be an http(s) URL"
        )));
    }
    for pkg in &index.packages {
        if !is_valid_slug(&pkg.id) {
            return Err(registry_error(format!(
                "package id '{}' is not a valid slug",
                pkg.id
            )));
        }
        if pkg.name.trim().is_empty()
            || pkg.version.trim().is_empty()
            || pkg.author.trim().is_empty()
            || pkg.license.trim().is_empty()
            || pkg.min_app_version.trim().is_empty()
        {
            return Err(registry_error(format!(
                "package '{}' is missing required metadata",
                pkg.id
            )));
        }
        if !is_hex_digest(&pkg.sha256, 64) {
            return Err(registry_error(format!(
                "package '{}' sha256 must be 64 lowercase hex characters",
                pkg.id
            )));
        }
        let signature = pkg.signature_ed25519.trim();
        if !signature.is_empty() && !is_hex_digest(signature, 128) {
            return Err(registry_error(format!(
                "package '{}' signature_ed25519 must be empty or 128 lowercase hex characters",
                pkg.id
            )));
        }
        if !signature.is_empty() && pkg.key_id.trim().is_empty() {
            return Err(registry_error(format!(
                "package '{}' declares a signature but no key_id",
                pkg.id
            )));
        }
        if pkg.size_bytes > limits.max_package_bytes {
            return Err(AssetsError::LimitExceeded(format!(
                "package '{}' declares {} bytes, above the {} byte (15 MB) limit",
                pkg.id, pkg.size_bytes, limits.max_package_bytes
            )));
        }
        let _ = resolve_url(&index.base_url, &pkg.download_url)?;
    }
    Ok(())
}

/// One registry index fetched as part of a [`RegistryHub`] refresh.
#[derive(Debug, Clone, PartialEq)]
pub struct RegistrySnapshot {
    pub registry_id: String,
    pub registry_kind: RegistryKind,
    pub index: RegistryIndex,
    pub etag: Option<String>,
    pub not_modified: bool,
}

/// A package match returned by [`RegistryHub`] search.
#[derive(Debug, Clone, PartialEq)]
pub struct RegistrySearchHit {
    pub registry_id: String,
    pub registry_kind: RegistryKind,
    pub package: RegistryPackage,
}

/// Multi-registry facade combining the public community registry with private org registries.
#[derive(Debug, Clone, Default)]
pub struct RegistryHub {
    registries: Vec<Arc<StaticRegistryClient>>,
}

impl RegistryHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hub pre-populated with one public community registry (`registry_id = "community"`).
    pub fn public_community(index_url: impl Into<String>) -> Self {
        Self {
            registries: vec![Arc::new(StaticRegistryClient::new(index_url))],
        }
    }

    /// Register a client, rejecting duplicate registry ids.
    pub fn register(&mut self, client: StaticRegistryClient) -> AssetsResult<()> {
        self.register_shared(Arc::new(client))
    }

    /// Register a shared client, rejecting duplicate registry ids.
    pub fn register_shared(&mut self, client: Arc<StaticRegistryClient>) -> AssetsResult<()> {
        if self
            .registries
            .iter()
            .any(|existing| existing.registry_id() == client.registry_id())
        {
            return Err(AssetsError::Duplicate(format!(
                "registry id '{}' is already registered",
                client.registry_id()
            )));
        }
        self.registries.push(client);
        Ok(())
    }

    /// Add a private org registry using bearer-token authentication (HTTPS required).
    pub fn add_private_org(
        &mut self,
        registry_id: impl Into<String>,
        index_url: impl Into<String>,
        token: impl Into<String>,
    ) -> AssetsResult<()> {
        self.register(StaticRegistryClient::private_org(
            registry_id,
            index_url,
            token,
        ))
    }

    pub fn registries(&self) -> &[Arc<StaticRegistryClient>] {
        &self.registries
    }

    pub fn get(&self, registry_id: &str) -> Option<&Arc<StaticRegistryClient>> {
        self.registries
            .iter()
            .find(|client| client.registry_id() == registry_id)
    }

    pub fn is_empty(&self) -> bool {
        self.registries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.registries.len()
    }

    /// Fetch all registry indices concurrently, preserving registration order.
    pub async fn fetch_all(&self) -> AssetsResult<Vec<RegistrySnapshot>> {
        let mut tasks = tokio::task::JoinSet::new();
        for (order, client) in self.registries.iter().enumerate() {
            let client = Arc::clone(client);
            tasks.spawn(async move {
                let fetch = client.fetch_index_with_meta().await?;
                Ok::<(usize, RegistrySnapshot), AssetsError>((
                    order,
                    RegistrySnapshot {
                        registry_id: fetch.registry_id,
                        registry_kind: client.kind(),
                        index: fetch.index,
                        etag: fetch.etag,
                        not_modified: fetch.not_modified,
                    },
                ))
            });
        }
        let mut ordered: Vec<(usize, RegistrySnapshot)> = Vec::with_capacity(self.registries.len());
        while let Some(joined) = tasks.join_next().await {
            let pair = joined
                .map_err(|e| registry_error(format!("registry fetch task failed: {e}")))?
                .map_err(|e| registry_error(e.to_string()))?;
            ordered.push(pair);
        }
        ordered.sort_by_key(|(order, _)| *order);
        Ok(ordered.into_iter().map(|(_, snapshot)| snapshot).collect())
    }

    /// Search every registry for packages matching `query` (empty query lists everything).
    pub async fn search(&self, query: &str) -> AssetsResult<Vec<RegistrySearchHit>> {
        let needle = query.trim().to_ascii_lowercase();
        let snapshots = self.fetch_all().await?;
        let mut hits = Vec::new();
        for snapshot in snapshots {
            for package in &snapshot.index.packages {
                let matches = needle.is_empty()
                    || package.id.to_ascii_lowercase().contains(&needle)
                    || package.name.to_ascii_lowercase().contains(&needle)
                    || package.description.to_ascii_lowercase().contains(&needle)
                    || package.author.to_ascii_lowercase().contains(&needle)
                    || package
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&needle));
                if matches {
                    hits.push(RegistrySearchHit {
                        registry_id: snapshot.registry_id.clone(),
                        registry_kind: snapshot.registry_kind,
                        package: package.clone(),
                    });
                }
            }
        }
        Ok(hits)
    }

    /// Find every version of `package_id` across all registered registries.
    pub async fn find_package(&self, package_id: &str) -> AssetsResult<Vec<RegistrySearchHit>> {
        let snapshots = self.fetch_all().await?;
        let mut hits = Vec::new();
        for snapshot in snapshots {
            for package in &snapshot.index.packages {
                if package.id == package_id {
                    hits.push(RegistrySearchHit {
                        registry_id: snapshot.registry_id.clone(),
                        registry_kind: snapshot.registry_kind,
                        package: package.clone(),
                    });
                }
            }
        }
        Ok(hits)
    }

    /// Download and verify a package through the client registered as `registry_id`.
    pub async fn download_verified(
        &self,
        registry_id: &str,
        package: &RegistryPackage,
    ) -> AssetsResult<VerifiedPackage> {
        let client = self.get(registry_id).ok_or_else(|| {
            AssetsError::NotFound(format!("registry '{registry_id}' is not registered"))
        })?;
        client.download_verified_checked(package).await
    }

    /// Download, verify, and safely extract a package from `registry_id` into `dest_dir`.
    pub async fn install(
        &self,
        registry_id: &str,
        package: &RegistryPackage,
        dest_dir: &Path,
    ) -> AssetsResult<ExtractionReport> {
        let client = self.get(registry_id).ok_or_else(|| {
            AssetsError::NotFound(format!("registry '{registry_id}' is not registered"))
        })?;
        client.download_and_extract(package, dest_dir).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_url_rejects_encoded_traversal_in_any_case() {
        for bad in [
            "https://registry.example/packages/%2E%2E/evil.zip",
            "https://registry.example/packages/.%2e/evil.zip",
            "https://registry.example/packages/%2e./evil.zip",
            "packages/%2E%2E/evil.zip",
            "packages/..%2fevil.zip",
            "packages/..%5cevil.zip",
            "/packages/%2E%2E/evil.zip",
        ] {
            assert!(
                resolve_url("https://registry.example/root", bad).is_err(),
                "url '{bad}' must be rejected"
            );
        }
        assert_eq!(
            resolve_url("https://registry.example/root", "packages/pkg.zip").expect("relative"),
            "https://registry.example/root/packages/pkg.zip"
        );
        assert_eq!(
            resolve_url("https://registry.example/root", "/packages/pkg.zip").expect("absolute path"),
            "https://registry.example/root/packages/pkg.zip"
        );
        assert_eq!(
            resolve_url("https://registry.example/root", "https://cdn.example/pkg.zip")
                .expect("absolute url"),
            "https://cdn.example/pkg.zip"
        );
        assert!(resolve_url("https://registry.example/root", "//evil.example/pkg.zip").is_err());
    }
}
