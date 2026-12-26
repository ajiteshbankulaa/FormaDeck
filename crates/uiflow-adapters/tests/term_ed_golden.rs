use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value as JsonValue;
use uiflow_adapters::editors::{NeovimAdapter, VSCodeBrand, VSCodeFamilyAdapter, ZedAdapter};
use uiflow_adapters::terminals::patchkit::{apply_file_patch_set, FilePatchSet};
use uiflow_adapters::terminals::{
    iterm2, AlacrittyAdapter, GhosttyAdapter, Iterm2Adapter, KittyAdapter, WezTermAdapter,
    WindowsTerminalAdapter,
};
use uiflow_core::testing::sample_theme;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "formadeck_b_{}_{}_{}",
            label,
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, parts: &[&str]) -> PathBuf {
        let mut path = self.path.clone();
        for part in parts {
            path.push(part);
        }
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(path, content).expect("write fixture");
}

fn read_file(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

/// Normalize temp paths (raw, escaped and forward-slash forms) and line
/// endings so golden fixtures are identical on Windows and Unix.
fn normalize(text: &str, dir: &Path) -> String {
    let native = dir.to_string_lossy().to_string();
    let escaped = native.replace('\\', "\\\\");
    let forward = native.replace('\\', "/");
    let out = text
        .replace(&escaped, "<TMP>")
        .replace(&native, "<TMP>")
        .replace(&forward, "<TMP>");
    // Collapse Windows path separators (single or escaped pairs) into `/`
    // without touching JSON string escapes such as `\"`.
    let mut normalized = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let mut count = 1;
            while chars.peek() == Some(&'\\') {
                chars.next();
                count += 1;
            }
            if chars.peek() == Some(&'"') {
                for _ in 0..count {
                    normalized.push('\\');
                }
            } else {
                normalized.push('/');
            }
        } else {
            normalized.push(ch);
        }
    }
    normalized.replace("\r\n", "\n")
}

fn assert_golden(label: &str, actual: &str, expected: &str) {
    assert_eq!(actual, expected, "golden mismatch for {label}");
}

fn assert_second_plan_noop(first: &FilePatchSet, second: &FilePatchSet) {
    assert_eq!(first.adapter_id, second.adapter_id);
    for patch in second.all_files() {
        assert!(
            patch.ops.is_empty(),
            "second plan must be a no-op for {}: {:?}",
            patch.path.display(),
            patch.ops
        );
        assert!(patch.preview_diff.is_empty());
        assert!(!patch.backup_required);
    }
    let paths: Vec<PathBuf> = first.all_files().map(|file| file.path.clone()).collect();
    let before: Vec<Vec<u8>> = paths
        .iter()
        .map(|path| fs::read(path).expect("read after first apply"))
        .collect();
    apply_file_patch_set(second).expect("apply second plan");
    for (path, old) in paths.iter().zip(before.iter()) {
        let new = fs::read(path).expect("read after second apply");
        assert_eq!(old, &new, "second apply changed {}", path.display());
    }
}

// ---------------------------------------------------------------------------
// 1. Ghostty
// ---------------------------------------------------------------------------

#[test]
fn golden_ghostty_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("ghostty");
    let user_config = tmp.join(&["ghostty", "config"]);
    write_file(
        &user_config,
        "# Ghostty user config\nfont-family = Fira Code\nwindow-padding-x = 4\n# keep this trailing comment\n",
    );
    let managed_dir = tmp.join(&["formadeck", "ghostty"]);
    let adapter = GhosttyAdapter::new(&user_config, &managed_dir);

    let first = adapter.plan(&theme).expect("plan");
    assert_eq!(first.adapter_id, "terminal.ghostty");
    assert_eq!(first.primary.path, user_config);
    assert!(first
        .primary
        .ops
        .iter()
        .all(|op| matches!(op, uiflow_core::PatchOp::ReplaceFile { .. })));
    apply_file_patch_set(&first).expect("apply");

    let expected_user_config = "\
# Ghostty user config
font-family = Fira Code
window-padding-x = 4
# keep this trailing comment
# >>> formadeck managed >>>
config-file = ?<TMP>/formadeck/ghostty/ghostty.conf
# <<< formadeck managed <<<
";
    assert_golden(
        "ghostty user config",
        &normalize(&read_file(&user_config), tmp.path()),
        expected_user_config,
    );

    let expected_managed = "\
# Managed by FormaDeck for Ghostty. Do not edit; changes are overwritten on theme sync.
# Theme: Obsidian Slate (obsidian-slate v1.0.0)
background = #0b0f14
foreground = #e6edf3
cursor-color = #58a6ff
cursor-text = #0b0f14
selection-background = #10294d
selection-foreground = #e6edf3
palette = 0=#0b0f14
palette = 1=#f85149
palette = 2=#3fb950
palette = 3=#d29922
palette = 4=#58a6ff
palette = 5=#bc8cff
palette = 6=#39c5cf
palette = 7=#b1bac4
palette = 8=#6e7681
palette = 9=#ff7b72
palette = 10=#56d364
palette = 11=#e3b341
palette = 12=#79c0ff
palette = 13=#d2a8ff
palette = 14=#56d4dd
palette = 15=#f0f6fc
font-family = \"JetBrains Mono\"
font-size = 13
cursor-style = bar
cursor-style-blink = true
background-opacity = 0.96
window-padding-x = 10
window-padding-y = 8
scrollback-limit = 20000
adjust-cell-height = 50%
custom-shader = <TMP>/formadeck/ghostty/uiflow.glsl
";
    let managed_path = adapter.managed_config_path();
    assert_golden(
        "ghostty managed config",
        &normalize(&read_file(&managed_path), tmp.path()),
        expected_managed,
    );

    let shader = read_file(&adapter.shader_path());
    for needle in [
        "// Generated by FormaDeck from theme shader pass 'subtle-grain' (grain).",
        "const float u_intensity = 0.2500;",
        "void mainImage(out vec4 fragColor, in vec2 fragCoord)",
        "float noise = formadeck_hash3(vec3(fragCoord, iTime)).x;",
        "fragColor = vec4(clamp(color, 0.0, 1.0), base.a);",
    ] {
        assert!(shader.contains(needle), "shader missing {needle}");
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 2. WezTerm
// ---------------------------------------------------------------------------

#[test]
fn golden_wezterm_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("wezterm");
    let user_config = tmp.join(&["wezterm", "wezterm.lua"]);
    write_file(
        &user_config,
        "-- WezTerm user config\nlocal wezterm = require \"wezterm\"\nlocal config = wezterm.config_builder()\n\nconfig.font_size = 14 -- keep my comment\nconfig.window_decorations = \"RESIZE\"\n\nreturn config\n",
    );
    let module_path = tmp.join(&["wezterm", "uiflow.lua"]);
    let adapter = WezTermAdapter::new(&user_config, &module_path);

    let first = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&first).expect("apply");

    let expected_user_config = "\
-- WezTerm user config
local wezterm = require \"wezterm\"
local config = wezterm.config_builder()

config.font_size = 14 -- keep my comment
config.window_decorations = \"RESIZE\"

-- >>> formadeck managed >>>
local __uiflow_ok, __uiflow = pcall(require, \"uiflow\")
if __uiflow_ok and type(config) == \"table\" then
  config = __uiflow.apply(config)
end
-- <<< formadeck managed <<<
return config
";
    assert_golden(
        "wezterm user config",
        &normalize(&read_file(&user_config), tmp.path()),
        expected_user_config,
    );

    let module = read_file(&module_path);
    for needle in [
        "-- Managed by FormaDeck for WezTerm. Do not edit; changes are overwritten on theme sync.",
        "-- Theme: Obsidian Slate (obsidian-slate v1.0.0)",
        "background = \"#0b0f14\",",
        "foreground = \"#e6edf3\",",
        "ansi = { \"#0b0f14\", \"#f85149\", \"#3fb950\", \"#d29922\", \"#58a6ff\", \"#bc8cff\", \"#39c5cf\", \"#b1bac4\" },",
        "brights = { \"#6e7681\", \"#ff7b72\", \"#56d364\", \"#e3b341\", \"#79c0ff\", \"#d2a8ff\", \"#56d4dd\", \"#f0f6fc\" },",
        "font = wezterm.font(\"JetBrains Mono\"),",
        "font_size = 13,",
        "line_height = 1.5,",
        "window_background_opacity = 0.96,",
        "window_padding = { left = 10, right = 10, top = 8, bottom = 8 },",
        "scrollback_lines = 20000,",
        "default_cursor_style = \"BlinkingBar\",",
        "function M.apply(config)",
        "return M",
    ] {
        assert!(module.contains(needle), "wezterm module missing {needle}");
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 3. Kitty
// ---------------------------------------------------------------------------

#[test]
fn golden_kitty_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("kitty");
    let user_config = tmp.join(&["kitty", "kitty.conf"]);
    write_file(
        &user_config,
        "# kitty user config\nfont_size 15\ntab_bar_edge top # keep comment\n",
    );
    let managed_conf = tmp.join(&["formadeck", "kitty", "kitty.conf"]);
    let adapter = KittyAdapter::new(&user_config, &managed_conf);

    let first = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&first).expect("apply");

    let expected_user_config = "\
# kitty user config
font_size 15
tab_bar_edge top # keep comment
# >>> formadeck managed >>>
include <TMP>/formadeck/kitty/kitty.conf
# <<< formadeck managed <<<
";
    assert_golden(
        "kitty user config",
        &normalize(&read_file(&user_config), tmp.path()),
        expected_user_config,
    );

    let managed = read_file(adapter.managed_conf_path());
    for needle in [
        "# Managed by FormaDeck for Kitty. Do not edit; changes are overwritten on theme sync.",
        "# Theme: Obsidian Slate (obsidian-slate v1.0.0)",
        "foreground #e6edf3",
        "background #0b0f14",
        "selection_background #10294d",
        "cursor #58a6ff",
        "color0 #0b0f14",
        "color1 #f85149",
        "color15 #f0f6fc",
        "font_family JetBrains Mono",
        "font_size 13",
        "cursor_shape beam",
        "cursor_blink_interval 0.5",
        "background_opacity 0.96",
        "window_padding_width 8 10",
        "scrollback_lines 20000",
        "disable_ligatures never",
    ] {
        assert!(
            managed.contains(needle),
            "kitty managed config missing {needle}"
        );
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 4. Alacritty
// ---------------------------------------------------------------------------

#[test]
fn golden_alacritty_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("alacritty");
    let config_path = tmp.join(&["alacritty", "alacritty.toml"]);
    write_file(
        &config_path,
        "# Alacritty user config\nlive_config_reload = true\n\n[window]\n# keep window comment\nopacity = 1.0 # custom opacity comment\ndecorations = \"Full\"\n\n[colors.primary]\n# keep primary comment\nbackground = \"#000000\"\nforeground = \"#ffffff\"\n",
    );
    let adapter = AlacrittyAdapter::new(&config_path);

    let first = adapter.plan(&theme).expect("plan");
    assert!(first.artifacts.is_empty());
    assert!(first
        .primary
        .ops
        .iter()
        .all(|op| matches!(op, uiflow_core::PatchOp::SetKey { .. })));
    apply_file_patch_set(&first).expect("apply");

    let expected = "\
# Alacritty user config
live_config_reload = true

[window]
# keep window comment
opacity = 0.96 # custom opacity comment
decorations = \"Full\"

[window.padding]
x = 10
y = 8

[colors.primary]
# keep primary comment
background = \"#0b0f14\"
foreground = \"#e6edf3\"

[colors.cursor]
cursor = \"#58a6ff\"
text = \"#0b0f14\"

[colors.selection]
text = \"#e6edf3\"
background = \"#10294d\"

[colors.normal]
black = \"#0b0f14\"
red = \"#f85149\"
green = \"#3fb950\"
yellow = \"#d29922\"
blue = \"#58a6ff\"
magenta = \"#bc8cff\"
cyan = \"#39c5cf\"
white = \"#b1bac4\"

[colors.bright]
black = \"#6e7681\"
red = \"#ff7b72\"
green = \"#56d364\"
yellow = \"#e3b341\"
blue = \"#79c0ff\"
magenta = \"#d2a8ff\"
cyan = \"#56d4dd\"
white = \"#f0f6fc\"

[font]
size = 13.0

[font.normal]
family = \"JetBrains Mono\"

[cursor.style]
shape = \"Beam\"
blinking = \"On\"

[scrolling]
history = 20000
";
    assert_golden(
        "alacritty config",
        &normalize(&read_file(&config_path), tmp.path()),
        expected,
    );

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 5. Windows Terminal
// ---------------------------------------------------------------------------

#[test]
fn golden_windows_terminal_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("wt");
    let settings_path = tmp.join(&["wt", "settings.json"]);
    write_file(
        &settings_path,
        "// This file was initially generated by Windows Terminal\n{\n    \"defaultProfile\": \"{61c54bbd-c2c6-5271-96e7-009a87ff44bf}\",\n    // Keep my comment about schemes\n    \"schemes\": [\n        {\n            \"name\": \"User Scheme\",\n            \"background\": \"#101010\",\n            \"foreground\": \"#f0f0f0\"\n        },\n    ],\n    \"profiles\": {\n        \"defaults\": {\n            // keep defaults comment\n            \"font\": { \"face\": \"Cascadia Mono\", \"size\": 11 },\n            \"colorScheme\": \"User Scheme\"\n        },\n        \"list\": [\n            { \"name\": \"PowerShell\", \"colorScheme\": \"User Scheme\" }\n        ]\n    },\n}\n",
    );
    let managed_dir = tmp.join(&["formadeck", "windows-terminal"]);
    let adapter = WindowsTerminalAdapter::new(&settings_path, &managed_dir);

    let first = adapter.plan(&theme).expect("plan");
    assert!(first
        .primary
        .ops
        .iter()
        .all(|op| matches!(op, uiflow_core::PatchOp::SetKey { .. })));
    apply_file_patch_set(&first).expect("apply");

    let expected = "\
// This file was initially generated by Windows Terminal
{
    \"defaultProfile\": \"{61c54bbd-c2c6-5271-96e7-009a87ff44bf}\",
    // Keep my comment about schemes
    \"schemes\": [
        {
            \"name\": \"User Scheme\",
            \"background\": \"#101010\",
            \"foreground\": \"#f0f0f0\"
        },
        {
            \"background\": \"#0b0f14\",
            \"black\": \"#0b0f14\",
            \"blue\": \"#58a6ff\",
            \"brightBlack\": \"#6e7681\",
            \"brightBlue\": \"#79c0ff\",
            \"brightCyan\": \"#56d4dd\",
            \"brightGreen\": \"#56d364\",
            \"brightMagenta\": \"#d2a8ff\",
            \"brightRed\": \"#ff7b72\",
            \"brightWhite\": \"#f0f6fc\",
            \"brightYellow\": \"#e3b341\",
            \"cursorColor\": \"#58a6ff\",
            \"cyan\": \"#39c5cf\",
            \"foreground\": \"#e6edf3\",
            \"green\": \"#3fb950\",
            \"magenta\": \"#bc8cff\",
            \"name\": \"FormaDeck\",
            \"red\": \"#f85149\",
            \"selectionBackground\": \"#10294d\",
            \"white\": \"#b1bac4\",
            \"yellow\": \"#d29922\"
        }
    ],
    \"profiles\": {
        \"defaults\": {
            // keep defaults comment
            \"font\": { \"face\": \"JetBrains Mono\", \"size\": 13 },
            \"colorScheme\": \"FormaDeck\",
            \"opacity\": 96,
            \"padding\": \"10, 8\",
            \"cursorShape\": \"bar\",
            \"cursorColor\": \"#58a6ff\",
            \"experimental.pixelShaderPath\": \"<TMP>/formadeck/windows-terminal/uiflow.hlsl\"
        },
        \"list\": [
            { \"name\": \"PowerShell\", \"colorScheme\": \"User Scheme\" }
        ]
    },
}
";
    assert_golden(
        "windows terminal settings",
        &normalize(&read_file(&settings_path), tmp.path()),
        expected,
    );

    let shader = read_file(&adapter.shader_path());
    for needle in [
        "// Generated by FormaDeck from theme shader pass 'subtle-grain' (grain).",
        "static const float u_intensity = 0.2500;",
        "Texture2D shaderTexture;",
        "SamplerState samplerState;",
        "cbuffer PixelShaderSettings {",
        "float4 main(float4 pos : SV_POSITION, float2 tex : TEXCOORD) : SV_TARGET",
        "float4 color = shaderTexture.Sample(samplerState, tex);",
        "float noise = frac(sin(dot(tex * Resolution + Time, float2(12.9898, 78.233))) * 43758.5453);",
        "return float4(saturate(color.rgb), color.a);",
    ] {
        assert!(shader.contains(needle), "hlsl shader missing {needle}");
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 6. iTerm2
// ---------------------------------------------------------------------------

#[test]
fn golden_iterm2_dynamic_profile_and_plist_is_never_touched() {
    let theme = sample_theme();
    let tmp = TempDir::new("iterm");
    let support_dir = tmp.join(&["iterm"]);
    let plist = support_dir.join("com.googlecode.iterm2.plist");
    let plist_bytes = b"bplist00-formadeck-must-not-change";
    write_file(&plist, "");
    fs::write(&plist, plist_bytes).expect("write plist fixture");
    let profile_path = support_dir.join("DynamicProfiles").join("uiflow.json");
    let adapter = Iterm2Adapter::new(&profile_path);

    let first = adapter.plan(&theme).expect("plan");
    assert_eq!(first.adapter_id, "terminal.iterm2");
    assert_eq!(first.primary.path, profile_path);
    apply_file_patch_set(&first).expect("apply");

    assert_eq!(
        fs::read(&plist).expect("read plist"),
        plist_bytes,
        "binary plist must never be modified"
    );

    let profile: JsonValue =
        serde_json::from_str(&read_file(&profile_path)).expect("iterm profile json");
    let entry = &profile["Profiles"][0];
    assert_eq!(profile["Profiles"].as_array().map(Vec::len), Some(1));
    assert_eq!(entry["Name"], "FormaDeck");
    assert_eq!(entry["Guid"], iterm2::profile_guid("obsidian-slate"));
    assert_eq!(
        entry["Dynamic Profile Parent Name"],
        JsonValue::String("Default".into())
    );
    assert_eq!(entry["Normal Font"], "JetBrainsMono-Regular 13");
    assert_eq!(entry["Non Ascii Font"], "JetBrainsMono-Regular 13");
    assert_eq!(entry["ASCII Ligatures"], true);
    assert_eq!(entry["Use Bright Bold"], true);
    assert_eq!(entry["Cursor Type"], 1);
    assert_eq!(entry["Blinking Cursor"], true);
    assert_eq!(entry["Transparency"], 0.04);
    assert_eq!(entry["Scrollback Lines"], 20_000);
    assert_eq!(entry["Unlimited Scrollback"], false);
    assert_eq!(entry["Background Color"]["Red Component"], 0.0431);
    assert_eq!(entry["Background Color"]["Green Component"], 0.0588);
    assert_eq!(entry["Background Color"]["Blue Component"], 0.0784);
    assert_eq!(entry["Background Color"]["Color Space"], "sRGB");
    assert_eq!(entry["Foreground Color"]["Red Component"], 0.902);
    assert_eq!(entry["Ansi 0 Color"], entry["Background Color"]);
    assert_eq!(entry["Ansi 1 Color"]["Red Component"], 0.9725);
    assert_eq!(entry["Ansi 1 Color"]["Green Component"], 0.3176);
    assert_eq!(entry["Ansi 1 Color"]["Blue Component"], 0.2863);
    assert_eq!(entry["Ansi 15 Color"]["Red Component"], 0.9412);
    assert_eq!(entry["Ansi 15 Color"]["Green Component"], 0.9647);
    assert_eq!(entry["Ansi 15 Color"]["Blue Component"], 0.9882);
    assert_eq!(entry["Selection Color"]["Red Component"], 0.0627);
    assert_eq!(entry["Selection Color"]["Green Component"], 0.1608);
    assert_eq!(entry["Selection Color"]["Blue Component"], 0.302);
    for index in 0..16 {
        assert!(
            entry.get(format!("Ansi {index} Color")).is_some(),
            "missing Ansi {index} Color"
        );
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
    assert_eq!(fs::read(&plist).expect("read plist"), plist_bytes);
}

// ---------------------------------------------------------------------------
// 7-9. VS Code, Cursor, Windsurf (shared parameterized adapter)
// ---------------------------------------------------------------------------

const VSCODE_SETTINGS_FIXTURE: &str = "\
// User settings - keep my comments
{
    // My editor comment
    \"editor.tabSize\": 2,
    \"workbench.iconTheme\": \"material-icon-theme\",
    \"files.autoSave\": \"onFocusChange\",
}
";

const VSCODE_SETTINGS_GOLDEN: &str = "\
// User settings - keep my comments
{
    // My editor comment
    \"editor.tabSize\": 4,
    \"workbench.iconTheme\": \"material-icon-theme\",
    \"files.autoSave\": \"onFocusChange\",
    \"workbench.colorTheme\": \"FormaDeck Obsidian Slate\",
    \"workbench.colorCustomizations\": {
        \"activityBar.background\": \"#121821\",
        \"activityBar.foreground\": \"#e6edf3\",
        \"activityBarBadge.background\": \"#58a6ff\",
        \"activityBarBadge.foreground\": \"#0b0f14\",
        \"button.background\": \"#58a6ff\",
        \"button.foreground\": \"#0b0f14\",
        \"editor.background\": \"#0b0f14\",
        \"editor.foreground\": \"#e6edf3\",
        \"editor.lineHighlightBackground\": \"#121821\",
        \"editor.selectionBackground\": \"#1f6feb44\",
        \"editorCursor.foreground\": \"#58a6ff\",
        \"editorGutter.background\": \"#0b0f14\",
        \"focusBorder\": \"#58a6ff\",
        \"panel.background\": \"#121821\",
        \"panel.border\": \"#263041\",
        \"sideBar.background\": \"#121821\",
        \"sideBar.border\": \"#263041\",
        \"sideBar.foreground\": \"#e6edf3\",
        \"statusBar.background\": \"#1a222e\",
        \"statusBar.foreground\": \"#e6edf3\",
        \"tab.activeBackground\": \"#0b0f14\",
        \"tab.activeBorderTop\": \"#58a6ff\",
        \"tab.activeForeground\": \"#e6edf3\",
        \"tab.inactiveBackground\": \"#121821\",
        \"tab.inactiveForeground\": \"#8b949e\",
        \"terminal.background\": \"#0b0f14\",
        \"terminal.foreground\": \"#e6edf3\",
        \"titleBar.activeBackground\": \"#121821\",
        \"titleBar.activeForeground\": \"#e6edf3\"
    },
    \"workbench.activityBar.location\": \"default\",
    \"workbench.sideBar.location\": \"left\",
    \"workbench.panel.defaultLocation\": \"bottom\",
    \"window.commandCenter\": true,
    \"window.density.editorTabHeight\": \"default\",
    \"workbench.tree.indent\": 12,
    \"editor.fontFamily\": \"\\\"JetBrains Mono\\\", monospace\",
    \"editor.fontSize\": 13.0,
    \"editor.lineHeight\": 1.5,
    \"editor.fontLigatures\": true,
    \"editor.cursorStyle\": \"line\",
    \"editor.minimap.enabled\": false,
    \"editor.wordWrap\": \"off\",
    \"editor.padding.top\": 12,
    \"terminal.integrated.fontFamily\": \"JetBrains Mono\",
    \"terminal.integrated.fontSize\": 13.0,
    \"terminal.integrated.lineHeight\": 1.5,
    \"terminal.integrated.cursorStyle\": \"line\",
    \"terminal.integrated.cursorBlinking\": true
}
";

fn golden_vscode_family(brand: VSCodeBrand, label: &str) {
    let theme = sample_theme();
    let tmp = TempDir::new(label);
    let settings_path = tmp.join(&[label, "settings.json"]);
    write_file(&settings_path, VSCODE_SETTINGS_FIXTURE);
    let extensions_dir = tmp.join(&[label, "extensions"]);
    let adapter = VSCodeFamilyAdapter::new(brand, &settings_path, &extensions_dir);

    let first = adapter.plan(&theme).expect("plan");
    assert_eq!(first.adapter_id, brand.adapter_id());
    apply_file_patch_set(&first).expect("apply");
    assert_golden(
        &format!("{label} settings"),
        &normalize(&read_file(&settings_path), tmp.path()),
        VSCODE_SETTINGS_GOLDEN,
    );

    let extension_dir = adapter.extension_dir();
    assert_eq!(
        extension_dir,
        extensions_dir.join("formadeck.uiflow-theme-1.0.0")
    );
    assert_eq!(
        extension_dir.file_name().and_then(|name| name.to_str()),
        Some("formadeck.uiflow-theme-1.0.0")
    );
    let manifest: JsonValue =
        serde_json::from_str(&read_file(&extension_dir.join("package.json"))).expect("manifest");
    assert_eq!(manifest["name"], "uiflow-theme");
    assert_eq!(manifest["publisher"], "formadeck");
    assert_eq!(manifest["version"], "1.0.0");
    assert_eq!(manifest["main"], "./extension.js");
    assert_eq!(
        manifest["contributes"]["themes"][0]["label"],
        "FormaDeck Obsidian Slate"
    );
    assert_eq!(manifest["contributes"]["themes"][0]["uiTheme"], "vs-dark");
    assert_eq!(
        manifest["contributes"]["themes"][0]["path"],
        "./themes/uiflow-color-theme.json"
    );

    let extension_js = read_file(&extension_dir.join("extension.js"));
    assert!(extension_js.contains("function activate(context)"));
    assert!(extension_js.contains("uiflow-color-theme.json"));

    let color_theme: JsonValue = serde_json::from_str(&read_file(
        &extension_dir.join("themes").join("uiflow-color-theme.json"),
    ))
    .expect("color theme");
    assert_eq!(color_theme["$schema"], "vscode://schemas/color-theme");
    assert_eq!(color_theme["name"], "FormaDeck Obsidian Slate");
    assert_eq!(color_theme["type"], "dark");
    assert_eq!(color_theme["colors"]["editor.background"], "#0b0f14");
    assert_eq!(color_theme["colors"]["editor.foreground"], "#e6edf3");
    assert_eq!(color_theme["colors"]["activityBar.background"], "#121821");
    assert_eq!(color_theme["colors"]["sideBar.background"], "#121821");
    assert_eq!(color_theme["colors"]["panel.background"], "#121821");
    assert_eq!(color_theme["colors"]["editorCursor.foreground"], "#58a6ff");
    assert_eq!(color_theme["colors"]["terminal.ansiRed"], "#f85149");
    assert_eq!(color_theme["colors"]["terminal.ansiBrightWhite"], "#f0f6fc");
    assert_eq!(
        color_theme["colors"]["terminal.selectionBackground"],
        "#1f6feb44"
    );
    assert!(
        color_theme["tokenColors"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0)
            >= 5
    );

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

#[test]
fn golden_vscode_settings_and_live_extension() {
    golden_vscode_family(VSCodeBrand::VsCode, "vscode");
}

#[test]
fn golden_cursor_settings_and_live_extension() {
    golden_vscode_family(VSCodeBrand::Cursor, "cursor");
}

#[test]
fn golden_windsurf_settings_and_live_extension() {
    golden_vscode_family(VSCodeBrand::Windsurf, "windsurf");
}

// ---------------------------------------------------------------------------
// 10. Zed
// ---------------------------------------------------------------------------

#[test]
fn golden_zed_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("zed");
    let settings_path = tmp.join(&["zed", "settings.json"]);
    write_file(
        &settings_path,
        "// Zed user settings\n{\n    // keep my zed comment\n    \"vim_mode\": true,\n    \"autosave\": \"on_focus_change\",\n}\n",
    );
    let themes_dir = tmp.join(&["zed", "themes"]);
    let adapter = ZedAdapter::new(&settings_path, &themes_dir);

    let first = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&first).expect("apply");

    let expected_settings = "\
// Zed user settings
{
    // keep my zed comment
    \"vim_mode\": true,
    \"autosave\": \"on_focus_change\",
    \"theme\": \"FormaDeck Obsidian Slate\",
    \"ui_font_family\": \"Inter\",
    \"ui_font_size\": 13.0,
    \"buffer_font_family\": \"JetBrains Mono\",
    \"buffer_font_size\": 13.0,
    \"buffer_line_height\": {
        \"custom\": 1.5
    },
    \"buffer_font_features\": {
        \"liga\": true
    },
    \"tab_size\": 4,
    \"cursor_shape\": \"bar\",
    \"minimap\": {
        \"show\": \"never\"
    },
    \"soft_wrap\": \"none\",
    \"project_panel\": {
        \"dock\": \"left\"
    },
    \"outline_panel\": {
        \"dock\": \"left\"
    },
    \"collaboration_panel\": {
        \"dock\": \"right\"
    },
    \"terminal\": {
        \"dock\": \"bottom\",
        \"font_family\": \"JetBrains Mono\",
        \"font_size\": 13.0
    },
    \"status_bar\": {
        \"show\": true
    },
    \"tab_bar\": {
        \"show\": true
    },
    \"toolbar\": {
        \"breadcrumbs\": true
    }
}
";
    assert_golden(
        "zed settings",
        &normalize(&read_file(&settings_path), tmp.path()),
        expected_settings,
    );

    let theme_file: JsonValue =
        serde_json::from_str(&read_file(&adapter.theme_file_path())).expect("zed theme");
    assert_eq!(
        theme_file["$schema"],
        "https://zed.dev/schema/themes/v0.2.0.json"
    );
    assert_eq!(theme_file["name"], "FormaDeck Obsidian Slate");
    assert_eq!(theme_file["author"], "FormaDeck Team");
    assert_eq!(theme_file["themes"][0]["name"], "FormaDeck Obsidian Slate");
    assert_eq!(theme_file["themes"][0]["appearance"], "dark");
    let style = &theme_file["themes"][0]["style"];
    assert_eq!(style["background"], "#121821");
    assert_eq!(style["editor.background"], "#0b0f14");
    assert_eq!(style["editor.foreground"], "#e6edf3");
    assert_eq!(style["editor.selection.background"], "#1f6feb44");
    assert_eq!(style["terminal.ansi.red"], "#f85149");
    assert_eq!(style["terminal.ansi.bright_white"], "#f0f6fc");
    assert_eq!(style["players"][0]["cursor"], "#58a6ff");
    assert_eq!(style["syntax"]["comment"]["color"], "#8b949e");
    assert_eq!(style["syntax"]["keyword"]["color"], "#bc8cff");
    assert_eq!(style["syntax"]["string"]["color"], "#3fb950");

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}

// ---------------------------------------------------------------------------
// 11. Neovim
// ---------------------------------------------------------------------------

#[test]
fn golden_neovim_preserves_comments_and_is_idempotent() {
    let theme = sample_theme();
    let tmp = TempDir::new("nvim");
    let init_path = tmp.join(&["nvim", "init.lua"]);
    write_file(
        &init_path,
        "-- My Neovim config\nvim.opt.number = true\nvim.opt.relativenumber = true -- keep me\n",
    );
    let generated_path = tmp.join(&["home", ".uiflow", "generated", "neovim.lua"]);
    let adapter = NeovimAdapter::new(&init_path, &generated_path);

    let first = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&first).expect("apply");

    let expected_init = "\
-- My Neovim config
vim.opt.number = true
vim.opt.relativenumber = true -- keep me
-- >>> formadeck managed >>>
package.preload[\"uiflow\"] = function()
  return dofile(\"<TMP>/home/.uiflow/generated/neovim.lua\")
end
pcall(require, \"uiflow\")
-- <<< formadeck managed <<<
";
    let normalized_init = normalize(&read_file(&init_path), tmp.path());
    assert_golden("neovim init.lua", &normalized_init, expected_init);
    assert_eq!(
        normalized_init
            .matches("pcall(require, \"uiflow\")")
            .count(),
        1,
        "marker must appear exactly once"
    );

    let generated = read_file(adapter.generated_path());
    for needle in [
        "-- Generated by FormaDeck from theme \"Obsidian Slate\" (obsidian-slate v1.0.0).",
        "vim.o.termguicolors = true",
        "vim.o.background = \"dark\"",
        "vim.o.guifont = \"JetBrains Mono:h13\"",
        "vim.o.tabstop = 4",
        "vim.o.shiftwidth = 4",
        "vim.o.expandtab = true",
        "vim.o.wrap = false",
        "vim.o.signcolumn = \"yes\"",
        "vim.o.laststatus = 2",
        "vim.o.showtabline = 2",
        "vim.o.cmdheight = 1",
        "vim.o.splitright = true",
        "vim.o.splitbelow = true",
        "vim.o.guicursor = \"n-v-c:ver25,i-ci-ve:ver25,r-cr-o:hor20\"",
        "vim.g.terminal_color_0 = \"#0b0f14\"",
        "vim.g.terminal_color_1 = \"#f85149\"",
        "vim.g.terminal_color_15 = \"#f0f6fc\"",
        "vim.api.nvim_set_hl(0, \"Normal\", { fg = \"#e6edf3\", bg = \"#0b0f14\" })",
        "vim.api.nvim_set_hl(0, \"Comment\", { fg = \"#8b949e\", italic = true })",
        "vim.api.nvim_set_hl(0, \"Cursor\", { fg = \"#0b0f14\", bg = \"#58a6ff\" })",
        "vim.api.nvim_set_hl(0, \"StatusLine\", { fg = \"#e6edf3\", bg = \"#1a222e\" })",
        "vim.api.nvim_set_hl(0, \"TabLineSel\", { fg = \"#e6edf3\", bg = \"#0b0f14\", bold = true })",
        "vim.api.nvim_set_hl(0, \"DiagnosticError\", { fg = \"#f85149\" })",
        "vim.g.colors_name = \"formadeck\"",
    ] {
        assert!(
            generated.contains(needle),
            "neovim generated lua missing {needle}"
        );
    }

    let second = adapter.plan(&theme).expect("second plan");
    assert_second_plan_noop(&first, &second);
}
