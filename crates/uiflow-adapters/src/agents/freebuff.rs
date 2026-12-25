//! Freebuff adapter: exports an importable theme JSON plus copy-ready
//! Freebuff Desktop hook configuration to `~/.uiflow/generated/`, and documents
//! the PTY fallback for the Freebuff CLI (which has no hook runner).

use std::path::PathBuf;

use serde_json::{json, Map, Value};
use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::common::{
    hook_group, remove_file_if_exists, require_home, resolve_home, sanitize_inline, tilde,
    PlanBuilder, SOURCE_FREEBUFF,
};

pub const ADAPTER_ID: &str = "freebuff";

const THEME_FILE: &str = "freebuff-theme.json";
const HOOKS_FILE: &str = "freebuff-hooks.json";
const GUIDE_FILE: &str = "freebuff-hooks.md";

/// Freebuff adapter.
#[derive(Debug, Clone)]
pub struct FreebuffAdapter {
    home: Option<PathBuf>,
}

impl FreebuffAdapter {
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

    fn generated_dir(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".uiflow")
            .join("generated"))
    }

    pub fn theme_export_path(&self) -> CoreResult<PathBuf> {
        Ok(self.generated_dir()?.join(THEME_FILE))
    }

    pub fn hooks_export_path(&self) -> CoreResult<PathBuf> {
        Ok(self.generated_dir()?.join(HOOKS_FILE))
    }

    pub fn guide_path(&self) -> CoreResult<PathBuf> {
        Ok(self.generated_dir()?.join(GUIDE_FILE))
    }

    fn apply_theme_sync(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        theme.validate()?;
        let generated = self.generated_dir()?;
        let theme_path = generated.join(THEME_FILE);
        let hooks_path = generated.join(HOOKS_FILE);
        let guide_path = generated.join(GUIDE_FILE);

        let mut plan = PlanBuilder::new(ADAPTER_ID, theme_path.display().to_string());
        plan.apply_text_file(
            &theme_path,
            &tilde(&format!(".uiflow/generated/{THEME_FILE}")),
            &render_freebuff_theme(theme),
            false,
        )?;
        plan.apply_text_file(
            &hooks_path,
            &tilde(&format!(".uiflow/generated/{HOOKS_FILE}")),
            &render_freebuff_hooks(),
            false,
        )?;
        plan.apply_text_file(
            &guide_path,
            &tilde(&format!(".uiflow/generated/{GUIDE_FILE}")),
            &render_freebuff_guide(theme),
            false,
        )?;
        Ok(plan.finish())
    }

    fn reset_sync(&self) -> CoreResult<()> {
        let generated = self.generated_dir()?;
        remove_file_if_exists(&generated.join(THEME_FILE))?;
        remove_file_if_exists(&generated.join(HOOKS_FILE))?;
        remove_file_if_exists(&generated.join(GUIDE_FILE))?;
        Ok(())
    }
}

impl Default for FreebuffAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl TargetAdapter for FreebuffAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Freebuff"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Agent
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        let home = self.home.clone();
        Box::pin(async move {
            Ok(home.is_some_and(|home| {
                home.join(".freebuff").is_dir()
                    || home.join(".agents").join("hooks.json").is_file()
                    || home.join(".uiflow").join("generated").join(THEME_FILE).is_file()
            }))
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

/// Exportable Freebuff theme JSON (with the full FormaDeck manifest for lossless re-import).
pub(crate) fn render_freebuff_theme(theme: &ThemeManifest) -> String {
    let tokens = &theme.tokens;
    let value = json!({
        "format": "formadeck-freebuff-theme@1",
        "source": "formadeck",
        "theme": {
            "id": theme.id,
            "name": theme.name,
            "appearance": theme.appearance,
            "colors": {
                "background": tokens.background,
                "surface": tokens.surface,
                "surfaceElevated": tokens.surface_elevated,
                "foreground": tokens.foreground,
                "mutedForeground": tokens.muted_foreground,
                "border": tokens.border,
                "accent": tokens.accent,
                "accentForeground": tokens.accent_foreground,
                "success": tokens.success,
                "warning": tokens.warning,
                "error": tokens.danger,
                "danger": tokens.danger,
                "info": tokens.info,
                "selection": tokens.selection,
                "cursor": tokens.cursor
            },
            "ansi": tokens.ansi,
            "typography": {
                "uiFamily": theme.typography.ui_family,
                "monoFamily": theme.typography.mono_family,
                "uiSizePx": theme.typography.ui_size_px,
                "monoSizePx": theme.typography.mono_size_px,
                "lineHeight": theme.typography.line_height,
                "ligatures": theme.typography.ligatures
            }
        },
        "manifest": theme
    });
    let mut out = serde_json::to_string_pretty(&value).unwrap_or_default();
    out.push('\n');
    out
}

/// Copy-ready Freebuff Desktop hooks file (Claude Code hooks format, strict handler keys).
pub(crate) fn render_freebuff_hooks() -> String {
    // Freebuff Desktop runs PreToolUse/PostToolUse today and parses the other
    // Claude Code events for forward compatibility.
    let events: &[(&str, Option<&str>)] = &[
        ("PreToolUse", Some("*")),
        ("PostToolUse", Some("*")),
        ("SessionStart", None),
        ("UserPromptSubmit", None),
        ("Stop", None),
    ];
    let mut hooks = Map::new();
    for &(event, matcher) in events {
        hooks.insert(
            event.to_string(),
            Value::Array(vec![hook_group(
                SOURCE_FREEBUFF,
                event,
                matcher,
                None,
                Some(5),
            )]),
        );
    }
    let value = json!({ "hooks": Value::Object(hooks) });
    let mut out = serde_json::to_string_pretty(&value).unwrap_or_default();
    out.push('\n');
    out
}

/// Markdown guide for wiring Freebuff Desktop hooks and the CLI PTY fallback.
pub(crate) fn render_freebuff_guide(theme: &ThemeManifest) -> String {
    let theme_id = sanitize_inline(&theme.id, 64);
    let theme_name = sanitize_inline(&theme.name, 120);
    format!(
        r#"# FormaDeck hooks for Freebuff

Generated for theme **{theme_name}** (`{theme_id}`).

## Files

- `~/.uiflow/generated/freebuff-theme.json` - importable FormaDeck theme export for Freebuff.
- `~/.uiflow/generated/freebuff-hooks.json` - copy-ready Freebuff Desktop hook configuration.
- `~/.uiflow/generated/freebuff-hooks.md` - this guide.

## Freebuff Desktop

1. Copy the `hooks` object from `~/.uiflow/generated/freebuff-hooks.json` into `~/.agents/hooks.json`.
   Keep your existing hook groups; add only the FormaDeck groups.
2. Open Freebuff Desktop, go to Settings > Hooks, and switch the FormaDeck hooks on.
   New or changed hooks do not run until you approve them there.
3. Run the FormaDeck local control plane on `http://127.0.0.1:17777` so `/v1/event` accepts the events.
   Every hook sends `Authorization: Bearer <token>` using the token in `~/.uiflow/state/token`.

Freebuff Desktop runs `PreToolUse` and `PostToolUse` hooks today. It reads `SessionStart`,
`UserPromptSubmit`, and `Stop`, but does not run them yet, so they are included for forward
compatibility. Freebuff accepts only `type`, `command`, and `timeout` in each hook handler; the
generated file uses exactly those fields.

## Freebuff CLI (PTY fallback)

The Freebuff CLI (SDK environment) has no hook runner: hooks are a no-op there. Use the PTY
fallback instead:

1. Start Freebuff CLI inside a PTY owned by FormaDeck, for example `formadeck run --pty -- freebuff`.
2. FormaDeck reads the PTY output stream as a terminal event source and forwards normalized
   events to `http://127.0.0.1:17777/v1/event` with the same bearer token from `~/.uiflow/state/token`.
3. Use the Desktop hooks when available. Use the PTY fallback only for the CLI.
"#
    )
}
