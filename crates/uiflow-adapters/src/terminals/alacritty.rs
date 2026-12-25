//! Alacritty adapter: `toml_edit` `SetKey` operations for `alacritty.toml`.

use std::path::{Path, PathBuf};

use serde_json::Value as JsonValue;
use uiflow_core::{
    BoxFuture, CoreResult, PatchOp, PatchPlan, TargetAdapter, TargetKind, TerminalCursorStyle,
    ThemeManifest,
};

use super::patchkit::{
    build_config_patch, composite_over, env_dirs_from_env, normalize_color, ConfigFormat, EnvDirs,
    FilePatchSet,
};

pub const ADAPTER_ID: &str = "terminal.alacritty";

/// Default Alacritty TOML config path.
pub fn default_config_path(env: &EnvDirs) -> PathBuf {
    env.config_home.join("alacritty").join("alacritty.toml")
}

/// Alacritty target adapter.
#[derive(Debug, Clone)]
pub struct AlacrittyAdapter {
    config_path: PathBuf,
}

impl AlacrittyAdapter {
    pub fn new(config_path: impl Into<PathBuf>) -> Self {
        Self {
            config_path: config_path.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_config_path(env))
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// Plan TOML key operations for `alacritty.toml`.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let ops = build_ops(theme)?;
        let primary = build_config_patch(self.config_path.clone(), ConfigFormat::Toml, ops)?;
        Ok(FilePatchSet::new(ADAPTER_ID, primary, Vec::new()))
    }

    /// Alacritty settings are patched in place and no generated files are
    /// owned by FormaDeck, so reset leaves the user's `alacritty.toml` intact.
    pub fn reset_sync(&self) -> CoreResult<()> {
        Ok(())
    }
}

impl TargetAdapter for AlacrittyAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Alacritty"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.config_path.exists()) })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

/// Build the ordered TOML `SetKey` operations for the theme.
pub fn build_ops(theme: &ThemeManifest) -> CoreResult<Vec<PatchOp>> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let terminal = &theme.ergonomics.terminal;

    let mut ops = Vec::new();
    let mut set = |path: &str, value: JsonValue| {
        ops.push(PatchOp::SetKey {
            path: path.to_string(),
            value,
        });
    };

    set(
        "colors.primary.background",
        JsonValue::String(normalize_color(&tokens.background)?),
    );
    set(
        "colors.primary.foreground",
        JsonValue::String(normalize_color(&tokens.foreground)?),
    );
    set(
        "colors.cursor.cursor",
        JsonValue::String(normalize_color(&tokens.cursor)?),
    );
    set(
        "colors.cursor.text",
        JsonValue::String(normalize_color(&tokens.background)?),
    );
    set(
        "colors.selection.text",
        JsonValue::String(normalize_color(&tokens.foreground)?),
    );
    set(
        "colors.selection.background",
        JsonValue::String(composite_over(&tokens.selection, &tokens.background)?),
    );

    let normal_names = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    for (index, name) in normal_names.iter().enumerate() {
        set(
            &format!("colors.normal.{name}"),
            JsonValue::String(normalize_color(&tokens.ansi[index])?),
        );
    }
    for (index, name) in normal_names.iter().enumerate() {
        set(
            &format!("colors.bright.{name}"),
            JsonValue::String(normalize_color(&tokens.ansi[index + 8])?),
        );
    }

    set(
        "font.normal.family",
        JsonValue::String(typography.mono_family.clone()),
    );
    set(
        "font.size",
        serde_json::Number::from_f64(typography.mono_size_px)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::from(13)),
    );
    set(
        "cursor.style.shape",
        JsonValue::String(
            match terminal.cursor_style {
                TerminalCursorStyle::Bar => "Beam",
                TerminalCursorStyle::Block => "Block",
                TerminalCursorStyle::Underline => "Underline",
            }
            .to_string(),
        ),
    );
    set(
        "cursor.style.blinking",
        JsonValue::String(if terminal.cursor_blink { "On" } else { "Off" }.to_string()),
    );
    set(
        "window.opacity",
        serde_json::Number::from_f64(terminal.opacity)
            .map(JsonValue::Number)
            .unwrap_or_else(|| JsonValue::from(1)),
    );
    set("window.padding.x", JsonValue::from(terminal.padding_x_px));
    set("window.padding.y", JsonValue::from(terminal.padding_y_px));
    set(
        "scrolling.history",
        JsonValue::from(terminal.scrollback_lines),
    );

    Ok(ops)
}
