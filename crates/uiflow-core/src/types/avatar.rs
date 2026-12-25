use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::types::AvatarState;
use crate::SCHEMA_VERSION_V1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimatedContainer {
    Webp,
    Apng,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    Loop,
    Once,
    PingPong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LottieRendererHint {
    Svg,
    Canvas,
    Skia,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VrmSpecVersion {
    #[serde(rename = "0.x")]
    V0x,
    #[serde(rename = "1.0")]
    V1_0,
}

/// Discriminated union for all 6 Avatar Model Hub formats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AvatarFormat {
    /// Petdex 8x9 sprite sheet.
    #[serde(rename = "sprite_sheet_8x9")]
    SpriteSheet8x9 {
        sheet_path: String,
        columns: u8,
        rows: u8,
        frame_width: u32,
        frame_height: u32,
        fps: u8,
    },
    /// Clawd companion theme descriptor.
    ClawdTheme {
        manifest_path: String,
        palette_variant: String,
    },
    /// Animated raster frames (WebP or APNG).
    AnimatedFrames {
        container: AnimatedContainer,
        asset_path: String,
        fps: u8,
        loop_mode: LoopMode,
    },
    /// Vector Lottie animation.
    VectorLottie {
        lottie_path: String,
        renderer_hint: LottieRendererHint,
    },
    /// 3D VRM avatar model.
    #[serde(rename = "vrm_3d")]
    Vrm3d {
        vrm_path: String,
        spec_version: VrmSpecVersion,
        spring_bones: bool,
    },
    /// Live2D Cubism model.
    Live2d {
        model_json_path: String,
        cubism_version: u8,
        physics_enabled: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitBox {
    pub width: u32,
    pub height: u32,
    pub anchor_x: f64,
    pub anchor_y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetIntegrity {
    pub sha256: String,
    pub signature_ed25519: Option<String>,
}

/// Complete frozen `avatar.v1.json` manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AvatarManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub license: String,
    pub format: AvatarFormat,
    pub states: Vec<AvatarState>,
    pub hit_box: HitBox,
    pub integrity: AssetIntegrity,
}

impl AvatarManifest {
    pub fn validate(&self) -> CoreResult<()> {
        if self.schema_version != SCHEMA_VERSION_V1 {
            return Err(CoreError::Validation(format!(
                "unsupported avatar schema_version: {}",
                self.schema_version
            )));
        }
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err(CoreError::Validation("avatar id and name must be non-empty".into()));
        }
        if self.states.is_empty() {
            return Err(CoreError::Validation("avatar must declare at least one state".into()));
        }
        if self.hit_box.width == 0 || self.hit_box.height == 0 {
            return Err(CoreError::Validation("avatar hit_box dimensions must be > 0".into()));
        }
        if !(0.0..=1.0).contains(&self.hit_box.anchor_x)
            || !(0.0..=1.0).contains(&self.hit_box.anchor_y)
        {
            return Err(CoreError::Validation("hit_box anchor must be in [0.0, 1.0]".into()));
        }
        if self.integrity.sha256.len() != 64 {
            return Err(CoreError::Validation("integrity.sha256 must be 64 hex chars".into()));
        }
        match &self.format {
            AvatarFormat::SpriteSheet8x9 { columns, rows, fps, .. } => {
                if *columns != 8 || *rows != 9 {
                    return Err(CoreError::Validation(
                        "sprite_sheet_8x9 requires exactly columns=8 and rows=9".into(),
                    ));
                }
                if *fps == 0 || *fps > 120 {
                    return Err(CoreError::Validation("sprite_sheet_8x9 fps must be in 1..=120".into()));
                }
            }
            AvatarFormat::Live2d { cubism_version, .. } if !(3..=5).contains(cubism_version) => {
                return Err(CoreError::Validation(
                    "live2d cubism_version must be in 3..=5".into(),
                ));
            }
            AvatarFormat::AnimatedFrames { fps, .. } if *fps == 0 || *fps > 120 => {
                return Err(CoreError::Validation(
                    "animated_frames fps must be in 1..=120".into(),
                ));
            }
            _ => {}
        }
        Ok(())
    }
}
