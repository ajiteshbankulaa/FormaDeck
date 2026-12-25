use uiflow_core::AvatarManifest;

/// Stub Avatar Model Hub catalog to be expanded by Agent D (`wave1/agent-d-assets`).
#[derive(Debug, Default)]
pub struct AvatarCatalog {
    pub avatars: Vec<AvatarManifest>,
}

impl AvatarCatalog {
    pub fn new() -> Self {
        Self::default()
    }
}
