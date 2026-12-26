use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use uiflow_adapters::editors::{
    neovim, vscode_family, zed, NeovimAdapter, VSCodeBrand, VSCodeFamilyAdapter, ZedAdapter,
};
use uiflow_adapters::terminals::patchkit::{apply_file_patch_set, EnvDirs, Platform};
use uiflow_core::testing::sample_theme;
use uiflow_core::{
    AppearanceMode, ChatDensity, EditorCursorStyle, TargetAdapter, TargetKind, TerminalCursorStyle,
};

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

fn compact_ws(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn env_linux() -> EnvDirs {
    let home = PathBuf::from("/home/formadeck");
    EnvDirs {
        config_home: home.join(".config"),
        app_data: home.join(".config"),
        local_app_data: home.join(".local").join("share"),
        home,
        platform: Platform::Linux,
    }
}

fn env_macos() -> EnvDirs {
    let home = PathBuf::from("/Users/formadeck");
    EnvDirs {
        config_home: home.join(".config"),
        app_data: home.join("Library").join("Application Support"),
        local_app_data: home.join(".config"),
        home,
        platform: Platform::MacOs,
    }
}

fn env_windows() -> EnvDirs {
    let home = PathBuf::from("C:/Users/formadeck");
    EnvDirs {
        config_home: home.join("AppData").join("Roaming"),
        app_data: home.join("AppData").join("Roaming"),
        local_app_data: home.join("AppData").join("Local"),
        home,
        platform: Platform::Windows,
    }
}

#[test]
fn registers_editor_adapters_with_distinct_ids() {
    let adapters = uiflow_adapters::editors::register();
    assert_eq!(adapters.len(), 6);
    let ids: Vec<&str> = adapters.iter().map(|adapter| adapter.id()).collect();
    assert_eq!(
        ids,
        vec![
            "editor.vscode",
            "editor.cursor",
            "editor.windsurf",
            "editor.antigravity",
            "editor.zed",
            "editor.neovim",
        ]
    );
    for adapter in &adapters {
        assert_eq!(adapter.kind(), TargetKind::Editor);
        assert!(!adapter.display_name().is_empty());
    }
}

#[test]
fn vscode_family_paths_for_every_brand_and_platform() {
    let linux = env_linux();
    let macos = env_macos();
    let windows = env_windows();

    for (brand, user_dir, dot_dir) in [
        (VSCodeBrand::VsCode, "Code", ".vscode"),
        (VSCodeBrand::Cursor, "Cursor", ".cursor"),
        (VSCodeBrand::Windsurf, "Windsurf", ".windsurf"),
        (VSCodeBrand::Antigravity, "Antigravity", ".antigravity"),
    ] {
        assert_eq!(
            vscode_family::default_settings_path(brand, &linux),
            linux
                .config_home
                .join(user_dir)
                .join("User")
                .join("settings.json")
        );
        assert_eq!(
            vscode_family::default_settings_path(brand, &macos),
            macos
                .app_data
                .join(user_dir)
                .join("User")
                .join("settings.json")
        );
        assert_eq!(
            vscode_family::default_settings_path(brand, &windows),
            windows
                .app_data
                .join(user_dir)
                .join("User")
                .join("settings.json")
        );
        assert_eq!(
            vscode_family::default_extensions_dir(brand, &linux),
            linux.home.join(dot_dir).join("extensions")
        );
        assert_eq!(
            vscode_family::default_extensions_dir(brand, &macos),
            macos.home.join(dot_dir).join("extensions")
        );
        assert!(!brand.adapter_id().is_empty());
        assert!(!brand.display_name().is_empty());
    }

    let zed_linux = zed::default_settings_path(&linux);
    assert_eq!(
        zed_linux,
        linux.config_home.join("zed").join("settings.json")
    );
    assert_eq!(
        zed::default_themes_dir(&linux),
        linux.config_home.join("zed").join("themes")
    );
    assert_eq!(
        zed::default_settings_path(&windows),
        windows.app_data.join("Zed").join("settings.json")
    );

    assert_eq!(
        neovim::default_init_path(&linux),
        linux.config_home.join("nvim").join("init.lua")
    );
    assert_eq!(
        neovim::default_init_path(&windows),
        windows.local_app_data.join("nvim").join("init.lua")
    );
    assert_eq!(
        neovim::default_generated_path(&linux),
        linux
            .home
            .join(".uiflow")
            .join("generated")
            .join("neovim.lua")
    );
}

#[tokio::test]
async fn vscode_family_syncs_density_layout_appearance_and_reset() {
    let tmp = TempDir::new("vscode_opts");

    // Compact + light theme: layout, toolbar, fonts, ligatures, minimap, density.
    let mut compact_theme = sample_theme();
    compact_theme.appearance = AppearanceMode::Light;
    compact_theme.typography.ligatures = false;
    compact_theme.ergonomics.chat.density = ChatDensity::Compact;
    compact_theme.ergonomics.editor.minimap = true;
    compact_theme.ergonomics.editor.wrap_lines = true;
    compact_theme.ergonomics.editor.cursor_style = EditorCursorStyle::Block;
    compact_theme.ergonomics.editor.tab_width = 2;
    compact_theme.ergonomics.terminal.cursor_style = TerminalCursorStyle::Underline;
    compact_theme.ergonomics.terminal.cursor_blink = false;

    let settings_path = tmp.join(&["compact", "settings.json"]);
    let extensions_dir = tmp.join(&["compact", "extensions"]);
    let adapter = VSCodeFamilyAdapter::new(VSCodeBrand::Cursor, &settings_path, &extensions_dir);
    assert!(!(adapter.detect().await.expect("detect")));
    let set = adapter.plan(&compact_theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(adapter.detect().await.expect("detect"));

    let settings = read_file(&settings_path);
    let compact = compact_ws(&settings);
    for expected in [
        "\"workbench.colorTheme\":\"FormaDeckObsidianSlate\"".to_string(),
        "\"workbench.activityBar.location\":\"top\"".to_string(),
        "\"workbench.sideBar.location\":\"left\"".to_string(),
        "\"workbench.panel.defaultLocation\":\"bottom\"".to_string(),
        "\"window.commandCenter\":false".to_string(),
        "\"window.density.editorTabHeight\":\"compact\"".to_string(),
        "\"workbench.tree.indent\":8".to_string(),
        "\"editor.fontLigatures\":false".to_string(),
        "\"editor.tabSize\":2".to_string(),
        "\"editor.cursorStyle\":\"block\"".to_string(),
        "\"editor.minimap.enabled\":true".to_string(),
        "\"editor.wordWrap\":\"on\"".to_string(),
        "\"terminal.integrated.cursorStyle\":\"underline\"".to_string(),
        "\"terminal.integrated.cursorBlinking\":false".to_string(),
    ] {
        assert!(
            compact.contains(&expected),
            "compact cursor settings missing {expected}:\n{settings}"
        );
    }

    let manifest_path = adapter.extension_dir().join("package.json");
    let manifest: serde_json::Value =
        serde_json::from_str(&read_file(&manifest_path)).expect("manifest");
    assert_eq!(manifest["contributes"]["themes"][0]["uiTheme"], "vs");
    let color_theme: serde_json::Value = serde_json::from_str(&read_file(
        &adapter
            .extension_dir()
            .join("themes")
            .join("uiflow-color-theme.json"),
    ))
    .expect("theme");
    assert_eq!(color_theme["type"], "light");

    adapter.reset().await.expect("reset");
    assert!(!adapter.extension_dir().exists());
    assert!(
        settings_path.exists(),
        "reset must not delete user settings"
    );

    // Spacious + high contrast theme.
    let mut spacious_theme = sample_theme();
    spacious_theme.appearance = AppearanceMode::HighContrast;
    spacious_theme.ergonomics.chat.density = ChatDensity::Spacious;
    spacious_theme.ergonomics.editor.cursor_style = EditorCursorStyle::Underline;
    let settings_path = tmp.join(&["spacious", "settings.json"]);
    let extensions_dir = tmp.join(&["spacious", "extensions"]);
    let adapter = VSCodeFamilyAdapter::new(VSCodeBrand::Windsurf, &settings_path, &extensions_dir);
    let set = adapter.plan(&spacious_theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let compact = compact_ws(&read_file(&settings_path));
    for expected in [
        "\"workbench.activityBar.location\":\"default\"".to_string(),
        "\"window.commandCenter\":true".to_string(),
        "\"window.density.editorTabHeight\":\"default\"".to_string(),
        "\"workbench.tree.indent\":16".to_string(),
        "\"editor.cursorStyle\":\"underline\"".to_string(),
    ] {
        assert!(
            compact.contains(&expected),
            "spacious settings missing {expected}"
        );
    }
    let manifest: serde_json::Value =
        serde_json::from_str(&read_file(&adapter.extension_dir().join("package.json")))
            .expect("manifest");
    assert_eq!(manifest["contributes"]["themes"][0]["uiTheme"], "hc-black");
}

#[tokio::test]
async fn zed_syncs_density_layout_and_resets_theme_file_only() {
    let tmp = TempDir::new("zed_opts");
    let settings_path = tmp.join(&["settings.json"]);
    let themes_dir = tmp.join(&["themes"]);
    write_file(&settings_path, "// keep\n{\n    \"vim_mode\": true,\n}\n");
    let adapter = ZedAdapter::new(&settings_path, &themes_dir);

    let mut light_theme = sample_theme();
    light_theme.appearance = AppearanceMode::Light;
    light_theme.ergonomics.chat.density = ChatDensity::Compact;
    light_theme.ergonomics.editor.minimap = true;
    light_theme.ergonomics.editor.wrap_lines = true;
    light_theme.ergonomics.editor.cursor_style = EditorCursorStyle::Underline;
    light_theme.ergonomics.editor.tab_width = 2;

    let set = adapter.plan(&light_theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");

    let settings = compact_ws(&read_file(&settings_path));
    for expected in [
        "\"theme\":\"FormaDeckObsidianSlate\"".to_string(),
        "\"vim_mode\":true".to_string(),
        "\"buffer_font_features\":{\"liga\":true}".to_string(),
        "\"minimap\":{\"show\":\"always\"}".to_string(),
        "\"soft_wrap\":\"editor_width\"".to_string(),
        "\"cursor_shape\":\"underline\"".to_string(),
        "\"tab_size\":2".to_string(),
        "\"project_panel\":{\"dock\":\"left\"}".to_string(),
        "\"terminal\":{\"dock\":\"bottom\"".to_string(),
        "\"status_bar\":{\"show\":true}".to_string(),
        "\"tab_bar\":{\"show\":true}".to_string(),
        "\"toolbar\":{\"breadcrumbs\":false}".to_string(),
    ] {
        assert!(
            settings.contains(&expected),
            "zed settings missing {expected}:\n{}",
            read_file(&settings_path)
        );
    }
    assert!(read_file(&settings_path).contains("// keep"));

    let theme_file: serde_json::Value =
        serde_json::from_str(&read_file(&adapter.theme_file_path())).expect("theme file");
    assert_eq!(theme_file["themes"][0]["appearance"], "light");

    let settings_after_apply = read_file(&settings_path);
    adapter.reset().await.expect("reset");
    assert!(!adapter.theme_file_path().exists());
    assert_eq!(read_file(&settings_path), settings_after_apply);

    // Spacious + dark switches breadcrumbs on.
    let mut spacious_theme = sample_theme();
    spacious_theme.ergonomics.chat.density = ChatDensity::Spacious;
    let set = adapter.plan(&spacious_theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let settings = compact_ws(&read_file(&settings_path));
    assert!(settings.contains("\"toolbar\":{\"breadcrumbs\":true}"));
}

#[tokio::test]
async fn neovim_syncs_ergonomics_and_reset_restores_init_lua() {
    let tmp = TempDir::new("nvim_opts");
    let init_path = tmp.join(&["nvim", "init.lua"]);
    let original_init = "-- my nvim\nvim.opt.number = true\n";
    write_file(&init_path, original_init);
    let generated_path = tmp.join(&["home", ".uiflow", "generated", "neovim.lua"]);
    let adapter = NeovimAdapter::new(&init_path, &generated_path);
    assert!(adapter.detect().await.expect("detect"));

    let mut theme = sample_theme();
    theme.ergonomics.chat.density = ChatDensity::Spacious;
    theme.ergonomics.editor.wrap_lines = true;
    theme.ergonomics.editor.cursor_style = EditorCursorStyle::Block;
    theme.ergonomics.editor.tab_width = 2;

    let set = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let generated = read_file(&generated_path);
    for expected in [
        "vim.o.tabstop = 2",
        "vim.o.shiftwidth = 2",
        "vim.o.wrap = true",
        "vim.o.guicursor = \"n-v-c:block,i-ci-ve:block,r-cr-o:block\"",
        "vim.o.showtabline = 2",
        "vim.o.cmdheight = 2",
        "vim.o.laststatus = 2",
        "vim.o.splitright = true",
        "vim.o.splitbelow = true",
    ] {
        assert!(
            generated.contains(expected),
            "neovim generated missing {expected}"
        );
    }
    assert_eq!(
        read_file(&init_path)
            .matches("pcall(require, \"uiflow\")")
            .count(),
        1
    );

    adapter.reset().await.expect("reset");
    assert!(!generated_path.exists());
    assert_eq!(read_file(&init_path), original_init);

    // Compact density shrinks tabline and command height.
    let mut compact_theme = sample_theme();
    compact_theme.ergonomics.chat.density = ChatDensity::Compact;
    let set = adapter.plan(&compact_theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let generated = read_file(&generated_path);
    assert!(generated.contains("vim.o.showtabline = 1"));
    assert!(generated.contains("vim.o.cmdheight = 1"));
}

#[tokio::test]
async fn missing_settings_files_are_created_valid() {
    let theme = sample_theme();
    let tmp = TempDir::new("fresh_editors");

    let settings_path = tmp.join(&["code", "settings.json"]);
    let vscode = VSCodeFamilyAdapter::new(
        VSCodeBrand::VsCode,
        &settings_path,
        tmp.join(&["code", "extensions"]),
    );
    let set = vscode.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let settings = read_file(&settings_path);
    assert!(settings.contains("\"workbench.colorTheme\": \"FormaDeck Obsidian Slate\""));
    assert!(settings.contains("\"editor.fontFamily\": \"\\\"JetBrains Mono\\\", monospace\""));

    let zed_settings = tmp.join(&["zed", "settings.json"]);
    let zed_adapter = ZedAdapter::new(&zed_settings, tmp.join(&["zed", "themes"]));
    let set = zed_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let settings = read_file(&zed_settings);
    assert!(settings.contains("\"theme\": \"FormaDeck Obsidian Slate\""));
    assert!(zed_adapter.theme_file_path().exists());
}

#[tokio::test]
async fn editor_trait_apply_theme_matches_primary_plan() {
    let theme = sample_theme();
    let tmp = TempDir::new("editor_trait");

    // VS Code-family adapter.
    let settings_path = tmp.join(&["code", "settings.json"]);
    let extensions_dir = tmp.join(&["code", "extensions"]);
    let vscode = VSCodeFamilyAdapter::new(VSCodeBrand::VsCode, &settings_path, &extensions_dir);
    assert!(!(vscode.detect().await.expect("detect")));
    let plan = vscode.apply_theme(&theme).await.expect("apply_theme");
    assert_eq!(
        plan,
        vscode
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    assert_eq!(
        plan.target_path,
        settings_path.to_string_lossy().into_owned()
    );
    write_file(&settings_path, "{}\n");
    assert!(vscode.detect().await.expect("detect"));

    // Zed adapter.
    let zed_settings = tmp.join(&["zed", "settings.json"]);
    let zed_adapter = ZedAdapter::new(&zed_settings, tmp.join(&["zed", "themes"]));
    assert!(!(zed_adapter.detect().await.expect("detect")));
    assert_eq!(
        zed_adapter.apply_theme(&theme).await.expect("apply_theme"),
        zed_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    write_file(&zed_settings, "{}\n");
    assert!(zed_adapter.detect().await.expect("detect"));

    // Neovim adapter.
    let nvim_init = tmp.join(&["nvim", "init.lua"]);
    let nvim_generated = tmp.join(&["home", ".uiflow", "generated", "neovim.lua"]);
    let nvim_adapter = NeovimAdapter::new(&nvim_init, &nvim_generated);
    assert!(!(nvim_adapter.detect().await.expect("detect")));
    let plan = nvim_adapter.apply_theme(&theme).await.expect("apply_theme");
    assert_eq!(
        plan,
        nvim_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    assert_eq!(plan.target_path, nvim_init.to_string_lossy().into_owned());
    write_file(&nvim_init, "{}\n");
    assert!(nvim_adapter.detect().await.expect("detect"));
}

#[test]
fn antigravity_generates_and_resets_native_ui_theme_plugin() {
    let tmp = TempDir::new("antigravity_plugin");
    let home = tmp.join(&["home"]);
    let settings = tmp.join(&["home", "AppData", "Roaming", "Antigravity", "User", "settings.json"]);
    let extensions = home.join(".antigravity").join("extensions");
    write_file(&settings, "{}\n");

    let adapter = VSCodeFamilyAdapter::new(VSCodeBrand::Antigravity, &settings, &extensions);
    let theme = sample_theme();
    let patch_set = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&patch_set).expect("apply");

    let plugin_dir = adapter.antigravity_plugin_dir().expect("plugin dir");
    let manifest_raw = read_file(&plugin_dir.join("plugin.json"));
    let theme_raw = read_file(&plugin_dir.join("themes").join("formadeck-active.json"));
    assert!(manifest_raw.contains("\"category\": \"themes\""));
    assert!(theme_raw.contains("\"label\": \"FormaDeck Live\""));
    assert!(theme_raw.contains("\"background\":"));

    adapter.reset_sync().expect("reset");
    assert!(!plugin_dir.exists());
}
