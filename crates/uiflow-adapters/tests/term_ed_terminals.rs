use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use uiflow_adapters::terminals::patchkit::{apply_file_patch_set, EnvDirs, Platform};
use uiflow_adapters::terminals::{
    alacritty, ghostty, iterm2, kitty, wezterm, windows_terminal, AlacrittyAdapter, GhosttyAdapter,
    Iterm2Adapter, KittyAdapter, WezTermAdapter, WindowsTerminalAdapter,
};
use uiflow_adapters::AdapterBundle;
use uiflow_core::testing::sample_theme;
use uiflow_core::{TargetAdapter, TargetKind};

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
fn registers_six_terminal_adapters_with_distinct_ids() {
    let adapters = uiflow_adapters::terminals::register();
    assert_eq!(adapters.len(), 6);
    let ids: Vec<&str> = adapters.iter().map(|adapter| adapter.id()).collect();
    assert_eq!(
        ids,
        vec![
            "terminal.ghostty",
            "terminal.wezterm",
            "terminal.kitty",
            "terminal.alacritty",
            "terminal.windows-terminal",
            "terminal.iterm2",
        ]
    );
    for adapter in &adapters {
        assert_eq!(adapter.kind(), TargetKind::Terminal);
        assert!(!adapter.display_name().is_empty());
    }
    let bundle = AdapterBundle::discover_all();
    assert_eq!(bundle.terminals.len(), 6);
    assert_eq!(bundle.editors.len(), 5);
    assert_eq!(
        bundle.total_count(),
        bundle.terminals.len() + bundle.editors.len() + bundle.agents.len()
    );
    assert!(bundle.total_count() >= 11);
}

#[test]
fn default_paths_cover_macos_xdg_and_windows() {
    let linux = env_linux();
    let macos = env_macos();
    let windows = env_windows();

    // Ghostty: macOS Application Support path and XDG path.
    assert_eq!(
        ghostty::default_user_config_path(&macos),
        macos.app_data.join("com.mitchellh.ghostty").join("config")
    );
    assert_eq!(
        ghostty::default_user_config_path(&linux),
        linux.config_home.join("ghostty").join("config")
    );
    assert_eq!(
        ghostty::default_managed_dir(&linux),
        linux.config_home.join("formadeck").join("ghostty")
    );

    // WezTerm.
    assert_eq!(
        wezterm::default_config_path(&linux),
        linux.config_home.join("wezterm").join("wezterm.lua")
    );
    assert_eq!(
        wezterm::default_module_path(&linux),
        linux.config_home.join("wezterm").join("uiflow.lua")
    );

    // Kitty.
    assert_eq!(
        kitty::default_user_config_path(&linux),
        linux.config_home.join("kitty").join("kitty.conf")
    );
    assert_eq!(
        kitty::default_managed_conf_path(&linux),
        linux
            .config_home
            .join("formadeck")
            .join("kitty")
            .join("kitty.conf")
    );

    // Alacritty.
    assert_eq!(
        alacritty::default_config_path(&linux),
        linux.config_home.join("alacritty").join("alacritty.toml")
    );
    assert_eq!(
        alacritty::default_config_path(&windows),
        windows.config_home.join("alacritty").join("alacritty.toml")
    );

    // iTerm2 dynamic profile path (never the binary plist).
    assert_eq!(
        iterm2::default_profile_path(&macos),
        macos
            .home
            .join("Library")
            .join("Application Support")
            .join("iTerm2")
            .join("DynamicProfiles")
            .join("uiflow.json")
    );
    assert_eq!(
        iterm2::preferences_plist_path(&macos)
            .file_name()
            .and_then(|name| name.to_str()),
        Some("com.googlecode.iterm2.plist")
    );
    assert_ne!(
        iterm2::default_profile_path(&macos),
        iterm2::preferences_plist_path(&macos)
    );
}

#[test]
fn windows_terminal_store_and_unpackaged_paths_and_variant_selection() {
    let tmp = TempDir::new("wtpaths");
    let env = EnvDirs {
        home: tmp.join(&["home"]),
        config_home: tmp.join(&["roaming"]),
        app_data: tmp.join(&["roaming"]),
        local_app_data: tmp.join(&["local"]),
        platform: Platform::Windows,
    };

    let store = windows_terminal::store_settings_path(&env.local_app_data);
    assert_eq!(
        store,
        env.local_app_data
            .join("Packages")
            .join("Microsoft.WindowsTerminal_8wekyb3d8bbwe")
            .join("LocalState")
            .join("settings.json")
    );
    let unpackaged = windows_terminal::unpackaged_settings_path(&env.local_app_data);
    assert_eq!(
        unpackaged,
        env.local_app_data
            .join("Microsoft")
            .join("Windows Terminal")
            .join("settings.json")
    );

    // Nothing exists: Store path is the fallback default.
    assert_eq!(windows_terminal::detect_settings_path(&env), store);

    // Unpackaged file present: chosen.
    write_file(&unpackaged, "{}");
    assert_eq!(windows_terminal::detect_settings_path(&env), unpackaged);
    let unpackaged_adapter = WindowsTerminalAdapter::unpackaged(&env);
    assert_eq!(unpackaged_adapter.settings_path(), unpackaged.as_path());

    // Store file present: Store takes priority.
    write_file(&store, "{}");
    assert_eq!(windows_terminal::detect_settings_path(&env), store);
    let store_adapter = WindowsTerminalAdapter::store(&env);
    assert_eq!(store_adapter.settings_path(), store.as_path());
    assert_eq!(
        store_adapter.managed_dir(),
        env.config_home.join("formadeck").join("windows-terminal")
    );
}

#[test]
fn kitty_reload_signal_contract() {
    assert_eq!(kitty::LIVE_RELOAD_SIGNAL, "SIGUSR1");
    #[cfg(unix)]
    assert_eq!(
        kitty::live_reload_argv(),
        Some(&["pkill", "-USR1", "kitty"][..])
    );
    #[cfg(not(unix))]
    assert_eq!(kitty::live_reload_argv(), None);
}

#[tokio::test]
async fn apply_theme_matches_primary_plan_and_detect_tracks_configs() {
    let theme = sample_theme();
    let tmp = TempDir::new("trait");

    // Ghostty.
    let ghostty_cfg = tmp.join(&["ghostty", "config"]);
    let ghostty_adapter = GhosttyAdapter::new(&ghostty_cfg, tmp.join(&["managed", "ghostty"]));
    assert!(!(ghostty_adapter.detect().await.expect("detect")));
    let plan = ghostty_adapter
        .apply_theme(&theme)
        .await
        .expect("apply_theme");
    let set = ghostty_adapter.plan(&theme).expect("plan");
    assert_eq!(plan, set.primary_plan().expect("primary plan"));
    assert_eq!(plan.target_path, ghostty_cfg.to_string_lossy().into_owned());
    assert!(!plan.backup_required, "missing file needs no backup");
    write_file(&ghostty_cfg, "font-size = 13\n");
    assert!(ghostty_adapter.detect().await.expect("detect"));

    // WezTerm.
    let wezterm_cfg = tmp.join(&["wezterm", "wezterm.lua"]);
    let wezterm_adapter = WezTermAdapter::new(&wezterm_cfg, tmp.join(&["wezterm", "uiflow.lua"]));
    assert!(!(wezterm_adapter.detect().await.expect("detect")));
    assert_eq!(
        wezterm_adapter
            .apply_theme(&theme)
            .await
            .expect("apply_theme"),
        wezterm_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    write_file(&wezterm_cfg, "return {}\n");
    assert!(wezterm_adapter.detect().await.expect("detect"));

    // Kitty.
    let kitty_cfg = tmp.join(&["kitty", "kitty.conf"]);
    let kitty_adapter = KittyAdapter::new(&kitty_cfg, tmp.join(&["managed", "kitty.conf"]));
    assert!(!(kitty_adapter.detect().await.expect("detect")));
    assert_eq!(
        kitty_adapter
            .apply_theme(&theme)
            .await
            .expect("apply_theme"),
        kitty_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    write_file(&kitty_cfg, "font_size 13\n");
    assert!(kitty_adapter.detect().await.expect("detect"));

    // Alacritty.
    let alacritty_cfg = tmp.join(&["alacritty", "alacritty.toml"]);
    let alacritty_adapter = AlacrittyAdapter::new(&alacritty_cfg);
    assert!(!(alacritty_adapter.detect().await.expect("detect")));
    assert_eq!(
        alacritty_adapter
            .apply_theme(&theme)
            .await
            .expect("apply_theme"),
        alacritty_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    write_file(&alacritty_cfg, "live_config_reload = true\n");
    assert!(alacritty_adapter.detect().await.expect("detect"));

    // Windows Terminal.
    let wt_settings = tmp.join(&["wt", "settings.json"]);
    let wt_adapter = WindowsTerminalAdapter::new(&wt_settings, tmp.join(&["managed", "wt"]));
    assert!(!(wt_adapter.detect().await.expect("detect")));
    assert_eq!(
        wt_adapter.apply_theme(&theme).await.expect("apply_theme"),
        wt_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    write_file(&wt_settings, "{}\n");
    assert!(wt_adapter.detect().await.expect("detect"));

    // iTerm2.
    let iterm_profile = tmp.join(&["iterm", "DynamicProfiles", "uiflow.json"]);
    let iterm_adapter = Iterm2Adapter::new(&iterm_profile);
    assert!(!(iterm_adapter.detect().await.expect("detect")));
    assert_eq!(
        iterm_adapter
            .apply_theme(&theme)
            .await
            .expect("apply_theme"),
        iterm_adapter
            .plan(&theme)
            .expect("plan")
            .primary_plan()
            .expect("primary")
    );
    fs::create_dir_all(tmp.join(&["iterm"])).expect("create support dir");
    assert!(iterm_adapter.detect().await.expect("detect"));
}

#[tokio::test]
async fn missing_configs_are_created_with_markers_and_valid_content() {
    let theme = sample_theme();
    let tmp = TempDir::new("fresh");

    // WezTerm without an existing config gets a usable entrypoint.
    let wezterm_cfg = tmp.join(&["wezterm", "wezterm.lua"]);
    let wezterm_adapter = WezTermAdapter::new(&wezterm_cfg, tmp.join(&["wezterm", "uiflow.lua"]));
    let set = wezterm_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let created = read_file(&wezterm_cfg);
    assert!(created.contains("local wezterm = require \"wezterm\""));
    assert!(created.contains("pcall(require, \"uiflow\")"));
    assert!(created.contains("return config"));

    // Alacritty without an existing config gets a valid TOML document.
    let alacritty_cfg = tmp.join(&["alacritty", "alacritty.toml"]);
    let alacritty_adapter = AlacrittyAdapter::new(&alacritty_cfg);
    let set = alacritty_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let created = read_file(&alacritty_cfg);
    assert!(created.contains("[colors.normal]"));
    assert!(created.contains("red = \"#f85149\""));
    assert!(created.contains("family = \"JetBrains Mono\""));
}

#[tokio::test]
async fn windows_terminal_disabling_shaders_removes_pixel_shader_reference() {
    let theme = sample_theme();
    let tmp = TempDir::new("wt_noshader");
    let settings = tmp.join(&["wt", "settings.json"]);
    write_file(
        &settings,
        "{\n    \"profiles\": {\n        \"defaults\": {}\n    }\n}\n",
    );
    let adapter = WindowsTerminalAdapter::new(&settings, tmp.join(&["wt", "managed"]));
    let first = adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&first).expect("apply");
    assert!(read_file(&settings).contains("experimental.pixelShaderPath"));

    let mut no_shader = sample_theme();
    no_shader.shaders.clear();
    let second = adapter.plan(&no_shader).expect("plan no shader");
    assert!(second.artifacts.is_empty());
    assert!(second.primary.ops.iter().any(|op| matches!(
        op,
        uiflow_core::PatchOp::RemoveKey { path } if path.contains("experimental.pixelShaderPath")
    )));
    apply_file_patch_set(&second).expect("apply no shader");
    let after = read_file(&settings);
    assert!(!after.contains("experimental.pixelShaderPath"));
    assert!(after.contains("\"colorScheme\": \"FormaDeck\""));
}

#[tokio::test]
async fn reset_removes_only_formadeck_artifacts_and_markers() {
    let theme = sample_theme();
    let tmp = TempDir::new("reset");

    // Ghostty.
    let ghostty_original = "# my ghostty\nfont-size = 14\n# keep me\n";
    let ghostty_cfg = tmp.join(&["ghostty", "config"]);
    write_file(&ghostty_cfg, ghostty_original);
    let ghostty_adapter = GhosttyAdapter::new(&ghostty_cfg, tmp.join(&["ghostty", "managed"]));
    let set = ghostty_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(ghostty_adapter.managed_config_path().exists());
    assert!(ghostty_adapter.shader_path().exists());
    ghostty_adapter.reset().await.expect("reset");
    ghostty_adapter.reset().await.expect("second reset");
    assert!(!ghostty_adapter.managed_config_path().exists());
    assert!(!ghostty_adapter.shader_path().exists());
    assert_eq!(read_file(&ghostty_cfg), ghostty_original);

    // WezTerm.
    let wezterm_original = "-- my wezterm\nlocal config = {}\nreturn config\n";
    let wezterm_cfg = tmp.join(&["wezterm", "wezterm.lua"]);
    let wezterm_module = tmp.join(&["wezterm", "uiflow.lua"]);
    write_file(&wezterm_cfg, wezterm_original);
    let wezterm_adapter = WezTermAdapter::new(&wezterm_cfg, &wezterm_module);
    let set = wezterm_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(wezterm_module.exists());
    wezterm_adapter.reset().await.expect("reset");
    assert!(!wezterm_module.exists());
    assert_eq!(read_file(&wezterm_cfg), wezterm_original);

    // Kitty.
    let kitty_original = "# my kitty\nfont_size 15\n";
    let kitty_cfg = tmp.join(&["kitty", "kitty.conf"]);
    let kitty_managed = tmp.join(&["kitty", "formadeck.conf"]);
    write_file(&kitty_cfg, kitty_original);
    let kitty_adapter = KittyAdapter::new(&kitty_cfg, &kitty_managed);
    let set = kitty_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(kitty_managed.exists());
    kitty_adapter.reset().await.expect("reset");
    assert!(!kitty_managed.exists());
    assert_eq!(read_file(&kitty_cfg), kitty_original);

    // Alacritty reset never deletes the user's config file.
    let alacritty_cfg = tmp.join(&["alacritty", "alacritty.toml"]);
    write_file(&alacritty_cfg, "[window]\nopacity = 1.0\n");
    let alacritty_adapter = AlacrittyAdapter::new(&alacritty_cfg);
    let set = alacritty_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    let after_apply = read_file(&alacritty_cfg);
    alacritty_adapter.reset().await.expect("reset");
    assert_eq!(read_file(&alacritty_cfg), after_apply);

    // Windows Terminal reset removes the shader artifact and its reference.
    let wt_settings = tmp.join(&["wt", "settings.json"]);
    write_file(&wt_settings, "{}\n");
    let wt_adapter = WindowsTerminalAdapter::new(&wt_settings, tmp.join(&["wt", "managed"]));
    let set = wt_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(read_file(&wt_settings).contains("experimental.pixelShaderPath"));
    assert!(wt_adapter.shader_path().exists());
    wt_adapter.reset().await.expect("reset");
    assert!(!wt_adapter.shader_path().exists());
    let wt_after_reset = read_file(&wt_settings);
    assert!(!wt_after_reset.contains("experimental.pixelShaderPath"));
    assert!(wt_after_reset.contains("\"colorScheme\": \"FormaDeck\""));

    // iTerm2 reset removes only uiflow.json and never touches the plist.
    let support_dir = tmp.join(&["iterm"]);
    let plist = support_dir.join("com.googlecode.iterm2.plist");
    write_file(&plist, "");
    fs::write(&plist, b"bplist00-untouched").expect("write plist");
    let profile_path = support_dir.join("DynamicProfiles").join("uiflow.json");
    let iterm_adapter = Iterm2Adapter::new(&profile_path);
    let set = iterm_adapter.plan(&theme).expect("plan");
    apply_file_patch_set(&set).expect("apply");
    assert!(profile_path.exists());
    iterm_adapter.reset().await.expect("reset");
    assert!(!profile_path.exists());
    assert_eq!(fs::read(&plist).expect("read plist"), b"bplist00-untouched");
}
