//! Universal cross-platform native theme adapters for modern developer tools.
//!
//! Covers: Git (`~/.gitconfig` 24-bit colors + `delta`), PowerShell (`PSReadLine`),
//! Docker (`BUILDKIT_COLORS` + Docker Desktop Dark/Light + `lazydocker`), `lazygit`,
//! GitHub CLI (`gh` Glamour style), Starship, Aider, Warp, `fzf`, JetBrains IDEs
//! (`.icls`), Obsidian CSS snippets, and Windows OS Light/Dark + Accent sync.
//!
//! Every file edit uses idempotent `# >>> FormaDeck` / `# <<< FormaDeck` marker
//! blocks so user configuration is never overwritten and resets stay clean.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uiflow_core::{AppearanceMode, ThemeManifest};

const MARKER_START: &str = "# >>> FormaDeck";
const MARKER_END: &str = "# <<< FormaDeck";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalToolInfo {
    pub id: String,
    pub display_name: String,
    pub kind: String,
    pub detected: bool,
    pub config_path: String,
    pub capabilities: String,
    pub status_detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct UniversalApplySummary {
    pub files_written: Vec<String>,
    pub notes: Vec<String>,
}

fn find_bin(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat", ".ps1"]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            for ext in exts {
                let cand = dir.join(format!("{name}{ext}"));
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn app_data_dir(home: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
    }
    #[cfg(target_os = "macos")]
    {
        home.join("Library").join("Application Support")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
    }
}

fn hex6(raw: &str) -> String {
    let s = raw.trim().trim_start_matches('#');
    if s.len() >= 6 {
        format!("#{}", s[..6].to_lowercase())
    } else if s.len() == 3 {
        let mut out = String::from("#");
        for ch in s.chars() {
            out.push(ch);
            out.push(ch);
        }
        out.to_lowercase()
    } else {
        "#7c8cff".to_string()
    }
}

fn upsert_marker_block(original: &str, block_body: &str) -> String {
    let block = format!("{MARKER_START}\n{}\n{MARKER_END}\n", block_body.trim_end());
    if let (Some(start), Some(end)) = (original.find(MARKER_START), original.find(MARKER_END)) {
        if end >= start {
            let after_end = original[end..]
                .find('\n')
                .map(|off| end + off + 1)
                .unwrap_or(original.len());
            let mut out = String::with_capacity(original.len() + block.len());
            out.push_str(&original[..start]);
            out.push_str(&block);
            out.push_str(&original[after_end..]);
            return out;
        }
    }
    let mut out = original.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&block);
    out
}

fn remove_marker_block(original: &str) -> Option<String> {
    let start = original.find(MARKER_START)?;
    let end = original.find(MARKER_END)?;
    if end < start {
        return None;
    }
    let after_end = original[end..]
        .find('\n')
        .map(|off| end + off + 1)
        .unwrap_or(original.len());
    let mut out = String::with_capacity(original.len());
    out.push_str(&original[..start]);
    out.push_str(&original[after_end..]);
    Some(out.trim_end().to_string() + if out.trim().is_empty() { "" } else { "\n" })
}

fn write_marker_file(path: &Path, body: &str) -> Result<bool, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating dir {}: {e}", parent.display()))?;
    }
    let before = fs::read_to_string(path).unwrap_or_default();
    let after = upsert_marker_block(&before, body);
    if after == before {
        return Ok(false);
    }
    fs::write(path, after).map_err(|e| format!("Failed writing {}: {e}", path.display()))?;
    Ok(true)
}

fn clear_marker_file(path: &Path) -> Result<bool, String> {
    if !path.is_file() {
        return Ok(false);
    }
    let before = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let Some(after) = remove_marker_block(&before) else {
        return Ok(false);
    };
    fs::write(path, after).map_err(|e| format!("Failed resetting {}: {e}", path.display()))?;
    Ok(true)
}

fn write_file_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating dir {}: {e}", parent.display()))?;
    }
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok(false);
    }
    fs::write(path, content).map_err(|e| format!("Failed writing {}: {e}", path.display()))?;
    Ok(true)
}

fn is_light_theme(theme: &ThemeManifest) -> bool {
    if theme.appearance == AppearanceMode::Light {
        return true;
    }
    let clean = hex6(&theme.tokens.background);
    let h = clean.trim_start_matches('#');
    if h.len() < 6 {
        return false;
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64;
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0 > 0.55
}

fn git_color_block(theme: &ThemeManifest, has_delta: bool) -> String {
    let t = &theme.tokens;
    let accent = hex6(&t.accent);
    let ok = hex6(&t.success);
    let warn = hex6(&t.warning);
    let danger = hex6(&t.danger);
    let info = hex6(&t.info);
    let muted = hex6(&t.muted_foreground);
    let fg = hex6(&t.foreground);
    let bg = hex6(&t.background);
    let surface = hex6(&t.surface);
    let mut out = format!(
        "[color]\n\tui = auto\n[color \"diff\"]\n\tmeta = {info}\n\tfrag = {accent} bold\n\told = {danger}\n\tnew = {ok}\n\twhitespace = {danger} reverse\n[color \"status\"]\n\tadded = {ok}\n\tchanged = {warn}\n\tuntracked = {info}\n\tbranch = {accent} bold\n[color \"branch\"]\n\tcurrent = {accent} bold\n\tlocal = {fg}\n\tremote = {muted}\n[color \"grep\"]\n\tfilename = {info}\n\tlinenumber = {muted}\n\tmatch = {accent} bold"
    );
    if has_delta {
        let is_light = is_light_theme(theme);
        out.push_str(&format!(
            "\n[delta]\n\tlight = {is_light}\n\tplus-style = syntax \"{surface}\"\n\tminus-style = syntax \"{bg}\"\n\tline-numbers-left-style = \"{muted}\"\n\tline-numbers-right-style = \"{muted}\"\n\thunk-header-decoration-style = \"{accent} box\""
        ));
    }
    out
}

fn psreadline_script(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        r#"# Managed by FormaDeck — PowerShell PSReadLine theme ({name})
if (Get-Module -ListAvailable -Name PSReadLine) {{
  try {{
    Set-PSReadLineOption -Colors @{{
      Command          = '{accent}'
      Parameter        = '{info}'
      String           = '{ok}'
      Number           = '{warn}'
      Variable         = '{fg}'
      Operator         = '{accent}'
      Keyword          = '{info}'
      Comment          = '{muted}'
      Error            = '{danger}'
      InlinePrediction = '{muted}'
      ListPrediction   = '{info}'
      Type             = '{warn}'
    }}
  }} catch {{}}
}}
"#,
        name = theme.name,
        accent = hex6(&t.accent),
        info = hex6(&t.info),
        ok = hex6(&t.success),
        warn = hex6(&t.warning),
        fg = hex6(&t.foreground),
        muted = hex6(&t.muted_foreground),
        danger = hex6(&t.danger),
    )
}

fn glamour_theme_json(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let doc = json!({
        "document": { "color": hex6(&t.foreground), "margin": 2 },
        "heading": { "color": hex6(&t.accent), "bold": true },
        "h1": { "color": hex6(&t.accent), "bold": true },
        "h2": { "color": hex6(&t.info), "bold": true },
        "link": { "color": hex6(&t.info), "underline": true },
        "link_text": { "color": hex6(&t.accent) },
        "code": { "color": hex6(&t.success), "background_color": hex6(&t.surface) },
        "code_block": { "color": hex6(&t.foreground), "background_color": hex6(&t.surface) },
        "emph": { "italic": true, "color": hex6(&t.warning) },
        "strong": { "bold": true, "color": hex6(&t.foreground) },
        "blockquote": { "color": hex6(&t.muted_foreground) },
        "horizontal_rule": { "color": hex6(&t.border) }
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n"
}

fn lazy_gui_theme_yaml(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        "gui:\n  theme:\n    activeBorderColor:\n      - '{accent}'\n      - bold\n    inactiveBorderColor:\n      - '{border}'\n    selectedLineBgColor:\n      - '{surface}'\n    optionsTextColor:\n      - '{info}'\n    cherryPickedCommitBgColor:\n      - '{elevated}'\n    cherryPickedCommitFgColor:\n      - '{accent}'\n    unstagedChangesColor:\n      - '{danger}'\n    defaultFgColor:\n      - '{fg}'",
        accent = hex6(&t.accent),
        border = hex6(&t.border),
        surface = hex6(&t.surface),
        info = hex6(&t.info),
        elevated = hex6(&t.surface_elevated),
        danger = hex6(&t.danger),
        fg = hex6(&t.foreground),
    )
}

fn starship_palette_toml(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        "palette = \"formadeck\"\n\n[palettes.formadeck]\nbackground = \"{bg}\"\nsurface = \"{surface}\"\nforeground = \"{fg}\"\nmuted = \"{muted}\"\naccent = \"{accent}\"\ninfo = \"{info}\"\nsuccess = \"{ok}\"\nwarning = \"{warn}\"\ndanger = \"{danger}\"",
        bg = hex6(&t.background),
        surface = hex6(&t.surface),
        fg = hex6(&t.foreground),
        muted = hex6(&t.muted_foreground),
        accent = hex6(&t.accent),
        info = hex6(&t.info),
        ok = hex6(&t.success),
        warn = hex6(&t.warning),
        danger = hex6(&t.danger),
    )
}

fn aider_yaml_block(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let light = is_light_theme(theme);
    let code_theme = if light { "friendly" } else { "monokai" };
    format!(
        "dark-mode: {dark}\nuser-input-color: \"{accent}\"\nassistant-output-color: \"{fg}\"\ntool-output-color: \"{muted}\"\ntool-error-color: \"{danger}\"\ntool-warning-color: \"{warn}\"\ncode-theme: \"{code_theme}\"",
        dark = !light,
        accent = hex6(&t.accent),
        fg = hex6(&t.foreground),
        muted = hex6(&t.muted_foreground),
        danger = hex6(&t.danger),
        warn = hex6(&t.warning),
    )
}

fn warp_theme_yaml(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        r#"# Managed by FormaDeck ({name})
accent: '{accent}'
background: '{bg}'
details: {details}
foreground: '{fg}'
terminal_colors:
  normal:
    black: '{c0}'
    red: '{c1}'
    green: '{c2}'
    yellow: '{c3}'
    blue: '{c4}'
    magenta: '{c5}'
    cyan: '{c6}'
    white: '{c7}'
  bright:
    black: '{c8}'
    red: '{c9}'
    green: '{c10}'
    yellow: '{c11}'
    blue: '{c12}'
    magenta: '{c13}'
    cyan: '{c14}'
    white: '{c15}'
"#,
        name = theme.name,
        accent = hex6(&t.accent),
        bg = hex6(&t.background),
        details = if is_light_theme(theme) { "lighter" } else { "darker" },
        fg = hex6(&t.foreground),
        c0 = hex6(&t.ansi[0]),
        c1 = hex6(&t.ansi[1]),
        c2 = hex6(&t.ansi[2]),
        c3 = hex6(&t.ansi[3]),
        c4 = hex6(&t.ansi[4]),
        c5 = hex6(&t.ansi[5]),
        c6 = hex6(&t.ansi[6]),
        c7 = hex6(&t.ansi[7]),
        c8 = hex6(&t.ansi[8]),
        c9 = hex6(&t.ansi[9]),
        c10 = hex6(&t.ansi[10]),
        c11 = hex6(&t.ansi[11]),
        c12 = hex6(&t.ansi[12]),
        c13 = hex6(&t.ansi[13]),
        c14 = hex6(&t.ansi[14]),
        c15 = hex6(&t.ansi[15]),
    )
}

fn jetbrains_icls_xml(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let strip = |c: &str| hex6(c).trim_start_matches('#').to_string();
    let parent = if is_light_theme(theme) {
        "Default"
    } else {
        "Darcula"
    };
    format!(
        r#"<scheme name="FormaDeck" version="142" parent_scheme="{parent}">
  <metaInfo>
    <property name="created">FormaDeck Studio</property>
  </metaInfo>
  <colors>
    <option name="CARET_COLOR" value="{cursor}" />
    <option name="CARET_ROW_COLOR" value="{surface}" />
    <option name="GUTTER_BACKGROUND" value="{bg}" />
    <option name="LINE_NUMBERS_COLOR" value="{muted}" />
    <option name="SELECTION_BACKGROUND" value="{accent}" />
    <option name="SELECTION_FOREGROUND" value="{accent_fg}" />
  </colors>
  <attributes>
    <option name="TEXT"><value><option name="FOREGROUND" value="{fg}" /><option name="BACKGROUND" value="{bg}" /></value></option>
    <option name="DEFAULT_KEYWORD"><value><option name="FOREGROUND" value="{kw}" /></value></option>
    <option name="DEFAULT_STRING"><value><option name="FOREGROUND" value="{str_c}" /></value></option>
    <option name="DEFAULT_NUMBER"><value><option name="FOREGROUND" value="{num}" /></value></option>
    <option name="DEFAULT_FUNCTION_DECLARATION"><value><option name="FOREGROUND" value="{fn_c}" /></value></option>
    <option name="DEFAULT_LINE_COMMENT"><value><option name="FOREGROUND" value="{muted}" /><option name="FONT_TYPE" value="2" /></value></option>
  </attributes>
</scheme>
"#,
        parent = parent,
        cursor = strip(&t.cursor),
        surface = strip(&t.surface),
        bg = strip(&t.background),
        muted = strip(&t.muted_foreground),
        accent = strip(&t.accent),
        accent_fg = strip(&t.accent_foreground),
        fg = strip(&t.foreground),
        kw = strip(&t.ansi[5]),
        str_c = strip(&t.ansi[2]),
        num = strip(&t.ansi[3]),
        fn_c = strip(&t.ansi[4]),
    )
}

fn fzf_opts_string(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        "--color=bg:{bg},bg+:{surface},fg:{fg},fg+:{fg},hl:{accent},hl+:{accent},info:{info},marker:{ok},prompt:{accent},spinner:{warn},pointer:{accent},header:{muted},border:{border}",
        bg = hex6(&t.background),
        surface = hex6(&t.surface),
        fg = hex6(&t.foreground),
        accent = hex6(&t.accent),
        info = hex6(&t.info),
        ok = hex6(&t.success),
        warn = hex6(&t.warning),
        muted = hex6(&t.muted_foreground),
        border = hex6(&t.border),
    )
}

fn buildkit_colors_value(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    format!(
        "run={}:error={}:warning={}:cancel={}",
        hex6(&t.accent),
        hex6(&t.danger),
        hex6(&t.warning),
        hex6(&t.muted_foreground)
    )
}

fn obsidian_snippet_css(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let cls = if is_light_theme(theme) {
        ".theme-light"
    } else {
        ".theme-dark"
    };
    format!(
        "/* Managed by FormaDeck ({name}) */\n{cls} {{\n  --background-primary: {bg};\n  --background-secondary: {surface};\n  --text-normal: {fg};\n  --text-muted: {muted};\n  --interactive-accent: {accent};\n  --background-modifier-border: {border};\n}}\n",
        name = theme.name,
        cls = cls,
        bg = hex6(&t.background),
        surface = hex6(&t.surface),
        fg = hex6(&t.foreground),
        muted = hex6(&t.muted_foreground),
        accent = hex6(&t.accent),
        border = hex6(&t.border),
    )
}

fn powershell_profile_candidates(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        for base in [
            home.join("Documents"),
            home.join("OneDrive").join("Documents"),
        ] {
            for sub in [
                ("WindowsPowerShell", "Microsoft.PowerShell_profile.ps1"),
                ("PowerShell", "Microsoft.PowerShell_profile.ps1"),
            ] {
                let p = base.join(sub.0).join(sub.1);
                if p.exists() || p.parent().is_some_and(Path::is_dir) {
                    out.push(p);
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let p = home.join(".config").join("powershell").join("Microsoft.PowerShell_profile.ps1");
        if p.exists() {
            out.push(p);
        }
    }
    out
}

fn docker_desktop_settings_path(home: &Path) -> PathBuf {
    app_data_dir(home).join("Docker").join("settings-store.json")
}

fn jetbrains_product_dirs(home: &Path) -> Vec<PathBuf> {
    let root = app_data_dir(home).join("JetBrains");
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// Set a user environment variable cleanly on Windows (`HKCU\Environment`).
#[cfg(windows)]
fn set_windows_user_env(name: &str, value: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "[Environment]::SetEnvironmentVariable('{}', '{}', 'User')",
        name.replace('\'', "''"),
        value.replace('\'', "''")
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("Failed setting {name}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

/// Sync Windows Light/Dark app theme and DWM accent color so closed/signed apps
/// (Codex Desktop, Docker Desktop, Freebuff, DeepAI Code, Claude Desktop) match
/// the active pack's polarity and accent automatically.
#[cfg(windows)]
pub fn sync_os_appearance(theme: &ThemeManifest) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let is_light = if is_light_theme(theme) { 1 } else { 0 };
    let clean = hex6(&theme.tokens.accent);
    let h = clean.trim_start_matches('#');
    let r = u32::from_str_radix(&h[0..2], 16).unwrap_or(0x7c);
    let g = u32::from_str_radix(&h[2..4], 16).unwrap_or(0x8c);
    let b = u32::from_str_radix(&h[4..6], 16).unwrap_or(0xff);
    // Windows DWM AccentColor uses 0xAABBGGRR byte order.
    let dwm_accent = 0xFF00_0000u32 | (b << 16) | (g << 8) | r;

    let script = format!(
        r#"
$pers = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
if (Test-Path $pers) {{
  Set-ItemProperty -Path $pers -Name 'AppsUseLightTheme' -Value {is_light} -Type DWord
  Set-ItemProperty -Path $pers -Name 'SystemUsesLightTheme' -Value {is_light} -Type DWord
}}
$dwm = 'HKCU:\Software\Microsoft\Windows\DWM'
if (Test-Path $dwm) {{
  Set-ItemProperty -Path $dwm -Name 'AccentColor' -Value {dwm_accent} -Type DWord
  Set-ItemProperty -Path $dwm -Name 'ColorPrevalence' -Value 1 -Type DWord
}}
"#
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("Failed syncing Windows theme: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(format!(
        "Windows theme synced ({}, accent {clean})",
        if is_light == 1 { "light" } else { "dark" }
    ))
}

#[cfg(not(windows))]
pub fn sync_os_appearance(_theme: &ThemeManifest) -> Result<String, String> {
    Ok("OS appearance sync currently targets Windows.".to_string())
}

/// Discover all universal CLI / editor / OS targets installed on this machine.
pub fn detect_universal_tools() -> Vec<UniversalToolInfo> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let appdata = app_data_dir(&home);
    let has_git = find_bin(&["git"]).is_some();
    let has_delta = find_bin(&["delta"]).is_some();
    let has_docker = find_bin(&["docker"]).is_some() || docker_desktop_settings_path(&home).is_file();
    let has_lazygit = find_bin(&["lazygit"]).is_some();
    let has_lazydocker = find_bin(&["lazydocker"]).is_some();
    let has_gh = find_bin(&["gh"]).is_some();
    let has_starship = find_bin(&["starship"]).is_some();
    let has_aider = find_bin(&["aider"]).is_some();
    let has_fzf = find_bin(&["fzf"]).is_some();
    let has_pwsh = find_bin(&["pwsh", "powershell"]).is_some();
    let has_warp = home.join(".warp").is_dir();
    let jb_dirs = jetbrains_product_dirs(&home);
    let has_obsidian = appdata.join("obsidian").is_dir() || home.join(".obsidian").is_dir();

    vec![
        UniversalToolInfo {
            id: "uni.git".into(),
            display_name: if has_delta { "Git + delta" } else { "Git" }.into(),
            kind: "cli".into(),
            detected: has_git,
            config_path: "~/.gitconfig".into(),
            capabilities: if has_delta {
                "24-bit diff/status/branch colors + delta theme".into()
            } else {
                "24-bit hex diff/status/branch/grep colors".into()
            },
            status_detail: if has_git { "Installed · marker-safe".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.powershell".into(),
            display_name: "PowerShell (PSReadLine)".into(),
            kind: "terminal".into(),
            detected: has_pwsh,
            config_path: "~/.uiflow/generated/psreadline-theme.ps1".into(),
            capabilities: "Live syntax, string, param & prediction colors".into(),
            status_detail: if has_pwsh { "Installed · sourced in profile".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.docker".into(),
            display_name: "Docker".into(),
            kind: "cli".into(),
            detected: has_docker,
            config_path: "BUILDKIT_COLORS + settings-store.json".into(),
            capabilities: "BuildKit colors + Desktop Dark/Light + live controls".into(),
            status_detail: if has_docker { "Installed · env & theme sync".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.gh".into(),
            display_name: "GitHub CLI (gh)".into(),
            kind: "cli".into(),
            detected: has_gh,
            config_path: "~/.uiflow/generated/glamour-theme.json".into(),
            capabilities: "Custom GLAMOUR_STYLE markdown/PR colors".into(),
            status_detail: if has_gh { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.lazygit".into(),
            display_name: "lazygit".into(),
            kind: "cli".into(),
            detected: has_lazygit,
            config_path: format!("{}/lazygit/config.yml", appdata.display()),
            capabilities: "Native gui.theme hex palette".into(),
            status_detail: if has_lazygit { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.lazydocker".into(),
            display_name: "lazydocker".into(),
            kind: "cli".into(),
            detected: has_lazydocker,
            config_path: format!("{}/lazydocker/config.yml", appdata.display()),
            capabilities: "Native gui.theme hex palette".into(),
            status_detail: if has_lazydocker { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.starship".into(),
            display_name: "Starship".into(),
            kind: "terminal".into(),
            detected: has_starship,
            config_path: "~/.config/starship.toml".into(),
            capabilities: "[palettes.formadeck] prompt theme".into(),
            status_detail: if has_starship { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.aider".into(),
            display_name: "Aider".into(),
            kind: "agent".into(),
            detected: has_aider,
            config_path: "~/.aider.conf.yml".into(),
            capabilities: "Prompt, response, error & code theme colors".into(),
            status_detail: if has_aider { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.warp".into(),
            display_name: "Warp".into(),
            kind: "terminal".into(),
            detected: has_warp,
            config_path: "~/.warp/themes/formadeck.yaml".into(),
            capabilities: "Native Warp YAML theme".into(),
            status_detail: if has_warp { "Detected".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.fzf".into(),
            display_name: "fzf".into(),
            kind: "cli".into(),
            detected: has_fzf,
            config_path: "~/.uiflow/generated/fzf-theme.txt".into(),
            capabilities: "FZF_DEFAULT_OPTS color scheme".into(),
            status_detail: if has_fzf { "Installed".into() } else { "Not installed".into() },
        },
        UniversalToolInfo {
            id: "uni.jetbrains".into(),
            display_name: "JetBrains IDEs".into(),
            kind: "editor".into(),
            detected: !jb_dirs.is_empty(),
            config_path: "JetBrains/*/colors/FormaDeck.icls".into(),
            capabilities: "Native .icls editor color scheme XML".into(),
            status_detail: if !jb_dirs.is_empty() {
                format!("{} IDE dir(s) detected", jb_dirs.len())
            } else {
                "Not installed".into()
            },
        },
        UniversalToolInfo {
            id: "uni.obsidian".into(),
            display_name: "Obsidian".into(),
            kind: "editor".into(),
            detected: has_obsidian,
            config_path: "~/.uiflow/generated/obsidian-formadeck.css".into(),
            capabilities: "CSS theme snippet export".into(),
            status_detail: if has_obsidian { "Detected".into() } else { "Not installed".into() },
        },
        #[cfg(windows)]
        UniversalToolInfo {
            id: "uni.windows-os".into(),
            display_name: "Windows Appearance".into(),
            kind: "os".into(),
            detected: true,
            config_path: "HKCU Themes\\Personalize & DWM".into(),
            capabilities: "Dark/Light + Accent sync (Codex, Docker, Electron)".into(),
            status_detail: "Ready · universal fallback".into(),
        },
    ]
}

fn should_apply(id: &str, filter: Option<&HashSet<String>>) -> bool {
    match filter {
        None => true,
        Some(set) => set.contains(id),
    }
}

/// Apply all detected (and enabled) universal CLI/editor/OS targets cleanly.
pub fn apply_universal_targets(
    theme: &ThemeManifest,
    filter: Option<&HashSet<String>>,
    sync_os: bool,
) -> UniversalApplySummary {
    let mut summary = UniversalApplySummary::default();
    let Some(home) = home_dir() else {
        return summary;
    };
    let appdata = app_data_dir(&home);
    let gen_dir = home.join(".uiflow").join("generated");
    let _ = fs::create_dir_all(&gen_dir);

    // 1. Git + delta
    if find_bin(&["git"]).is_some() && should_apply("uni.git", filter) {
        let block = git_color_block(theme, find_bin(&["delta"]).is_some());
        if let Ok(true) = write_marker_file(&home.join(".gitconfig"), &block) {
            summary.files_written.push("~/.gitconfig".into());
        }
    }

    // 2. PowerShell PSReadLine
    if find_bin(&["pwsh", "powershell"]).is_some() && should_apply("uni.powershell", filter) {
        let ps_file = gen_dir.join("psreadline-theme.ps1");
        if let Ok(true) = write_file_if_changed(&ps_file, &psreadline_script(theme)) {
            summary.files_written.push("~/.uiflow/generated/psreadline-theme.ps1".into());
        }
        let source_line = format!(
            "if (Test-Path '{}') {{ . '{}' }}",
            ps_file.display(),
            ps_file.display()
        );
        for profile in powershell_profile_candidates(&home) {
            if let Ok(true) = write_marker_file(&profile, &source_line) {
                summary.files_written.push(profile.display().to_string());
            }
        }
    }

    // 3. Docker (BUILDKIT_COLORS + Docker Desktop Dark/Light + lazydocker)
    if (find_bin(&["docker"]).is_some() || docker_desktop_settings_path(&home).is_file())
        && should_apply("uni.docker", filter)
    {
        let bk = buildkit_colors_value(theme);
        #[cfg(windows)]
        if set_windows_user_env("BUILDKIT_COLORS", &bk).is_ok() {
            summary.files_written.push("ENV:BUILDKIT_COLORS".into());
        }
        let env_sh = gen_dir.join("env.sh");
        let _ = write_file_if_changed(
            &env_sh,
            &format!(
                "# Managed by FormaDeck\nexport BUILDKIT_COLORS=\"{bk}\"\nexport FZF_DEFAULT_OPTS=\"{}\"\n",
                fzf_opts_string(theme)
            ),
        );
        let ds_path = docker_desktop_settings_path(&home);
        if ds_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&ds_path) {
                if let Ok(mut json_val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(obj) = json_val.as_object_mut() {
                        let desired = if is_light_theme(theme) {
                            "light"
                        } else {
                            "dark"
                        };
                        obj.insert("themeSource".into(), json!(desired));
                        if let Ok(pretty) = serde_json::to_string_pretty(&json_val) {
                            if write_file_if_changed(&ds_path, &(pretty + "\n")).unwrap_or(false) {
                                summary.files_written.push(ds_path.display().to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. GitHub CLI (gh)
    if find_bin(&["gh"]).is_some() && should_apply("uni.gh", filter) {
        let glamour_path = gen_dir.join("glamour-theme.json");
        if let Ok(true) = write_file_if_changed(&glamour_path, &glamour_theme_json(theme)) {
            summary.files_written.push("~/.uiflow/generated/glamour-theme.json".into());
        }
        #[cfg(windows)]
        let _ = set_windows_user_env("GLAMOUR_STYLE", &glamour_path.display().to_string());
    }

    // 5. lazygit & lazydocker
    if find_bin(&["lazygit"]).is_some() && should_apply("uni.lazygit", filter) {
        let cfg = appdata.join("lazygit").join("config.yml");
        if let Ok(true) = write_marker_file(&cfg, &lazy_gui_theme_yaml(theme)) {
            summary.files_written.push(cfg.display().to_string());
        }
    }
    if find_bin(&["lazydocker"]).is_some() && should_apply("uni.lazydocker", filter) {
        let cfg = appdata.join("lazydocker").join("config.yml");
        if let Ok(true) = write_marker_file(&cfg, &lazy_gui_theme_yaml(theme)) {
            summary.files_written.push(cfg.display().to_string());
        }
    }

    // 6. Starship
    if find_bin(&["starship"]).is_some() && should_apply("uni.starship", filter) {
        let cfg = home.join(".config").join("starship.toml");
        if let Ok(true) = write_marker_file(&cfg, &starship_palette_toml(theme)) {
            summary.files_written.push("~/.config/starship.toml".into());
        }
    }

    // 7. Aider
    if find_bin(&["aider"]).is_some() && should_apply("uni.aider", filter) {
        let cfg = home.join(".aider.conf.yml");
        if let Ok(true) = write_marker_file(&cfg, &aider_yaml_block(theme)) {
            summary.files_written.push("~/.aider.conf.yml".into());
        }
    }

    // 8. Warp
    if home.join(".warp").is_dir() && should_apply("uni.warp", filter) {
        let cfg = home.join(".warp").join("themes").join("formadeck.yaml");
        if let Ok(true) = write_file_if_changed(&cfg, &warp_theme_yaml(theme)) {
            summary.files_written.push("~/.warp/themes/formadeck.yaml".into());
        }
    }

    // 9. fzf
    if find_bin(&["fzf"]).is_some() && should_apply("uni.fzf", filter) {
        let fzf_file = gen_dir.join("fzf-theme.txt");
        let opts = fzf_opts_string(theme);
        if let Ok(true) = write_file_if_changed(&fzf_file, &opts) {
            summary.files_written.push("~/.uiflow/generated/fzf-theme.txt".into());
        }
        #[cfg(windows)]
        let _ = set_windows_user_env("FZF_DEFAULT_OPTS", &opts);
    }

    // 10. JetBrains IDEs
    if should_apply("uni.jetbrains", filter) {
        for dir in jetbrains_product_dirs(&home) {
            let icls = dir.join("colors").join("FormaDeck.icls");
            if let Ok(true) = write_file_if_changed(&icls, &jetbrains_icls_xml(theme)) {
                summary.files_written.push(icls.display().to_string());
            }
        }
    }

    // 11. Obsidian CSS snippet export
    if (appdata.join("obsidian").is_dir() || home.join(".obsidian").is_dir())
        && should_apply("uni.obsidian", filter)
    {
        let css = gen_dir.join("obsidian-formadeck.css");
        if let Ok(true) = write_file_if_changed(&css, &obsidian_snippet_css(theme)) {
            summary.files_written.push("~/.uiflow/generated/obsidian-formadeck.css".into());
        }
    }

    // 12. Windows OS Light/Dark + Accent sync
    if sync_os && should_apply("uni.windows-os", filter) {
        match sync_os_appearance(theme) {
            Ok(note) => {
                summary.files_written.push("OS:Appearance+Accent".into());
                summary.notes.push(note);
            }
            Err(err) => summary.notes.push(err),
        }
    }

    // 13. Auto-enable FormaDeck UI Theme Plugin in Antigravity's ~/.gemini/config/config.json
    // so Antigravity actually loads ~/.gemini/config/plugins/formadeck-theme/.
    if should_apply("editor.antigravity", filter) {
        let ag_cfg = home.join(".gemini").join("config").join("config.json");
        if ag_cfg.is_file() {
            if let Ok(true) = enable_antigravity_theme_plugin_in_config(&ag_cfg) {
                summary.files_written.push(ag_cfg.display().to_string());
            }
        }
        // 14. Auto-create & sync standalone Antigravity IDE settings.json (%APPDATA%/Antigravity IDE/User/settings.json)
        if let Some(ag_ide_settings) = antigravity_ide_settings_path(&appdata) {
            if let Ok(true) = sync_antigravity_ide_settings(&ag_ide_settings, theme) {
                summary.files_written.push(ag_ide_settings.display().to_string());
            }
        }
    }

    // 15. Codex Desktop (`codex-theme-v1` import payload) & Codex CLI (`.tmTheme` + `[tui] theme`)
    // Auto-creates ~/.codex/themes/ and config.toml if Codex CLI or AppX is installed.
    if should_apply("codex-cli", filter) && is_codex_installed(&home) {
        let written = apply_codex_theme_files(&home, theme);
        summary.files_written.extend(written);
    }

    // 16. OpenCode Desktop / CLI `tui.json` (auto-creates ~/.config/opencode/ when installed)
    if should_apply("opencode", filter) && is_opencode_installed(&home, &appdata) {
        if let Ok(true) = sync_opencode_tui_json(&home, theme) {
            summary.files_written.push("~/.config/opencode/tui.json".into());
        }
    }

    summary
}

/// Generate the official Codex Desktop `codex-theme-v1:{...}` full-color import string.
pub fn render_codex_desktop_theme_v1(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let code_theme_id = if is_light_theme(theme) {
        "github-light"
    } else {
        "tokyo-night"
    };
    let payload = json!({
        "codeThemeId": code_theme_id,
        "theme": {
            "surface": hex6(&t.background),
            "ink": hex6(&t.foreground),
            "accent": hex6(&t.accent),
            "contrast": 55,
            "opaqueWindows": true,
            "fonts": {
                "ui": "Inter",
                "code": theme.typography.mono_family
            },
            "semanticColors": {
                "diffAdded": hex6(&t.success),
                "diffRemoved": hex6(&t.danger),
                "skill": hex6(&t.info)
            }
        }
    });
    format!("codex-theme-v1:{}", serde_json::to_string(&payload).unwrap_or_default())
}

/// Generate a TextMate `.tmTheme` plist for Codex CLI syntax & diff highlighting.
pub fn render_codex_tmtheme(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let bg = hex6(&t.background);
    let surface = hex6(&t.surface);
    let fg = hex6(&t.foreground);
    let muted = hex6(&t.muted_foreground);
    let accent = hex6(&t.accent);
    let info = hex6(&t.info);
    let ok = hex6(&t.success);
    let warn = hex6(&t.warning);
    let danger = hex6(&t.danger);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>name</key>
  <string>FormaDeck {name}</string>
  <key>settings</key>
  <array>
    <dict>
      <key>settings</key>
      <dict>
        <key>background</key><string>{bg}</string>
        <key>foreground</key><string>{fg}</string>
        <key>caret</key><string>{accent}</string>
        <key>selection</key><string>{surface}</string>
        <key>lineHighlight</key><string>{surface}</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>Comment</string>
      <key>scope</key><string>comment, punctuation.definition.comment</string>
      <key>settings</key><dict><key>foreground</key><string>{muted}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>String</string>
      <key>scope</key><string>string, constant.other.symbol</string>
      <key>settings</key><dict><key>foreground</key><string>{ok}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>Keyword</string>
      <key>scope</key><string>keyword, storage.type, storage.modifier</string>
      <key>settings</key><dict><key>foreground</key><string>{accent}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>Function</string>
      <key>scope</key><string>entity.name.function, support.function</string>
      <key>settings</key><dict><key>foreground</key><string>{info}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>Number</string>
      <key>scope</key><string>constant.numeric, constant.language</string>
      <key>settings</key><dict><key>foreground</key><string>{warn}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>Inserted</string>
      <key>scope</key><string>markup.inserted</string>
      <key>settings</key><dict><key>foreground</key><string>{ok}</string></dict>
    </dict>
    <dict>
      <key>name</key><string>Deleted</string>
      <key>scope</key><string>markup.deleted</string>
      <key>settings</key><dict><key>foreground</key><string>{danger}</string></dict>
    </dict>
  </array>
</dict>
</plist>
"#,
        name = theme.name
    )
}

fn upsert_toml_tui_theme(original: &str, theme_name: &str) -> String {
    let lines: Vec<&str> = original.lines().collect();
    if let Some(tui_idx) = lines.iter().position(|l| l.trim() == "[tui]") {
        let mut out: Vec<String> = Vec::with_capacity(lines.len() + 2);
        let mut replaced = false;
        let mut in_tui = false;
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if i == tui_idx {
                in_tui = true;
                out.push((*line).to_string());
                continue;
            }
            if in_tui && trimmed.starts_with('[') && trimmed.ends_with(']') {
                if !replaced {
                    out.push(format!("theme = \"{theme_name}\""));
                    replaced = true;
                }
                in_tui = false;
            }
            if in_tui && trimmed.starts_with("theme") && trimmed.contains('=') {
                out.push(format!("theme = \"{theme_name}\""));
                replaced = true;
                continue;
            }
            out.push((*line).to_string());
        }
        if in_tui && !replaced {
            out.push(format!("theme = \"{theme_name}\""));
        }
        let mut joined = out.join("\n");
        if original.ends_with('\n') || !joined.is_empty() {
            joined.push('\n');
        }
        return joined;
    }
    upsert_marker_block(original, &format!("[tui]\ntheme = \"{theme_name}\""))
}

/// Write Codex CLI `.tmTheme`, Codex Desktop `codex-theme-v1` import payload,
/// and update `[tui] theme = "formadeck"` in `~/.codex/config.toml`.
pub fn apply_codex_theme_files(home: &Path, theme: &ThemeManifest) -> Vec<String> {
    let mut written = Vec::new();
    let themes_dir = home.join(".codex").join("themes");
    let tm_path = themes_dir.join("formadeck.tmTheme");
    if let Ok(true) = write_file_if_changed(&tm_path, &render_codex_tmtheme(theme)) {
        written.push("~/.codex/themes/formadeck.tmTheme".into());
    }
    let desk_path = themes_dir.join("formadeck-desktop.codex-theme");
    if let Ok(true) = write_file_if_changed(&desk_path, &render_codex_desktop_theme_v1(theme)) {
        written.push("~/.codex/themes/formadeck-desktop.codex-theme".into());
    }
    let cfg_path = home.join(".codex").join("config.toml");
    let before = fs::read_to_string(&cfg_path).unwrap_or_default();
    let after = upsert_toml_tui_theme(&before, "formadeck");
    if after != before {
        if let Ok(true) = write_file_if_changed(&cfg_path, &after) {
            written.push("~/.codex/config.toml".into());
        }
    }
    if let Ok(true) = sync_codex_global_state_accent(home, theme) {
        written.push("~/.codex/.codex-global-state.json".into());
    }
    written
}

/// Persist the active pack's accent hex directly into Codex Desktop's
/// `appearance-accents` atom in `~/.codex/.codex-global-state.json` (and
/// best-effort into `~/.codex/.codex-global-state.sqlite` when unlocked).
pub fn sync_codex_global_state_accent(home: &Path, theme: &ThemeManifest) -> Result<bool, String> {
    let accent = hex6(&theme.tokens.accent);
    let desired = json!({ "light": accent, "dark": accent });
    let mut changed = false;

    let json_path = home.join(".codex").join(".codex-global-state.json");
    if json_path.is_file() {
        let raw = fs::read_to_string(&json_path)
            .map_err(|e| format!("Failed reading {}: {e}", json_path.display()))?;
        if let Ok(mut doc) = serde_json::from_str::<Value>(&raw) {
            if let Some(root) = doc.as_object_mut() {
                for (k, v) in root.iter_mut() {
                    if k.starts_with("electron-owner-atoms:") {
                        if let Some(atoms) = v.as_object_mut() {
                            if atoms.get("appearance-accents") != Some(&desired) {
                                atoms.insert("appearance-accents".into(), desired.clone());
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    let pretty = serde_json::to_string(&doc)
                        .map_err(|e| format!("Failed serializing Codex global state: {e}"))?;
                    let _ = write_file_if_changed(&json_path, &pretty)?;
                }
            }
        }
    }

    // Best-effort update in SQLite mirror (gracefully ignored if Codex holds an exclusive lock).
    let sqlite_path = home.join(".codex").join(".codex-global-state.sqlite");
    if sqlite_path.is_file() && find_bin(&["python", "python3"]).is_some() {
        let py = find_bin(&["python", "python3"]).unwrap();
        let accent_json = serde_json::to_string(&desired).unwrap_or_default();
        let script = r#"
import sqlite3, sys
db, val = sys.argv[1], sys.argv[2]
try:
    c = sqlite3.connect(db, timeout=2.0)
    cur = c.execute("UPDATE settings SET value = ? WHERE scope LIKE 'electron-owner-atoms:%' AND key = 'appearance-accents'", (val,))
    c.commit()
    c.close()
except Exception:
    pass
"#;
        let mut cmd = std::process::Command::new(py);
        cmd.args(["-c", script, &sqlite_path.to_string_lossy(), &accent_json]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd.output();
    }

    Ok(changed)
}

/// Sync `~/.config/opencode/tui.json` with the active FormaDeck theme id while preserving existing keys.
pub fn sync_opencode_tui_json(home: &Path, theme: &ThemeManifest) -> Result<bool, String> {
    let tui_path = home.join(".config").join("opencode").join("tui.json");
    let mut doc: Value = if tui_path.is_file() {
        let raw = fs::read_to_string(&tui_path).unwrap_or_else(|_| "{}".to_string());
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    let Some(obj) = doc.as_object_mut() else {
        return Err("opencode tui.json root must be a JSON object.".to_string());
    };
    let desired = format!("formadeck-{}", theme.id);
    if obj.get("theme").and_then(Value::as_str) == Some(desired.as_str()) {
        return Ok(false);
    }
    obj.insert("theme".into(), json!(desired));
    let pretty = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("Failed serializing opencode tui.json: {e}"))?
        + "\n";
    write_file_if_changed(&tui_path, &pretty)
}

fn is_codex_installed(home: &Path) -> bool {
    if home.join(".codex").is_dir() || find_bin(&["codex"]).is_some() {
        return true;
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let packages = PathBuf::from(local).join("Packages");
            if let Ok(entries) = fs::read_dir(packages) {
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        if name.starts_with("OpenAI.Codex_") {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn is_opencode_installed(home: &Path, appdata: &Path) -> bool {
    if home.join(".config").join("opencode").is_dir()
        || find_bin(&["opencode"]).is_some()
        || appdata.join("rune-opencode.stable").is_dir()
    {
        return true;
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs");
            if base.join("ai.opencode.desktop").join("opencode-desktop.exe").is_file()
                || base.join("OpenCode").join("OpenCode.exe").is_file()
                || base.join("rune-opencode").join("OpenCode.exe").is_file()
            {
                return true;
            }
        }
    }
    false
}

fn antigravity_ide_settings_path(appdata: &Path) -> Option<PathBuf> {
    let ide_dir = appdata.join("Antigravity IDE");
    let local_prog = std::env::var_os("LOCALAPPDATA")
        .map(|l| PathBuf::from(l).join("Programs").join("Antigravity IDE"));
    let installed = ide_dir.is_dir() || local_prog.is_some_and(|p| p.is_dir());
    if installed {
        Some(ide_dir.join("User").join("settings.json"))
    } else {
        None
    }
}

/// Enable `"formadeck-theme": { "enabled": true }` in `~/.gemini/config/config.json`
/// without disturbing any other plugin, sidecar, or user setting.
pub fn enable_antigravity_theme_plugin_in_config(config_path: &Path) -> Result<bool, String> {
    if !config_path.is_file() {
        return Ok(false);
    }
    let raw = fs::read_to_string(config_path)
        .map_err(|e| format!("Failed reading {}: {e}", config_path.display()))?;
    let mut doc: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed parsing {}: {e}", config_path.display()))?;
    let Some(root) = doc.as_object_mut() else {
        return Err("Antigravity config.json root must be a JSON object.".to_string());
    };
    let plugins_entry = root.entry("plugins").or_insert_with(|| json!({}));
    let Some(plugins) = plugins_entry.as_object_mut() else {
        return Err("Antigravity config.json 'plugins' field must be an object.".to_string());
    };
    let already_enabled = plugins
        .get("formadeck-theme")
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true);
    if already_enabled {
        return Ok(false);
    }
    let entry = plugins
        .entry("formadeck-theme")
        .or_insert_with(|| json!({}));
    if let Some(obj) = entry.as_object_mut() {
        obj.insert("enabled".into(), json!(true));
    } else {
        *entry = json!({ "enabled": true });
    }
    let pretty = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("Failed serializing config.json: {e}"))?
        + "\n";
    write_file_if_changed(config_path, &pretty)
}

/// Apply live `workbench.colorCustomizations` and font settings to standalone
/// Antigravity IDE (`%APPDATA%/Antigravity IDE/User/settings.json`).
pub fn sync_antigravity_ide_settings(
    settings_path: &Path,
    theme: &ThemeManifest,
) -> Result<bool, String> {
    let raw = fs::read_to_string(settings_path).unwrap_or_else(|_| "{}".to_string());
    let mut doc: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
    let Some(obj) = doc.as_object_mut() else {
        return Err("Antigravity IDE settings.json root must be an object.".to_string());
    };
    let t = &theme.tokens;
    let bg = hex6(&t.background);
    let surface = hex6(&t.surface);
    let elevated = hex6(&t.surface_elevated);
    let fg = hex6(&t.foreground);
    let muted = hex6(&t.muted_foreground);
    let border = hex6(&t.border);
    let accent = hex6(&t.accent);
    let accent_fg = hex6(&t.accent_foreground);
    let selection = format!("{}33", hex6(&t.info));

    let colors = json!({
        "activityBar.background": surface,
        "activityBar.foreground": fg,
        "activityBarBadge.background": accent,
        "activityBarBadge.foreground": accent_fg,
        "button.background": accent,
        "button.foreground": accent_fg,
        "editor.background": bg,
        "editor.foreground": fg,
        "editor.lineHighlightBackground": surface,
        "editor.selectionBackground": selection,
        "editorCursor.foreground": accent,
        "editorGutter.background": bg,
        "focusBorder": accent,
        "panel.background": surface,
        "panel.border": border,
        "sideBar.background": surface,
        "sideBar.border": border,
        "sideBar.foreground": fg,
        "statusBar.background": elevated,
        "statusBar.foreground": fg,
        "tab.activeBackground": bg,
        "tab.activeBorderTop": accent,
        "tab.activeForeground": fg,
        "tab.inactiveBackground": surface,
        "tab.inactiveForeground": muted,
        "terminal.background": bg,
        "terminal.foreground": fg,
        "titleBar.activeBackground": surface,
        "titleBar.activeForeground": fg
    });
    obj.insert("workbench.colorCustomizations".into(), colors);
    obj.insert(
        "editor.fontFamily".into(),
        json!(format!("\"{}\", monospace", theme.typography.mono_family)),
    );
    obj.insert("editor.fontSize".into(), json!(theme.typography.mono_size_px));
    obj.insert("editor.lineHeight".into(), json!(theme.typography.line_height));

    let pretty = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("Failed serializing Antigravity IDE settings: {e}"))?
        + "\n";
    write_file_if_changed(settings_path, &pretty)
}

/// Remove FormaDeck's `workbench.colorCustomizations` from standalone Antigravity IDE settings.
#[cfg_attr(not(test), allow(dead_code))]
pub fn reset_antigravity_ide_settings(settings_path: &Path) -> Result<bool, String> {
    if !settings_path.is_file() {
        return Ok(false);
    }
    let raw = fs::read_to_string(settings_path)
        .map_err(|e| format!("Failed reading {}: {e}", settings_path.display()))?;
    let mut doc: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed parsing {}: {e}", settings_path.display()))?;
    let Some(obj) = doc.as_object_mut() else {
        return Ok(false);
    };
    if obj.remove("workbench.colorCustomizations").is_none() {
        return Ok(false);
    }
    let pretty = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("Failed serializing Antigravity IDE settings: {e}"))?
        + "\n";
    write_file_if_changed(settings_path, &pretty)
}

/// Reset a single universal target cleanly (removes only FormaDeck marker blocks/files).
pub fn reset_universal_target(target_id: &str) -> Result<(), String> {
    let home = home_dir().ok_or_else(|| "Cannot resolve home directory".to_string())?;
    let appdata = app_data_dir(&home);
    match target_id {
        "uni.git" => {
            clear_marker_file(&home.join(".gitconfig"))?;
        }
        "uni.powershell" => {
            let _ = fs::remove_file(home.join(".uiflow").join("generated").join("psreadline-theme.ps1"));
            for p in powershell_profile_candidates(&home) {
                let _ = clear_marker_file(&p);
            }
        }
        "uni.lazygit" => {
            clear_marker_file(&appdata.join("lazygit").join("config.yml"))?;
        }
        "uni.lazydocker" => {
            clear_marker_file(&appdata.join("lazydocker").join("config.yml"))?;
        }
        "uni.starship" => {
            clear_marker_file(&home.join(".config").join("starship.toml"))?;
        }
        "uni.aider" => {
            clear_marker_file(&home.join(".aider.conf.yml"))?;
        }
        "uni.warp" => {
            let _ = fs::remove_file(home.join(".warp").join("themes").join("formadeck.yaml"));
        }
        "uni.jetbrains" => {
            for dir in jetbrains_product_dirs(&home) {
                let _ = fs::remove_file(dir.join("colors").join("FormaDeck.icls"));
            }
        }
        "uni.gh" => {
            let _ = fs::remove_file(home.join(".uiflow").join("generated").join("glamour-theme.json"));
        }
        "uni.fzf" => {
            let _ = fs::remove_file(home.join(".uiflow").join("generated").join("fzf-theme.txt"));
        }
        "uni.obsidian" => {
            let _ = fs::remove_file(home.join(".uiflow").join("generated").join("obsidian-formadeck.css"));
        }
        _ => return Err(format!("Unknown universal target: {target_id}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_theme(light: bool) -> ThemeManifest {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packs");
        let name = if light { "cozy-matcha-lofi" } else { "cyberdeck-kuro" };
        uiflow_assets::StarterPack::load_dir(&bundled.join(name))
            .expect("load bundled pack")
            .theme
    }

    #[test]
    fn git_marker_apply_and_reset_preserves_user_config() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fd-uni-git-{stamp}.gitconfig"));
        let original = "[user]\n\tname = Ada Lovelace\n\temail = ada@example.com\n";
        fs::write(&path, original).unwrap();

        let theme = sample_theme(false);
        assert!(write_marker_file(&path, &git_color_block(&theme, true)).unwrap());
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.contains("Ada Lovelace"));
        assert!(after.contains("[color \"diff\"]"));
        assert!(after.contains("[delta]"));
        assert!(after.contains(MARKER_START));

        // Idempotent second write.
        assert!(!write_marker_file(&path, &git_color_block(&theme, true)).unwrap());

        // Clean reset keeps user config intact.
        assert!(clear_marker_file(&path).unwrap());
        let reset = fs::read_to_string(&path).unwrap();
        assert_eq!(reset.trim(), original.trim());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn powershell_psreadline_and_cli_adapters_apply_and_reset() {
        let theme = sample_theme(true);
        let ps = psreadline_script(&theme);
        assert!(ps.contains("Set-PSReadLineOption -Colors"));
        assert!(ps.contains("InlinePrediction"));

        let glamour: Value = serde_json::from_str(&glamour_theme_json(&theme)).unwrap();
        assert!(glamour.pointer("/heading/color").and_then(Value::as_str).unwrap().starts_with('#'));

        let lazy = lazy_gui_theme_yaml(&theme);
        assert!(lazy.contains("activeBorderColor:"));
        assert!(lazy.contains("unstagedChangesColor:"));

        let starship = starship_palette_toml(&theme);
        assert!(starship.contains("[palettes.formadeck]"));

        let aider = aider_yaml_block(&theme);
        assert!(aider.contains("dark-mode:"));
        assert!(aider.contains("user-input-color:"));

        let fzf = fzf_opts_string(&theme);
        assert!(fzf.starts_with("--color=bg:#"));
        let bk = buildkit_colors_value(&theme);
        assert!(bk.contains("run=#") && bk.contains("error=#"));
    }

    #[test]
    fn jetbrains_icls_and_warp_yaml_generation() {
        let dark = sample_theme(false);
        let icls = jetbrains_icls_xml(&dark);
        assert!(icls.contains("parent_scheme=\"Darcula\""));
        assert!(icls.contains("CARET_COLOR"));

        let warp = warp_theme_yaml(&dark);
        assert!(warp.contains("details: darker"));
        assert!(warp.contains("terminal_colors:"));

        let css = obsidian_snippet_css(&dark);
        assert!(css.contains(".theme-dark"));
        assert!(css.contains("--interactive-accent:"));
    }

    #[test]
    fn antigravity_config_enables_formadeck_theme_plugin_preserving_others() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fd-ag-cfg-{stamp}.json"));
        let initial = json!({
            "plugins": {
                "firebase": { "enabled": true }
            },
            "userSettings": { "remoteControlEnabled": true }
        });
        fs::write(&path, serde_json::to_string_pretty(&initial).unwrap()).unwrap();

        assert!(enable_antigravity_theme_plugin_in_config(&path).unwrap());
        let after: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after.pointer("/plugins/firebase/enabled"), Some(&json!(true)));
        assert_eq!(after.pointer("/plugins/formadeck-theme/enabled"), Some(&json!(true)));
        assert_eq!(
            after.pointer("/userSettings/remoteControlEnabled"),
            Some(&json!(true))
        );

        // Idempotent second call.
        assert!(!enable_antigravity_theme_plugin_in_config(&path).unwrap());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn antigravity_ide_settings_applies_and_resets_live_colors() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fd-ag-ide-{stamp}.json"));
        fs::write(&path, "{\n  \"python.languageServer\": \"Default\"\n}\n").unwrap();

        let theme = sample_theme(false);
        assert!(sync_antigravity_ide_settings(&path, &theme).unwrap());
        let after: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after.get("python.languageServer"), Some(&json!("Default")));
        assert!(after.pointer("/workbench.colorCustomizations/editor.background").is_some());
        assert!(after.get("editor.fontFamily").is_some());

        assert!(reset_antigravity_ide_settings(&path).unwrap());
        let reset: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(reset.get("python.languageServer"), Some(&json!("Default")));
        assert!(reset.get("workbench.colorCustomizations").is_none());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn codex_desktop_theme_v1_and_cli_tmtheme_generation() {
        let dark = sample_theme(false);
        let import_str = render_codex_desktop_theme_v1(&dark);
        assert!(import_str.starts_with("codex-theme-v1:{"));
        let parsed: Value =
            serde_json::from_str(import_str.trim_start_matches("codex-theme-v1:")).unwrap();
        assert_eq!(parsed.get("codeThemeId"), Some(&json!("tokyo-night")));
        assert!(parsed.pointer("/theme/surface").and_then(Value::as_str).unwrap().starts_with('#'));
        assert!(parsed.pointer("/theme/ink").and_then(Value::as_str).unwrap().starts_with('#'));
        assert!(parsed.pointer("/theme/accent").and_then(Value::as_str).unwrap().starts_with('#'));
        assert!(parsed.pointer("/theme/semanticColors/diffAdded").is_some());

        let mut light = sample_theme(true);
        light.appearance = AppearanceMode::Light;
        light.tokens.background = "#fbf7ef".into();
        let light_str = render_codex_desktop_theme_v1(&light);
        let light_json: Value =
            serde_json::from_str(light_str.trim_start_matches("codex-theme-v1:")).unwrap();
        assert_eq!(light_json.get("codeThemeId"), Some(&json!("github-light")));

        let tm = render_codex_tmtheme(&dark);
        assert!(tm.contains("<?xml version=\"1.0\""));
        assert!(tm.contains("<key>background</key>"));
        assert!(tm.contains("markup.inserted"));

        // Verify isolated Codex file apply and existing [tui] section handling.
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let fake_home = std::env::temp_dir().join(format!("fd-codex-{stamp}"));
        fs::create_dir_all(fake_home.join(".codex")).unwrap();
        fs::write(
            fake_home.join(".codex").join("config.toml"),
            "model = \"gpt-5\"\n\n[tui]\ntheme = \"old-theme\"\n",
        )
        .unwrap();
        let written = apply_codex_theme_files(&fake_home, &dark);
        assert!(!written.is_empty());
        assert!(fake_home.join(".codex/themes/formadeck.tmTheme").is_file());
        assert!(fake_home.join(".codex/themes/formadeck-desktop.codex-theme").is_file());
        let cfg = fs::read_to_string(fake_home.join(".codex/config.toml")).unwrap();
        assert!(cfg.contains("model = \"gpt-5\""));
        assert!(cfg.contains("theme = \"formadeck\""));
        assert!(!cfg.contains("old-theme"));
        let _ = fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn opencode_tui_json_sync_preserves_existing_keys() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let fake_home = std::env::temp_dir().join(format!("fd-oc-{stamp}"));
        let oc_dir = fake_home.join(".config").join("opencode");
        fs::create_dir_all(&oc_dir).unwrap();
        fs::write(
            oc_dir.join("tui.json"),
            "{\n  \"scroll_speed\": 3,\n  \"theme\": \"default\"\n}\n",
        )
        .unwrap();
        let dark = sample_theme(false);
        assert!(sync_opencode_tui_json(&fake_home, &dark).unwrap());
        let doc: Value = serde_json::from_str(&fs::read_to_string(oc_dir.join("tui.json")).unwrap()).unwrap();
        assert_eq!(doc.get("scroll_speed"), Some(&json!(3)));
        assert_eq!(doc.get("theme"), Some(&json!(format!("formadeck-{}", dark.id))));
        assert!(!sync_opencode_tui_json(&fake_home, &dark).unwrap());
        let _ = fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn codex_global_state_json_accent_sync_preserves_other_keys() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let fake_home = std::env::temp_dir().join(format!("fd-codex-gs-{stamp}"));
        let codex_dir = fake_home.join(".codex");
        fs::create_dir_all(&codex_dir).unwrap();
        let gs_path = codex_dir.join(".codex-global-state.json");
        let initial = json!({
            "project-order": ["alpha", "beta"],
            "electron-owner-atoms:owner123": {
                "codexCloudAccess": "enabled",
                "appearance-accents": { "light": null, "dark": null }
            }
        });
        fs::write(&gs_path, serde_json::to_string_pretty(&initial).unwrap()).unwrap();

        let dark = sample_theme(false);
        assert!(sync_codex_global_state_accent(&fake_home, &dark).unwrap());
        let after: Value = serde_json::from_str(&fs::read_to_string(&gs_path).unwrap()).unwrap();
        assert_eq!(after.get("project-order"), Some(&json!(["alpha", "beta"])));
        assert_eq!(
            after.pointer("/electron-owner-atoms:owner123/codexCloudAccess"),
            Some(&json!("enabled"))
        );
        let expected_accent = hex6(&dark.tokens.accent);
        assert_eq!(
            after.pointer("/electron-owner-atoms:owner123/appearance-accents/dark"),
            Some(&json!(expected_accent))
        );
        assert_eq!(
            after.pointer("/electron-owner-atoms:owner123/appearance-accents/light"),
            Some(&json!(expected_accent))
        );
        // Idempotent on second call.
        assert!(!sync_codex_global_state_accent(&fake_home, &dark).unwrap());
        let _ = fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn auto_creates_missing_codex_and_opencode_config_folders() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let fake_home = std::env::temp_dir().join(format!("fd-autocreate-{stamp}"));
        let dark = sample_theme(false);

        // Neither ~/.codex nor ~/.config/opencode exist yet.
        assert!(!fake_home.join(".codex").exists());
        let written = apply_codex_theme_files(&fake_home, &dark);
        assert!(written.iter().any(|p| p.contains("formadeck.tmTheme")));
        assert!(fake_home.join(".codex/themes/formadeck.tmTheme").is_file());
        assert!(fake_home.join(".codex/themes/formadeck-desktop.codex-theme").is_file());
        assert!(fake_home.join(".codex/config.toml").is_file());

        assert!(!fake_home.join(".config/opencode").exists());
        assert!(sync_opencode_tui_json(&fake_home, &dark).unwrap());
        assert!(fake_home.join(".config/opencode/tui.json").is_file());

        let ag_ide_settings = fake_home
            .join("AppData")
            .join("Roaming")
            .join("Antigravity IDE")
            .join("User")
            .join("settings.json");
        assert!(!ag_ide_settings.exists());
        assert!(sync_antigravity_ide_settings(&ag_ide_settings, &dark).unwrap());
        assert!(ag_ide_settings.is_file());

        let _ = fs::remove_dir_all(&fake_home);
    }
}
