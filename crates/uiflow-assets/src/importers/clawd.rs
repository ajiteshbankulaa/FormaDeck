//! Clawd-on-Desk theme importer: `theme.json` + `assets/` + magic-byte validated WAV/OGG `sounds/`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::Deserialize;
use uiflow_core::{AssetIntegrity, AvatarFormat, AvatarManifest, AvatarState, HitBox, LoopMode};

use crate::error::{AssetsError, AssetsResult};
use crate::importers::media::{validate_media, MediaKind, MediaLimits, PackBudget, MAX_MANIFEST_BYTES};
use crate::model::{
    AvatarAsset, AvatarClip, AvatarModel, AvatarSound, AvatarSource, CANONICAL_STATE_ORDER,
};
use crate::paths::{ensure_bare_filename, resolve_under};
use crate::validate::{is_valid_slug, slugify, validate_avatar_manifest};

const CLAWD_SCHEMA_VERSION: u32 = 1;
const CLAWD_DEFAULT_FPS: u8 = 12;
const DEFAULT_VIEWBOX_SIZE: f64 = 45.0;
const MAX_FALLBACK_DEPTH: usize = 4;

const REQUIRED_STATES: [&str; 3] = ["idle", "thinking", "working"];

/// Clawd logical state -> canonical FormaDeck state.
const CLAWD_STATE_MAP: [(&str, AvatarState); 7] = [
    ("idle", AvatarState::Idle),
    ("thinking", AvatarState::Thinking),
    ("working", AvatarState::Working),
    ("attention", AvatarState::Success),
    ("error", AvatarState::Error),
    ("notification", AvatarState::WaitingApproval),
    ("sleeping", AvatarState::Sleeping),
];

/// Options for [`import_clawd_theme_with`].
#[derive(Debug, Clone, Default)]
pub struct ClawdImportOptions {
    /// Explicit avatar id (defaults to a slug derived from the theme directory name).
    pub avatar_id: Option<String>,
    /// Media and pack limits (defaults to the standard 15 MB / 4096x4096 limits).
    pub limits: MediaLimits,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClawdThemeFile {
    #[serde(default)]
    schema_version: Option<u32>,
    name: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    description: Option<String>,
    #[serde(default)]
    view_box: Option<ClawdViewBox>,
    #[serde(default)]
    states: BTreeMap<String, ClawdStateSpec>,
    #[serde(default)]
    sounds: BTreeMap<String, Option<String>>,
    #[serde(default)]
    working_tiers: Vec<ClawdTier>,
    #[serde(default)]
    juggling_tiers: Vec<ClawdTier>,
    #[serde(default)]
    idle_animations: Vec<ClawdIdleAnimation>,
    #[serde(default)]
    reactions: Option<ClawdReactions>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct ClawdViewBox {
    #[serde(default)]
    #[allow(dead_code)]
    x: f64,
    #[serde(default)]
    #[allow(dead_code)]
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ClawdStateSpec {
    Files(Vec<String>),
    Descriptor {
        #[serde(default)]
        files: Option<Vec<String>>,
        #[serde(default, rename = "fallbackTo")]
        fallback_to: Option<String>,
    },
}

impl ClawdStateSpec {
    fn files(&self) -> &[String] {
        match self {
            Self::Files(files) => files,
            Self::Descriptor { files, .. } => files.as_deref().unwrap_or(&[]),
        }
    }

    fn fallback(&self) -> Option<&str> {
        match self {
            Self::Files(_) => None,
            Self::Descriptor { fallback_to, .. } => fallback_to.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClawdTier {
    file: String,
    #[serde(default)]
    min_sessions: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClawdIdleAnimation {
    file: String,
    #[serde(default)]
    duration: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClawdReactionFile {
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    file_left: Option<String>,
    #[serde(default)]
    file_right: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    duration: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClawdReactions {
    #[serde(default)]
    drag: Option<ClawdReactionFile>,
    #[serde(default)]
    click_left: Option<ClawdReactionFile>,
    #[serde(default)]
    click_right: Option<ClawdReactionFile>,
    #[serde(default)]
    double: Option<ClawdReactionFile>,
}

struct ExtraClip {
    id: String,
    file: String,
    duration_ms: Option<u32>,
    loop_mode: LoopMode,
}

fn to_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn resolve_state_key(
    states: &BTreeMap<String, ClawdStateSpec>,
    state: &str,
    depth: usize,
) -> AssetsResult<(String, Vec<String>)> {
    if depth > MAX_FALLBACK_DEPTH {
        return Err(AssetsError::InvalidManifest(format!(
            "Clawd state '{state}' fallbackTo chain is too deep or cyclic"
        )));
    }
    let Some(spec) = states.get(state) else {
        return Err(AssetsError::InvalidManifest(format!(
            "Clawd theme is missing state '{state}'"
        )));
    };
    let files = spec.files();
    if !files.is_empty() {
        return Ok((state.to_string(), files.to_vec()));
    }
    let Some(target) = spec.fallback() else {
        return Err(AssetsError::InvalidManifest(format!(
            "Clawd state '{state}' defines neither files nor fallbackTo"
        )));
    };
    if target == state {
        return Err(AssetsError::InvalidManifest(format!(
            "Clawd state '{state}' cannot fall back to itself"
        )));
    }
    resolve_state_key(states, target, depth + 1)
}

fn validate_all_states(states: &BTreeMap<String, ClawdStateSpec>) -> AssetsResult<()> {
    for state in states.keys() {
        let _ = resolve_state_key(states, state, 0)?;
    }
    Ok(())
}

struct ValidatedAsset {
    relative: String,
    kind: MediaKind,
    digest: String,
    byte_len: u64,
    width: Option<u32>,
    height: Option<u32>,
}

fn validate_and_read_asset(
    dir: &Path,
    file: &str,
    limits: &MediaLimits,
    budget: &mut PackBudget,
) -> AssetsResult<ValidatedAsset> {
    let bare = ensure_bare_filename(file)?;
    let lower = bare.to_ascii_lowercase();
    let (_, ext) = lower.rsplit_once('.').ok_or_else(|| {
        AssetsError::UnsupportedFormat(format!(
            "Clawd asset '{file}' has no file extension"
        ))
    })?;
    let allowed: &[MediaKind] = match ext {
        "png" => &[MediaKind::Png, MediaKind::Apng],
        "apng" => &[MediaKind::Apng],
        "webp" => &[MediaKind::Webp],
        "gif" => &[MediaKind::Gif],
        "jpg" | "jpeg" => &[MediaKind::Jpeg],
        "svg" => &[MediaKind::Svg],
        _ => {
            return Err(AssetsError::UnsupportedFormat(format!(
                "Clawd asset '{file}' must be SVG, GIF, APNG, WebP, PNG, JPG or JPEG"
            )));
        }
    };
    let relative = format!("assets/{bare}");
    let path = resolve_under(&dir.join("assets"), bare)?;
    if !path.is_file() {
        return Err(AssetsError::NotFound(format!(
            "Clawd asset '{relative}' is missing"
        )));
    }
    let bytes = read_limited(&path, limits.max_pack_bytes, &relative)?;
    budget.consume(bytes.len() as u64)?;
    let info = validate_media(&bytes, &relative, allowed, limits)?;
    let digest = uiflow_core::sha256_hex(&bytes);
    Ok(ValidatedAsset {
        relative,
        kind: info.kind,
        digest,
        byte_len: info.byte_len,
        width: info.width,
        height: info.height,
    })
}

fn validate_and_read_sound(
    dir: &Path,
    file: &str,
    limits: &MediaLimits,
    budget: &mut PackBudget,
) -> AssetsResult<(String, MediaKind)> {
    let bare = ensure_bare_filename(file)?;
    let lower = bare.to_ascii_lowercase();
    let (_, ext) = lower.rsplit_once('.').ok_or_else(|| {
        AssetsError::UnsupportedFormat(format!("Clawd sound '{file}' has no file extension"))
    })?;
    let allowed: &[MediaKind] = match ext {
        "wav" => &[MediaKind::Wav],
        "ogg" => &[MediaKind::Ogg],
        _ => {
            return Err(AssetsError::UnsupportedFormat(format!(
                "Clawd sound '{file}' must be WAV (.wav) or OGG (.ogg); MP3 and other formats are not accepted"
            )));
        }
    };
    let relative = format!("sounds/{bare}");
    let path = resolve_under(&dir.join("sounds"), bare)?;
    if !path.is_file() {
        return Err(AssetsError::NotFound(format!(
            "Clawd sound '{relative}' is missing"
        )));
    }
    let bytes = read_limited(&path, limits.max_pack_bytes, &relative)?;
    budget.consume(bytes.len() as u64)?;
    let info = validate_media(&bytes, &relative, allowed, limits)?;
    Ok((relative, info.kind))
}

fn read_limited(path: &Path, max_bytes: u64, label: &str) -> AssetsResult<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > max_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "{label} is {} bytes, above the {max_bytes} byte limit",
            metadata.len()
        )));
    }
    Ok(fs::read(path)?)
}

fn canonical_state_for_clawd(state: &str) -> Option<AvatarState> {
    CLAWD_STATE_MAP
        .iter()
        .find(|(name, _)| *name == state)
        .map(|(_, canonical)| *canonical)
}

struct AssetCollector<'a> {
    dir: &'a Path,
    limits: &'a MediaLimits,
    budget: PackBudget,
    assets: Vec<AvatarAsset>,
    seen: BTreeSet<String>,
}

impl AssetCollector<'_> {
    fn asset(&mut self, file: &str) -> AssetsResult<(String, MediaKind)> {
        let asset = validate_and_read_asset(self.dir, file, self.limits, &mut self.budget)?;
        if self.seen.insert(asset.relative.clone()) {
            self.assets.push(AvatarAsset {
                path: asset.relative.clone(),
                media_kind: asset.kind,
                sha256: asset.digest,
                byte_len: asset.byte_len,
                width: asset.width,
                height: asset.height,
            });
        }
        Ok((asset.relative, asset.kind))
    }

    fn sound(&mut self, file: &str) -> AssetsResult<(String, MediaKind)> {
        validate_and_read_sound(self.dir, file, self.limits, &mut self.budget)
    }
}

/// Import a Clawd-on-Desk theme directory using default options.
pub fn import_clawd_theme_dir(dir: &Path) -> AssetsResult<AvatarModel> {
    import_clawd_theme_with(dir, &ClawdImportOptions::default())
}

/// Import a Clawd-on-Desk theme directory with an explicit avatar id.
pub fn import_clawd_theme_with_id(dir: &Path, avatar_id: &str) -> AssetsResult<AvatarModel> {
    import_clawd_theme_with(
        dir,
        &ClawdImportOptions {
            avatar_id: Some(avatar_id.to_string()),
            limits: MediaLimits::default(),
        },
    )
}

/// Import a Clawd-on-Desk theme directory (must contain `theme.json`).
pub fn import_clawd_theme_with(
    dir: &Path,
    options: &ClawdImportOptions,
) -> AssetsResult<AvatarModel> {
    let limits = &options.limits;
    let theme_path = dir.join("theme.json");
    if !theme_path.is_file() {
        return Err(AssetsError::NotFound(format!(
            "Clawd theme at '{}' has no theme.json",
            dir.display()
        )));
    }
    let theme_json = read_limited(&theme_path, MAX_MANIFEST_BYTES, "theme.json")?;
    let mut budget = PackBudget::new(limits.clone());
    budget.consume(theme_json.len() as u64)?;
    let theme: ClawdThemeFile = serde_json::from_slice(&theme_json).map_err(|e| {
        AssetsError::InvalidManifest(format!("invalid Clawd theme.json: {e}"))
    })?;
    if let Some(version) = theme.schema_version {
        if version != CLAWD_SCHEMA_VERSION {
            return Err(AssetsError::UnsupportedFormat(format!(
                "unsupported Clawd theme schemaVersion {version}; expected {CLAWD_SCHEMA_VERSION}"
            )));
        }
    }
    let name = theme.name.trim().to_string();
    if name.is_empty() {
        return Err(AssetsError::InvalidManifest(
            "Clawd theme.json name must be non-empty".to_string(),
        ));
    }
    let avatar_id = match &options.avatar_id {
        Some(id) => {
            if !is_valid_slug(id) {
                return Err(AssetsError::InvalidManifest(format!(
                    "avatar id '{id}' must match ^[a-z0-9][a-z0-9._-]{{1,63}}$"
                )));
            }
            id.clone()
        }
        None => {
            let derived = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| slugify(n, "clawd"))
                .unwrap_or_else(|| "clawd-theme".to_string());
            slugify(&derived, "clawd-theme")
        }
    };

    validate_all_states(&theme.states)?;
    for required in REQUIRED_STATES {
        let _ = resolve_state_key(&theme.states, required, 0)?;
    }
    let _ = resolve_state_key(&theme.states, "sleeping", 0)?;

    let mut collector = AssetCollector {
        dir,
        limits,
        budget,
        assets: Vec::new(),
        seen: BTreeSet::new(),
    };
    let mut clips: Vec<AvatarClip> = Vec::new();
    let mut seen_clip_ids: BTreeSet<String> = BTreeSet::new();

    for (state_key, spec) in &theme.states {
        let files = spec.files();
        for (index, file) in files.iter().enumerate() {
            let (asset_path, _kind) = collector.asset(file)?;
            let mut clip_id = if index == 0 {
                state_key.clone()
            } else {
                format!("{state_key}-{}", index + 1)
            };
            while !seen_clip_ids.insert(clip_id.clone()) {
                clip_id.push('-');
            }
            clips.push(AvatarClip {
                id: clip_id,
                state: if index == 0 {
                    canonical_state_for_clawd(state_key)
                } else {
                    None
                },
                asset_path,
                atlas_row: None,
                columns: Vec::new(),
                frame_durations_ms: Vec::new(),
                fps: CLAWD_DEFAULT_FPS,
                loop_mode: LoopMode::Loop,
                duration_ms: None,
            });
        }
    }

    let mut state_clips = HashMap::new();
    let mut supported = HashSet::new();
    for (clawd_state, canonical) in CLAWD_STATE_MAP {
        if !theme.states.contains_key(clawd_state) {
            continue;
        }
        let (resolved_key, resolved_files) = resolve_state_key(&theme.states, clawd_state, 0)?;
        if resolved_files.is_empty() || !seen_clip_ids.contains(&resolved_key) {
            return Err(AssetsError::InvalidManifest(format!(
                "Clawd state '{clawd_state}' did not resolve to a playable clip"
            )));
        }
        state_clips.insert(canonical, resolved_key);
        supported.insert(canonical);
    }
    let states: Vec<AvatarState> = CANONICAL_STATE_ORDER
        .iter()
        .copied()
        .filter(|state| supported.contains(state))
        .collect();

    let mut extras: Vec<ExtraClip> = Vec::new();
    for (index, tier) in theme.working_tiers.iter().enumerate() {
        let suffix = tier
            .min_sessions
            .map(|n| n.to_string())
            .unwrap_or_else(|| (index + 1).to_string());
        extras.push(ExtraClip {
            id: format!("working-tier-{suffix}"),
            file: tier.file.clone(),
            duration_ms: None,
            loop_mode: LoopMode::Loop,
        });
    }
    for (index, tier) in theme.juggling_tiers.iter().enumerate() {
        let suffix = tier
            .min_sessions
            .map(|n| n.to_string())
            .unwrap_or_else(|| (index + 1).to_string());
        extras.push(ExtraClip {
            id: format!("juggling-tier-{suffix}"),
            file: tier.file.clone(),
            duration_ms: None,
            loop_mode: LoopMode::Loop,
        });
    }
    for (index, animation) in theme.idle_animations.iter().enumerate() {
        extras.push(ExtraClip {
            id: format!("idle-animation-{}", index + 1),
            file: animation.file.clone(),
            duration_ms: animation.duration.map(to_u32),
            loop_mode: LoopMode::Once,
        });
    }
    if let Some(reactions) = &theme.reactions {
        let groups: [(&str, Option<&ClawdReactionFile>); 4] = [
            ("reaction-drag", reactions.drag.as_ref()),
            ("reaction-click-left", reactions.click_left.as_ref()),
            ("reaction-click-right", reactions.click_right.as_ref()),
            ("reaction-double", reactions.double.as_ref()),
        ];
        for (base_id, spec) in groups {
            let Some(spec) = spec else { continue };
            let duration_ms = spec.duration.map(to_u32);
            if let Some(file) = &spec.file {
                extras.push(ExtraClip {
                    id: base_id.to_string(),
                    file: file.clone(),
                    duration_ms,
                    loop_mode: LoopMode::Once,
                });
            }
            if let Some(file) = &spec.file_left {
                extras.push(ExtraClip {
                    id: format!("{base_id}-left"),
                    file: file.clone(),
                    duration_ms,
                    loop_mode: LoopMode::Once,
                });
            }
            if let Some(file) = &spec.file_right {
                extras.push(ExtraClip {
                    id: format!("{base_id}-right"),
                    file: file.clone(),
                    duration_ms,
                    loop_mode: LoopMode::Once,
                });
            }
            if let Some(files) = &spec.files {
                for (index, file) in files.iter().enumerate() {
                    let id = if index == 0 {
                        base_id.to_string()
                    } else {
                        format!("{base_id}-{}", index + 1)
                    };
                    extras.push(ExtraClip {
                        id,
                        file: file.clone(),
                        duration_ms,
                        loop_mode: LoopMode::Once,
                    });
                }
            }
        }
    }
    for extra in extras {
        let (asset_path, _kind) = collector.asset(&extra.file)?;
        let mut clip_id = extra.id;
        while !seen_clip_ids.insert(clip_id.clone()) {
            clip_id.push('-');
        }
        clips.push(AvatarClip {
            id: clip_id,
            state: None,
            asset_path,
            atlas_row: None,
            columns: Vec::new(),
            frame_durations_ms: Vec::new(),
            fps: CLAWD_DEFAULT_FPS,
            loop_mode: extra.loop_mode,
            duration_ms: extra.duration_ms,
        });
    }

    let mut sounds = Vec::new();
    for (name, file) in &theme.sounds {
        let Some(file) = file else { continue };
        let (asset_path, media_kind) = collector.sound(file)?;
        sounds.push(AvatarSound {
            name: name.clone(),
            asset_path,
            media_kind,
        });
    }

    let (hit_width, hit_height) = match &theme.view_box {
        Some(view_box) => {
            let valid = view_box.width.is_finite()
                && view_box.height.is_finite()
                && view_box.width > 0.0
                && view_box.height > 0.0
                && view_box.width <= 4096.0
                && view_box.height <= 4096.0;
            if !valid {
                return Err(AssetsError::InvalidManifest(
                    "Clawd viewBox width/height must be finite and within (0, 4096]".to_string(),
                ));
            }
            (
                (view_box.width.round() as u32).max(1),
                (view_box.height.round() as u32).max(1),
            )
        }
        None => (
            DEFAULT_VIEWBOX_SIZE as u32,
            DEFAULT_VIEWBOX_SIZE as u32,
        ),
    };

    let non_empty = |value: &Option<String>| -> Option<String> {
        value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let manifest = AvatarManifest {
        schema_version: uiflow_core::SCHEMA_VERSION_V1.to_string(),
        id: avatar_id,
        name,
        author: non_empty(&theme.author).unwrap_or_else(|| "Unknown".to_string()),
        version: non_empty(&theme.version).unwrap_or_else(|| "1.0.0".to_string()),
        license: non_empty(&theme.license).unwrap_or_else(|| "NOASSERTION".to_string()),
        format: AvatarFormat::ClawdTheme {
            manifest_path: "theme.json".to_string(),
            palette_variant: "default".to_string(),
        },
        states,
        hit_box: HitBox {
            width: hit_width,
            height: hit_height,
            anchor_x: 0.5,
            anchor_y: 1.0,
        },
        integrity: AssetIntegrity {
            sha256: uiflow_core::sha256_hex(&theme_json),
            signature_ed25519: None,
        },
    };
    validate_avatar_manifest(&manifest)?;

    Ok(AvatarModel {
        manifest,
        atlas: None,
        clips,
        state_clips,
        assets: collector.assets,
        sounds,
        source: AvatarSource::ClawdTheme,
    })
}
