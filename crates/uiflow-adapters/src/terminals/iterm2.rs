//! iTerm2 adapter: writes the FormaDeck-owned Dynamic Profile JSON at
//! `~/Library/Application Support/iTerm2/DynamicProfiles/uiflow.json`.
//!
//! The binary `com.googlecode.iterm2.plist` preference file is never read or
//! written by this adapter.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value as JsonValue};
use uiflow_core::{
    sha256_hex, BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, TerminalCursorStyle,
    ThemeManifest,
};

use super::patchkit::{
    build_replace_patch, composite_over, env_dirs_from_env, format_number, normalize_color,
    parse_rgba, remove_file_if_exists, EnvDirs, FilePatchSet,
};

pub const ADAPTER_ID: &str = "terminal.iterm2";

/// iTerm2 profile name used inside the Dynamic Profile JSON.
pub const PROFILE_NAME: &str = "FormaDeck";

/// Default iTerm2 Application Support directory.
pub fn default_support_dir(env: &EnvDirs) -> PathBuf {
    env.home
        .join("Library")
        .join("Application Support")
        .join("iTerm2")
}

/// Default Dynamic Profile JSON path. Never touch the binary plist.
pub fn default_profile_path(env: &EnvDirs) -> PathBuf {
    default_support_dir(env)
        .join("DynamicProfiles")
        .join("uiflow.json")
}

/// Path of the binary preferences plist that this adapter never modifies.
pub fn preferences_plist_path(env: &EnvDirs) -> PathBuf {
    default_support_dir(env).join("com.googlecode.iterm2.plist")
}

/// iTerm2 target adapter.
#[derive(Debug, Clone)]
pub struct Iterm2Adapter {
    profile_path: PathBuf,
}

impl Iterm2Adapter {
    pub fn new(profile_path: impl Into<PathBuf>) -> Self {
        Self {
            profile_path: profile_path.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_profile_path(env))
    }

    pub fn profile_path(&self) -> &Path {
        &self.profile_path
    }

    /// Plan the Dynamic Profile JSON replacement.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let content = render_dynamic_profile(theme)?;
        let primary = build_replace_patch(self.profile_path.clone(), content)?;
        Ok(FilePatchSet::new(ADAPTER_ID, primary, Vec::new()))
    }

    /// Remove only the FormaDeck-owned `uiflow.json` Dynamic Profile.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.profile_path)
    }
}

impl TargetAdapter for Iterm2Adapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "iTerm2"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move {
            let support_dir = self
                .profile_path
                .parent()
                .and_then(|dynamic_profiles| dynamic_profiles.parent())
                .map(Path::to_path_buf);
            Ok(self.profile_path.exists() || support_dir.map(|dir| dir.exists()).unwrap_or(false))
        })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn iterm_color(color: &str) -> CoreResult<JsonValue> {
    let (red, green, blue, _alpha) = parse_rgba(color)?;
    let mut map = Map::new();
    map.insert(
        "Red Component".into(),
        json!(round4(f64::from(red) / 255.0)),
    );
    map.insert(
        "Green Component".into(),
        json!(round4(f64::from(green) / 255.0)),
    );
    map.insert(
        "Blue Component".into(),
        json!(round4(f64::from(blue) / 255.0)),
    );
    map.insert("Color Space".into(), json!("sRGB"));
    Ok(JsonValue::Object(map))
}

/// Deterministic UUID-formatted profile GUID derived from the theme id.
pub fn profile_guid(theme_id: &str) -> String {
    let hash = sha256_hex(theme_id.as_bytes());
    format!(
        "{}-{}-{}-{}-{}",
        &hash[0..8],
        &hash[8..12],
        &hash[12..16],
        &hash[16..20],
        &hash[20..32]
    )
}

/// Render the Dynamic Profile JSON document.
pub fn render_dynamic_profile(theme: &ThemeManifest) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let terminal = &theme.ergonomics.terminal;

    let postscript_family: String = typography
        .mono_family
        .split_whitespace()
        .collect::<String>();
    let font = format!(
        "{}-Regular {}",
        postscript_family,
        format_number(typography.mono_size_px)
    );
    let cursor_type = match terminal.cursor_style {
        TerminalCursorStyle::Underline => 0,
        TerminalCursorStyle::Bar => 1,
        TerminalCursorStyle::Block => 2,
    };

    let mut profile = Map::new();
    profile.insert("Name".into(), json!(PROFILE_NAME));
    profile.insert("Guid".into(), json!(profile_guid(&theme.id)));
    profile.insert("Dynamic Profile Parent Name".into(), json!("Default"));
    profile.insert(
        "Background Color".into(),
        iterm_color(&normalize_color(&tokens.background)?)?,
    );
    profile.insert(
        "Foreground Color".into(),
        iterm_color(&normalize_color(&tokens.foreground)?)?,
    );
    profile.insert(
        "Bold Color".into(),
        iterm_color(&normalize_color(&tokens.foreground)?)?,
    );
    profile.insert(
        "Cursor Color".into(),
        iterm_color(&normalize_color(&tokens.cursor)?)?,
    );
    profile.insert(
        "Cursor Text Color".into(),
        iterm_color(&normalize_color(&tokens.background)?)?,
    );
    profile.insert(
        "Selection Color".into(),
        iterm_color(&composite_over(&tokens.selection, &tokens.background)?)?,
    );
    profile.insert(
        "Selected Text Color".into(),
        iterm_color(&normalize_color(&tokens.foreground)?)?,
    );
    profile.insert(
        "Link Color".into(),
        iterm_color(&normalize_color(&tokens.accent)?)?,
    );
    profile.insert(
        "Badge Color".into(),
        iterm_color(&normalize_color(&tokens.accent)?)?,
    );
    for (index, color) in tokens.ansi.iter().enumerate() {
        profile.insert(
            format!("Ansi {index} Color"),
            iterm_color(&normalize_color(color)?)?,
        );
    }
    profile.insert("Normal Font".into(), json!(font));
    profile.insert("Non Ascii Font".into(), json!(font));
    profile.insert("ASCII Ligatures".into(), json!(typography.ligatures));
    profile.insert("Use Bright Bold".into(), json!(true));
    profile.insert("Cursor Type".into(), json!(cursor_type));
    profile.insert("Blinking Cursor".into(), json!(terminal.cursor_blink));
    profile.insert("Transparency".into(), json!(round4(1.0 - terminal.opacity)));
    profile.insert("Scrollback Lines".into(), json!(terminal.scrollback_lines));
    profile.insert("Unlimited Scrollback".into(), json!(false));

    let root = json!({ "Profiles": [JsonValue::Object(profile)] });
    let mut output = serde_json::to_string_pretty(&root)?;
    output.push('\n');
    Ok(output)
}
