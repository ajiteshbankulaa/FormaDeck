//! Claude Code adapter: JSONC settings patch for `~/.claude/settings.json`.
//!
//! Sets the FormaDeck theme, points `statusLine` at a generated script, and
//! merges FormaDeck hooks into the `UserPromptSubmit`, `PreToolUse`,
//! `PermissionRequest`, `PostToolUse`, and `Stop` arrays without touching
//! existing user hooks.

use std::path::PathBuf;

use serde_json::{json, Value};
use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::common::{
    adapter_err, hex_to_rgb, managed_theme_label, read_optional_text, remove_file_if_exists,
    require_home, resolve_home, sanitize_inline, tilde, write_bytes_atomic, PlanBuilder,
    MANAGED_THEME_PREFIX, SOURCE_CLAUDE, STATUSLINE_SCRIPT_REL,
};
use super::jsonc::{
    remove_object_property, set_object_property, JsoncDocument, JsoncHookSpec,
};

pub const ADAPTER_ID: &str = "claude-code";

const HOOK_EVENTS: &[(&str, Option<&str>)] = &[
    ("UserPromptSubmit", None),
    ("PreToolUse", Some("*")),
    ("PermissionRequest", Some("*")),
    ("PostToolUse", Some("*")),
    ("Stop", None),
];

/// Claude Code coding-agent adapter.
#[derive(Debug, Clone)]
pub struct ClaudeCodeAdapter {
    home: Option<PathBuf>,
}

impl ClaudeCodeAdapter {
    pub fn new() -> Self {
        Self {
            home: resolve_home(),
        }
    }

    /// Construct an adapter rooted at `home` (useful for tests and portable installs).
    pub fn with_home(home: impl Into<PathBuf>) -> Self {
        Self {
            home: Some(home.into()),
        }
    }

    pub fn settings_path(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".claude")
            .join("settings.json"))
    }

    pub fn statusline_script_path(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?.join(STATUSLINE_SCRIPT_REL))
    }

    fn apply_theme_sync(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        theme.validate()?;
        let settings_path = self.settings_path()?;
        let script_path = self.statusline_script_path()?;

        let before = read_optional_text(&settings_path)?.unwrap_or_default();
        let after = patch_claude_settings(&before, theme, ADAPTER_ID)?;

        let mut plan = PlanBuilder::new(ADAPTER_ID, settings_path.display().to_string());
        plan.apply_text_file(
            &settings_path,
            &tilde(".claude/settings.json"),
            &after,
            false,
        )?;

        let script = render_statusline_script(theme);
        plan.apply_text_file(
            &script_path,
            &tilde(STATUSLINE_SCRIPT_REL),
            &script,
            true,
        )?;
        Ok(plan.finish())
    }

    fn reset_sync(&self) -> CoreResult<()> {
        let settings_path = self.settings_path()?;
        if let Some(before) = read_optional_text(&settings_path)? {
            if !before.trim().is_empty() {
                if let Some(after) = reset_claude_settings(&before, ADAPTER_ID)? {
                    if after != before {
                        write_bytes_atomic(&settings_path, after.as_bytes(), false)?;
                    }
                }
            }
        }
        remove_file_if_exists(&self.statusline_script_path()?)?;
        Ok(())
    }
}

impl Default for ClaudeCodeAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl TargetAdapter for ClaudeCodeAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Claude Code"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Agent
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        let home = self.home.clone();
        Box::pin(async move {
            Ok(home.is_some_and(|home| home.join(".claude").is_dir()))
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

fn claude_hook_spec() -> JsoncHookSpec {
    JsoncHookSpec {
        source: SOURCE_CLAUDE,
        events: HOOK_EVENTS,
        handler_name: None,
        timeout_secs: None,
    }
}

/// Patch Claude Code settings JSONC text. Comments and user keys are preserved.
pub(crate) fn patch_claude_settings(
    original: &str,
    theme: &ThemeManifest,
    adapter: &str,
) -> CoreResult<String> {
    let mut doc = JsoncDocument::parse(original, adapter)?;
    if let Some(root) = doc.snapshot() {
        if !root.is_object() {
            return Err(adapter_err(adapter, "settings root must be a JSON object"));
        }
    }

    let desired_theme = Value::String(managed_theme_label(theme));
    let desired_statusline = json!({
        "type": "command",
        "command": format!("~/{STATUSLINE_SCRIPT_REL}"),
        "padding": 1
    });
    {
        let root = doc.root_object(adapter)?;
        if doc.snapshot().and_then(|value| value.get("theme")) != Some(&desired_theme) {
            set_object_property(&root, "theme", &desired_theme);
        }
        if doc.snapshot().and_then(|value| value.get("statusLine")) != Some(&desired_statusline) {
            set_object_property(&root, "statusLine", &desired_statusline);
        }
    }

    let spec = claude_hook_spec();
    doc.merge_managed_hooks(adapter, &spec)?;
    Ok(doc.to_text())
}

fn reset_claude_settings(original: &str, adapter: &str) -> CoreResult<Option<String>> {
    let mut doc = JsoncDocument::parse(original, adapter)?;
    if let Some(root) = doc.snapshot() {
        if !root.is_object() {
            return Err(adapter_err(adapter, "settings root must be a JSON object"));
        }
    }

    let mut changed = doc.remove_managed_hooks(adapter, SOURCE_CLAUDE)?;

    let managed_theme = doc
        .snapshot()
        .and_then(|value| value.get("theme"))
        .and_then(Value::as_str)
        .is_some_and(|theme| theme.starts_with(MANAGED_THEME_PREFIX));
    let managed_statusline = doc
        .snapshot()
        .and_then(|value| value.get("statusLine"))
        .and_then(|status| status.get("command"))
        .and_then(Value::as_str)
        .is_some_and(|command| command.contains("uiflow-statusline.sh"));

    if managed_theme || managed_statusline {
        let root = doc.root_object(adapter)?;
        if managed_theme {
            remove_object_property(&root, "theme");
        }
        if managed_statusline {
            remove_object_property(&root, "statusLine");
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

fn rgb_escape(rgb: Option<(u8, u8, u8)>, fallback: (u8, u8, u8)) -> String {
    let (red, green, blue) = rgb.unwrap_or(fallback);
    format!("${{ESC}}[38;2;{red};{green};{blue}m")
}

/// Render the Claude Code status line script for `theme`.
pub(crate) fn render_statusline_script(theme: &ThemeManifest) -> String {
    let accent = rgb_escape(hex_to_rgb(&theme.tokens.accent), (88, 166, 255));
    let foreground = rgb_escape(hex_to_rgb(&theme.tokens.foreground), (230, 237, 243));
    let muted = rgb_escape(hex_to_rgb(&theme.tokens.muted_foreground), (139, 148, 158));
    let theme_id = sanitize_inline(&theme.id, 64);
    let theme_name = sanitize_inline(&theme.name, 120);

    format!(
        r#"#!/bin/sh
# Managed by FormaDeck (theme: {theme_id} - {theme_name}). Do not edit; regenerated on apply.
# Reads Claude Code statusLine JSON from stdin and prints a themed status line.
input=$(cat 2>/dev/null || true)
model=""
cwd=""
pct=""
if command -v jq >/dev/null 2>&1; then
  model=$(printf '%s' "$input" | jq -r '.model.display_name // .model.id // empty' 2>/dev/null)
  cwd=$(printf '%s' "$input" | jq -r '.workspace.current_dir // .cwd // empty' 2>/dev/null)
  pct=$(printf '%s' "$input" | jq -r '.context_window.used_percentage // empty' 2>/dev/null)
fi
if [ -n "$cwd" ]; then
  cwd=$(basename "$cwd" 2>/dev/null || printf '%s' "$cwd")
fi
ESC=$(printf '\033')
ACCENT="{accent}"
FG="{foreground}"
MUTED="{muted}"
RESET="${{ESC}}[0m"
out="${{ACCENT}}◆ FormaDeck${{RESET}} ${{FG}}${{model:-claude}}${{RESET}}"
if [ -n "$cwd" ]; then
  out="${{out}} ${{MUTED}}in ${{cwd}}${{RESET}}"
fi
if [ -n "$pct" ]; then
  out="${{out}} ${{ACCENT}}${{pct}}% ctx${{RESET}}"
fi
printf '%s\n' "$out"
"#
    )
}
