//! Curated starter pack loading: `theme.v1.json` + `workflow.v1.json` + `avatar.v1.json` + assets.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use uiflow_core::{
    AnimatedContainer, AvatarFormat, AvatarManifest, CapabilityTier, ShaderKind, ThemeManifest,
    WallpaperKind, WorkflowAction, WorkflowManifest,
};

use crate::avatars::verify_avatar_integrity;
use crate::error::{AssetsError, AssetsResult};
use crate::importers::clawd::import_clawd_theme_with_id;
use crate::importers::media::{
    validate_media, MediaKind, MediaLimits, PackBudget, MAX_MANIFEST_BYTES,
};
use crate::importers::shader::{validate_shader_file, ShaderLanguage};
use crate::paths::{ensure_safe_relative_path, resolve_under};
use crate::registry::archive::{has_forbidden_extension, has_forbidden_magic};
use crate::validate::{
    validate_avatar_manifest, validate_theme_manifest, validate_workflow_manifest,
};

/// Theme manifest file name inside every starter pack.
pub const PACK_THEME_FILE: &str = "theme.v1.json";
/// Workflow manifest file name inside every starter pack.
pub const PACK_WORKFLOW_FILE: &str = "workflow.v1.json";
/// Avatar manifest file name inside every starter pack.
pub const PACK_AVATAR_FILE: &str = "avatar.v1.json";

/// Directory containing the curated starter packs shipped with the repository.
pub fn bundled_packs_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("packs")
}

/// Read a regular, non-symlink file under a hard byte cap.
///
/// Symlinks and special files (devices, FIFOs, sockets) are rejected before
/// opening, and the read is capped so a file that grows after the metadata
/// check cannot exhaust memory.
fn io_or_not_found(error: std::io::Error, description: &str) -> AssetsError {
    if error.kind() == std::io::ErrorKind::NotFound {
        AssetsError::NotFound(format!("{description} cannot be read: {error}"))
    } else {
        AssetsError::Io(error)
    }
}

pub(crate) fn read_bounded_file(
    path: &Path,
    max_bytes: u64,
    description: &str,
) -> AssetsResult<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| io_or_not_found(e, description))?;
    if metadata.file_type().is_symlink() {
        return Err(AssetsError::ForbiddenFile {
            path: description.to_string(),
            reason: "symlinks are not allowed in packs".to_string(),
        });
    }
    if !metadata.file_type().is_file() {
        return Err(AssetsError::NotFound(format!(
            "{description} is not a regular file"
        )));
    }
    if metadata.len() > max_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "{description} is {} bytes, above the {max_bytes} byte limit",
            metadata.len()
        )));
    }
    let file = fs::File::open(path).map_err(|e| io_or_not_found(e, description))?;
    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(64 * 1024));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| io_or_not_found(e, description))?;
    if bytes.len() as u64 > max_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "{description} grew past the {max_bytes} byte limit while reading"
        )));
    }
    Ok(bytes)
}

pub(crate) fn read_manifest_file<T: DeserializeOwned>(path: &Path, label: &str) -> AssetsResult<T> {
    let description = format!("{label} at '{}'", path.display());
    let bytes = read_bounded_file(path, MAX_MANIFEST_BYTES, &description)?;
    serde_json::from_slice(&bytes).map_err(|e| {
        AssetsError::InvalidManifest(format!("invalid {label} at '{}': {e}", path.display()))
    })
}

pub(crate) fn list_pack_dirs(root: &Path) -> AssetsResult<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| {
        AssetsError::NotFound(format!(
            "packs directory '{}' cannot be read: {e}",
            root.display()
        ))
    })? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// A validated curated starter pack with its three manifests and asset root.
#[derive(Debug, Clone, PartialEq)]
pub struct StarterPack {
    /// Shared pack id (identical in all three manifests).
    pub id: String,
    /// Pack directory that acts as the asset root for theme shaders and avatars.
    pub root: PathBuf,
    pub theme: ThemeManifest,
    pub workflow: WorkflowManifest,
    pub avatar: AvatarManifest,
}

impl StarterPack {
    /// Load and fully validate a starter pack directory.
    ///
    /// Starter packs must be `L2_WORKFLOW` with zero L3 shims, must agree on one id,
    /// must stay inside the 15 MB pack budget, and every referenced asset must pass
    /// the strict media/shader validators.
    pub fn load_dir(dir: &Path) -> AssetsResult<Self> {
        let theme: ThemeManifest = read_manifest_file(&dir.join(PACK_THEME_FILE), PACK_THEME_FILE)?;
        let workflow: WorkflowManifest =
            read_manifest_file(&dir.join(PACK_WORKFLOW_FILE), PACK_WORKFLOW_FILE)?;
        let avatar: AvatarManifest =
            read_manifest_file(&dir.join(PACK_AVATAR_FILE), PACK_AVATAR_FILE)?;

        validate_theme_manifest(&theme)?;
        validate_workflow_manifest(&workflow)?;
        validate_avatar_manifest(&avatar)?;

        let id = theme.id.clone();
        if workflow.id != id || avatar.id != id {
            return Err(AssetsError::InvalidManifest(format!(
                "starter pack '{}' must use one id across theme.v1.json ('{}'), workflow.v1.json ('{}'), and avatar.v1.json ('{}')",
                dir.display(),
                theme.id,
                workflow.id,
                avatar.id
            )));
        }
        if workflow.capability_tier != CapabilityTier::L2Workflow {
            return Err(AssetsError::InvalidManifest(format!(
                "starter pack '{id}' workflow must declare capability_tier = L2_WORKFLOW"
            )));
        }
        if !workflow.shims.is_empty() {
            return Err(AssetsError::InvalidManifest(format!(
                "starter pack '{id}' must not define L3 shims; packs never execute shell commands silently"
            )));
        }
        validate_cross_references(&theme, &workflow, &avatar)?;

        let limits = MediaLimits::standard();
        validate_pack_size(dir, &limits)?;
        validate_theme_assets(&theme, dir, &limits)?;
        validate_avatar_assets(&avatar, dir, &limits)?;

        Ok(Self {
            id,
            root: dir.to_path_buf(),
            theme,
            workflow,
            avatar,
        })
    }

    /// Load every curated starter pack bundled in the repository `packs/` directory.
    pub fn load_bundled() -> AssetsResult<Vec<Self>> {
        load_starter_packs(&bundled_packs_dir())
    }

    /// Re-run asset, size, and integrity validation for an already loaded pack.
    pub fn verify_assets(&self) -> AssetsResult<()> {
        let limits = MediaLimits::standard();
        validate_pack_size(&self.root, &limits)?;
        validate_theme_assets(&self.theme, &self.root, &limits)?;
        validate_avatar_assets(&self.avatar, &self.root, &limits)
    }

    pub fn theme_path(&self) -> PathBuf {
        self.root.join(PACK_THEME_FILE)
    }

    pub fn workflow_path(&self) -> PathBuf {
        self.root.join(PACK_WORKFLOW_FILE)
    }

    pub fn avatar_path(&self) -> PathBuf {
        self.root.join(PACK_AVATAR_FILE)
    }
}

/// Load all starter packs under `packs_root`, rejecting duplicate pack ids.
pub fn load_starter_packs(packs_root: &Path) -> AssetsResult<Vec<StarterPack>> {
    let mut packs = Vec::new();
    let mut seen = HashSet::new();
    for dir in list_pack_dirs(packs_root)? {
        let pack = StarterPack::load_dir(&dir)?;
        if !seen.insert(pack.id.clone()) {
            return Err(AssetsError::Duplicate(format!(
                "starter pack id '{}' appears more than once under '{}'",
                pack.id,
                packs_root.display()
            )));
        }
        packs.push(pack);
    }
    Ok(packs)
}

fn validate_cross_references(
    theme: &ThemeManifest,
    workflow: &WorkflowManifest,
    avatar: &AvatarManifest,
) -> AssetsResult<()> {
    if let Some(avatar_id) = &theme.companion.avatar_id {
        if avatar_id != &avatar.id {
            return Err(AssetsError::InvalidManifest(format!(
                "theme '{}' companion.avatar_id '{}' does not match pack avatar '{}'",
                theme.id, avatar_id, avatar.id
            )));
        }
    }
    let mut mode_ids = HashSet::new();
    for mode in &workflow.modes {
        if !mode_ids.insert(mode.id.as_str()) {
            return Err(AssetsError::InvalidManifest(format!(
                "workflow '{}' has duplicate mode id '{}'",
                workflow.id, mode.id
            )));
        }
        if let Some(theme_id) = &mode.theme_id {
            if theme_id != &theme.id {
                return Err(AssetsError::InvalidManifest(format!(
                    "mode '{}' references unknown theme '{theme_id}'",
                    mode.id
                )));
            }
        }
        if let Some(avatar_id) = &mode.avatar_id {
            if avatar_id != &avatar.id {
                return Err(AssetsError::InvalidManifest(format!(
                    "mode '{}' references unknown avatar '{avatar_id}'",
                    mode.id
                )));
            }
        }
    }
    let actions = workflow
        .rules
        .iter()
        .flat_map(|rule| rule.actions.iter())
        .chain(
            workflow
                .modes
                .iter()
                .flat_map(|mode| mode.enter_actions.iter().chain(mode.exit_actions.iter())),
        );
    for action in actions {
        match action {
            WorkflowAction::ApplyTheme { theme_id } if theme_id != &theme.id => {
                return Err(AssetsError::InvalidManifest(format!(
                    "workflow action references unknown theme '{theme_id}'"
                )));
            }
            WorkflowAction::SwitchMode { mode_id } if !mode_ids.contains(mode_id.as_str()) => {
                return Err(AssetsError::InvalidManifest(format!(
                    "workflow action references unknown mode '{mode_id}'"
                )));
            }
            WorkflowAction::RunShim { shim_id } => {
                return Err(AssetsError::InvalidManifest(format!(
                    "workflow action references shim '{shim_id}' but starter packs must not run shims"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

fn read_limited_file(path: &Path, max_bytes: u64, label: &str) -> AssetsResult<Vec<u8>> {
    let description = format!("asset '{label}'");
    read_bounded_file(path, max_bytes, &description)
}

fn walk_pack_files(dir: &Path, prefix: &Path, out: &mut Vec<(String, u64)>) -> AssetsResult<()> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        let rel = prefix.join(entry.file_name());
        let display = rel
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if file_type.is_symlink() {
            return Err(AssetsError::ForbiddenFile {
                path: display,
                reason: "symlinks are not allowed in packs".to_string(),
            });
        }
        if file_type.is_dir() {
            walk_pack_files(&path, &rel, out)?;
        } else if file_type.is_file() {
            if has_forbidden_extension(&display) {
                return Err(AssetsError::ForbiddenFile {
                    path: display,
                    reason: "executable file extensions are not allowed in packs".to_string(),
                });
            }
            let mut prefix = [0u8; 4];
            let mut file = fs::File::open(&path)?;
            let mut read = 0usize;
            while read < prefix.len() {
                let n = file.read(&mut prefix[read..])?;
                if n == 0 {
                    break;
                }
                read += n;
            }
            if has_forbidden_magic(&prefix[..read]) {
                return Err(AssetsError::ForbiddenFile {
                    path: display,
                    reason: "executable binaries and script shebang files are not allowed in packs"
                        .to_string(),
                });
            }
            out.push((display, entry.metadata()?.len()));
        }
    }
    Ok(())
}

fn validate_pack_size(root: &Path, limits: &MediaLimits) -> AssetsResult<()> {
    let mut files = Vec::new();
    walk_pack_files(root, Path::new(""), &mut files)?;
    let mut budget = PackBudget::new(limits.clone());
    for (display, size) in files {
        budget.consume(size).map_err(|err| match err {
            AssetsError::LimitExceeded(message) => AssetsError::LimitExceeded(format!(
                "pack '{}' is over the 15 MB limit ({message})",
                display
            )),
            other => other,
        })?;
    }
    Ok(())
}

fn validate_theme_assets(
    theme: &ThemeManifest,
    root: &Path,
    limits: &MediaLimits,
) -> AssetsResult<()> {
    for shader in &theme.shaders {
        if shader.kind == ShaderKind::CustomWgsl {
            return Err(AssetsError::ShaderRejected {
                path: shader.entry_path.clone(),
                reason: "custom WGSL shaders are not allowlisted; only fragment-only GLSL/HLSL is accepted"
                    .to_string(),
            });
        }
        let _ = ensure_safe_relative_path(&shader.entry_path)?;
        let path = resolve_under(root, &shader.entry_path)?;
        if !path.is_file() {
            return Err(AssetsError::NotFound(format!(
                "shader '{}' entry_path '{}' is missing",
                shader.name, shader.entry_path
            )));
        }
        let language = validate_shader_file(&path)?;
        if shader.kind == ShaderKind::CustomGlsl && language != ShaderLanguage::Glsl {
            return Err(AssetsError::ShaderRejected {
                path: shader.entry_path.clone(),
                reason: "custom_glsl passes must reference a GLSL fragment shader (.frag, .fs, or .glsl)"
                    .to_string(),
            });
        }
    }
    if theme.wallpaper.kind == WallpaperKind::Image {
        let _ = ensure_safe_relative_path(&theme.wallpaper.source)?;
        let path = resolve_under(root, &theme.wallpaper.source)?;
        let bytes = read_limited_file(&path, limits.max_pack_bytes, &theme.wallpaper.source)?;
        validate_media(
            &bytes,
            &theme.wallpaper.source,
            &[
                MediaKind::Png,
                MediaKind::Apng,
                MediaKind::Webp,
                MediaKind::Gif,
                MediaKind::Jpeg,
                MediaKind::Svg,
            ],
            limits,
        )?;
    }
    Ok(())
}

fn validate_avatar_assets(
    avatar: &AvatarManifest,
    root: &Path,
    limits: &MediaLimits,
) -> AssetsResult<()> {
    verify_avatar_integrity(avatar, root)?;
    match &avatar.format {
        AvatarFormat::SpriteSheet8x9 {
            sheet_path,
            columns,
            rows,
            frame_width,
            frame_height,
            ..
        } => {
            let _ = ensure_safe_relative_path(sheet_path)?;
            let path = resolve_under(root, sheet_path)?;
            let bytes = read_limited_file(&path, limits.max_pack_bytes, sheet_path)?;
            let allowed: &[MediaKind] = if sheet_path.to_ascii_lowercase().ends_with(".webp") {
                &[MediaKind::Webp]
            } else {
                &[MediaKind::Png]
            };
            let info = validate_media(&bytes, sheet_path, allowed, limits)?;
            let expected_width = u32::from(*columns) * *frame_width;
            let expected_height = u32::from(*rows) * *frame_height;
            limits.check_dimensions(sheet_path, expected_width, expected_height)?;
            let width = info.width.unwrap_or(0);
            let height = info.height.unwrap_or(0);
            if width != expected_width || height != expected_height {
                return Err(AssetsError::InvalidMedia {
                    path: sheet_path.clone(),
                    reason: format!(
                        "spritesheet must be {expected_width}x{expected_height} ({columns}x{rows} cells of {frame_width}x{frame_height}), got {width}x{height}"
                    ),
                });
            }
        }
        AvatarFormat::ClawdTheme { manifest_path, .. } => {
            let manifest_file = resolve_under(root, manifest_path)?;
            if manifest_file.file_name().and_then(|name| name.to_str()) != Some("theme.json") {
                return Err(AssetsError::InvalidManifest(
                    "clawd_theme manifest_path must point to a theme.json file".to_string(),
                ));
            }
            let theme_dir = manifest_file.parent().ok_or_else(|| {
                AssetsError::InvalidManifest(
                    "clawd_theme manifest_path has no parent directory".to_string(),
                )
            })?;
            let model = import_clawd_theme_with_id(theme_dir, &avatar.id)?;
            // The importer reports `theme.json` relative to the Clawd theme directory, while the
            // pack manifest reports the same file relative to the pack root. Compare everything
            // else verbatim and normalize only that path.
            let mut expected = model.manifest;
            if let (
                AvatarFormat::ClawdTheme {
                    manifest_path: pack_manifest_path,
                    palette_variant: pack_variant,
                },
                AvatarFormat::ClawdTheme {
                    palette_variant: imported_variant,
                    ..
                },
            ) = (&avatar.format, &expected.format)
            {
                if pack_variant != imported_variant {
                    return Err(AssetsError::InvalidManifest(format!(
                        "avatar.v1.json for clawd_theme '{}' uses palette_variant '{pack_variant}' but the theme imports as '{imported_variant}'",
                        avatar.id
                    )));
                }
                expected.format = AvatarFormat::ClawdTheme {
                    manifest_path: pack_manifest_path.clone(),
                    palette_variant: pack_variant.clone(),
                };
            }
            if expected != *avatar {
                return Err(AssetsError::InvalidManifest(format!(
                    "avatar.v1.json for clawd_theme '{}' does not match the theme imported from '{}'",
                    avatar.id, manifest_path
                )));
            }
        }
        AvatarFormat::AnimatedFrames {
            container,
            asset_path,
            ..
        } => {
            let allowed: &[MediaKind] = match container {
                AnimatedContainer::Webp => &[MediaKind::Webp],
                AnimatedContainer::Apng => &[MediaKind::Apng],
            };
            let path = resolve_under(root, asset_path)?;
            let bytes = read_limited_file(&path, limits.max_pack_bytes, asset_path)?;
            validate_media(&bytes, asset_path, allowed, limits)?;
        }
        AvatarFormat::VectorLottie { lottie_path, .. } => {
            let path = resolve_under(root, lottie_path)?;
            let bytes = read_limited_file(&path, limits.max_pack_bytes, lottie_path)?;
            validate_media(&bytes, lottie_path, &[MediaKind::LottieJson], limits)?;
        }
        AvatarFormat::Vrm3d { vrm_path, .. } => {
            let path = resolve_under(root, vrm_path)?;
            let bytes = read_limited_file(&path, limits.max_pack_bytes, vrm_path)?;
            validate_media(&bytes, vrm_path, &[MediaKind::Vrm3d], limits)?;
        }
        AvatarFormat::Live2d { model_json_path, .. } => {
            let path = resolve_under(root, model_json_path)?;
            let bytes = read_limited_file(&path, limits.max_pack_bytes, model_json_path)?;
            let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
                AssetsError::InvalidMedia {
                    path: model_json_path.clone(),
                    reason: format!("invalid Live2D model JSON: {e}"),
                }
            })?;
            if !value.is_object() {
                return Err(AssetsError::InvalidMedia {
                    path: model_json_path.clone(),
                    reason: "Live2D model JSON must be an object".to_string(),
                });
            }
        }
    }
    Ok(())
}
