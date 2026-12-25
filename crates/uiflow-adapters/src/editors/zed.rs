//! Zed adapter: JSONC settings ops for `settings.json` plus a generated
//! `themes/uiflow.json` theme family.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value as JsonValue};
use uiflow_core::{
    AppearanceMode, BoxFuture, ChatDensity, CoreResult, PatchOp, PatchPlan, TargetAdapter,
    TargetKind, ThemeManifest,
};

use crate::terminals::patchkit::{
    build_config_patch, build_replace_patch, composite_over, env_dirs_from_env, normalize_color,
    remove_file_if_exists, ConfigFormat, EnvDirs, FilePatchSet, Platform,
};

pub const ADAPTER_ID: &str = "editor.zed";

/// Zed theme name used in generated themes and `settings.json`.
pub fn theme_label(theme: &ThemeManifest) -> String {
    format!("FormaDeck {}", theme.name)
}

/// Default Zed settings path (`~/.config/zed/settings.json`, or `%APPDATA%\Zed`).
pub fn default_settings_path(env: &EnvDirs) -> PathBuf {
    match env.platform {
        Platform::Windows => env.app_data.join("Zed").join("settings.json"),
        Platform::Linux | Platform::MacOs => env.config_home.join("zed").join("settings.json"),
    }
}

/// Default Zed themes directory (`<settings dir>/themes`).
pub fn default_themes_dir(env: &EnvDirs) -> PathBuf {
    default_settings_path(env)
        .parent()
        .map(|dir| dir.join("themes"))
        .unwrap_or_else(|| env.config_home.join("zed").join("themes"))
}

/// Zed target adapter.
#[derive(Debug, Clone)]
pub struct ZedAdapter {
    settings_path: PathBuf,
    themes_dir: PathBuf,
}

impl ZedAdapter {
    pub fn new(settings_path: impl Into<PathBuf>, themes_dir: impl Into<PathBuf>) -> Self {
        Self {
            settings_path: settings_path.into(),
            themes_dir: themes_dir.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_settings_path(env), default_themes_dir(env))
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn themes_dir(&self) -> &Path {
        &self.themes_dir
    }

    pub fn theme_file_path(&self) -> PathBuf {
        self.themes_dir.join("uiflow.json")
    }

    /// Plan settings ops and the generated theme family artifact.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let label = theme_label(theme);
        let artifact =
            build_replace_patch(self.theme_file_path(), render_theme_family(theme, &label)?)?;
        let ops = build_settings_ops(theme, &label)?;
        let primary = build_config_patch(self.settings_path.clone(), ConfigFormat::Jsonc, ops)?;
        Ok(FilePatchSet::new(ADAPTER_ID, primary, vec![artifact]))
    }

    /// Remove the generated `uiflow.json` theme family only.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.theme_file_path())
    }
}

impl TargetAdapter for ZedAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Zed"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Editor
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.settings_path.exists() || self.theme_file_path().exists()) })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

/// Render the generated Zed theme family JSON.
pub fn render_theme_family(theme: &ThemeManifest, label: &str) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let background = normalize_color(&tokens.background)?;
    let surface = normalize_color(&tokens.surface)?;
    let surface_elevated = normalize_color(&tokens.surface_elevated)?;
    let foreground = normalize_color(&tokens.foreground)?;
    let muted = normalize_color(&tokens.muted_foreground)?;
    let border = normalize_color(&tokens.border)?;
    let accent = normalize_color(&tokens.accent)?;
    let warning = normalize_color(&tokens.warning)?;
    let cursor = normalize_color(&tokens.cursor)?;
    let selection = composite_over(&tokens.selection, &tokens.background)?;
    let selection_soft = normalize_color(&tokens.selection)?;
    let ansi: Vec<String> = tokens
        .ansi
        .iter()
        .map(|color| normalize_color(color))
        .collect::<CoreResult<Vec<_>>>()?;

    let mut style = Map::new();
    let mut put = |key: &str, value: &str| {
        style.insert(key.to_string(), JsonValue::String(value.to_string()));
    };
    put("border", &border);
    put("border.variant", &border);
    put("border.focused", &accent);
    put("background", &surface);
    put("surface.background", &surface);
    put("elevated_surface.background", &surface_elevated);
    put("editor.background", &background);
    put("editor.foreground", &foreground);
    put("editor.gutter.background", &background);
    put("editor.line_number", &muted);
    put("editor.active_line_number", &foreground);
    put("editor.active_line.background", &surface);
    put(
        "editor.document_highlight.read_background",
        &surface_elevated,
    );
    put("editor.selection.background", &selection_soft);
    put("editor.cursor", &cursor);
    put("text", &foreground);
    put("text.muted", &muted);
    put("text.accent", &accent);
    put("text.placeholder", &muted);
    put("element.background", &surface_elevated);
    put("element.hover", &surface_elevated);
    put("element.active", &surface_elevated);
    put("element.selected", &selection);
    put("element.disabled", &muted);
    put("panel.background", &surface);
    put("panel.focused_border", &accent);
    put("title_bar.background", &surface);
    put("title_bar.inactive_background", &surface);
    put("tab_bar.background", &surface);
    put("tab.active_background", &background);
    put("tab.inactive_background", &surface);
    put("tab.active_foreground", &foreground);
    put("tab.inactive_foreground", &muted);
    put("toolbar.background", &surface);
    put("toolbar.foreground", &foreground);
    put("status_bar.background", &surface_elevated);
    put("status_bar.foreground", &foreground);
    put("scrollbar.thumb.background", &surface_elevated);
    put("scrollbar.thumb.hover_background", &border);
    put("terminal.background", &background);
    put("terminal.foreground", &foreground);
    put("terminal.bright_foreground", &foreground);
    put("terminal.dim_foreground", &muted);
    let ansi_names = [
        "terminal.ansi.black",
        "terminal.ansi.red",
        "terminal.ansi.green",
        "terminal.ansi.yellow",
        "terminal.ansi.blue",
        "terminal.ansi.magenta",
        "terminal.ansi.cyan",
        "terminal.ansi.white",
        "terminal.ansi.bright_black",
        "terminal.ansi.bright_red",
        "terminal.ansi.bright_green",
        "terminal.ansi.bright_yellow",
        "terminal.ansi.bright_blue",
        "terminal.ansi.bright_magenta",
        "terminal.ansi.bright_cyan",
        "terminal.ansi.bright_white",
    ];
    for (name, color) in ansi_names.iter().zip(ansi.iter()) {
        put(name, color);
    }
    style.insert(
        "players".into(),
        json!([
            {
                "cursor": cursor,
                "background": background,
                "foreground": foreground,
                "selection": selection_soft
            }
        ]),
    );
    style.insert(
        "syntax".into(),
        json!({
            "attribute": { "color": ansi[3] },
            "boolean": { "color": warning },
            "comment": { "color": muted, "font_style": "italic" },
            "comment.doc": { "color": muted, "font_style": "italic" },
            "constant": { "color": warning },
            "constructor": { "color": ansi[6] },
            "embedded": { "color": foreground },
            "emphasis": { "color": foreground, "font_style": "italic" },
            "entity": { "color": ansi[6] },
            "function": { "color": ansi[4] },
            "function.builtin": { "color": ansi[4] },
            "keyword": { "color": ansi[5] },
            "number": { "color": ansi[3] },
            "operator": { "color": accent },
            "property": { "color": foreground },
            "punctuation": { "color": foreground },
            "punctuation.bracket": { "color": foreground },
            "string": { "color": ansi[2] },
            "string.escape": { "color": ansi[6] },
            "string.special": { "color": ansi[6] },
            "tag": { "color": ansi[1] },
            "text.literal": { "color": ansi[2] },
            "type": { "color": ansi[6] },
            "variable": { "color": foreground },
            "variable.special": { "color": ansi[5] },
            "variant": { "color": ansi[1] }
        }),
    );

    let appearance = match theme.appearance {
        AppearanceMode::Light => "light",
        AppearanceMode::Dark | AppearanceMode::HighContrast => "dark",
    };
    let root = json!({
        "$schema": "https://zed.dev/schema/themes/v0.2.0.json",
        "name": label,
        "author": theme.author,
        "themes": [
            {
                "name": label,
                "appearance": appearance,
                "style": JsonValue::Object(style)
            }
        ]
    });
    let mut output = serde_json::to_string_pretty(&root)?;
    output.push('\n');
    Ok(output)
}

/// Build JSONC setting operations for colors and layout/toolbar ergonomics.
pub fn build_settings_ops(theme: &ThemeManifest, label: &str) -> CoreResult<Vec<PatchOp>> {
    let editor = &theme.ergonomics.editor;
    let typography = &theme.typography;
    let density = theme.ergonomics.chat.density;
    let breadcrumbs = !matches!(density, ChatDensity::Compact);

    let mut ops = Vec::new();
    let mut set = |path: &str, value: JsonValue| {
        ops.push(PatchOp::SetKey {
            path: path.to_string(),
            value,
        });
    };

    set("theme", json!(label));
    set("ui_font_family", json!(typography.ui_family));
    set("ui_font_size", JsonValue::from(typography.ui_size_px));
    set("buffer_font_family", json!(typography.mono_family));
    set("buffer_font_size", JsonValue::from(typography.mono_size_px));
    set(
        "buffer_line_height",
        json!({ "custom": typography.line_height }),
    );
    set("buffer_font_features.liga", json!(typography.ligatures));
    set("tab_size", json!(editor.tab_width));
    set(
        "cursor_shape",
        json!(match editor.cursor_style {
            uiflow_core::EditorCursorStyle::Line => "bar",
            uiflow_core::EditorCursorStyle::Block => "block",
            uiflow_core::EditorCursorStyle::Underline => "underline",
        }),
    );
    set(
        "minimap.show",
        json!(if editor.minimap { "always" } else { "never" }),
    );
    set(
        "soft_wrap",
        json!(if editor.wrap_lines {
            "editor_width"
        } else {
            "none"
        }),
    );
    set("project_panel.dock", json!("left"));
    set("outline_panel.dock", json!("left"));
    set("collaboration_panel.dock", json!("right"));
    set("terminal.dock", json!("bottom"));
    set("terminal.font_family", json!(typography.mono_family));
    set(
        "terminal.font_size",
        JsonValue::from(typography.mono_size_px),
    );
    set("status_bar.show", json!(true));
    set("tab_bar.show", json!(true));
    set("toolbar.breadcrumbs", json!(breadcrumbs));

    Ok(ops)
}
