//! Kitty adapter: managed `kitty.conf`, an `include` marker in the user's
//! `kitty.conf`, and a Unix `SIGUSR1` live reload helper.

use std::path::{Path, PathBuf};

use uiflow_core::{
    BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, TerminalCursorStyle, ThemeManifest,
};

use super::patchkit::{
    build_replace_patch, build_replace_patch_with_existing, composite_over, env_dirs_from_env,
    format_number, normalize_color, quote_config_value, read_optional, remove_file_if_exists,
    strip_marker_block, upsert_marker_block, EnvDirs, FilePatchSet, MarkerPlacement,
};

pub const ADAPTER_ID: &str = "terminal.kitty";

/// Unix signal Kitty uses to reload its configuration in place.
pub const LIVE_RELOAD_SIGNAL: &str = "SIGUSR1";

/// Default user kitty config (`$XDG_CONFIG_HOME/kitty/kitty.conf`).
pub fn default_user_config_path(env: &EnvDirs) -> PathBuf {
    env.config_home.join("kitty").join("kitty.conf")
}

/// Default managed kitty config (`$XDG_CONFIG_HOME/formadeck/kitty/kitty.conf`).
pub fn default_managed_conf_path(env: &EnvDirs) -> PathBuf {
    env.config_home
        .join("formadeck")
        .join("kitty")
        .join("kitty.conf")
}

/// Return the argv used to ask Kitty to reload on Unix, or `None` elsewhere.
pub fn live_reload_argv() -> Option<&'static [&'static str]> {
    #[cfg(unix)]
    {
        Some(&["pkill", "-USR1", "kitty"])
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Kitty target adapter.
#[derive(Debug, Clone)]
pub struct KittyAdapter {
    user_config_path: PathBuf,
    managed_conf_path: PathBuf,
}

impl KittyAdapter {
    pub fn new(
        user_config_path: impl Into<PathBuf>,
        managed_conf_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            user_config_path: user_config_path.into(),
            managed_conf_path: managed_conf_path.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(
            default_user_config_path(env),
            default_managed_conf_path(env),
        )
    }

    pub fn user_config_path(&self) -> &Path {
        &self.user_config_path
    }

    pub fn managed_conf_path(&self) -> &Path {
        &self.managed_conf_path
    }

    /// Plan the managed config and the marker `include` line.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let managed = render_managed_conf(theme)?;
        let artifact = build_replace_patch(self.managed_conf_path.clone(), managed)?;

        let existing = read_optional(&self.user_config_path)?;
        let include_line = format!(
            "include {}",
            quote_config_value(&self.managed_conf_path.to_string_lossy())
        );
        let updated = upsert_marker_block(
            existing.as_deref().unwrap_or(""),
            "#",
            &[include_line],
            MarkerPlacement::End,
        );
        let primary = build_replace_patch_with_existing(
            self.user_config_path.clone(),
            existing.as_deref(),
            updated,
        );
        Ok(FilePatchSet::new(ADAPTER_ID, primary, vec![artifact]))
    }

    /// Send `SIGUSR1` to running Kitty instances on Unix. Returns `false` when
    /// no reload was attempted (non-Unix or no `pkill`).
    pub fn send_live_reload(&self) -> CoreResult<bool> {
        let Some(argv) = live_reload_argv() else {
            return Ok(false);
        };
        #[cfg(unix)]
        {
            let status = std::process::Command::new(argv[0])
                .args(&argv[1..])
                .status()
                .map_err(uiflow_core::CoreError::Io)?;
            Ok(status.success())
        }
        #[cfg(not(unix))]
        {
            let _ = argv;
            Ok(false)
        }
    }

    /// Remove the managed config and marker block.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.managed_conf_path)?;
        if let Some(existing) = read_optional(&self.user_config_path)? {
            let stripped = strip_marker_block(&existing, "#");
            if stripped != existing {
                crate::terminals::patchkit::write_file_atomic(&self.user_config_path, stripped.as_bytes())?;
            }
        }
        Ok(())
    }
}

impl TargetAdapter for KittyAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Kitty"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(
            async move { Ok(self.user_config_path.exists() || self.managed_conf_path.exists()) },
        )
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

/// Render the managed Kitty config file.
pub fn render_managed_conf(theme: &ThemeManifest) -> CoreResult<String> {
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
    let border = normalize_color(&tokens.border)?;
    let accent = normalize_color(&tokens.accent)?;

    let mut out = String::new();
    push_line(
        &mut out,
        "# Managed by FormaDeck for Kitty. Do not edit; changes are overwritten on theme sync.",
    );
    push_line(
        &mut out,
        format!("# Theme: {} ({} v{})", theme.name, theme.id, theme.version),
    );
    push_line(&mut out, format!("foreground {foreground}"));
    push_line(&mut out, format!("background {background}"));
    push_line(&mut out, format!("selection_foreground {foreground}"));
    push_line(&mut out, format!("selection_background {selection}"));
    push_line(&mut out, format!("cursor {cursor}"));
    push_line(&mut out, format!("cursor_text_color {background}"));
    push_line(&mut out, format!("url_color {accent}"));
    push_line(&mut out, format!("active_border_color {accent}"));
    push_line(&mut out, format!("inactive_border_color {border}"));
    push_line(&mut out, format!("active_tab_background {background}"));
    push_line(&mut out, format!("active_tab_foreground {foreground}"));
    push_line(&mut out, format!("inactive_tab_background {surface}"));
    push_line(&mut out, format!("inactive_tab_foreground {muted}"));
    push_line(&mut out, format!("tab_bar_background {surface_elevated}"));
    for (index, color) in tokens.ansi.iter().enumerate() {
        push_line(
            &mut out,
            format!("color{index} {}", normalize_color(color)?),
        );
    }
    push_line(&mut out, format!("font_family {}", typography.mono_family));
    push_line(
        &mut out,
        format!("font_size {}", format_number(typography.mono_size_px)),
    );
    push_line(
        &mut out,
        format!(
            "cursor_shape {}",
            match terminal.cursor_style {
                TerminalCursorStyle::Bar => "beam",
                TerminalCursorStyle::Block => "block",
                TerminalCursorStyle::Underline => "underline",
            }
        ),
    );
    push_line(
        &mut out,
        format!(
            "cursor_blink_interval {}",
            if terminal.cursor_blink { "0.5" } else { "0" }
        ),
    );
    push_line(
        &mut out,
        format!("background_opacity {}", format_number(terminal.opacity)),
    );
    if terminal.padding_x_px == terminal.padding_y_px {
        push_line(
            &mut out,
            format!("window_padding_width {}", terminal.padding_x_px),
        );
    } else {
        // Kitty expects two values as vertical horizontal padding.
        push_line(
            &mut out,
            format!(
                "window_padding_width {} {}",
                terminal.padding_y_px, terminal.padding_x_px
            ),
        );
    }
    push_line(
        &mut out,
        format!("scrollback_lines {}", terminal.scrollback_lines),
    );
    push_line(
        &mut out,
        format!(
            "disable_ligatures {}",
            if typography.ligatures {
                "never"
            } else {
                "always"
            }
        ),
    );
    Ok(out)
}
