//! OpenCode adapter: JSONC patch for `~/.config/opencode/cli.json` (theme) plus
//! generated custom theme JSON and the `uiflow-bridge.ts` plugin that forwards
//! OpenCode lifecycle events to the FormaDeck control plane.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::common::{
    adapter_err, managed_theme_label, read_optional_text, remove_file_if_exists, require_home,
    resolve_home, tilde, write_bytes_atomic, PlanBuilder, MANAGED_THEME_PREFIX, SOURCE_OPENCODE,
};
use super::jsonc::{remove_object_property, set_object_property, JsoncDocument};

pub const ADAPTER_ID: &str = "opencode";

const BRIDGE_PLUGIN_FILENAME: &str = "uiflow-bridge.ts";

/// OpenCode coding-agent adapter.
#[derive(Debug, Clone)]
pub struct OpenCodeAdapter {
    home: Option<PathBuf>,
}

impl OpenCodeAdapter {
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

    fn opencode_dir(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".config")
            .join("opencode"))
    }

    pub fn config_path(&self) -> CoreResult<PathBuf> {
        Ok(self.opencode_dir()?.join("cli.json"))
    }

    pub fn opencode_json_path(&self) -> CoreResult<PathBuf> {
        Ok(self.opencode_dir()?.join("opencode.json"))
    }

    pub fn plugin_path(&self) -> CoreResult<PathBuf> {
        Ok(self
            .opencode_dir()?
            .join("plugins")
            .join(BRIDGE_PLUGIN_FILENAME))
    }

    pub fn theme_path(&self, theme: &ThemeManifest) -> CoreResult<PathBuf> {
        Ok(self
            .opencode_dir()?
            .join("themes")
            .join(format!("{}.json", managed_theme_label(theme))))
    }

    fn apply_theme_sync(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        theme.validate()?;
        let config_path = self.config_path()?;

        let before = read_optional_text(&config_path)?.unwrap_or_default();
        let after = patch_opencode_config(&before, theme, ADAPTER_ID)?;

        let mut plan = PlanBuilder::new(ADAPTER_ID, config_path.display().to_string());
        plan.apply_text_file(
            &config_path,
            &tilde(".config/opencode/cli.json"),
            &after,
            false,
        )?;

        let theme_path = self.theme_path(theme)?;
        let theme_json = render_opencode_theme(theme);
        plan.apply_text_file(
            &theme_path,
            &tilde(&format!(
                ".config/opencode/themes/{}.json",
                managed_theme_label(theme)
            )),
            &theme_json,
            false,
        )?;

        let plugin_path = self.plugin_path()?;
        let plugin = render_bridge_plugin(theme);
        plan.apply_text_file(
            &plugin_path,
            &tilde(&format!(".config/opencode/plugins/{BRIDGE_PLUGIN_FILENAME}")),
            &plugin,
            false,
        )?;

        // Also update opencode.json when present (used by OpenCode v2 / Rune Desktop).
        let opencode_json = self.opencode_json_path()?;
        if opencode_json.is_file() {
            if let Some(oc_before) = read_optional_text(&opencode_json)? {
                if let Ok(oc_after) = patch_opencode_config(&oc_before, theme, ADAPTER_ID) {
                    plan.apply_text_file(
                        &opencode_json,
                        &tilde(".config/opencode/opencode.json"),
                        &oc_after,
                        false,
                    )?;
                }
            }
        }
        Ok(plan.finish())
    }

    fn reset_sync(&self) -> CoreResult<()> {
        let config_path = self.config_path()?;
        if let Some(before) = read_optional_text(&config_path)? {
            if !before.trim().is_empty() {
                if let Some(after) = reset_opencode_config(&before, ADAPTER_ID)? {
                    if after != before {
                        write_bytes_atomic(&config_path, after.as_bytes(), false)?;
                    }
                }
            }
        }
        let opencode_json = self.opencode_json_path()?;
        if opencode_json.is_file() {
            if let Some(before) = read_optional_text(&opencode_json)? {
                if !before.trim().is_empty() {
                    if let Some(after) = reset_opencode_config(&before, ADAPTER_ID)? {
                        if after != before {
                            write_bytes_atomic(&opencode_json, after.as_bytes(), false)?;
                        }
                    }
                }
            }
        }
        remove_file_if_exists(&self.plugin_path()?)?;
        remove_managed_theme_files(&self.opencode_dir()?.join("themes"))?;
        Ok(())
    }
}

impl Default for OpenCodeAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl TargetAdapter for OpenCodeAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "OpenCode"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Agent
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        let home = self.home.clone();
        Box::pin(async move {
            Ok(home.is_some_and(|home| home.join(".config").join("opencode").is_dir()))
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

fn remove_managed_theme_files(themes_dir: &Path) -> CoreResult<()> {
    let entries = match fs::read_dir(themes_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    for entry in entries {
        let entry = entry?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.starts_with(MANAGED_THEME_PREFIX) && name.ends_with(".json") {
            remove_file_if_exists(&entry.path())?;
        }
    }
    Ok(())
}

/// Patch OpenCode `cli.json` JSONC text so `theme` points at the FormaDeck theme.
pub(crate) fn patch_opencode_config(
    original: &str,
    theme: &ThemeManifest,
    adapter: &str,
) -> CoreResult<String> {
    let doc = JsoncDocument::parse(original, adapter)?;
    if let Some(root) = doc.snapshot() {
        if !root.is_object() {
            return Err(adapter_err(adapter, "config root must be a JSON object"));
        }
    }
    let desired = Value::String(managed_theme_label(theme));
    if doc.snapshot().and_then(|value| value.get("theme")) != Some(&desired) {
        let root = doc.root_object(adapter)?;
        set_object_property(&root, "theme", &desired);
    }
    Ok(doc.to_text())
}

fn reset_opencode_config(original: &str, adapter: &str) -> CoreResult<Option<String>> {
    let doc = JsoncDocument::parse(original, adapter)?;
    if let Some(root) = doc.snapshot() {
        if !root.is_object() {
            return Err(adapter_err(adapter, "config root must be a JSON object"));
        }
    }
    let managed_theme = doc
        .snapshot()
        .and_then(|value| value.get("theme"))
        .and_then(Value::as_str)
        .is_some_and(|theme| theme.starts_with(MANAGED_THEME_PREFIX));
    if !managed_theme {
        return Ok(None);
    }
    let root = doc.root_object(adapter)?;
    remove_object_property(&root, "theme");
    let text = doc.to_text();
    if text == original {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

/// OpenCode custom theme definition for `theme`.
pub(crate) fn render_opencode_theme(theme: &ThemeManifest) -> String {
    let tokens = &theme.tokens;
    let value = json!({
        "$schema": "https://opencode.ai/theme.json",
        "theme": {
            "primary": tokens.accent,
            "secondary": tokens.info,
            "accent": tokens.accent,
            "error": tokens.danger,
            "warning": tokens.warning,
            "success": tokens.success,
            "info": tokens.info,
            "text": tokens.foreground,
            "textMuted": tokens.muted_foreground,
            "background": tokens.background,
            "backgroundPanel": tokens.surface,
            "backgroundElement": tokens.surface_elevated,
            "border": tokens.border,
            "borderActive": tokens.accent,
            "borderSubtle": tokens.border,
            "diffAdded": tokens.success,
            "diffRemoved": tokens.danger,
            "diffContext": tokens.muted_foreground,
            "diffHighlightAdded": tokens.success,
            "diffHighlightRemoved": tokens.danger,
            "diffAddedBg": tokens.surface,
            "diffRemovedBg": tokens.surface,
            "diffContextBg": tokens.background,
            "diffLineNumber": tokens.muted_foreground,
            "diffAddedLineNumberBg": tokens.surface,
            "diffRemovedLineNumberBg": tokens.surface,
            "markdownText": tokens.foreground,
            "markdownHeading": tokens.accent,
            "markdownLink": tokens.info,
            "markdownLinkText": tokens.accent,
            "markdownCode": tokens.success,
            "markdownBlockQuote": tokens.muted_foreground,
            "markdownEmph": tokens.warning,
            "markdownStrong": tokens.foreground,
            "markdownHorizontalRule": tokens.border,
            "markdownListItem": tokens.accent,
            "markdownTableBorder": tokens.border,
            "markdownTableHeader": tokens.accent,
            "markdownTableHeaderText": tokens.foreground
        }
    });
    let mut out = serde_json::to_string_pretty(&value).unwrap_or_default();
    out.push('\n');
    out
}

const BRIDGE_PLUGIN_TEMPLATE: &str = r#"// Managed by FormaDeck (theme: __THEME_ID__). Regenerated on apply; do not edit.
// Bridges OpenCode lifecycle events to the local FormaDeck control plane.
import { Plugin } from "@opencode/plugin"
import { readFile } from "node:fs/promises"
import { homedir } from "node:os"
import { join } from "node:path"

const ENDPOINT = "http://127.0.0.1:17777/v1/event"
const TOKEN_PATH = join(homedir(), ".uiflow", "state", "token")
const SOURCE = "__SOURCE__"
const THEME_ID = "__THEME_ID__"

async function post(hook: string, payload: unknown): Promise<void> {
  try {
    const token = (await readFile(TOKEN_PATH, "utf8")).trim()
    await fetch(ENDPOINT, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${token}`,
        "Content-Type": "application/json",
        "X-FormaDeck-Source": SOURCE,
        "X-FormaDeck-Hook": hook,
      },
      body: JSON.stringify({ source: SOURCE, hook, theme_id: THEME_ID, payload }),
      signal: AbortSignal.timeout(2000),
    })
  } catch {
    // The FormaDeck control plane is optional. Never block OpenCode on it.
  }
}

export default Plugin.define({
  id: "uiflow-bridge",
  async setup(ctx) {
    const controller = new AbortController()
    void (async () => {
      try {
        for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
          await post(event.type, event)
        }
      } catch {
        // The subscription ends when the plugin is disposed.
      }
    })()

    const before = await ctx.tool.hook("execute.before", async (event) => {
      await post("tool.execute.before", event)
    })
    const after = await ctx.tool.hook("execute.after", async (event) => {
      await post("tool.execute.after", event)
    })

    return async () => {
      controller.abort()
      await before.dispose()
      await after.dispose()
    }
  },
})
"#;

/// OpenCode TypeScript bridge plugin for `theme`.
pub(crate) fn render_bridge_plugin(theme: &ThemeManifest) -> String {
    BRIDGE_PLUGIN_TEMPLATE
        .replace("__THEME_ID__", &theme.id)
        .replace("__SOURCE__", SOURCE_OPENCODE)
}
