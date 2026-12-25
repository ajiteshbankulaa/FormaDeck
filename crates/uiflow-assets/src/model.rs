//! Canonical, format-independent avatar model produced by every importer.

use std::collections::HashMap;

use uiflow_core::{AvatarFormat, AvatarManifest, AvatarState, LoopMode};

use crate::importers::media::MediaKind;

/// Canonical order used when emitting `AvatarManifest.states`.
pub const CANONICAL_STATE_ORDER: [AvatarState; 8] = [
    AvatarState::Idle,
    AvatarState::Thinking,
    AvatarState::Working,
    AvatarState::Success,
    AvatarState::Warning,
    AvatarState::Error,
    AvatarState::WaitingApproval,
    AvatarState::Sleeping,
];

/// One frame region inside a sprite atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRect {
    pub column: u8,
    pub row: u8,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// One directional look pose from a Petdex v2 atlas (rows 9-10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookDirection {
    /// Direction index 0..16, clockwise starting at up (0 degrees).
    pub index: u8,
    /// Clockwise screen-space angle from up, in degrees (0.0, 22.5, ..., 337.5).
    pub angle_deg: f32,
    pub column: u8,
    pub row: u8,
}

/// Layout of an 8-column sprite sheet atlas.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteAtlas {
    pub sheet_path: String,
    pub columns: u8,
    /// 9 for Petdex/Codex v1, 11 for Petdex/Codex v2 (rows 9-10 are look directions).
    pub rows: u8,
    pub frame_width: u32,
    pub frame_height: u32,
    pub look_directions: Vec<LookDirection>,
}

/// A named animation clip exposed by an avatar model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarClip {
    /// Clip name, e.g. `idle`, `running-right`, or a Clawd state name.
    pub id: String,
    /// Canonical FormaDeck state this clip serves, when one maps directly.
    pub state: Option<AvatarState>,
    /// Asset path relative to the avatar package root.
    pub asset_path: String,
    /// Source row when this clip is part of a sprite atlas.
    pub atlas_row: Option<u8>,
    /// Active atlas columns in playback order; empty for single-asset clips.
    pub columns: Vec<u8>,
    /// Per-frame durations in milliseconds (empty means "use fps").
    pub frame_durations_ms: Vec<u32>,
    pub fps: u8,
    pub loop_mode: LoopMode,
    /// Optional total duration hint for single-asset reaction/tier clips.
    pub duration_ms: Option<u32>,
}

/// A validated media asset referenced by an avatar model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarAsset {
    pub path: String,
    pub media_kind: MediaKind,
    pub sha256: String,
    pub byte_len: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// A validated audio cue referenced by an avatar package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarSound {
    /// Logical sound name, e.g. `complete`.
    pub name: String,
    /// Asset path relative to the avatar package root, e.g. `sounds/complete.wav`.
    pub asset_path: String,
    pub media_kind: MediaKind,
}

/// Importer that produced the canonical model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AvatarSource {
    PetdexV1,
    PetdexV2,
    ClawdTheme,
    AnimatedFrames,
    VectorLottie,
    Vrm3d,
    Live2d,
}

impl AvatarSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PetdexV1 => "petdex_v1",
            Self::PetdexV2 => "petdex_v2",
            Self::ClawdTheme => "clawd_theme",
            Self::AnimatedFrames => "animated_frames",
            Self::VectorLottie => "vector_lottie",
            Self::Vrm3d => "vrm_3d",
            Self::Live2d => "live2d",
        }
    }
}

/// Canonical, format-independent avatar model handed to renderers and the app.
#[derive(Debug, Clone, PartialEq)]
pub struct AvatarModel {
    pub manifest: AvatarManifest,
    pub atlas: Option<SpriteAtlas>,
    pub clips: Vec<AvatarClip>,
    /// Maps each supported canonical state to the clip id that serves it.
    pub state_clips: HashMap<AvatarState, String>,
    pub assets: Vec<AvatarAsset>,
    pub sounds: Vec<AvatarSound>,
    pub source: AvatarSource,
}

impl AvatarModel {
    /// Look up a clip by id.
    pub fn clip(&self, id: &str) -> Option<&AvatarClip> {
        self.clips.iter().find(|clip| clip.id == id)
    }

    /// Resolve the clip that serves a canonical state.
    pub fn clip_for_state(&self, state: AvatarState) -> Option<&AvatarClip> {
        let clip_id = self.state_clips.get(&state)?;
        self.clip(clip_id)
    }

    /// Compute the pixel rectangle of frame `frame_index` of an atlas clip.
    pub fn frame_rect(&self, clip: &AvatarClip, frame_index: usize) -> Option<FrameRect> {
        let atlas = self.atlas.as_ref()?;
        let row = clip.atlas_row?;
        let column = *clip.columns.get(frame_index)?;
        if column >= atlas.columns || row >= atlas.rows {
            return None;
        }
        Some(FrameRect {
            column,
            row,
            x: u32::from(column) * atlas.frame_width,
            y: u32::from(row) * atlas.frame_height,
            width: atlas.frame_width,
            height: atlas.frame_height,
        })
    }
}

/// Relative path of the primary asset covered by `AvatarManifest.integrity.sha256`.
pub fn primary_avatar_asset_path(format: &AvatarFormat) -> &str {
    match format {
        AvatarFormat::SpriteSheet8x9 { sheet_path, .. } => sheet_path,
        AvatarFormat::ClawdTheme { manifest_path, .. } => manifest_path,
        AvatarFormat::AnimatedFrames { asset_path, .. } => asset_path,
        AvatarFormat::VectorLottie { lottie_path, .. } => lottie_path,
        AvatarFormat::Vrm3d { vrm_path, .. } => vrm_path,
        AvatarFormat::Live2d { model_json_path, .. } => model_json_path,
    }
}
