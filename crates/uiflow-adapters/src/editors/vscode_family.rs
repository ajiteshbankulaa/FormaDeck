//! Shared VS Code-family adapter for VS Code, Cursor, and Windsurf.
//!
//! It generates a local live theme extension (manifest, color theme JSON, and
//! activation script) and patches the editor's `settings.json` with JSONC ops
//! for colors plus layout/toolbar, font, ligature, minimap, and density settings.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value as JsonValue};
use uiflow_core::{
    AppearanceMode, BoxFuture, ChatDensity, CoreResult, PatchOp, PatchPlan, TargetAdapter,
    TargetKind, ThemeManifest,
};

use crate::terminals::patchkit::{
    apply_ops, build_config_patch, build_replace_patch, composite_over, env_dirs_from_env,
    normalize_color, remove_dir_if_exists, ConfigFormat, EnvDirs, FilePatchSet, Platform,
};

/// Extension version pinned so the generated folder name is stable across
/// theme syncs (VS Code scans `<publisher>.<name>-<version>`).
pub const EXTENSION_VERSION: &str = "1.0.0";
/// Folder name of the generated live theme extension.
pub const EXTENSION_FOLDER: &str = "formadeck.uiflow-theme-1.0.0";

/// Supported editors in the VS Code family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VSCodeBrand {
    VsCode,
    Cursor,
    Windsurf,
    Antigravity,
}

impl VSCodeBrand {
    /// Stable adapter id fragment.
    pub fn adapter_id(self) -> &'static str {
        match self {
            Self::VsCode => "editor.vscode",
            Self::Cursor => "editor.cursor",
            Self::Windsurf => "editor.windsurf",
            Self::Antigravity => "editor.antigravity",
        }
    }

    /// Human-readable editor name.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::VsCode => "Visual Studio Code",
            Self::Cursor => "Cursor",
            Self::Windsurf => "Windsurf",
            Self::Antigravity => "Antigravity",
        }
    }

    /// Per-user config directory name (`Code`, `Cursor`, `Windsurf`, `Antigravity`).
    pub fn user_dir_name(self) -> &'static str {
        match self {
            Self::VsCode => "Code",
            Self::Cursor => "Cursor",
            Self::Windsurf => "Windsurf",
            Self::Antigravity => "Antigravity",
        }
    }

    /// Home dot-directory that holds the extensions folder.
    pub fn dot_dir_name(self) -> &'static str {
        match self {
            Self::VsCode => ".vscode",
            Self::Cursor => ".cursor",
            Self::Windsurf => ".windsurf",
            Self::Antigravity => ".antigravity",
        }
    }
}

/// Theme label contributed by the generated extension and selected in settings.
pub fn theme_label(theme: &ThemeManifest) -> String {
    format!("FormaDeck {}", theme.name)
}

/// Default `settings.json` path for `brand`.
pub fn default_settings_path(brand: VSCodeBrand, env: &EnvDirs) -> PathBuf {
    let base = match env.platform {
        Platform::MacOs | Platform::Windows => &env.app_data,
        Platform::Linux => &env.config_home,
    };
    base.join(brand.user_dir_name())
        .join("User")
        .join("settings.json")
}

/// Default extensions directory for `brand`.
pub fn default_extensions_dir(brand: VSCodeBrand, env: &EnvDirs) -> PathBuf {
    env.home.join(brand.dot_dir_name()).join("extensions")
}

/// Parameterized VS Code / Cursor / Windsurf adapter.
#[derive(Debug, Clone)]
pub struct VSCodeFamilyAdapter {
    brand: VSCodeBrand,
    settings_path: PathBuf,
    extensions_dir: PathBuf,
}

impl VSCodeFamilyAdapter {
    pub fn new(
        brand: VSCodeBrand,
        settings_path: impl Into<PathBuf>,
        extensions_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            brand,
            settings_path: settings_path.into(),
            extensions_dir: extensions_dir.into(),
        }
    }

    pub fn from_env(brand: VSCodeBrand) -> Self {
        Self::from_env_dirs(brand, &env_dirs_from_env())
    }

    pub fn from_env_dirs(brand: VSCodeBrand, env: &EnvDirs) -> Self {
        Self::new(
            brand,
            default_settings_path(brand, env),
            default_extensions_dir(brand, env),
        )
    }

    pub fn brand(&self) -> VSCodeBrand {
        self.brand
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn extensions_dir(&self) -> &Path {
        &self.extensions_dir
    }

    /// Directory of the generated live theme extension.
    pub fn extension_dir(&self) -> PathBuf {
        self.extensions_dir.join(EXTENSION_FOLDER)
    }

    /// Official Antigravity UI Theme Plugin directory (`<home>/.gemini/config/plugins/formadeck-theme`).
    /// Derived from `extensions_dir` (`<home>/.antigravity/extensions`) so isolated temp-dir
    /// tests never touch the user's real home directory.
    pub fn antigravity_plugin_dir(&self) -> Option<PathBuf> {
        if self.brand != VSCodeBrand::Antigravity {
            return None;
        }
        let home = self.extensions_dir.parent()?.parent()?;
        Some(
            home.join(".gemini")
                .join("config")
                .join("plugins")
                .join("formadeck-theme"),
        )
    }

    /// Plan the extension files and JSONC settings ops.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let label = theme_label(theme);
        let extension_dir = self.extension_dir();

        let mut artifacts = vec![
            build_replace_patch(
                extension_dir.join("package.json"),
                render_extension_manifest(theme, &label)?,
            )?,
            build_replace_patch(extension_dir.join("extension.js"), EXTENSION_JS.to_string())?,
            build_replace_patch(
                extension_dir.join("themes").join("uiflow-color-theme.json"),
                render_color_theme(theme, &label)?,
            )?,
        ];

        // Also generate a real Antigravity UI Theme Plugin so Chat, Home, Sidebar,
        // and cards re-theme natively alongside the VS Code editor pane.
        if let Some(plugin_dir) = self.antigravity_plugin_dir() {
            artifacts.push(build_replace_patch(
                plugin_dir.join("plugin.json"),
                render_antigravity_plugin_manifest()?,
            )?);
            artifacts.push(build_replace_patch(
                plugin_dir.join("themes").join("formadeck-active.json"),
                render_antigravity_theme_plugin(theme)?,
            )?);
        }

        let ops = build_settings_ops(theme, &label)?;
        let primary = build_config_patch(self.settings_path.clone(), ConfigFormat::Jsonc, ops)?;
        Ok(FilePatchSet::new(
            self.brand.adapter_id(),
            primary,
            artifacts,
        ))
    }

    /// Remove the generated live theme extension directory (plus Antigravity UI plugin)
    /// and clear FormaDeck's live `workbench.colorCustomizations` / theme selection.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_dir_if_exists(&self.extension_dir())?;
        if let Some(plugin_dir) = self.antigravity_plugin_dir() {
            remove_dir_if_exists(&plugin_dir)?;
        }
        if self.settings_path.is_file() {
            if let Ok(before) = std::fs::read_to_string(&self.settings_path) {
                let mut ops = vec![PatchOp::RemoveKey {
                    path: "[\"workbench.colorCustomizations\"]".to_string(),
                }];
                let is_formadeck_theme = before.contains("\"FormaDeck ");
                if is_formadeck_theme {
                    ops.push(PatchOp::RemoveKey {
                        path: "[\"workbench.colorTheme\"]".to_string(),
                    });
                }
                if let Ok(after) = apply_ops(ConfigFormat::Jsonc, &before, &ops) {
                    if after != before {
                        std::fs::write(&self.settings_path, after)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl TargetAdapter for VSCodeFamilyAdapter {
    fn id(&self) -> &str {
        self.brand.adapter_id()
    }

    fn display_name(&self) -> &str {
        self.brand.display_name()
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Editor
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.settings_path.exists() || self.extension_dir().exists()) })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn ui_theme_kind(appearance: AppearanceMode) -> &'static str {
    match appearance {
        AppearanceMode::Dark => "vs-dark",
        AppearanceMode::Light => "vs",
        AppearanceMode::HighContrast => "hc-black",
    }
}

fn color_theme_type(appearance: AppearanceMode) -> &'static str {
    match appearance {
        AppearanceMode::Dark => "dark",
        AppearanceMode::Light => "light",
        AppearanceMode::HighContrast => "hc",
    }
}

/// Generated `extension.js` that watches the live theme file and reloads the
/// active FormaDeck theme.
pub const EXTENSION_JS: &str = r#"// Generated by FormaDeck. Live theme bridge for VS Code-family editors.
"use strict";

const fs = require("fs");
const path = require("path");
const vscode = require("vscode");

function activate(context) {
  const themeFile = path.join(context.extensionPath, "themes", "uiflow-color-theme.json");
  let timer = null;
  const listener = () => {
    if (timer) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      const configuration = vscode.workspace.getConfiguration("workbench");
      const active = configuration.get("colorTheme");
      if (typeof active === "string" && active.indexOf("FormaDeck ") === 0) {
        vscode.commands.executeCommand("workbench.action.reloadWindow");
      }
    }, 250);
  };
  fs.watchFile(themeFile, { interval: 1000 }, listener);
  context.subscriptions.push({
    dispose() {
      if (timer) {
        clearTimeout(timer);
      }
      fs.unwatchFile(themeFile, listener);
    },
  });
}

function deactivate() {}

module.exports = { activate, deactivate };
"#;

/// Render the extension `package.json`.
pub fn render_extension_manifest(theme: &ThemeManifest, label: &str) -> CoreResult<String> {
    let manifest = json!({
        "name": "uiflow-theme",
        "displayName": "FormaDeck Live Theme",
        "description": "Live local theme generated by FormaDeck from L1_THEME manifests.",
        "publisher": "formadeck",
        "version": EXTENSION_VERSION,
        "license": "Apache-2.0",
        "engines": { "vscode": "^1.85.0" },
        "categories": ["Themes"],
        "activationEvents": ["onStartupFinished"],
        "main": "./extension.js",
        "contributes": {
            "themes": [
                {
                    "label": label,
                    "uiTheme": ui_theme_kind(theme.appearance),
                    "path": "./themes/uiflow-color-theme.json"
                }
            ]
        }
    });
    let mut output = serde_json::to_string_pretty(&manifest)?;
    output.push('\n');
    Ok(output)
}

/// Render the generated `uiflow-color-theme.json` color theme.
pub fn render_color_theme(theme: &ThemeManifest, label: &str) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let background = normalize_color(&tokens.background)?;
    let surface = normalize_color(&tokens.surface)?;
    let surface_elevated = normalize_color(&tokens.surface_elevated)?;
    let foreground = normalize_color(&tokens.foreground)?;
    let muted = normalize_color(&tokens.muted_foreground)?;
    let border = normalize_color(&tokens.border)?;
    let accent = normalize_color(&tokens.accent)?;
    let accent_foreground = normalize_color(&tokens.accent_foreground)?;
    let success = normalize_color(&tokens.success)?;
    let warning = normalize_color(&tokens.warning)?;
    let danger = normalize_color(&tokens.danger)?;
    let info = normalize_color(&tokens.info)?;
    let selection = normalize_color(&tokens.selection)?;
    let selection_opaque = composite_over(&tokens.selection, &tokens.background)?;
    let cursor = normalize_color(&tokens.cursor)?;

    let ansi: Vec<String> = tokens
        .ansi
        .iter()
        .map(|color| normalize_color(color))
        .collect::<CoreResult<Vec<_>>>()?;

    let mut colors = Map::new();
    let mut put = |key: &str, value: &str| {
        colors.insert(key.to_string(), JsonValue::String(value.to_string()));
    };
    put("foreground", &foreground);
    put("focusBorder", &accent);
    put("widget.shadow", &background);
    put("editor.background", &background);
    put("editor.foreground", &foreground);
    put("editorCursor.foreground", &cursor);
    put("editor.selectionBackground", &selection);
    put("editor.inactiveSelectionBackground", &surface_elevated);
    put("editor.lineHighlightBackground", &surface);
    put("editorLineNumber.foreground", &muted);
    put("editorLineNumber.activeForeground", &accent);
    put("editorGutter.background", &background);
    put("editorIndentGuide.background1", &border);
    put("editorIndentGuide.activeBackground1", &accent);
    put("editorWidget.background", &surface_elevated);
    put("editorWidget.border", &border);
    put("editorGroup.border", &border);
    put("editorGroupHeader.tabsBackground", &surface);
    put("activityBar.background", &surface);
    put("activityBar.foreground", &foreground);
    put("activityBar.inactiveForeground", &muted);
    put("activityBar.border", &border);
    put("activityBarBadge.background", &accent);
    put("activityBarBadge.foreground", &accent_foreground);
    put("sideBar.background", &surface);
    put("sideBar.foreground", &foreground);
    put("sideBar.border", &border);
    put("sideBarTitle.foreground", &foreground);
    put("sideBarSectionHeader.background", &surface_elevated);
    put("panel.background", &surface);
    put("panel.border", &border);
    put("panelTitle.activeBorder", &accent);
    put("panelTitle.activeForeground", &foreground);
    put("panelTitle.inactiveForeground", &muted);
    put("statusBar.background", &surface_elevated);
    put("statusBar.foreground", &foreground);
    put("statusBar.border", &border);
    put("statusBar.noFolderBackground", &surface_elevated);
    put("statusBar.debuggingBackground", &warning);
    put("statusBarItem.errorBackground", &danger);
    put("statusBarItem.warningBackground", &warning);
    put("tab.activeBackground", &background);
    put("tab.activeForeground", &foreground);
    put("tab.inactiveBackground", &surface);
    put("tab.inactiveForeground", &muted);
    put("tab.border", &border);
    put("tab.activeBorderTop", &accent);
    put("titleBar.activeBackground", &surface);
    put("titleBar.activeForeground", &foreground);
    put("titleBar.inactiveBackground", &surface);
    put("titleBar.inactiveForeground", &muted);
    put("titleBar.border", &border);
    put("menu.background", &surface);
    put("menu.foreground", &foreground);
    put("menu.selectionBackground", &accent);
    put("menu.selectionForeground", &accent_foreground);
    put("input.background", &surface_elevated);
    put("input.foreground", &foreground);
    put("input.border", &border);
    put("input.placeholderForeground", &muted);
    put("dropdown.background", &surface_elevated);
    put("dropdown.foreground", &foreground);
    put("button.background", &accent);
    put("button.foreground", &accent_foreground);
    put("button.hoverBackground", &info);
    put("badge.background", &accent);
    put("badge.foreground", &accent_foreground);
    put("scrollbarSlider.background", &surface_elevated);
    put("scrollbarSlider.hoverBackground", &border);
    put("scrollbarSlider.activeBackground", &accent);
    put("list.activeSelectionBackground", &selection_opaque);
    put("list.activeSelectionForeground", &foreground);
    put("list.hoverBackground", &surface_elevated);
    put("list.inactiveSelectionBackground", &surface_elevated);
    put("list.highlightForeground", &accent);
    put("notifications.background", &surface_elevated);
    put("notifications.border", &border);
    put("terminal.background", &background);
    put("terminal.foreground", &foreground);
    put("terminalCursor.foreground", &cursor);
    put("terminal.selectionBackground", &selection);
    let ansi_names = [
        "ansiBlack",
        "ansiRed",
        "ansiGreen",
        "ansiYellow",
        "ansiBlue",
        "ansiMagenta",
        "ansiCyan",
        "ansiWhite",
        "ansiBrightBlack",
        "ansiBrightRed",
        "ansiBrightGreen",
        "ansiBrightYellow",
        "ansiBrightBlue",
        "ansiBrightMagenta",
        "ansiBrightCyan",
        "ansiBrightWhite",
    ];
    for (name, color) in ansi_names.iter().zip(ansi.iter()) {
        put(&format!("terminal.{name}"), color);
    }
    put("gitDecoration.addedResourceForeground", &success);
    put("gitDecoration.modifiedResourceForeground", &warning);
    put("gitDecoration.deletedResourceForeground", &danger);
    put("gitDecoration.untrackedResourceForeground", &info);
    put("editorError.foreground", &danger);
    put("editorWarning.foreground", &warning);
    put("editorInfo.foreground", &info);
    put("editorHint.foreground", &muted);

    let token_colors = json!([
        { "settings": { "background": background, "foreground": foreground } },
        {
            "name": "Comment",
            "scope": ["comment", "punctuation.definition.comment"],
            "settings": { "foreground": muted, "fontStyle": "italic" }
        },
        {
            "name": "String",
            "scope": ["string", "punctuation.definition.string"],
            "settings": { "foreground": ansi[2] }
        },
        {
            "name": "Number",
            "scope": ["constant.numeric", "constant.language"],
            "settings": { "foreground": ansi[3] }
        },
        {
            "name": "Keyword",
            "scope": ["keyword", "storage.type", "storage.modifier"],
            "settings": { "foreground": ansi[5] }
        },
        {
            "name": "Function",
            "scope": ["entity.name.function", "support.function"],
            "settings": { "foreground": ansi[4] }
        },
        {
            "name": "Type",
            "scope": ["entity.name.type", "entity.name.class", "support.type"],
            "settings": { "foreground": ansi[6] }
        },
        {
            "name": "Variable",
            "scope": ["variable", "variable.other.readwrite"],
            "settings": { "foreground": foreground }
        },
        {
            "name": "Constant",
            "scope": ["variable.other.constant", "support.constant"],
            "settings": { "foreground": warning }
        },
        {
            "name": "Operator",
            "scope": ["keyword.operator"],
            "settings": { "foreground": accent }
        },
        {
            "name": "Invalid",
            "scope": ["invalid", "invalid.illegal"],
            "settings": { "foreground": danger }
        }
    ]);

    let root = json!({
        "$schema": "vscode://schemas/color-theme",
        "name": label,
        "type": color_theme_type(theme.appearance),
        "colors": JsonValue::Object(colors),
        "tokenColors": token_colors
    });
    let mut output = serde_json::to_string_pretty(&root)?;
    output.push('\n');
    Ok(output)
}

fn css_font_family(family: &str) -> String {
    format!("\"{}\", monospace", family.replace('"', ""))
}

fn opaque_hex(color: &str) -> CoreResult<String> {
    let normalized = normalize_color(color)?;
    Ok(if normalized.len() >= 7 {
        normalized[..7].to_string()
    } else {
        normalized
    })
}

/// Render the Antigravity UI theme plugin manifest (`plugin.json`).
pub fn render_antigravity_plugin_manifest() -> CoreResult<String> {
    let manifest = json!({
        "name": "formadeck-theme",
        "category": "themes",
        "description": "Live FormaDeck unified theme synced from FormaDeck Studio."
    });
    let mut output = serde_json::to_string_pretty(&manifest)?;
    output.push('\n');
    Ok(output)
}

/// Render an Antigravity UI theme JSON (`themes/formadeck-active.json`) with
/// opaque `#rrggbb` core seeds and syntax overrides matching the active pack.
pub fn render_antigravity_theme_plugin(theme: &ThemeManifest) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let mode = match theme.appearance {
        AppearanceMode::Light => "light",
        AppearanceMode::Dark | AppearanceMode::HighContrast => "dark",
    };
    let bg = opaque_hex(&tokens.background)?;
    let surface = opaque_hex(&tokens.surface)?;
    let elevated = opaque_hex(&tokens.surface_elevated)?;
    let fg = opaque_hex(&tokens.foreground)?;
    let muted = opaque_hex(&tokens.muted_foreground)?;
    let border = opaque_hex(&tokens.border)?;
    let accent = opaque_hex(&tokens.accent)?;
    let accent_fg = opaque_hex(&tokens.accent_foreground)?;
    let info = opaque_hex(&tokens.info)?;
    let success = opaque_hex(&tokens.success)?;
    let warning = opaque_hex(&tokens.warning)?;
    let danger = opaque_hex(&tokens.danger)?;
    let ansi_str = opaque_hex(&tokens.ansi[2])?;
    let ansi_num = opaque_hex(&tokens.ansi[3])?;
    let ansi_fn = opaque_hex(&tokens.ansi[4])?;
    let ansi_kw = opaque_hex(&tokens.ansi[5])?;
    let ansi_type = opaque_hex(&tokens.ansi[6])?;

    let payload = json!({
        "id": "formadeck-active",
        "label": "FormaDeck Live",
        "mode": mode,
        "seeds": {
            "background": bg,
            "foreground": fg,
            "primary": accent,
            "primaryForeground": accent_fg,
            "codeForeground": info,
            "sidebar": surface,
            "card": elevated,
            "border": border,
            "cardBorder": border,
            "link": info,
            "success": success,
            "warning": warning,
            "error": danger
        },
        "syntax": {
            "comment": muted,
            "string": ansi_str,
            "number": ansi_num,
            "constant": warning,
            "keyword": ansi_kw,
            "function": ansi_fn,
            "className": ansi_type,
            "operator": accent,
            "variable": fg,
            "deleted": danger,
            "inserted": success
        }
    });
    let mut output = serde_json::to_string_pretty(&payload)?;
    output.push('\n');
    Ok(output)
}

/// Build the focused `workbench.colorCustomizations` object written directly
/// into `settings.json` so VS Code, Antigravity, Cursor, and Windsurf re-theme
/// immediately without needing an extension reload or restart.
pub fn build_live_color_customizations(theme: &ThemeManifest) -> CoreResult<JsonValue> {
    let tokens = &theme.tokens;
    let background = normalize_color(&tokens.background)?;
    let surface = normalize_color(&tokens.surface)?;
    let surface_elevated = normalize_color(&tokens.surface_elevated)?;
    let foreground = normalize_color(&tokens.foreground)?;
    let muted = normalize_color(&tokens.muted_foreground)?;
    let border = normalize_color(&tokens.border)?;
    let accent = normalize_color(&tokens.accent)?;
    let accent_foreground = normalize_color(&tokens.accent_foreground)?;
    let selection = normalize_color(&tokens.selection)?;
    let cursor = normalize_color(&tokens.cursor)?;

    Ok(json!({
        "editor.background": background,
        "editor.foreground": foreground,
        "editorCursor.foreground": cursor,
        "editor.selectionBackground": selection,
        "editor.lineHighlightBackground": surface,
        "editorGutter.background": background,
        "sideBar.background": surface,
        "sideBar.foreground": foreground,
        "sideBar.border": border,
        "activityBar.background": surface,
        "activityBar.foreground": foreground,
        "activityBarBadge.background": accent,
        "activityBarBadge.foreground": accent_foreground,
        "titleBar.activeBackground": surface,
        "titleBar.activeForeground": foreground,
        "statusBar.background": surface_elevated,
        "statusBar.foreground": foreground,
        "tab.activeBackground": background,
        "tab.activeForeground": foreground,
        "tab.inactiveBackground": surface,
        "tab.inactiveForeground": muted,
        "tab.activeBorderTop": accent,
        "panel.background": surface,
        "panel.border": border,
        "terminal.background": background,
        "terminal.foreground": foreground,
        "focusBorder": accent,
        "button.background": accent,
        "button.foreground": accent_foreground,
    }))
}

/// Build JSONC setting operations for colors and layout/toolbar ergonomics.
pub fn build_settings_ops(theme: &ThemeManifest, label: &str) -> CoreResult<Vec<PatchOp>> {
    let editor = &theme.ergonomics.editor;
    let terminal = &theme.ergonomics.terminal;
    let typography = &theme.typography;
    let density = theme.ergonomics.chat.density;

    let activity_bar_location = match density {
        ChatDensity::Compact => "top",
        ChatDensity::Comfortable | ChatDensity::Spacious => "default",
    };
    let tab_height = match density {
        ChatDensity::Compact => "compact",
        ChatDensity::Comfortable | ChatDensity::Spacious => "default",
    };
    let command_center = !matches!(density, ChatDensity::Compact);
    let tree_indent = match density {
        ChatDensity::Compact => 8,
        ChatDensity::Comfortable => 12,
        ChatDensity::Spacious => 16,
    };

    let mut ops = Vec::new();
    let mut set = |path: &str, value: JsonValue| {
        ops.push(PatchOp::SetKey {
            path: path.to_string(),
            value,
        });
    };

    // VS Code settings keys are flat dotted strings, so every key uses a
    // quoted bracket segment instead of nested objects.
    set("[\"workbench.colorTheme\"]", json!(label));
    set(
        "[\"workbench.colorCustomizations\"]",
        build_live_color_customizations(theme)?,
    );
    set(
        "[\"workbench.activityBar.location\"]",
        json!(activity_bar_location),
    );
    set("[\"workbench.sideBar.location\"]", json!("left"));
    set("[\"workbench.panel.defaultLocation\"]", json!("bottom"));
    set("[\"window.commandCenter\"]", json!(command_center));
    set("[\"window.density.editorTabHeight\"]", json!(tab_height));
    set("[\"workbench.tree.indent\"]", json!(tree_indent));
    set(
        "[\"editor.fontFamily\"]",
        json!(css_font_family(&typography.mono_family)),
    );
    set(
        "[\"editor.fontSize\"]",
        JsonValue::from(typography.mono_size_px),
    );
    set(
        "[\"editor.lineHeight\"]",
        JsonValue::from(typography.line_height),
    );
    set("[\"editor.fontLigatures\"]", json!(typography.ligatures));
    set("[\"editor.tabSize\"]", json!(editor.tab_width));
    set(
        "[\"editor.cursorStyle\"]",
        json!(match editor.cursor_style {
            uiflow_core::EditorCursorStyle::Line => "line",
            uiflow_core::EditorCursorStyle::Block => "block",
            uiflow_core::EditorCursorStyle::Underline => "underline",
        }),
    );
    set("[\"editor.minimap.enabled\"]", json!(editor.minimap));
    set(
        "[\"editor.wordWrap\"]",
        json!(if editor.wrap_lines { "on" } else { "off" }),
    );
    set("[\"editor.padding.top\"]", json!(editor.padding_px));
    set(
        "[\"terminal.integrated.fontFamily\"]",
        json!(typography.mono_family),
    );
    set(
        "[\"terminal.integrated.fontSize\"]",
        JsonValue::from(typography.mono_size_px),
    );
    set(
        "[\"terminal.integrated.lineHeight\"]",
        JsonValue::from(typography.line_height),
    );
    set(
        "[\"terminal.integrated.cursorStyle\"]",
        json!(match terminal.cursor_style {
            uiflow_core::TerminalCursorStyle::Bar => "line",
            uiflow_core::TerminalCursorStyle::Block => "block",
            uiflow_core::TerminalCursorStyle::Underline => "underline",
        }),
    );
    set(
        "[\"terminal.integrated.cursorBlinking\"]",
        json!(terminal.cursor_blink),
    );

    Ok(ops)
}
