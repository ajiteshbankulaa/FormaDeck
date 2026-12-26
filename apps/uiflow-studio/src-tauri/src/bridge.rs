//! Real desktop backend bridge for FormaDeck Studio.
//!
//! Uses `uiflow-app`, `uiflow-adapters`, `uiflow-assets`, and `uiflow-control`
//! directly in-process so tool detection, diff previews, transactional
//! apply/undo, per-tool reset, Docker/Git/process telemetry, and live hook
//! event ingestion all work out of the box even if `uiflowd` is not running.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex as AsyncMutex;

/// Serializes transactional applies and undos so rapid clicks never race on
/// target config files or the audit ledger.
fn apply_mutex() -> &'static AsyncMutex<()> {
    static LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| AsyncMutex::new(()))
}
use uiflow_adapters::AdapterBundle;
use uiflow_app::apply::{
    apply_pack as app_apply_pack, cli_actor, undo_transaction, ApplyOptions, ApplyReport,
    UndoReport,
};
use uiflow_app::doctor::run_doctor;
use uiflow_app::packs::load_available_packs;
use uiflow_app::paths::RuntimeEnv;
use uiflow_assets::StarterPack;
use uiflow_control::ControlPlane;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Resolve the runtime environment, finding bundled `packs/` from the repo
/// root when running in dev mode or next to the executable.
pub fn runtime_env() -> Result<RuntimeEnv, String> {
    let mut env = RuntimeEnv::discover(None, None, None)
        .map_err(|err| format!("Could not resolve FormaDeck environment: {err}"))?;
    if !env.bundled_packs_dir.is_dir() {
        let candidates = [
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packs"),
            std::env::current_dir()
                .unwrap_or_default()
                .join("packs"),
            std::env::current_dir()
                .unwrap_or_default()
                .join("../../packs"),
        ];
        for cand in candidates {
            if cand.is_dir() {
                env.bundled_packs_dir = cand;
                break;
            }
        }
    }
    Ok(env)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedToolInfo {
    pub id: String,
    pub display_name: String,
    pub kind: String,
    pub detected: bool,
    pub config_path: String,
    pub capabilities: String,
    pub status_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedToolInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub installed: bool,
    pub running: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSnapshot {
    pub uiflow_home: String,
    pub bundled_packs_dir: String,
    pub active_pack_id: Option<String>,
    pub detected_count: usize,
    pub total_count: usize,
    pub tools: Vec<DetectedToolInfo>,
    pub extended_tools: Vec<ExtendedToolInfo>,
    pub packs: Vec<Value>,
    pub recent_tx_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainerInfo {
    pub name: String,
    pub status: String,
    pub image: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRepoInfo {
    pub branch: String,
    pub changed_files: usize,
    pub root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveActivitySnapshot {
    pub running_apps: Vec<String>,
    pub docker_containers: Vec<DockerContainerInfo>,
    pub git: Option<GitRepoInfo>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomPackInput {
    pub id: String,
    pub name: String,
    pub tagline: Option<String>,
    pub bg: String,
    pub surface: String,
    pub accent: String,
    pub secondary: String,
    pub text: String,
    pub muted: String,
    pub font_family: String,
    pub font_size: f64,
    pub line_height: f64,
    pub density: String,
    pub tab_width: u32,
    pub terminal_padding: u32,
}

fn default_config_path_hint(adapter_id: &str) -> String {
    match adapter_id {
        "terminal.windows-terminal" => {
            "%LOCALAPPDATA%/Packages/Microsoft.WindowsTerminal/settings.json"
        }
        "terminal.ghostty" => "~/.config/ghostty/config",
        "terminal.wezterm" => "~/.wezterm.lua",
        "terminal.kitty" => "~/.config/kitty/kitty.conf",
        "terminal.alacritty" => "~/.config/alacritty/alacritty.toml",
        "terminal.iterm2" => "~/Library/Application Support/iTerm2/DynamicProfiles",
        "editor.vscode" => "%APPDATA%/Code/User/settings.json",
        "editor.cursor" => "%APPDATA%/Cursor/User/settings.json",
        "editor.windsurf" => "%APPDATA%/Windsurf/User/settings.json",
        "editor.antigravity" => "%APPDATA%/Antigravity/User/settings.json",
        "editor.zed" => "~/.config/zed/settings.json",
        "editor.neovim" => "~/.config/nvim/init.lua",
        "claude-code" => "~/.claude/settings.json",
        "codex-cli" => "~/.codex/config.toml",
        "gemini-cli" => "~/.gemini/settings.json",
        "opencode" => "~/.config/opencode/opencode.json",
        "freebuff" => "~/.uiflow/generated/freebuff-theme.json",
        _ => "auto-detected",
    }
    .to_string()
}

fn tool_capabilities_hint(adapter_id: &str) -> &'static str {
    match adapter_id {
        "terminal.windows-terminal" => "Live color scheme + font + padding",
        "terminal.ghostty" | "terminal.wezterm" | "terminal.kitty" | "terminal.alacritty"
        | "terminal.iterm2" => "Live terminal palette + font",
        "editor.vscode" | "editor.antigravity" | "editor.cursor" | "editor.windsurf" => {
            "Instant live colors + theme extension + layout"
        }
        "editor.zed" | "editor.neovim" => "Live theme file + editor settings",
        "codex-cli" => "Live event hooks + Petdex sprite (TUI uses terminal colors)",
        "gemini-cli" => "Custom TUI theme + live event hooks",
        "claude-code" => "TUI theme + themed statusline + live event hooks",
        "opencode" => "Custom TUI theme + event bridge plugin",
        "freebuff" => "Theme JSON export + desktop hooks",
        _ => "Auto-detected",
    }
}

/// Fast subprocess-free lookup for a CLI executable on `PATH`.
fn find_binary_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat", ".ps1"]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            for ext in exts {
                let candidate = dir.join(format!("{name}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn has_codex_desktop_package() -> bool {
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

fn silent_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn command_exists(program: &str) -> bool {
    find_binary_on_path(&[program]).is_some()
}

fn detect_running_process_names() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    #[cfg(windows)]
    let output = silent_command("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output();
    #[cfg(not(windows))]
    let output = silent_command("ps").args(["-e", "-o", "comm="]).output();

    let Ok(out) = output else {
        return found;
    };
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    let watch = [
        ("antigravity", "Antigravity"),
        ("code.exe", "VS Code"),
        ("code", "VS Code"),
        ("cursor", "Cursor"),
        ("windsurf", "Windsurf"),
        ("zed", "Zed"),
        ("nvim", "Neovim"),
        ("windowsterminal", "Windows Terminal"),
        ("wt.exe", "Windows Terminal"),
        ("ghostty", "Ghostty"),
        ("wezterm", "WezTerm"),
        ("kitty", "Kitty"),
        ("alacritty", "Alacritty"),
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("codex-computer-use", "Codex"),
        ("openai.codex", "Codex"),
        ("gemini", "Gemini CLI"),
        ("opencode", "OpenCode"),
        ("freebuff", "Freebuff"),
        ("docker desktop", "Docker"),
        ("dockerd", "Docker"),
        ("docker", "Docker"),
        ("com.docker.backend", "Docker"),
        ("lazygit", "lazygit"),
    ];
    for line in text.lines() {
        let first = if cfg!(windows) {
            line.split(',').next().unwrap_or("").trim_matches('"')
        } else {
            line.trim()
        };
        for (needle, label) in watch {
            if first == needle || (needle.len() >= 5 && first.contains(needle)) {
                found.insert(label.to_string());
            }
        }
    }
    found
}

fn query_docker_containers() -> Vec<DockerContainerInfo> {
    let Ok(out) = silent_command("docker")
        .args(["ps", "--format", "{{.Names}}|{{.Status}}|{{.Image}}"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            let name = parts.next()?.trim();
            if name.is_empty() {
                return None;
            }
            Some(DockerContainerInfo {
                name: name.to_string(),
                status: parts.next().unwrap_or("").trim().to_string(),
                image: parts.next().unwrap_or("").trim().to_string(),
            })
        })
        .take(8)
        .collect()
}

fn query_git_status() -> Option<GitRepoInfo> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .ok()
        .or_else(|| std::env::current_dir().ok())?;
    let branch_out = silent_command("git")
        .args(["-C", &root.to_string_lossy(), "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()?;
    if !branch_out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&branch_out.stdout).trim().to_string();
    let status_out = silent_command("git")
        .args(["-C", &root.to_string_lossy(), "status", "--short"])
        .output()
        .ok()?;
    let changed_files = String::from_utf8_lossy(&status_out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    Some(GitRepoInfo {
        branch,
        changed_files,
        root: root.display().to_string(),
    })
}

fn recent_apply_tx_ids(applies_dir: &Path) -> Vec<String> {
    let Ok(read_dir) = fs::read_dir(applies_dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(SystemTime, String)> = read_dir
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let stem = path.file_stem()?.to_str()?.to_string();
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, stem))
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries.into_iter().take(10).map(|(_, id)| id).collect()
}

fn pack_manifest_to_json(pack: &StarterPack) -> Value {
    let theme = &pack.theme;
    let density = match theme.ergonomics.chat.density {
        uiflow_core::ChatDensity::Compact => "compact",
        uiflow_core::ChatDensity::Comfortable => "balanced",
        uiflow_core::ChatDensity::Spacious => "relaxed",
    };
    json!({
        "id": pack.id,
        "name": theme.name,
        "author": theme.author,
        "tagline": format!("{} v{}", theme.name, theme.version),
        "tokens": {
            "bg": theme.tokens.background,
            "surface": theme.tokens.surface,
            "accent": theme.tokens.accent,
            "secondary": theme.tokens.info,
            "text": theme.tokens.foreground,
            "muted": theme.tokens.muted_foreground,
        },
        "typography": {
            "fontFamily": theme.typography.mono_family,
            "fontSize": theme.typography.mono_size_px,
            "lineHeight": theme.typography.line_height,
        },
        "ergonomics": {
            "density": density,
            "tabWidth": theme.ergonomics.editor.tab_width,
            "terminalPadding": theme.ergonomics.terminal.padding_x_px,
        },
        "effects": {
            "scanlines": !theme.shaders.is_empty(),
            "glow": false,
            "wallpaperTint": theme.wallpaper.kind != uiflow_core::WallpaperKind::None,
            "blur": theme.wallpaper.blur_px > 0.0,
            "intensity": 0.35,
        }
    })
}

/// Real environment scan: all 17 FormaDeck adapters + extended dev tools + packs.
pub async fn detect_environment() -> Result<EnvironmentSnapshot, String> {
    let env = runtime_env()?;
    let doc = run_doctor(&env)
        .await
        .map_err(|err| format!("Environment scan failed: {err}"))?;

    let items = doc
        .pointer("/adapters/items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut tools = Vec::with_capacity(items.len());
    for item in items {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let display_name = item
            .get("display_name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("tool")
            .to_string();
        let raw_detected = item
            .get("detected")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        // For CLI coding agents, require the actual executable on PATH (or Codex
        // Desktop package) so leftover config folders don't report fake connections.
        let (detected, status_detail) = match id.as_str() {
            "claude-code" => {
                let has_bin = find_binary_on_path(&["claude"]).is_some();
                if has_bin {
                    (true, "CLI installed · hooks & statusline ready".to_string())
                } else if raw_detected {
                    (false, "Config folder found, but `claude` CLI not on PATH".to_string())
                } else {
                    (false, "Not installed".to_string())
                }
            }
            "codex-cli" => {
                let has_bin = find_binary_on_path(&["codex"]).is_some();
                let has_desktop = has_codex_desktop_package();
                if has_bin && has_desktop {
                    (true, "Codex CLI & Desktop installed · hooks synced".to_string())
                } else if has_bin {
                    (true, "Codex CLI installed · hooks synced".to_string())
                } else if has_desktop {
                    (true, "Codex Desktop installed · hooks synced".to_string())
                } else if raw_detected {
                    (false, "Config folder found, but Codex binary not found".to_string())
                } else {
                    (false, "Not installed".to_string())
                }
            }
            "gemini-cli" => {
                let has_bin = find_binary_on_path(&["gemini"]).is_some();
                if has_bin {
                    (true, "CLI installed · custom theme & hooks ready".to_string())
                } else if raw_detected {
                    (false, "~/.gemini found (Antigravity data), `gemini` CLI not on PATH".to_string())
                } else {
                    (false, "Not installed".to_string())
                }
            }
            "opencode" => {
                let has_bin = find_binary_on_path(&["opencode"]).is_some();
                if has_bin {
                    (true, "CLI installed · theme & plugin ready".to_string())
                } else if raw_detected {
                    (false, "Config folder found, but `opencode` CLI not on PATH".to_string())
                } else {
                    (false, "Not installed".to_string())
                }
            }
            "freebuff" => {
                let has_bin = find_binary_on_path(&["freebuff"]).is_some();
                if has_bin {
                    (true, "CLI installed · theme export & hooks ready".to_string())
                } else if raw_detected {
                    (false, "Config folder found, but `freebuff` CLI not on PATH".to_string())
                } else {
                    (false, "Not installed".to_string())
                }
            }
            _ => {
                let detail = if raw_detected {
                    "Detected & synced".to_string()
                } else {
                    "Not detected".to_string()
                };
                (raw_detected, detail)
            }
        };

        tools.push(DetectedToolInfo {
            config_path: default_config_path_hint(&id),
            capabilities: tool_capabilities_hint(&id).to_string(),
            status_detail,
            id,
            display_name,
            kind,
            detected,
        });
    }

    let detected_count = tools.iter().filter(|t| t.detected).count();
    let total_count = tools.len();
    let active_pack_id = doc
        .pointer("/active_pack/pack_id")
        .and_then(Value::as_str)
        .map(|s| s.to_string());

    let loaded_packs = load_available_packs(&env.bundled_packs_dir, &env.paths.packs_dir());
    let packs = loaded_packs.iter().map(pack_manifest_to_json).collect();

    let (running, docker_installed, git_installed, gh_installed, lazygit_installed, git_info, docker_containers) =
        tauri::async_runtime::spawn_blocking(|| {
            let running = detect_running_process_names();
            let docker_installed = command_exists("docker");
            let git_installed = command_exists("git");
            let gh_installed = command_exists("gh");
            let lazygit_installed = command_exists("lazygit");
            let git_info = query_git_status();
            let docker_containers = if docker_installed && running.contains("Docker") {
                query_docker_containers()
            } else {
                Vec::new()
            };
            (
                running,
                docker_installed,
                git_installed,
                gh_installed,
                lazygit_installed,
                git_info,
                docker_containers,
            )
        })
        .await
        .map_err(|err| format!("Telemetry scan failed: {err}"))?;

    let extended_tools = vec![
        ExtendedToolInfo {
            id: "ext.docker".into(),
            name: "Docker".into(),
            kind: "container".into(),
            installed: docker_installed,
            running: running.contains("Docker") || !docker_containers.is_empty(),
            detail: if !docker_installed {
                "Not installed".into()
            } else if !docker_containers.is_empty() {
                format!("Running · {} container(s) active", docker_containers.len())
            } else if running.contains("Docker") {
                "Running · 0 containers active".into()
            } else {
                "Installed · Docker Desktop engine stopped".into()
            },
        },
        ExtendedToolInfo {
            id: "ext.git".into(),
            name: "Git".into(),
            kind: "vcs".into(),
            installed: git_installed,
            running: git_info.is_some(),
            detail: match git_info {
                Some(g) => format!("branch {} · {} changed", g.branch, g.changed_files),
                None if git_installed => "Installed".into(),
                None => "Not installed".into(),
            },
        },
        ExtendedToolInfo {
            id: "ext.gh".into(),
            name: "GitHub CLI".into(),
            kind: "vcs".into(),
            installed: gh_installed,
            running: false,
            detail: if gh_installed {
                "Installed (gh)".into()
            } else {
                "Not installed".into()
            },
        },
        ExtendedToolInfo {
            id: "ext.lazygit".into(),
            name: "lazygit".into(),
            kind: "vcs".into(),
            installed: lazygit_installed,
            running: running.contains("lazygit"),
            detail: if lazygit_installed {
                "Installed".into()
            } else {
                "Not installed".into()
            },
        },
    ];

    let recent_tx_ids = recent_apply_tx_ids(&env.paths.uiflow_home().join("state").join("applies"));

    Ok(EnvironmentSnapshot {
        uiflow_home: env.paths.uiflow_home().display().to_string(),
        bundled_packs_dir: env.bundled_packs_dir.display().to_string(),
        active_pack_id,
        detected_count,
        total_count,
        tools,
        extended_tools,
        packs,
        recent_tx_ids,
    })
}

/// Live running dev apps, Docker containers, and Git status for the Edge Drawer & Companion.
pub fn live_activity() -> LiveActivitySnapshot {
    let running_apps: Vec<String> = detect_running_process_names().into_iter().collect();
    let docker_containers =
        if find_binary_on_path(&["docker"]).is_some() && running_apps.iter().any(|a| a == "Docker")
        {
            query_docker_containers()
        } else {
            Vec::new()
        };
    let git = query_git_status();
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    LiveActivitySnapshot {
        running_apps,
        docker_containers,
        git,
        checked_at: secs.to_string(),
    }
}

/// Materialize a custom pack JSON from the Editor into a temp pack dir based on
/// the nearest bundled pack manifest so all frozen schema fields stay valid.
fn materialize_custom_pack(env: &RuntimeEnv, input: &CustomPackInput) -> Result<PathBuf, String> {
    let loaded = load_available_packs(&env.bundled_packs_dir, &env.paths.packs_dir());
    let base = loaded
        .iter()
        .find(|p| p.id == input.id || (input.id == "cozy-matcha" && p.id == "cozy-matcha-lofi"))
        .or_else(|| loaded.first())
        .ok_or_else(|| "No base pack found to build custom manifest".to_string())?;

    let mut theme = base.theme.clone();
    theme.id = input.id.clone();
    theme.name = input.name.clone();
    theme.tokens.background = input.bg.clone();
    theme.tokens.surface = input.surface.clone();
    theme.tokens.accent = input.accent.clone();
    theme.tokens.info = input.secondary.clone();
    theme.tokens.foreground = input.text.clone();
    theme.tokens.muted_foreground = input.muted.clone();
    theme.typography.mono_family = input.font_family.clone();
    theme.typography.mono_size_px = input.font_size;
    theme.typography.line_height = input.line_height;
    theme.ergonomics.chat.density = match input.density.as_str() {
        "compact" => uiflow_core::ChatDensity::Compact,
        "relaxed" => uiflow_core::ChatDensity::Spacious,
        _ => uiflow_core::ChatDensity::Comfortable,
    };
    theme.ergonomics.editor.tab_width = input.tab_width.clamp(1, 8) as u8;
    theme.ergonomics.terminal.padding_x_px = input.terminal_padding.min(48) as u16;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = env
        .paths
        .uiflow_home()
        .join("tmp")
        .join(format!("custom-{}-{stamp}", input.id.replace(['/', '\\'], "-")));
    fs::create_dir_all(&dir).map_err(|err| format!("Failed creating temp pack dir: {err}"))?;

    let theme_bytes = serde_json::to_vec_pretty(&theme)
        .map_err(|err| format!("Failed serializing custom theme: {err}"))?;
    fs::write(dir.join("theme.v1.json"), theme_bytes)
        .map_err(|err| format!("Failed writing theme.v1.json: {err}"))?;

    let wf_src = base.root.join("workflow.v1.json");
    if wf_src.is_file() {
        let _ = fs::copy(&wf_src, dir.join("workflow.v1.json"));
    }
    let av_src = base.root.join("avatar.v1.json");
    if av_src.is_file() {
        let _ = fs::copy(&av_src, dir.join("avatar.v1.json"));
    }
    Ok(dir)
}

fn build_apply_options(dry_run: bool, enabled_tool_ids: Option<Vec<String>>) -> ApplyOptions {
    ApplyOptions {
        dry_run,
        headless: false,
        target_filter: enabled_tool_ids
            .map(|list| list.into_iter().collect::<HashSet<String>>()),
    }
}

/// Real dry-run diff preview across enabled, detected dev tools.
pub async fn preview_diff(
    pack_spec: String,
    custom_pack: Option<CustomPackInput>,
    enabled_tool_ids: Option<Vec<String>>,
) -> Result<ApplyReport, String> {
    let env = runtime_env()?;
    let temp_dir = match custom_pack.as_ref() {
        Some(custom) => Some(materialize_custom_pack(&env, custom)?),
        None => None,
    };
    let spec = temp_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or(pack_spec);
    let opts = build_apply_options(true, enabled_tool_ids);
    let result = app_apply_pack(&env, &spec, &opts)
        .await
        .map_err(|err| format!("Diff preview failed: {err}"));
    if let Some(dir) = temp_dir {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

/// Real transactional apply that actually writes themed configs for selected detected tools.
pub async fn apply_pack(
    pack_spec: String,
    custom_pack: Option<CustomPackInput>,
    enabled_tool_ids: Option<Vec<String>>,
) -> Result<ApplyReport, String> {
    let _guard = apply_mutex().lock().await;
    let env = runtime_env()?;
    let temp_dir = match custom_pack.as_ref() {
        Some(custom) => Some(materialize_custom_pack(&env, custom)?),
        None => None,
    };
    let spec = temp_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or(pack_spec);
    let opts = build_apply_options(false, enabled_tool_ids);
    let result = app_apply_pack(&env, &spec, &opts)
        .await
        .map_err(|err| format!("Apply failed: {err}"));
    if let Some(dir) = temp_dir {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

/// Real rollback of the newest (or given) apply transaction.
pub async fn undo_apply(tx_id: Option<String>) -> Result<UndoReport, String> {
    let _guard = apply_mutex().lock().await;
    let env = runtime_env()?;
    let audit = uiflow_control::audit::AuditService::with_ledger(env.paths.audit_ledger()).ok();
    undo_transaction(&env, audit.as_ref(), &cli_actor(), tx_id.as_deref())
        .await
        .map_err(|err| format!("Undo failed: {err}"))
}

/// Reset a single detected dev tool back to its original unmanaged configuration.
pub async fn reset_tool(tool_id: String) -> Result<(), String> {
    let bundle = AdapterBundle::discover_all();
    let all = bundle
        .terminals
        .into_iter()
        .chain(bundle.editors)
        .chain(bundle.agents);
    for adapter in all {
        if adapter.id() == tool_id {
            return adapter
                .reset()
                .await
                .map_err(|err| format!("Reset failed for {tool_id}: {err}"));
        }
    }
    Err(format!("Adapter '{tool_id}' not found"))
}

/// Start an embedded loopback control API (`127.0.0.1:17777`) when no external
/// `uiflowd` is already bound there, forwarding live coding-agent events to all
/// Studio & overlay windows via Tauri events.
pub fn spawn_embedded_event_bridge(app: AppHandle) {
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let plane = Arc::new(ControlPlane::local_default(workspace));
            let mut rx = plane.event_bus.subscribe();

            let Ok(_handle) = uiflow_control::serve_default_control_api(Arc::clone(&plane)).await
            else {
                // Another daemon (e.g. uiflowd) already owns 127.0.0.1:17777 — fine.
                return;
            };

            while let Ok(event) = rx.recv().await {
                let _ = app.emit("formadeck:live-event", &event);
            }
        });
    });
}
