//! Hub registry helpers (`uiflow hub search|install|import`).

use std::env;

use serde_json::Value;
use uiflow_assets::registry::{RegistryHub, DEFAULT_COMMUNITY_INDEX_URL};
use uiflow_core::CoreResult;

use crate::packs::{hub_install, hub_search, install_local_path};
use crate::paths::AppPaths;

/// Environment override for the community registry index URL.
pub const ENV_REGISTRY_URL: &str = "UIFLOW_REGISTRY_URL";

/// Resolve the registry index URL from an explicit flag, the environment, or the
/// default GitHub-hosted community index.
pub fn default_registry_url() -> String {
    if let Ok(value) = env::var(ENV_REGISTRY_URL) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    DEFAULT_COMMUNITY_INDEX_URL.to_string()
}

/// Build a hub with one public community registry.
pub fn build_hub(registry_url: Option<&str>) -> RegistryHub {
    RegistryHub::public_community(
        registry_url
            .map(str::to_string)
            .unwrap_or_else(default_registry_url),
    )
}

/// Search the registry for packages.
pub async fn search(url: Option<&str>, query: &str, limit: Option<usize>) -> CoreResult<Value> {
    let hub = build_hub(url);
    hub_search(&hub, query, limit).await
}

/// Install a package from the registry by id (newest version unless pinned).
pub async fn install(
    url: Option<&str>,
    paths: &AppPaths,
    package_id: &str,
    version: Option<&str>,
) -> CoreResult<Value> {
    let hub = build_hub(url);
    hub_install(&hub, paths, package_id, version).await
}

/// Import a local pack directory, manifest, or archive.
pub fn import(paths: &AppPaths, path: &str) -> CoreResult<Value> {
    install_local_path(paths, path)
}
