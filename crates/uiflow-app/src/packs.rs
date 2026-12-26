//! Pack resolution, installation, hub registry helpers, and local imports.
//!
//! Starter packs are validated with `uiflow_assets::StarterPack` before any file
//! is copied. Archives are extracted through the bounded, symlink-rejecting
//! `extract_zip` helper. Nothing here executes pack content.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use uiflow_assets::registry::archive::extract_zip;
use uiflow_assets::registry::RegistryHub;
use uiflow_assets::{
    import_tinted_file, validate_avatar_manifest, validate_theme_manifest, validate_workflow_manifest,
    ArchiveLimits, AssetsError, StarterPack, MAX_PACK_BYTES, PACK_AVATAR_FILE, PACK_THEME_FILE,
    PACK_WORKFLOW_FILE,
};
use uiflow_core::{
    AvatarManifest, CoreError, CoreResult, ThemeManifest, WorkflowManifest,
};

use crate::paths::AppPaths;
use crate::state::write_json;

/// Maximum size of a single imported manifest file (JSON/YAML).
pub const MAX_MANIFEST_IMPORT_BYTES: usize = 4 * 1024 * 1024;
const MAX_COPY_DEPTH: usize = 16;
const MAX_COPY_FILES: usize = 2048;

fn stamp() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

fn assets_error(err: AssetsError) -> CoreError {
    CoreError::Validation(format!("asset error: {err}"))
}

fn safe_file_stem(id: &str) -> CoreResult<String> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(CoreError::Validation(format!("invalid manifest id '{id}'")));
    }
    Ok(trimmed.to_string())
}

fn read_bounded(path: &Path, max_bytes: usize) -> CoreResult<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(CoreError::Validation(format!(
            "'{}' is not a regular file",
            path.display()
        )));
    }
    if metadata.len() > max_bytes as u64 {
        return Err(CoreError::Validation(format!(
            "'{}' is {} bytes, above the {} byte limit",
            path.display(),
            metadata.len(),
            max_bytes
        )));
    }
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(CoreError::Validation(format!(
            "'{}' grew above the {} byte limit while reading",
            path.display(),
            max_bytes
        )));
    }
    Ok(bytes)
}

/// Load every valid starter pack directly under `dir` (sorted, hidden/staging dirs skipped).
pub fn load_packs_in_dir(dir: &Path) -> Vec<StarterPack> {
    let mut packs = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return packs;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        match StarterPack::load_dir(&path) {
            Ok(pack) => packs.push(pack),
            Err(err) => tracing::warn!("skipping invalid pack at '{}': {err}", path.display()),
        }
    }
    packs
}

/// Installed packs override bundled packs with the same id.
pub fn load_available_packs(bundled_dir: &Path, installed_dir: &Path) -> Vec<StarterPack> {
    let mut by_id: BTreeMap<String, StarterPack> = BTreeMap::new();
    for pack in load_packs_in_dir(bundled_dir) {
        by_id.insert(pack.id.clone(), pack);
    }
    for pack in load_packs_in_dir(installed_dir) {
        by_id.insert(pack.id.clone(), pack);
    }
    by_id.into_values().collect()
}

/// Resolve a pack by id, directory path, or `.zip` archive path.
pub fn resolve_pack(spec: &str, paths: &AppPaths, bundled_dir: &Path) -> CoreResult<StarterPack> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("pack specifier must not be empty".into()));
    }
    let candidate = Path::new(trimmed);
    if candidate.exists() {
        if candidate.is_dir() {
            return StarterPack::load_dir(candidate).map_err(|err| {
                CoreError::Validation(format!("invalid pack at '{}': {err}", candidate.display()))
            });
        }
        if candidate.is_file() {
            let is_zip = candidate
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("zip"))
                .unwrap_or(false);
            if is_zip {
                let bytes = read_bounded(candidate, MAX_PACK_BYTES as usize)?;
                return load_pack_from_archive(&bytes, paths, trimmed);
            }
            return Err(CoreError::Validation(format!(
                "pack path '{}' is not a directory or .zip archive",
                candidate.display()
            )));
        }
    }
    for dir in [paths.packs_dir(), bundled_dir.to_path_buf()] {
        if !dir.is_dir() {
            continue;
        }
        let direct = dir.join(trimmed);
        if direct.is_dir() {
            if let Ok(pack) = StarterPack::load_dir(&direct) {
                return Ok(pack);
            }
        }
        for pack in load_packs_in_dir(&dir) {
            if pack.id == trimmed {
                return Ok(pack);
            }
        }
    }
    let available: Vec<String> = load_available_packs(bundled_dir, &paths.packs_dir())
        .into_iter()
        .map(|pack| pack.id)
        .collect();
    Err(CoreError::NotFound(format!(
        "pack '{trimmed}' was not found; available packs: {}",
        available.join(", ")
    )))
}

fn load_pack_from_archive(bytes: &[u8], paths: &AppPaths, label: &str) -> CoreResult<StarterPack> {
    let staging = paths.staging_dir().join(format!("pack-{}", stamp()));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    extract_zip(bytes, &staging, &ArchiveLimits::default())
        .map_err(|err| CoreError::Validation(format!("pack archive '{label}' rejected: {err}")))?;
    if let Ok(pack) = StarterPack::load_dir(&staging) {
        return Ok(pack);
    }
    // Archives sometimes wrap the pack in one top-level directory.
    if let Ok(entries) = fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Ok(pack) = StarterPack::load_dir(&path) {
                    if pack.id == path.file_name().and_then(|name| name.to_str()).unwrap_or(&pack.id)
                        || StarterPack::load_dir(&staging).is_err()
                    {
                        return Ok(StarterPack {
                            root: path,
                            ..pack
                        });
                    }
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&staging);
    Err(CoreError::Validation(format!(
        "archive '{label}' does not contain a starter pack ({PACK_THEME_FILE}, {PACK_WORKFLOW_FILE}, {PACK_AVATAR_FILE})"
    )))
}

fn copy_tree_bounded(
    source: &Path,
    destination: &Path,
    depth: usize,
    total_bytes: &mut u64,
    total_files: &mut usize,
) -> CoreResult<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(CoreError::Validation(format!(
            "pack directory nesting exceeds {MAX_COPY_DEPTH} levels"
        )));
    }
    fs::create_dir_all(destination)?;
    let mut entries: Vec<_> = fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(CoreError::Validation(format!(
                "pack contains a symlink: {}",
                path.display()
            )));
        }
        if file_type.is_dir() {
            copy_tree_bounded(
                &path,
                &destination.join(entry.file_name()),
                depth + 1,
                total_bytes,
                total_files,
            )?;
        } else if file_type.is_file() {
            *total_files += 1;
            if *total_files > MAX_COPY_FILES {
                return Err(CoreError::Validation(format!(
                    "pack contains more than {MAX_COPY_FILES} files"
                )));
            }
            *total_bytes = total_bytes.saturating_add(metadata.len());
            if *total_bytes > MAX_PACK_BYTES {
                return Err(CoreError::Validation(format!(
                    "pack exceeds the {MAX_PACK_BYTES} byte limit"
                )));
            }
            fs::copy(&path, destination.join(entry.file_name()))?;
        } else {
            return Err(CoreError::Validation(format!(
                "pack contains a special file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Copy a validated pack into `<dest_root>/<pack_id>` and return the installed root.
///
/// Re-installing an identical pack is idempotent; a different pack with the same
/// id is rejected unless `overwrite` is true.
pub fn copy_pack_to(pack: &StarterPack, dest_root: &Path, overwrite: bool) -> CoreResult<PathBuf> {
    let dest = dest_root.join(&pack.id);
    if dest.exists() {
        if let Ok(existing) = StarterPack::load_dir(&dest) {
            if existing.id == pack.id
                && existing.theme == pack.theme
                && existing.workflow == pack.workflow
                && existing.avatar == pack.avatar
            {
                return Ok(dest);
            }
        }
        if !overwrite {
            return Err(CoreError::Validation(format!(
                "pack '{}' is already installed at '{}' with different content",
                pack.id,
                dest.display()
            )));
        }
    }
    fs::create_dir_all(dest_root)?;
    let staging = dest_root.join(format!(".staging-{}-{}", pack.id, stamp()));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    let result = (|| -> CoreResult<()> {
        let mut total_bytes = 0u64;
        let mut total_files = 0usize;
        copy_tree_bounded(&pack.root, &staging, 0, &mut total_bytes, &mut total_files)?;
        let copied = StarterPack::load_dir(&staging).map_err(|err| {
            CoreError::Validation(format!("copied pack failed validation: {err}"))
        })?;
        if copied.id != pack.id {
            return Err(CoreError::Validation(format!(
                "copied pack id '{}' does not match '{}'",
                copied.id, pack.id
            )));
        }
        if dest.exists() {
            fs::remove_dir_all(&dest)?;
        }
        fs::rename(&staging, &dest)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result?;
    Ok(dest)
}

/// Concise machine-readable summary of a starter pack.
pub fn pack_summary(pack: &StarterPack) -> Value {
    let modes: Vec<Value> = pack
        .workflow
        .modes
        .iter()
        .map(|mode| json!({ "id": mode.id, "label": mode.label }))
        .collect();
    json!({
        "id": pack.id,
        "name": pack.theme.name,
        "version": pack.theme.version,
        "author": pack.theme.author,
        "root": pack.root.display().to_string(),
        "theme": {
            "id": pack.theme.id,
            "name": pack.theme.name,
            "version": pack.theme.version,
            "capability_tier": pack.theme.capability_tier.as_str(),
        },
        "workflow": {
            "id": pack.workflow.id,
            "name": pack.workflow.name,
            "capability_tier": pack.workflow.capability_tier.as_str(),
            "modes": modes,
            "rule_count": pack.workflow.rules.len(),
        },
        "avatar": {
            "id": pack.avatar.id,
            "name": pack.avatar.name,
            "format": serde_json::to_value(&pack.avatar.format).unwrap_or(Value::Null),
        },
    })
}

/// Validate and store a theme manifest under `<uiflow_home>/themes/<id>.json`.
pub fn install_theme(paths: &AppPaths, theme: ThemeManifest) -> CoreResult<Value> {
    validate_theme_manifest(&theme).map_err(assets_error)?;
    theme
        .validate()
        .map_err(|err| CoreError::Validation(format!("invalid theme manifest: {err}")))?;
    let id = safe_file_stem(&theme.id)?;
    let path = paths.themes_dir().join(format!("{id}.json"));
    write_json(&path, &theme)?;
    Ok(json!({
        "kind": "theme",
        "id": theme.id,
        "version": theme.version,
        "path": path.display().to_string(),
    }))
}

/// Validate and store a workflow manifest under `<uiflow_home>/workflows/<id>.json`.
pub fn install_workflow(paths: &AppPaths, workflow: WorkflowManifest) -> CoreResult<Value> {
    validate_workflow_manifest(&workflow).map_err(assets_error)?;
    workflow
        .validate()
        .map_err(|err| CoreError::Validation(format!("invalid workflow manifest: {err}")))?;
    let id = safe_file_stem(&workflow.id)?;
    let path = paths.workflows_dir().join(format!("{id}.json"));
    write_json(&path, &workflow)?;
    Ok(json!({
        "kind": "workflow",
        "id": workflow.id,
        "version": workflow.version,
        "path": path.display().to_string(),
    }))
}

/// Validate and store an avatar manifest under `<uiflow_home>/avatars/<id>.json`.
pub fn install_avatar(paths: &AppPaths, avatar: AvatarManifest) -> CoreResult<Value> {
    validate_avatar_manifest(&avatar).map_err(assets_error)?;
    let id = safe_file_stem(&avatar.id)?;
    let path = paths.avatars_dir().join(format!("{id}.json"));
    write_json(&path, &avatar)?;
    Ok(json!({
        "kind": "avatar",
        "id": avatar.id,
        "version": avatar.version,
        "path": path.display().to_string(),
    }))
}

fn install_manifest_bytes(paths: &AppPaths, bytes: &[u8]) -> CoreResult<Value> {
    if let Ok(theme) = serde_json::from_slice::<ThemeManifest>(bytes) {
        return install_theme(paths, theme);
    }
    if let Ok(workflow) = serde_json::from_slice::<WorkflowManifest>(bytes) {
        return install_workflow(paths, workflow);
    }
    if let Ok(avatar) = serde_json::from_slice::<AvatarManifest>(bytes) {
        return install_avatar(paths, avatar);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        if let Ok(pack) = uiflow_assets::import_tinted_yaml(text) {
            if let Ok(theme) = pack.to_manifest() {
                return install_theme(paths, theme);
            }
        }
    }
    Err(CoreError::Validation(
        "data is not a valid theme, workflow, avatar, or tinted theme manifest".into(),
    ))
}

fn install_staged_manifest(paths: &AppPaths, staging: &Path) -> CoreResult<Option<Value>> {
    for (file, _kind) in [
        (PACK_THEME_FILE, "theme"),
        (PACK_WORKFLOW_FILE, "workflow"),
        (PACK_AVATAR_FILE, "avatar"),
    ] {
        let candidate = staging.join(file);
        if candidate.is_file() {
            let bytes = read_bounded(&candidate, MAX_MANIFEST_IMPORT_BYTES)?;
            return match serde_json::from_slice::<ThemeManifest>(&bytes) {
                Ok(theme) if file == PACK_THEME_FILE => install_theme(paths, theme).map(Some),
                _ => match serde_json::from_slice::<WorkflowManifest>(&bytes) {
                    Ok(workflow) if file == PACK_WORKFLOW_FILE => install_workflow(paths, workflow).map(Some),
                    _ => match serde_json::from_slice::<AvatarManifest>(&bytes) {
                        Ok(avatar) if file == PACK_AVATAR_FILE => install_avatar(paths, avatar).map(Some),
                        _ => Err(CoreError::Validation(format!(
                            "'{}' is not a valid manifest",
                            file
                        ))),
                    },
                },
            };
        }
    }
    Ok(None)
}

fn install_archive_bytes(
    paths: &AppPaths,
    bytes: &[u8],
    label: &str,
) -> CoreResult<Value> {
    let staging = paths.staging_dir().join(format!("pkg-{}", stamp()));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    let result = (|| -> CoreResult<Value> {
        extract_zip(bytes, &staging, &ArchiveLimits::default()).map_err(|err| {
            CoreError::Validation(format!("package archive '{label}' rejected: {err}"))
        })?;
        if let Ok(pack) = StarterPack::load_dir(&staging) {
            let dest = copy_pack_to(&pack, &paths.packs_dir(), false)?;
            return Ok(json!({
                "kind": "pack",
                "id": pack.id,
                "version": pack.theme.version,
                "path": dest.display().to_string(),
            }));
        }
        if let Some(installed) = install_staged_manifest(paths, &staging)? {
            return Ok(installed);
        }
        // One-level wrapper directory.
        if let Ok(entries) = fs::read_dir(&staging) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                if let Ok(pack) = StarterPack::load_dir(&path) {
                    let dest = copy_pack_to(&pack, &paths.packs_dir(), false)?;
                    return Ok(json!({
                        "kind": "pack",
                        "id": pack.id,
                        "version": pack.theme.version,
                        "path": dest.display().to_string(),
                    }));
                }
                if let Some(installed) = install_staged_manifest(paths, &path)? {
                    return Ok(installed);
                }
            }
        }
        Err(CoreError::Validation(format!(
            "package archive '{label}' does not contain a starter pack or a theme/workflow/avatar manifest"
        )))
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Install a registry package payload (ZIP bundle/pack archive or single manifest document).
pub fn install_package_bytes(paths: &AppPaths, bytes: &[u8], label: &str) -> CoreResult<Value> {
    if bytes.is_empty() {
        return Err(CoreError::Validation(format!("package '{label}' is empty")));
    }
    if bytes.len() >= 4 && bytes[..4] == [0x50, 0x4b, 0x03, 0x04] {
        return install_archive_bytes(paths, bytes, label);
    }
    if bytes.len() > MAX_MANIFEST_IMPORT_BYTES {
        return Err(CoreError::Validation(format!(
            "package '{label}' is {} bytes, above the {} byte manifest limit",
            bytes.len(),
            MAX_MANIFEST_IMPORT_BYTES
        )));
    }
    install_manifest_bytes(paths, bytes)
        .map_err(|err| CoreError::Validation(format!("package '{label}': {err}")))
}

/// Import a local pack directory, manifest file (JSON/YAML), or package archive.
pub fn install_local_path(paths: &AppPaths, raw: &str) -> CoreResult<Value> {
    let path = PathBuf::from(raw.trim());
    if !path.exists() {
        return Err(CoreError::NotFound(format!(
            "import path '{}' does not exist",
            path.display()
        )));
    }
    if path.is_dir() {
        if path.join(PACK_THEME_FILE).is_file()
            && path.join(PACK_WORKFLOW_FILE).is_file()
            && path.join(PACK_AVATAR_FILE).is_file()
        {
            let pack = StarterPack::load_dir(&path).map_err(|err| {
                CoreError::Validation(format!("invalid pack at '{}': {err}", path.display()))
            })?;
            let dest = copy_pack_to(&pack, &paths.packs_dir(), false)?;
            return Ok(json!({
                "kind": "pack",
                "id": pack.id,
                "version": pack.theme.version,
                "path": dest.display().to_string(),
            }));
        }
        for file in [PACK_THEME_FILE, PACK_WORKFLOW_FILE, PACK_AVATAR_FILE] {
            let candidate = path.join(file);
            if candidate.is_file() {
                let bytes = read_bounded(&candidate, MAX_MANIFEST_IMPORT_BYTES)?;
                return install_manifest_bytes(paths, &bytes);
            }
        }
        return Err(CoreError::Validation(format!(
            "directory '{}' does not contain a starter pack ({PACK_THEME_FILE}, {PACK_WORKFLOW_FILE}, {PACK_AVATAR_FILE})",
            path.display()
        )));
    }
    let label = path.display().to_string();
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "zip" => {
            let bytes = read_bounded(&path, MAX_PACK_BYTES as usize)?;
            install_archive_bytes(paths, &bytes, &label)
        }
        "yaml" | "yml" | "tinted" => {
            let pack = import_tinted_file(&path)
                .map_err(|err| CoreError::Validation(format!("invalid tinted theme '{label}': {err}")))?;
            let theme = pack
                .to_manifest()
                .map_err(|err| CoreError::Validation(format!("invalid tinted theme '{label}': {err}")))?;
            install_theme(paths, theme)
        }
        "json" => {
            let bytes = read_bounded(&path, MAX_MANIFEST_IMPORT_BYTES)?;
            install_manifest_bytes(paths, &bytes)
        }
        _ => Err(CoreError::Validation(format!(
            "unsupported import file '{label}' (expected a pack directory, .zip, .json, or tinted .yaml)"
        ))),
    }
}

fn version_parts(version: &str) -> Vec<u64> {
    version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// Search every registry in the hub for packages matching `query`.
pub async fn hub_search(
    hub: &RegistryHub,
    query: &str,
    limit: Option<usize>,
) -> CoreResult<Value> {
    let hits = hub
        .search(query)
        .await
        .map_err(|err| CoreError::Registry(err.to_string()))?;
    let mut packages: Vec<Value> = hits
        .iter()
        .map(|hit| {
            json!({
                "registry_id": hit.registry_id,
                "id": hit.package.id,
                "name": hit.package.name,
                "version": hit.package.version,
                "kind": serde_json::to_value(hit.package.kind).unwrap_or(Value::Null),
                "description": hit.package.description,
                "author": hit.package.author,
                "license": hit.package.license,
                "tags": hit.package.tags,
                "capability_tier": hit.package.capability_tier.as_str(),
                "sha256": hit.package.sha256,
                "size_bytes": hit.package.size_bytes,
            })
        })
        .collect();
    if let Some(limit) = limit {
        packages.truncate(limit);
    }
    let count = packages.len();
    Ok(json!({ "query": query, "count": count, "packages": packages }))
}

/// Download, signature-verify, and install one registry package.
///
/// A starter-pack ZIP installs into `<uiflow_home>/packs/<id>`; single theme,
/// workflow, or avatar manifests install into the matching catalog directory.
pub async fn hub_install(
    hub: &RegistryHub,
    paths: &AppPaths,
    package_id: &str,
    version: Option<&str>,
) -> CoreResult<Value> {
    let hits = hub
        .find_package(package_id)
        .await
        .map_err(|err| CoreError::Registry(err.to_string()))?;
    if hits.is_empty() {
        return Err(CoreError::NotFound(format!(
            "package '{package_id}' was not found in any registered registry"
        )));
    }
    let selected = match version {
        Some(wanted) => hits
            .iter()
            .find(|hit| hit.package.version == wanted)
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "package '{package_id}' version '{wanted}' was not found"
                ))
            })?,
        None => hits
            .iter()
            .max_by(|a, b| {
                version_parts(&a.package.version).cmp(&version_parts(&b.package.version))
            })
            .ok_or_else(|| CoreError::NotFound(format!("package '{package_id}' was not found")))?,
    };
    let verified = hub
        .download_verified(&selected.registry_id, &selected.package)
        .await
        .map_err(|err| CoreError::Registry(err.to_string()))?;
    let installed = install_package_bytes(paths, &verified.bytes, &verified.package.id)?;
    Ok(json!({
        "registry_id": selected.registry_id,
        "package_id": verified.package.id,
        "version": verified.package.version,
        "signature_verified": verified.signature_verified,
        "sha256": verified.sha256,
        "installed": installed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "uiflow-packs-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    #[test]
    fn resolve_pack_finds_bundled_pack_by_id() {
        let root = temp_root("resolve");
        let paths = AppPaths::new(root.join(".uiflow"), root.join("home"));
        let bundled = uiflow_assets::bundled_packs_dir();
        let pack = resolve_pack("minimal-ink", &paths, &bundled).expect("bundled pack");
        assert_eq!(pack.id, "minimal-ink");
        assert!(pack.workflow.modes.iter().any(|mode| mode.id == "writing"));

        let err = resolve_pack("does-not-exist", &paths, &bundled).expect_err("missing pack");
        match err {
            CoreError::NotFound(message) => assert!(message.contains("minimal-ink")),
            other => panic!("expected NotFound, got {other}"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_and_import_pack_round_trip_is_idempotent() {
        let root = temp_root("import");
        let paths = AppPaths::new(root.join(".uiflow"), root.join("home"));
        let bundled = uiflow_assets::bundled_packs_dir();
        let pack = resolve_pack("retro-amber-crt", &paths, &bundled).expect("bundled pack");
        let installed = copy_pack_to(&pack, &paths.packs_dir(), false).expect("copy pack");
        assert!(installed.join(PACK_THEME_FILE).is_file());
        assert!(installed.join("avatars").is_dir());
        // Idempotent re-copy.
        let again = copy_pack_to(&pack, &paths.packs_dir(), false).expect("re-copy");
        assert_eq!(again, installed);

        let imported = install_local_path(&paths, &installed.to_string_lossy()).expect("import dir");
        assert_eq!(imported["kind"], "pack");
        assert_eq!(imported["id"], "retro-amber-crt");

        // Theme-only directory import.
        let theme_dir = root.join("theme-only");
        fs::create_dir_all(&theme_dir).expect("theme dir");
        fs::copy(
            bundled.join("minimal-ink").join(PACK_THEME_FILE),
            theme_dir.join(PACK_THEME_FILE),
        )
        .expect("copy theme");
        let imported = install_local_path(&paths, &theme_dir.to_string_lossy()).expect("import theme");
        assert_eq!(imported["kind"], "theme");
        assert_eq!(imported["id"], "minimal-ink");
        assert!(paths.themes_dir().join("minimal-ink.json").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_manifest_file_is_rejected() {
        let root = temp_root("invalid");
        let paths = AppPaths::new(root.join(".uiflow"), root.join("home"));
        let bad = root.join("bad.json");
        fs::write(&bad, br#"{"hello":"world"}"#).expect("write bad manifest");
        assert!(install_local_path(&paths, &bad.to_string_lossy()).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
