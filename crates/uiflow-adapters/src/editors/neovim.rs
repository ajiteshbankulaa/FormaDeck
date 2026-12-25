//! Neovim adapter: generated `~/.uiflow/generated/neovim.lua` plus an
//! idempotent `pcall(require, "uiflow")` marker in `init.lua`.

use std::path::{Path, PathBuf};

use uiflow_core::{
    BoxFuture, ChatDensity, CoreResult, EditorCursorStyle, PatchPlan, TargetAdapter, TargetKind,
    ThemeManifest,
};

use crate::terminals::patchkit::{
    build_replace_patch, build_replace_patch_with_existing, composite_over, env_dirs_from_env,
    format_number, lua_string, normalize_color, read_optional, remove_file_if_exists,
    strip_marker_block, upsert_marker_block, EnvDirs, FilePatchSet, MarkerPlacement, Platform,
};

pub const ADAPTER_ID: &str = "editor.neovim";

/// Default Neovim `init.lua` path.
pub fn default_init_path(env: &EnvDirs) -> PathBuf {
    match env.platform {
        Platform::Windows => env.local_app_data.join("nvim").join("init.lua"),
        Platform::Linux | Platform::MacOs => env.config_home.join("nvim").join("init.lua"),
    }
}

/// Default generated Lua file path (`~/.uiflow/generated/neovim.lua`).
pub fn default_generated_path(env: &EnvDirs) -> PathBuf {
    env.home
        .join(".uiflow")
        .join("generated")
        .join("neovim.lua")
}

/// Neovim target adapter.
#[derive(Debug, Clone)]
pub struct NeovimAdapter {
    init_path: PathBuf,
    generated_path: PathBuf,
}

impl NeovimAdapter {
    pub fn new(init_path: impl Into<PathBuf>, generated_path: impl Into<PathBuf>) -> Self {
        Self {
            init_path: init_path.into(),
            generated_path: generated_path.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_init_path(env), default_generated_path(env))
    }

    pub fn init_path(&self) -> &Path {
        &self.init_path
    }

    pub fn generated_path(&self) -> &Path {
        &self.generated_path
    }

    /// Plan the generated Lua module and the marker block in `init.lua`.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let artifact =
            build_replace_patch(self.generated_path.clone(), render_generated_lua(theme)?)?;

        let existing = read_optional(&self.init_path)?;
        let marker_body = vec![
            "package.preload[\"uiflow\"] = function()".to_string(),
            format!(
                "  return dofile({})",
                lua_string(&self.generated_path.to_string_lossy())
            ),
            "end".to_string(),
            "pcall(require, \"uiflow\")".to_string(),
        ];
        let updated = upsert_marker_block(
            existing.as_deref().unwrap_or(""),
            "--",
            &marker_body,
            MarkerPlacement::End,
        );
        let primary =
            build_replace_patch_with_existing(self.init_path.clone(), existing.as_deref(), updated);
        Ok(FilePatchSet::new(ADAPTER_ID, primary, vec![artifact]))
    }

    /// Remove the generated Lua file and the marker block from `init.lua`.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.generated_path)?;
        if let Some(existing) = read_optional(&self.init_path)? {
            let stripped = strip_marker_block(&existing, "--");
            if stripped != existing {
                crate::terminals::patchkit::write_file_atomic(&self.init_path, stripped.as_bytes())?;
            }
        }
        Ok(())
    }
}

impl TargetAdapter for NeovimAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Neovim"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Editor
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.init_path.exists() || self.generated_path.exists()) })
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

fn highlight_line(
    out: &mut String,
    group: &str,
    fg: Option<&str>,
    bg: Option<&str>,
    bold: bool,
    italic: bool,
) {
    let mut parts = Vec::new();
    if let Some(color) = fg {
        parts.push(format!("fg = {}", lua_string(color)));
    }
    if let Some(color) = bg {
        parts.push(format!("bg = {}", lua_string(color)));
    }
    if bold {
        parts.push("bold = true".to_string());
    }
    if italic {
        parts.push("italic = true".to_string());
    }
    push_line(
        out,
        format!(
            "vim.api.nvim_set_hl(0, {}, {{ {} }})",
            lua_string(group),
            parts.join(", ")
        ),
    );
}

fn guicursor_value(style: EditorCursorStyle) -> &'static str {
    match style {
        EditorCursorStyle::Line => "n-v-c:ver25,i-ci-ve:ver25,r-cr-o:hor20",
        EditorCursorStyle::Block => "n-v-c:block,i-ci-ve:block,r-cr-o:block",
        EditorCursorStyle::Underline => "n-v-c:hor20,i-ci-ve:hor20,r-cr-o:hor20",
    }
}

/// Render the generated `neovim.lua` configuration script.
pub fn render_generated_lua(theme: &ThemeManifest) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let editor = &theme.ergonomics.editor;
    let density = theme.ergonomics.chat.density;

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
    let cursor = normalize_color(&tokens.cursor)?;
    let selection = composite_over(&tokens.selection, &tokens.background)?;
    let ansi: Vec<String> = tokens
        .ansi
        .iter()
        .map(|color| normalize_color(color))
        .collect::<CoreResult<Vec<_>>>()?;

    let mut out = String::new();
    push_line(
        &mut out,
        format!(
            "-- Generated by FormaDeck from theme \"{}\" ({} v{}).",
            theme.name, theme.id, theme.version
        ),
    );
    push_line(
        &mut out,
        "-- Do not edit directly; FormaDeck overwrites this file on theme sync.",
    );
    push_line(&mut out, "vim.o.termguicolors = true");
    push_line(
        &mut out,
        format!(
            "vim.o.background = {}",
            lua_string(match theme.appearance {
                uiflow_core::AppearanceMode::Light => "light",
                uiflow_core::AppearanceMode::Dark | uiflow_core::AppearanceMode::HighContrast =>
                    "dark",
            })
        ),
    );
    push_line(
        &mut out,
        format!(
            "vim.o.guifont = {}",
            lua_string(&format!(
                "{}:h{}",
                typography.mono_family,
                format_number(typography.mono_size_px)
            ))
        ),
    );
    push_line(&mut out, format!("vim.o.tabstop = {}", editor.tab_width));
    push_line(&mut out, format!("vim.o.shiftwidth = {}", editor.tab_width));
    push_line(
        &mut out,
        format!("vim.o.softtabstop = {}", editor.tab_width),
    );
    push_line(&mut out, "vim.o.expandtab = true");
    push_line(
        &mut out,
        format!(
            "vim.o.wrap = {}",
            if editor.wrap_lines { "true" } else { "false" }
        ),
    );
    push_line(&mut out, "vim.o.signcolumn = \"yes\"");
    push_line(&mut out, "vim.o.laststatus = 2");
    push_line(
        &mut out,
        format!(
            "vim.o.showtabline = {}",
            if matches!(density, ChatDensity::Compact) {
                1
            } else {
                2
            }
        ),
    );
    push_line(
        &mut out,
        format!(
            "vim.o.cmdheight = {}",
            if matches!(density, ChatDensity::Spacious) {
                2
            } else {
                1
            }
        ),
    );
    push_line(&mut out, "vim.o.splitright = true");
    push_line(&mut out, "vim.o.splitbelow = true");
    push_line(
        &mut out,
        format!(
            "vim.o.guicursor = {}",
            lua_string(guicursor_value(editor.cursor_style))
        ),
    );
    for (index, color) in ansi.iter().enumerate() {
        push_line(
            &mut out,
            format!("vim.g.terminal_color_{index} = {}", lua_string(color)),
        );
    }
    push_line(&mut out, "");
    highlight_line(
        &mut out,
        "Normal",
        Some(&foreground),
        Some(&background),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "NormalNC",
        Some(&foreground),
        Some(&background),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "NormalFloat",
        Some(&foreground),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "FloatBorder",
        Some(&border),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "FloatTitle",
        Some(&accent),
        Some(&surface_elevated),
        true,
        false,
    );
    highlight_line(
        &mut out,
        "Cursor",
        Some(&background),
        Some(&cursor),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "lCursor",
        Some(&background),
        Some(&cursor),
        false,
        false,
    );
    highlight_line(&mut out, "CursorLine", None, Some(&surface), false, false);
    highlight_line(
        &mut out,
        "CursorLineNr",
        Some(&accent),
        Some(&surface),
        true,
        false,
    );
    highlight_line(&mut out, "LineNr", Some(&muted), None, false, false);
    highlight_line(
        &mut out,
        "SignColumn",
        Some(&muted),
        Some(&background),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "Folded",
        Some(&muted),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "Visual",
        Some(&foreground),
        Some(&selection),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "VisualNOS",
        Some(&foreground),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "Search",
        Some(&accent_foreground),
        Some(&accent),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "IncSearch",
        Some(&background),
        Some(&warning),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "MatchParen",
        Some(&accent),
        Some(&surface_elevated),
        true,
        false,
    );
    highlight_line(
        &mut out,
        "Pmenu",
        Some(&foreground),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "PmenuSel",
        Some(&accent_foreground),
        Some(&accent),
        false,
        false,
    );
    highlight_line(&mut out, "PmenuSbar", None, Some(&surface), false, false);
    highlight_line(&mut out, "PmenuThumb", None, Some(&border), false, false);
    highlight_line(
        &mut out,
        "StatusLine",
        Some(&foreground),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "StatusLineNC",
        Some(&muted),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "WinBar",
        Some(&foreground),
        Some(&surface),
        true,
        false,
    );
    highlight_line(
        &mut out,
        "WinBarNC",
        Some(&muted),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "TabLine",
        Some(&muted),
        Some(&surface),
        false,
        false,
    );
    highlight_line(&mut out, "TabLineFill", None, Some(&surface), false, false);
    highlight_line(
        &mut out,
        "TabLineSel",
        Some(&foreground),
        Some(&background),
        true,
        false,
    );
    highlight_line(
        &mut out,
        "WinSeparator",
        Some(&border),
        Some(&background),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "VertSplit",
        Some(&border),
        Some(&background),
        false,
        false,
    );
    highlight_line(&mut out, "Title", Some(&accent), None, true, false);
    highlight_line(&mut out, "Directory", Some(&info), None, false, false);
    highlight_line(&mut out, "ErrorMsg", Some(&danger), None, false, false);
    highlight_line(&mut out, "WarningMsg", Some(&warning), None, false, false);
    highlight_line(&mut out, "ModeMsg", Some(&success), None, true, false);
    highlight_line(&mut out, "MoreMsg", Some(&success), None, false, false);
    highlight_line(&mut out, "Question", Some(&info), None, false, false);
    highlight_line(&mut out, "NonText", Some(&border), None, false, false);
    highlight_line(&mut out, "SpecialKey", Some(&muted), None, false, false);
    highlight_line(&mut out, "Whitespace", Some(&border), None, false, false);
    highlight_line(&mut out, "Comment", Some(&muted), None, false, true);
    highlight_line(&mut out, "Constant", Some(&warning), None, false, false);
    highlight_line(&mut out, "String", Some(&ansi[2]), None, false, false);
    highlight_line(&mut out, "Character", Some(&ansi[2]), None, false, false);
    highlight_line(&mut out, "Number", Some(&ansi[3]), None, false, false);
    highlight_line(&mut out, "Boolean", Some(&warning), None, false, false);
    highlight_line(
        &mut out,
        "Identifier",
        Some(&foreground),
        None,
        false,
        false,
    );
    highlight_line(&mut out, "Function", Some(&ansi[4]), None, false, false);
    highlight_line(&mut out, "Statement", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Keyword", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Operator", Some(&accent), None, false, false);
    highlight_line(&mut out, "Type", Some(&ansi[6]), None, false, false);
    highlight_line(&mut out, "Structure", Some(&ansi[6]), None, false, false);
    highlight_line(&mut out, "PreProc", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Include", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Define", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Macro", Some(&ansi[5]), None, false, false);
    highlight_line(&mut out, "Special", Some(&ansi[6]), None, false, false);
    highlight_line(
        &mut out,
        "Todo",
        Some(&accent_foreground),
        Some(&warning),
        true,
        false,
    );
    highlight_line(&mut out, "Error", Some(&danger), None, false, false);
    highlight_line(&mut out, "Added", Some(&success), None, false, false);
    highlight_line(&mut out, "Changed", Some(&warning), None, false, false);
    highlight_line(&mut out, "Removed", Some(&danger), None, false, false);
    highlight_line(
        &mut out,
        "DiffAdd",
        Some(&success),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "DiffChange",
        Some(&warning),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "DiffDelete",
        Some(&danger),
        Some(&surface),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "DiffText",
        Some(&foreground),
        Some(&surface_elevated),
        false,
        false,
    );
    highlight_line(
        &mut out,
        "DiagnosticError",
        Some(&danger),
        None,
        false,
        false,
    );
    highlight_line(
        &mut out,
        "DiagnosticWarn",
        Some(&warning),
        None,
        false,
        false,
    );
    highlight_line(&mut out, "DiagnosticInfo", Some(&info), None, false, false);
    highlight_line(&mut out, "DiagnosticHint", Some(&muted), None, false, false);
    highlight_line(&mut out, "DiagnosticOk", Some(&success), None, false, false);
    highlight_line(
        &mut out,
        "Terminal",
        Some(&foreground),
        Some(&background),
        false,
        false,
    );
    push_line(&mut out, "vim.g.colors_name = \"formadeck\"");
    Ok(out)
}
