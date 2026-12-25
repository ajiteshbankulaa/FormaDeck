use uiflow_core::ThemeManifest;

/// Stub theme catalog to be expanded by Agent D (`wave1/agent-d-assets`).
#[derive(Debug, Default)]
pub struct ThemeCatalog {
    pub themes: Vec<ThemeManifest>,
}

impl ThemeCatalog {
    pub fn new() -> Self {
        Self::default()
    }
}
