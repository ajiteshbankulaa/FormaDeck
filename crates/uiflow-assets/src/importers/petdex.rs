//! Petdex / Codex pet importer (v1 8x9 atlas and v2 8x11 atlas, 192x208 cells).

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde_json::Value;
use uiflow_core::{
    AvatarFormat, AvatarManifest, AvatarState, HitBox, AssetIntegrity, LoopMode,
};

use crate::error::{AssetsError, AssetsResult};
use crate::importers::media::{validate_media, MediaKind, MediaLimits, PackBudget, MAX_MANIFEST_BYTES};
use crate::model::{
    AvatarAsset, AvatarClip, AvatarModel, AvatarSource, LookDirection, SpriteAtlas,
    CANONICAL_STATE_ORDER,
};
use crate::paths::{ensure_safe_relative_path, resolve_under};
use crate::validate::{is_valid_slug, validate_avatar_manifest};

/// Number of columns in every Petdex / Codex atlas.
pub const PETDEX_COLUMNS: u8 = 8;
/// Cell width in pixels (192).
pub const PETDEX_FRAME_WIDTH: u32 = 192;
/// Cell height in pixels (208).
pub const PETDEX_FRAME_HEIGHT: u32 = 208;
/// Default manifest-level fps; per-row timings live on each clip.
pub const PETDEX_MANIFEST_FPS: u8 = 8;

const V1_ROWS: u8 = 9;
const V2_ROWS: u8 = 11;

struct RowSpec {
    name: &'static str,
    state: Option<AvatarState>,
    durations: &'static [u32],
}

/// Rows 0-8 of the Petdex / Codex pet contract.
const ROWS: [RowSpec; 9] = [
    RowSpec {
        name: "idle",
        state: Some(AvatarState::Idle),
        durations: &[280, 110, 110, 140, 140, 320],
    },
    RowSpec {
        name: "running-right",
        state: None,
        durations: &[120, 120, 120, 120, 120, 120, 120, 220],
    },
    RowSpec {
        name: "running-left",
        state: None,
        durations: &[120, 120, 120, 120, 120, 120, 120, 220],
    },
    RowSpec {
        name: "waving",
        state: None,
        durations: &[140, 140, 140, 280],
    },
    RowSpec {
        name: "jumping",
        state: Some(AvatarState::Success),
        durations: &[140, 140, 140, 140, 280],
    },
    RowSpec {
        name: "failed",
        state: Some(AvatarState::Error),
        durations: &[140, 140, 140, 140, 140, 140, 140, 240],
    },
    RowSpec {
        name: "waiting",
        state: Some(AvatarState::WaitingApproval),
        durations: &[150, 150, 150, 150, 150, 260],
    },
    RowSpec {
        name: "running",
        state: Some(AvatarState::Working),
        durations: &[120, 120, 120, 120, 120, 220],
    },
    RowSpec {
        name: "review",
        state: Some(AvatarState::Thinking),
        durations: &[150, 150, 150, 150, 150, 280],
    },
];

/// Petdex / Codex atlas contract version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PetdexVersion {
    /// 8x9 atlas (1536x1872): rows 0-8 only.
    V1,
    /// 8x11 atlas (1536x2288): rows 0-8 plus 16 clockwise look directions in rows 9-10.
    V2,
}

impl PetdexVersion {
    /// Number of rows in the atlas image.
    pub fn grid_rows(&self) -> u8 {
        match self {
            Self::V1 => V1_ROWS,
            Self::V2 => V2_ROWS,
        }
    }

    /// Expected atlas width in pixels (8 * 192).
    pub fn sheet_width(&self) -> u32 {
        u32::from(PETDEX_COLUMNS) * PETDEX_FRAME_WIDTH
    }

    /// Expected atlas height in pixels (9 * 208 or 11 * 208).
    pub fn sheet_height(&self) -> u32 {
        u32::from(self.grid_rows()) * PETDEX_FRAME_HEIGHT
    }

    /// Parse the optional `spriteVersionNumber` field (absent/null/1 = v1, 2 = v2).
    pub fn from_manifest_value(value: Option<&Value>) -> AssetsResult<Self> {
        match value {
            None | Some(Value::Null) => Ok(Self::V1),
            Some(Value::Number(n)) if n.as_i64() == Some(1) => Ok(Self::V1),
            Some(Value::Number(n)) if n.as_i64() == Some(2) => Ok(Self::V2),
            Some(other) => Err(AssetsError::InvalidManifest(format!(
                "spriteVersionNumber must be 1 or 2, got {other}"
            ))),
        }
    }
}

struct PetHeader {
    id: String,
    name: String,
    author: String,
    version: String,
    license: String,
    spritesheet_path: Option<String>,
    atlas_version: PetdexVersion,
}

fn header_string(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(value) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn parse_pet_header(pet_json: &[u8]) -> AssetsResult<PetHeader> {
    let value: Value = serde_json::from_slice(pet_json)?;
    let obj = value.as_object().ok_or_else(|| {
        AssetsError::InvalidManifest("pet.json must be a JSON object".to_string())
    })?;
    let id = header_string(obj, &["id", "slug"]).ok_or_else(|| {
        AssetsError::InvalidManifest("pet.json requires a non-empty 'id' or 'slug'".to_string())
    })?;
    if !is_valid_slug(&id) {
        return Err(AssetsError::InvalidManifest(format!(
            "pet id '{id}' must match ^[a-z0-9][a-z0-9._-]{{1,63}}$"
        )));
    }
    let name = header_string(obj, &["displayName", "display_name", "name"])
        .unwrap_or_else(|| id.clone());
    let author = header_string(obj, &["author"]).unwrap_or_else(|| "Unknown".to_string());
    let version = header_string(obj, &["version"]).unwrap_or_else(|| "1.0.0".to_string());
    let license =
        header_string(obj, &["license"]).unwrap_or_else(|| "NOASSERTION".to_string());
    let spritesheet_path = header_string(
        obj,
        &["spritesheetPath", "spritesheet_path", "spritesheet"],
    );
    let version_value = obj
        .get("spriteVersionNumber")
        .or_else(|| obj.get("sprite_version_number"))
        .or_else(|| obj.get("spriteVersion"));
    let atlas_version = PetdexVersion::from_manifest_value(version_value)?;
    Ok(PetHeader {
        id,
        name,
        author,
        version,
        license,
        spritesheet_path,
        atlas_version,
    })
}

fn clip_fps(durations: &[u32]) -> u8 {
    if durations.is_empty() {
        return PETDEX_MANIFEST_FPS;
    }
    let total: u64 = durations.iter().map(|d| u64::from(*d)).sum();
    let avg = total as f64 / durations.len() as f64;
    if avg <= 0.0 {
        return PETDEX_MANIFEST_FPS;
    }
    ((1000.0 / avg).round() as i64).clamp(1, 120) as u8
}

fn validate_sheet_extension(sheet_path: &str) -> AssetsResult<&'static str> {
    let lower = sheet_path.to_ascii_lowercase();
    if lower.ends_with(".webp") {
        Ok("webp")
    } else if lower.ends_with(".png") {
        Ok("png")
    } else {
        Err(AssetsError::InvalidMedia {
            path: sheet_path.to_string(),
            reason: "Petdex spritesheets must be .webp or .png files".to_string(),
        })
    }
}

fn build_model(
    header: PetHeader,
    sheet_path: &str,
    sheet_bytes: &[u8],
    limits: &MediaLimits,
) -> AssetsResult<AvatarModel> {
    let safe_rel = ensure_safe_relative_path(sheet_path)?;
    let normalized_path = safe_rel
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    let expected_ext = validate_sheet_extension(&normalized_path)?;
    let info = validate_media(
        sheet_bytes,
        &normalized_path,
        &[MediaKind::Png, MediaKind::Webp],
        limits,
    )?;
    let ext_matches = match expected_ext {
        "webp" => info.kind == MediaKind::Webp,
        _ => info.kind == MediaKind::Png,
    };
    if !ext_matches {
        return Err(AssetsError::InvalidMedia {
            path: normalized_path,
            reason: format!(
                "file extension implies {expected_ext} but content is {}",
                info.kind.as_str()
            ),
        });
    }
    let expected_width = header.atlas_version.sheet_width();
    let expected_height = header.atlas_version.sheet_height();
    let (actual_width, actual_height) = (info.width.unwrap_or(0), info.height.unwrap_or(0));
    if actual_width != expected_width || actual_height != expected_height {
        return Err(AssetsError::InvalidMedia {
            path: normalized_path,
            reason: format!(
                "Petdex {:?} atlas must be {expected_width}x{expected_height} (8x{} cells of 192x208), got {actual_width}x{actual_height}",
                header.atlas_version,
                header.atlas_version.grid_rows()
            ),
        });
    }

    let manifest = AvatarManifest {
        schema_version: uiflow_core::SCHEMA_VERSION_V1.to_string(),
        id: header.id.clone(),
        name: header.name.clone(),
        author: header.author.clone(),
        version: header.version.clone(),
        license: header.license.clone(),
        format: AvatarFormat::SpriteSheet8x9 {
            sheet_path: normalized_path.clone(),
            columns: PETDEX_COLUMNS,
            rows: V1_ROWS,
            frame_width: PETDEX_FRAME_WIDTH,
            frame_height: PETDEX_FRAME_HEIGHT,
            fps: PETDEX_MANIFEST_FPS,
        },
        states: CANONICAL_STATE_ORDER.to_vec(),
        hit_box: HitBox {
            width: PETDEX_FRAME_WIDTH,
            height: PETDEX_FRAME_HEIGHT,
            anchor_x: 0.5,
            anchor_y: 1.0,
        },
        integrity: AssetIntegrity {
            sha256: uiflow_core::sha256_hex(sheet_bytes),
            signature_ed25519: None,
        },
    };
    validate_avatar_manifest(&manifest)?;

    let mut look_directions = Vec::new();
    if header.atlas_version == PetdexVersion::V2 {
        for index in 0u8..16 {
            look_directions.push(LookDirection {
                index,
                angle_deg: f32::from(index) * 22.5,
                column: index % PETDEX_COLUMNS,
                row: 9 + index / PETDEX_COLUMNS,
            });
        }
    }
    let atlas = SpriteAtlas {
        sheet_path: normalized_path.clone(),
        columns: PETDEX_COLUMNS,
        rows: header.atlas_version.grid_rows(),
        frame_width: PETDEX_FRAME_WIDTH,
        frame_height: PETDEX_FRAME_HEIGHT,
        look_directions,
    };

    let mut clips = Vec::with_capacity(ROWS.len());
    for (row_index, spec) in ROWS.iter().enumerate() {
        let row = u8::try_from(row_index).map_err(|_| {
            AssetsError::InvalidManifest("Petdex row index overflow".to_string())
        })?;
        let durations = spec.durations.to_vec();
        let columns: Vec<u8> = (0..spec.durations.len() as u8).collect();
        clips.push(AvatarClip {
            id: spec.name.to_string(),
            state: spec.state,
            asset_path: normalized_path.clone(),
            atlas_row: Some(row),
            columns,
            fps: clip_fps(&durations),
            frame_durations_ms: durations,
            loop_mode: LoopMode::Loop,
            duration_ms: None,
        });
    }

    let mut state_clips = HashMap::new();
    state_clips.insert(AvatarState::Idle, "idle".to_string());
    state_clips.insert(AvatarState::Thinking, "review".to_string());
    state_clips.insert(AvatarState::Working, "running".to_string());
    state_clips.insert(AvatarState::Success, "jumping".to_string());
    state_clips.insert(AvatarState::Warning, "failed".to_string());
    state_clips.insert(AvatarState::Error, "failed".to_string());
    state_clips.insert(AvatarState::WaitingApproval, "waiting".to_string());
    state_clips.insert(AvatarState::Sleeping, "waiting".to_string());

    let source = match header.atlas_version {
        PetdexVersion::V1 => AvatarSource::PetdexV1,
        PetdexVersion::V2 => AvatarSource::PetdexV2,
    };
    Ok(AvatarModel {
        manifest,
        atlas: Some(atlas),
        clips,
        state_clips,
        assets: vec![AvatarAsset {
            path: normalized_path,
            media_kind: info.kind,
            sha256: uiflow_core::sha256_hex(sheet_bytes),
            byte_len: info.byte_len,
            width: info.width,
            height: info.height,
        }],
        sounds: Vec::new(),
        source,
    })
}

/// Import a Petdex / Codex pet from in-memory `pet.json` and spritesheet bytes.
pub fn import_petdex_files(
    pet_json: &[u8],
    sheet_path: &str,
    sheet_bytes: &[u8],
) -> AssetsResult<AvatarModel> {
    import_petdex_files_with_limits(pet_json, sheet_path, sheet_bytes, &MediaLimits::default())
}

/// Same as [`import_petdex_files`] with explicit limits.
pub fn import_petdex_files_with_limits(
    pet_json: &[u8],
    sheet_path: &str,
    sheet_bytes: &[u8],
    limits: &MediaLimits,
) -> AssetsResult<AvatarModel> {
    if pet_json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(AssetsError::LimitExceeded(format!(
            "pet.json is {} bytes, above the {} byte manifest limit",
            pet_json.len(),
            MAX_MANIFEST_BYTES
        )));
    }
    let header = parse_pet_header(pet_json)?;
    if let Some(declared) = &header.spritesheet_path {
        let declared_safe = ensure_safe_relative_path(declared)?;
        let provided_safe = ensure_safe_relative_path(sheet_path)?;
        if declared_safe != provided_safe {
            return Err(AssetsError::InvalidManifest(format!(
                "pet.json spritesheetPath '{declared}' does not match provided sheet path '{sheet_path}'"
            )));
        }
    }
    let mut budget = PackBudget::new(limits.clone());
    budget.consume(pet_json.len() as u64)?;
    budget.consume(sheet_bytes.len() as u64)?;
    build_model(header, sheet_path, sheet_bytes, limits)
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

/// Import a Petdex / Codex pet directory containing `pet.json` and a spritesheet.
pub fn import_petdex_dir(dir: &Path) -> AssetsResult<AvatarModel> {
    import_petdex_dir_with_limits(dir, &MediaLimits::default())
}

/// Same as [`import_petdex_dir`] with explicit limits.
pub fn import_petdex_dir_with_limits(dir: &Path, limits: &MediaLimits) -> AssetsResult<AvatarModel> {
    let pet_json_path = dir.join("pet.json");
    if !pet_json_path.is_file() {
        return Err(AssetsError::NotFound(format!(
            "Petdex package at '{}' has no pet.json",
            dir.display()
        )));
    }
    let pet_json = read_limited(&pet_json_path, MAX_MANIFEST_BYTES, "pet.json")?;
    let header = parse_pet_header(&pet_json)?;
    let mut budget = PackBudget::new(limits.clone());
    budget.consume(pet_json.len() as u64)?;

    let (sheet_path, sheet_bytes) = if let Some(declared) = &header.spritesheet_path {
        let resolved = resolve_under(dir, declared)?;
        if !resolved.is_file() {
            return Err(AssetsError::NotFound(format!(
                "spritesheet '{declared}' referenced by pet.json does not exist"
            )));
        }
        let bytes = read_limited(&resolved, limits.max_pack_bytes, declared)?;
        (declared.clone(), bytes)
    } else {
        let mut found = None;
        for candidate in ["spritesheet.webp", "spritesheet.png"] {
            let resolved = resolve_under(dir, candidate)?;
            if resolved.is_file() {
                let bytes = read_limited(&resolved, limits.max_pack_bytes, candidate)?;
                found = Some((candidate.to_string(), bytes));
                break;
            }
        }
        found.ok_or_else(|| {
            AssetsError::NotFound(format!(
                "Petdex package at '{}' has no spritesheet.webp or spritesheet.png",
                dir.display()
            ))
        })?
    };
    budget.consume(sheet_bytes.len() as u64)?;
    build_model(header, &sheet_path, &sheet_bytes, limits)
}
