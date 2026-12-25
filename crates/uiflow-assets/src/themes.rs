//! Theme catalog for validated `theme.v1.json` manifests.

use std::path::Path;

use uiflow_core::ThemeManifest;

use crate::error::{AssetsError, AssetsResult};
use crate::pack::{bundled_packs_dir, list_pack_dirs, read_manifest_file, PACK_THEME_FILE};
use crate::validate::validate_theme_manifest;

/// In-memory catalog of validated `L1_THEME` manifests.
#[derive(Debug, Default, Clone)]
pub struct ThemeCatalog {
    pub themes: Vec<ThemeManifest>,
}

impl ThemeCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate and add a theme manifest, rejecting duplicate ids.
    pub fn register(&mut self, theme: ThemeManifest) -> AssetsResult<()> {
        validate_theme_manifest(&theme)?;
        if self.themes.iter().any(|existing| existing.id == theme.id) {
            return Err(AssetsError::Duplicate(format!(
                "theme '{}' is already registered",
                theme.id
            )));
        }
        self.themes.push(theme);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&ThemeManifest> {
        self.themes.iter().find(|theme| theme.id == id)
    }

    pub fn len(&self) -> usize {
        self.themes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.themes.is_empty()
    }

    pub fn remove(&mut self, id: &str) -> Option<ThemeManifest> {
        let index = self.themes.iter().position(|theme| theme.id == id)?;
        Some(self.themes.remove(index))
    }

    /// Load `theme.v1.json` from a pack directory and register it.
    pub fn load_pack_dir(&mut self, pack_dir: &Path) -> AssetsResult<()> {
        let manifest: ThemeManifest =
            read_manifest_file(&pack_dir.join(PACK_THEME_FILE), "theme.v1.json")?;
        self.register(manifest)
    }

    /// Load every pack under `packs_root` (sorted by directory name).
    pub fn load_packs_root(&mut self, packs_root: &Path) -> AssetsResult<usize> {
        let mut count = 0;
        for dir in list_pack_dirs(packs_root)? {
            self.load_pack_dir(&dir)?;
            count += 1;
        }
        Ok(count)
    }

    /// Load the five curated starter packs shipped in the repository `packs/` directory.
    pub fn bundled() -> AssetsResult<Self> {
        let mut catalog = Self::new();
        catalog.load_packs_root(&bundled_packs_dir())?;
        Ok(catalog)
    }
}
