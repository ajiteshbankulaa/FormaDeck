use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::types::CapabilityTier;
use crate::SCHEMA_VERSION_V1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    Dark,
    Light,
    HighContrast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaderKind {
    Crt,
    Bloom,
    Scanlines,
    Grain,
    Blur,
    CustomWgsl,
    CustomGlsl,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShaderPass {
    pub name: String,
    pub kind: ShaderKind,
    pub enabled: bool,
    pub entry_path: String,
    pub uniforms: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperKind {
    None,
    Solid,
    Gradient,
    Image,
    Video,
    Shader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperFit {
    Cover,
    Contain,
    Tile,
    Center,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallpaperConfig {
    pub kind: WallpaperKind,
    pub source: String,
    pub opacity: f64,
    pub blur_px: f64,
    pub fit: WallpaperFit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub background: String,
    pub surface: String,
    pub surface_elevated: String,
    pub foreground: String,
    pub muted_foreground: String,
    pub border: String,
    pub accent: String,
    pub accent_foreground: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
    pub info: String,
    pub selection: String,
    pub cursor: String,
    pub ansi: [String; 16],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeTypography {
    pub ui_family: String,
    pub mono_family: String,
    pub ui_size_px: f64,
    pub mono_size_px: f64,
    pub line_height: f64,
    pub ligatures: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorCursorStyle {
    Line,
    Block,
    Underline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorErgonomics {
    pub tab_width: u8,
    pub cursor_style: EditorCursorStyle,
    pub minimap: bool,
    pub wrap_lines: bool,
    pub padding_px: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalCursorStyle {
    Bar,
    Block,
    Underline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalErgonomics {
    pub cursor_blink: bool,
    pub cursor_style: TerminalCursorStyle,
    pub opacity: f64,
    pub padding_x_px: u16,
    pub padding_y_px: u16,
    pub scrollback_lines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDensity {
    Compact,
    Comfortable,
    Spacious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatBubbleStyle {
    Flat,
    Bordered,
    Elevated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatErgonomics {
    pub density: ChatDensity,
    pub bubble_style: ChatBubbleStyle,
    pub show_avatars: bool,
    pub code_block_theme: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeErgonomics {
    pub editor: EditorErgonomics,
    pub terminal: TerminalErgonomics,
    pub chat: ChatErgonomics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionAnchor {
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
    Floating,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompanionConfig {
    pub avatar_id: Option<String>,
    pub anchor: CompanionAnchor,
    pub scale: f64,
    pub opacity: f64,
    pub click_through: bool,
    pub react_to_events: bool,
    pub muted: bool,
}

/// Complete frozen `theme.v1.json` manifest (`L1_THEME`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub capability_tier: CapabilityTier,
    pub appearance: AppearanceMode,
    pub tokens: ThemeTokens,
    pub typography: ThemeTypography,
    pub shaders: Vec<ShaderPass>,
    pub wallpaper: WallpaperConfig,
    pub ergonomics: ThemeErgonomics,
    pub companion: CompanionConfig,
}

impl ThemeManifest {
    pub fn validate(&self) -> CoreResult<()> {
        if self.schema_version != SCHEMA_VERSION_V1 {
            return Err(CoreError::Validation(format!(
                "unsupported theme schema_version: {}",
                self.schema_version
            )));
        }
        if self.capability_tier != CapabilityTier::L1Theme {
            return Err(CoreError::Validation(
                "theme manifests must declare capability_tier = L1_THEME".into(),
            ));
        }
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err(CoreError::Validation("theme id and name must be non-empty".into()));
        }
        if !(0.0..=1.0).contains(&self.wallpaper.opacity) {
            return Err(CoreError::Validation("wallpaper.opacity must be in [0.0, 1.0]".into()));
        }
        if !(0.1..=1.0).contains(&self.ergonomics.terminal.opacity) {
            return Err(CoreError::Validation(
                "ergonomics.terminal.opacity must be in [0.1, 1.0]".into(),
            ));
        }
        if !(0.25..=4.0).contains(&self.companion.scale) {
            return Err(CoreError::Validation("companion.scale must be in [0.25, 4.0]".into()));
        }
        if !(0.0..=1.0).contains(&self.companion.opacity) {
            return Err(CoreError::Validation("companion.opacity must be in [0.0, 1.0]".into()));
        }
        Ok(())
    }
}
