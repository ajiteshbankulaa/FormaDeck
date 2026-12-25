//! Avatar Model Hub catalog and manifest integrity helpers.

use std::fs;
use std::path::Path;

use uiflow_core::{sha256_hex, AvatarManifest};

use crate::error::{AssetsError, AssetsResult};
use crate::model::primary_avatar_asset_path;
use crate::pack::{list_pack_dirs, read_manifest_file, bundled_packs_dir, PACK_AVATAR_FILE};
use crate::paths::resolve_under;
use crate::validate::validate_avatar_manifest;

/// In-memory catalog of validated `avatar.v1.json` manifests.
#[derive(Debug, Default, Clone)]
pub struct AvatarCatalog {
    pub avatars: Vec<AvatarManifest>,
}

impl AvatarCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate and add a manifest, rejecting duplicate ids.
    pub fn register(&mut self, avatar: AvatarManifest) -> AssetsResult<()> {
        validate_avatar_manifest(&avatar)?;
        if self.avatars.iter().any(|existing| existing.id == avatar.id) {
            return Err(AssetsError::Duplicate(format!(
                "avatar '{}' is already registered",
                avatar.id
            )));
        }
        self.avatars.push(avatar);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&AvatarManifest> {
        self.avatars.iter().find(|avatar| avatar.id == id)
    }

    pub fn len(&self) -> usize {
        self.avatars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.avatars.is_empty()
    }

    pub fn remove(&mut self, id: &str) -> Option<AvatarManifest> {
        let index = self.avatars.iter().position(|avatar| avatar.id == id)?;
        Some(self.avatars.remove(index))
    }

    /// Load `avatar.v1.json` from a pack directory and register it.
    pub fn load_pack_dir(&mut self, pack_dir: &Path) -> AssetsResult<()> {
        let manifest: AvatarManifest =
            read_manifest_file(&pack_dir.join(PACK_AVATAR_FILE), "avatar.v1.json")?;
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

/// Verify `AvatarManifest.integrity.sha256` against the primary asset file under `asset_root`.
///
/// The primary asset is the spritesheet, `theme.json`, animated file, Lottie JSON,
/// VRM model, or Live2D model JSON depending on `avatar.format`.
pub fn verify_avatar_integrity(avatar: &AvatarManifest, asset_root: &Path) -> AssetsResult<()> {
    let primary = primary_avatar_asset_path(&avatar.format);
    let path = resolve_under(asset_root, primary)?;
    let bytes = fs::read(&path).map_err(|e| {
        AssetsError::NotFound(format!(
            "primary asset '{primary}' for avatar '{}' cannot be read: {e}",
            avatar.id
        ))
    })?;
    let actual = sha256_hex(&bytes);
    if actual != avatar.integrity.sha256 {
        return Err(AssetsError::DigestMismatch {
            expected: avatar.integrity.sha256.clone(),
            actual,
        });
    }
    Ok(())
}
