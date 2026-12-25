//! Gemini CLI adapter: JSONC patch for `~/.gemini/settings.json`.
//!
//! Adds a FormaDeck custom theme under `ui.customThemes`, selects it with
//! `ui.theme`, and merges lifecycle hooks without wiping user hook groups.

use std::path::PathBuf;

use serde_json::{json, Value};
use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::common::{
    adapter_err, read_optional_text, require_home, resolve_home, tilde, write_bytes_atomic,
    PlanBuilder, SOURCE_GEMINI,
};
use super::jsonc::{
    ensure_object_property, remove_object_property, set_object_property, validate_optional_object,
    JsoncDocument, JsoncHookSpec,
};

pub const ADAPTER_ID: &str = "gemini-cli";

/// Prefix of the custom theme key FormaDeck owns in Gemini settings.
pub(crate) const GEMINI_THEME_PREFIX: &str = "FormaDeck ";

const HOOK_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("BeforeAgent", None),
    ("BeforeTool", Some("*")),
    ("AfterTool", Some("*")),
    ("AfterAgent", None),
    ("SessionEnd", None),
];

/// Gemini CLI coding-agent adapter.
#[derive(Debug, Clone)]
pub struct GeminiAdapter {
    home: Option<PathBuf>,
}

impl GeminiAdapter {
    pub fn new() -> Self {
        Self {
            home: resolve_home(),
        }
    }

    pub fn with_home(home: impl Into<PathBuf>) -> Self {
        Self {
            home: Some(home.into()),
        }
    }

    pub fn settings_path(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".gemini")
            .join("settings.json"))
    }

    fn apply_theme_sync(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        theme.validate()?;
        let settings_path = self.settings_path()?;
        let before = read_optional_text(&settings_path)?.unwrap_or_default();
        let after = patch_gemini_settings(&before, theme, ADAPTER_ID)?;

        let mut plan = PlanBuilder::new(ADAPTER_ID, settings_path.display().to_string());
        plan.apply_text_file(
            &settings_path,
            &tilde(".gemini/settings.json"),
            &after,
            false,
        )?;
        Ok(plan.finish())
    }

    fn reset_sync(&self) -> CoreResult<()> {
        let settings_path = self.settings_path()?;
        if let Some(before) = read_optional_text(&settings_path)? {
            if !before.trim().is_empty() {
                if let Some(after) = reset_gemini_settings(&before, ADAPTER_ID)? {
                    if after != before {
                        write_bytes_atomic(&settings_path, after.as_bytes(), false)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Default for GeminiAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl TargetAdapter for GeminiAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Gemini CLI"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Agent
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        let home = self.home.clone();
        Box::pin(async move {
            Ok(home.is_some_and(|home| home.join(".gemini").is_dir()))
        })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let theme = theme.clone();
        Box::pin(async move { self.apply_theme_sync(&theme) })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn gemini_hook_spec() -> JsoncHookSpec {
    JsoncHookSpec {
        source: SOURCE_GEMINI,
        events: HOOK_EVENTS,
        handler_name: Some("formadeck-uiflow"),
        timeout_secs: None,
    }
}

pub(crate) fn gemini_theme_name(theme: &ThemeManifest) -> String {
    format!("{GEMINI_THEME_PREFIX}{}", theme.name)
}

fn gemini_custom_theme(theme: &ThemeManifest) -> Value {
    let tokens = &theme.tokens;
    json!({
        "name": gemini_theme_name(theme),
        "type": "custom",
        "background": {
            "primary": tokens.background,
            "diff": {
                "added": tokens.success,
                "removed": tokens.danger
            }
        },
        "text": {
            "primary": tokens.foreground,
            "secondary": tokens.muted_foreground,
            "link": tokens.info,
            "accent": tokens.accent,
            "response": tokens.foreground
        },
        "border": { "default": tokens.border },
        "status": {
            "success": tokens.success,
            "warning": tokens.warning,
            "error": tokens.danger
        },
        "ui": {
            "comment": tokens.muted_foreground,
            "symbol": tokens.info,
            "active": tokens.accent,
            "focus": tokens.accent,
            "gradient": [tokens.accent, tokens.info, tokens.warning]
        }
    })
}

/// Patch Gemini settings JSONC text.
pub(crate) fn patch_gemini_settings(
    original: &str,
    theme: &ThemeManifest,
    adapter: &str,
) -> CoreResult<String> {
    let mut doc = JsoncDocument::parse(original, adapter)?;
    let snapshot = doc.snapshot().cloned();
    if let Some(root) = &snapshot {
        if !root.is_object() {
            return Err(adapter_err(adapter, "settings root must be a JSON object"));
        }
    }
    validate_optional_object(snapshot.as_ref(), "ui", adapter)?;
    validate_optional_object(
        snapshot.as_ref().and_then(|root| root.get("ui")),
        "customThemes",
        adapter,
    )?;

    let theme_name = gemini_theme_name(theme);
    let theme_value = gemini_custom_theme(theme);
    {
        let root = doc.root_object(adapter)?;
        let ui = ensure_object_property(&root, "ui");
        let custom_themes = ensure_object_property(&ui, "customThemes");
        let existing_theme = snapshot
            .as_ref()
            .and_then(|root| root.get("ui"))
            .and_then(|ui| ui.get("customThemes"))
            .and_then(|themes| themes.get(&theme_name));
        if existing_theme != Some(&theme_value) {
            set_object_property(&custom_themes, &theme_name, &theme_value);
        }
        let desired_ui_theme = Value::String(theme_name.clone());
        let existing_ui_theme = snapshot
            .as_ref()
            .and_then(|root| root.get("ui"))
            .and_then(|ui| ui.get("theme"));
        if existing_ui_theme != Some(&desired_ui_theme) {
            set_object_property(&ui, "theme", &desired_ui_theme);
        }
    }

    let spec = gemini_hook_spec();
    doc.merge_managed_hooks(adapter, &spec)?;
    Ok(doc.to_text())
}

fn reset_gemini_settings(original: &str, adapter: &str) -> CoreResult<Option<String>> {
    let mut doc = JsoncDocument::parse(original, adapter)?;
    let snapshot = doc.snapshot().cloned();
    if let Some(root) = &snapshot {
        if !root.is_object() {
            return Err(adapter_err(adapter, "settings root must be a JSON object"));
        }
    }

    let mut changed = doc.remove_managed_hooks(adapter, SOURCE_GEMINI)?;

    let ui_snapshot = snapshot.as_ref().and_then(|root| root.get("ui"));
    let managed_theme_keys: Vec<String> = ui_snapshot
        .and_then(|ui| ui.get("customThemes"))
        .and_then(Value::as_object)
        .map(|themes| {
            themes
                .keys()
                .filter(|key| key.starts_with(GEMINI_THEME_PREFIX))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let managed_ui_theme = ui_snapshot
        .and_then(|ui| ui.get("theme"))
        .and_then(Value::as_str)
        .is_some_and(|name| name.starts_with(GEMINI_THEME_PREFIX));

    if !managed_theme_keys.is_empty() || managed_ui_theme {
        let root = doc.root_object(adapter)?;
        let ui = ensure_object_property(&root, "ui");
        if !managed_theme_keys.is_empty() {
            let custom_themes = ensure_object_property(&ui, "customThemes");
            for key in &managed_theme_keys {
                remove_object_property(&custom_themes, key);
            }
        }
        if managed_ui_theme {
            remove_object_property(&ui, "theme");
        }
        changed = true;
    }

    if !changed {
        return Ok(None);
    }
    let text = doc.to_text();
    if text == original {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}
