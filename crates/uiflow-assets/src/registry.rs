use uiflow_core::{BoxFuture, CoreError, CoreResult, RegistryClient, RegistryIndex, RegistryPackage};

/// Stub GitHub-hosted static registry client to be expanded by Agent D (`wave1/agent-d-assets`).
#[derive(Debug, Clone)]
pub struct StaticRegistryClient {
    pub index_url: String,
}

impl StaticRegistryClient {
    pub fn new(index_url: impl Into<String>) -> Self {
        Self {
            index_url: index_url.into(),
        }
    }
}

impl RegistryClient for StaticRegistryClient {
    fn fetch_index(&self) -> BoxFuture<'_, CoreResult<RegistryIndex>> {
        Box::pin(async {
            Err(CoreError::Unsupported(
                "StaticRegistryClient::fetch_index is implemented in Wave 1 by Agent D".into(),
            ))
        })
    }

    fn download_verified(&self, _package: &RegistryPackage) -> BoxFuture<'_, CoreResult<Vec<u8>>> {
        Box::pin(async {
            Err(CoreError::Unsupported(
                "StaticRegistryClient::download_verified is implemented in Wave 1 by Agent D".into(),
            ))
        })
    }
}
