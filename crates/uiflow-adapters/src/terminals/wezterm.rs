//! WezTerm adapter: managed `uiflow.lua` module plus an idempotent
//! `pcall(require, "uiflow")` marker in the user's `wezterm.lua`.

use std::path::{Path, PathBuf};

use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::patchkit::{
    build_replace_patch, build_replace_patch_with_existing, composite_over, env_dirs_from_env,
    format_number, lua_string, normalize_color, read_optional, remove_file_if_exists,
    render_marker_block, strip_marker_block, upsert_marker_block, EnvDirs, FilePatchSet,
    MarkerPlacement, MARKER_BEGIN_TAG, MARKER_END_TAG,
};

pub const ADAPTER_ID: &str = "terminal.wezterm";

/// Default WezTerm user config path (`~/.config/wezterm/wezterm.lua`).
pub fn default_config_path(env: &EnvDirs) -> PathBuf {
    env.config_home.join("wezterm").join("wezterm.lua")
}

/// Default managed module path (`uiflow.lua` in WezTerm's config directory so
/// `require("uiflow")` resolves without extra `package.path` setup).
pub fn default_module_path(env: &EnvDirs) -> PathBuf {
    env.config_home.join("wezterm").join("uiflow.lua")
}

/// WezTerm target adapter.
#[derive(Debug, Clone)]
pub struct WezTermAdapter {
    config_path: PathBuf,
    module_path: PathBuf,
}

impl WezTermAdapter {
    pub fn new(config_path: impl Into<PathBuf>, module_path: impl Into<PathBuf>) -> Self {
        Self {
            config_path: config_path.into(),
            module_path: module_path.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_config_path(env), default_module_path(env))
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn module_path(&self) -> &Path {
        &self.module_path
    }

    /// Plan every file this adapter owns for `theme`.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let existing = read_optional(&self.config_path)?;
        let updated = match existing.as_deref() {
            Some(current) if !current.trim().is_empty() => ensure_marker(current),
            _ => ensure_marker(
                "-- FormaDeck WezTerm entrypoint. Existing WezTerm settings are preserved on later syncs.\nlocal wezterm = require \"wezterm\"\nlocal config = wezterm.config_builder()\n\nreturn config\n",
            ),
        };
        let primary = build_replace_patch_with_existing(
            self.config_path.clone(),
            existing.as_deref(),
            updated,
        );

        let module = render_module(theme)?;
        let artifact = build_replace_patch(self.module_path.clone(), module)?;
        Ok(FilePatchSet::new(ADAPTER_ID, primary, vec![artifact]))
    }

    /// Remove the managed module and marker block.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.module_path)?;
        if let Some(existing) = read_optional(&self.config_path)? {
            let stripped = strip_marker_block(&existing, "--");
            if stripped != existing {
                crate::terminals::patchkit::write_file_atomic(&self.config_path, stripped.as_bytes())?;
            }
        }
        Ok(())
    }
}

impl TargetAdapter for WezTermAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "WezTerm"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.config_path.exists() || self.module_path.exists()) })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn push_line(out: &mut String, line: impl AsRef<str>) {
    out.push_str(line.as_ref());
    out.push('\n');
}

/// Inject the idempotent marker block. For the common `return <var>` ending,
/// the block loads `uiflow` with `pcall(require, "uiflow")` and merges the
/// theme into `<var>` via `uiflow.apply`. Other return shapes fall back to a
/// top-of-file marker that only loads the module.
fn ensure_marker(current: &str) -> String {
    if current.contains(MARKER_BEGIN_TAG) && current.contains(MARKER_END_TAG) {
        return current.to_string();
    }
    let newline = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    if let Some((return_start, var)) = trailing_return_var(current) {
        let body = vec![
            "local __uiflow_ok, __uiflow = pcall(require, \"uiflow\")".to_string(),
            format!("if __uiflow_ok and type({var}) == \"table\" then"),
            format!("  {var} = __uiflow.apply({var})"),
            "end".to_string(),
        ];
        let block = render_marker_block("--", &body, newline);
        let mut out = String::with_capacity(current.len() + block.len() + newline.len() * 2);
        out.push_str(&current[..return_start]);
        if return_start > 0 && !current[..return_start].ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str(&block);
        out.push_str(newline);
        out.push_str(&current[return_start..]);
        return out;
    }
    upsert_marker_block(
        current,
        "--",
        &["pcall(require, \"uiflow\")".to_string()],
        MarkerPlacement::Top,
    )
}

/// Find the byte offset and variable name of a trailing `return <var>` line,
/// ignoring trailing blank lines and Lua comments.
fn trailing_return_var(current: &str) -> Option<(usize, String)> {
    let mut offset = 0usize;
    let mut candidate = None;
    for line in current.split_inclusive('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("--") {
            candidate = None;
            let code = trimmed.split("--").next().unwrap_or("").trim();
            if let Some(rest) = code.strip_prefix("return") {
                if rest.starts_with([' ', '\t']) {
                    let var = rest.trim();
                    if var
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
                        && var
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                    {
                        candidate = Some((offset, var.to_string()));
                    }
                }
            }
        }
        offset += line.len();
    }
    candidate
}

/// Render the managed `uiflow.lua` module consumed through `require("uiflow")`.
pub fn render_module(theme: &ThemeManifest) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let terminal = &theme.ergonomics.terminal;
    let background = normalize_color(&tokens.background)?;
    let foreground = normalize_color(&tokens.foreground)?;
    let cursor = normalize_color(&tokens.cursor)?;
    let selection = composite_over(&tokens.selection, &tokens.background)?;
    let surface = normalize_color(&tokens.surface)?;
    let surface_elevated = normalize_color(&tokens.surface_elevated)?;
    let muted = normalize_color(&tokens.muted_foreground)?;

    let mut ansi_normal = Vec::new();
    for color in &tokens.ansi[0..8] {
        ansi_normal.push(normalize_color(color)?);
    }
    let mut ansi_bright = Vec::new();
    for color in &tokens.ansi[8..16] {
        ansi_bright.push(normalize_color(color)?);
    }

    let mut out = String::new();
    push_line(
        &mut out,
        "-- Managed by FormaDeck for WezTerm. Do not edit; changes are overwritten on theme sync.",
    );
    push_line(
        &mut out,
        format!("-- Theme: {} ({} v{})", theme.name, theme.id, theme.version),
    );
    push_line(&mut out, "local wezterm = require \"wezterm\"");
    push_line(&mut out, "local M = {}");
    push_line(&mut out, "");
    push_line(&mut out, "M.colors = {");
    push_line(
        &mut out,
        format!("  background = {},", lua_string(&background)),
    );
    push_line(
        &mut out,
        format!("  foreground = {},", lua_string(&foreground)),
    );
    push_line(&mut out, format!("  cursor_bg = {},", lua_string(&cursor)));
    push_line(
        &mut out,
        format!("  cursor_border = {},", lua_string(&cursor)),
    );
    push_line(
        &mut out,
        format!("  cursor_fg = {},", lua_string(&background)),
    );
    push_line(
        &mut out,
        format!("  selection_bg = {},", lua_string(&selection)),
    );
    push_line(
        &mut out,
        format!("  selection_fg = {},", lua_string(&foreground)),
    );
    push_line(
        &mut out,
        format!(
            "  ansi = {{ {} }},",
            ansi_normal
                .iter()
                .map(|color| lua_string(color))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    push_line(
        &mut out,
        format!(
            "  brights = {{ {} }},",
            ansi_bright
                .iter()
                .map(|color| lua_string(color))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    push_line(&mut out, "  tab_bar = {");
    push_line(
        &mut out,
        format!("    background = {},", lua_string(&surface)),
    );
    push_line(
        &mut out,
        format!(
            "    active_tab = {{ bg_color = {}, fg_color = {} }},",
            lua_string(&background),
            lua_string(&foreground)
        ),
    );
    push_line(
        &mut out,
        format!(
            "    inactive_tab = {{ bg_color = {}, fg_color = {} }},",
            lua_string(&surface),
            lua_string(&muted)
        ),
    );
    push_line(
        &mut out,
        format!(
            "    inactive_tab_hover = {{ bg_color = {}, fg_color = {} }},",
            lua_string(&surface_elevated),
            lua_string(&foreground)
        ),
    );
    push_line(
        &mut out,
        format!(
            "    new_tab = {{ bg_color = {}, fg_color = {} }},",
            lua_string(&surface),
            lua_string(&muted)
        ),
    );
    push_line(
        &mut out,
        format!(
            "    new_tab_hover = {{ bg_color = {}, fg_color = {} }},",
            lua_string(&surface_elevated),
            lua_string(&foreground)
        ),
    );
    push_line(&mut out, "  },");
    push_line(&mut out, "}");
    push_line(&mut out, "");
    push_line(&mut out, "M.config = {");
    push_line(&mut out, "  colors = M.colors,");
    push_line(
        &mut out,
        format!(
            "  font = wezterm.font({}),",
            lua_string(&typography.mono_family)
        ),
    );
    push_line(
        &mut out,
        format!("  font_size = {},", format_number(typography.mono_size_px)),
    );
    push_line(
        &mut out,
        format!("  line_height = {},", format_number(typography.line_height)),
    );
    push_line(
        &mut out,
        format!(
            "  window_background_opacity = {},",
            format_number(terminal.opacity)
        ),
    );
    push_line(
        &mut out,
        format!(
            "  window_padding = {{ left = {}, right = {}, top = {}, bottom = {} }},",
            terminal.padding_x_px,
            terminal.padding_x_px,
            terminal.padding_y_px,
            terminal.padding_y_px
        ),
    );
    push_line(
        &mut out,
        format!("  scrollback_lines = {},", terminal.scrollback_lines),
    );
    push_line(
        &mut out,
        format!(
            "  default_cursor_style = {},",
            lua_string(&cursor_style(terminal))
        ),
    );
    push_line(&mut out, "}");
    push_line(&mut out, "");
    push_line(&mut out, "function M.apply(config)");
    push_line(&mut out, "  config.colors = config.colors or {}");
    push_line(&mut out, "  for key, value in pairs(M.colors) do");
    push_line(&mut out, "    config.colors[key] = value");
    push_line(&mut out, "  end");
    push_line(&mut out, "  config.font = M.config.font");
    push_line(&mut out, "  config.font_size = M.config.font_size");
    push_line(&mut out, "  config.line_height = M.config.line_height");
    push_line(
        &mut out,
        "  config.window_background_opacity = M.config.window_background_opacity",
    );
    push_line(
        &mut out,
        "  config.window_padding = M.config.window_padding",
    );
    push_line(
        &mut out,
        "  config.scrollback_lines = M.config.scrollback_lines",
    );
    push_line(
        &mut out,
        "  config.default_cursor_style = M.config.default_cursor_style",
    );
    push_line(&mut out, "  return config");
    push_line(&mut out, "end");
    push_line(&mut out, "");
    push_line(&mut out, "return M");
    Ok(out)
}

fn cursor_style(terminal: &uiflow_core::TerminalErgonomics) -> String {
    let blink = if terminal.cursor_blink {
        "Blinking"
    } else {
        "Steady"
    };
    let shape = match terminal.cursor_style {
        uiflow_core::TerminalCursorStyle::Bar => "Bar",
        uiflow_core::TerminalCursorStyle::Block => "Block",
        uiflow_core::TerminalCursorStyle::Underline => "Underline",
    };
    format!("{blink}{shape}")
}
