//! Real desktop backend bridge for FormaDeck Studio.
//!
//! Uses `uiflow-app`, `uiflow-adapters`, `uiflow-assets`, and `uiflow-control`
//! directly in-process so tool detection, diff previews, transactional
//! apply/undo, per-tool reset, Docker/Git/process telemetry, and live hook
//! event ingestion all work out of the box even if `uiflowd` is not running.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

/// Shared live runtime holding the embedded `ControlPlane` and recent hook events.
#[derive(Clone, Default)]
pub struct BridgeRuntime {
    plane: Arc<Mutex<Option<Arc<ControlPlane>>>>,
    recent_events: Arc<Mutex<VecDeque<LiveHookEvent>>>,
}

impl BridgeRuntime {
    pub fn set_plane(&self, plane: Arc<ControlPlane>) {
        if let Ok(mut guard) = self.plane.lock() {
            *guard = Some(plane);
        }
    }

    pub fn push_event(&self, event: LiveHookEvent) {
        if let Ok(mut guard) = self.recent_events.lock() {
            guard.push_front(event);
            while guard.len() > 30 {
                guard.pop_back();
            }
        }
    }

    pub fn recent_events(&self) -> Vec<LiveHookEvent> {
        self.recent_events
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn pending_escalations(&self) -> Vec<Value> {
        let maybe_plane = self.plane.lock().ok().and_then(|g| g.clone());
        let Some(plane) = maybe_plane else {
            return Vec::new();
        };
        plane
            .broker
            .pending()
            .into_iter()
            .filter_map(|view| serde_json::to_value(view).ok())
            .collect()
    }

    pub fn resolve_embedded_escalation(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
    ) -> Option<Result<Value, String>> {
        let maybe_plane = self.plane.lock().ok().and_then(|g| g.clone());
        let plane = maybe_plane?;
        match plane
            .broker
            .resolve(request_id, approved, "formadeck-studio", note)
        {
            Ok(resp) => Some(serde_json::to_value(resp).map_err(|e| e.to_string())),
            Err(uiflow_core::CoreError::NotFound(_)) => None,
            Err(err) => Some(Err(err.to_string())),
        }
    }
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
    pub electron_apps: Vec<crate::electron_cdp::ElectronAppInfo>,
    pub packs: Vec<Value>,
    pub recent_tx_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainerInfo {
    pub name: String,
    pub status: String,
    pub image: String,
    pub running: bool,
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
pub struct LiveTerminalTask {
    pub pid: u32,
    pub name: String,
    pub command_line: String,
    pub elapsed_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAgentSession {
    pub source: String,
    pub session_id: String,
    pub workspace: String,
    pub status: String,
    pub summary: String,
    pub updated_secs_ago: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHookEvent {
    pub id: String,
    pub source: String,
    pub kind: String,
    pub summary: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandResult {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveActivitySnapshot {
    pub running_apps: Vec<String>,
    pub terminal_tasks: Vec<LiveTerminalTask>,
    pub agent_sessions: Vec<LiveAgentSession>,
    pub docker_containers: Vec<DockerContainerInfo>,
    pub git: Option<GitRepoInfo>,
    pub recent_events: Vec<LiveHookEvent>,
    pub pending_escalations: Vec<Value>,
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
        .args(["ps", "-a", "--format", "{{.Names}}|{{.Status}}|{{.Image}}|{{.State}}"])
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
            let mut parts = line.splitn(4, '|');
            let name = parts.next()?.trim();
            if name.is_empty() {
                return None;
            }
            let status = parts.next().unwrap_or("").trim().to_string();
            let image = parts.next().unwrap_or("").trim().to_string();
            let state = parts.next().unwrap_or("").trim().to_lowercase();
            let running = state == "running" || status.to_lowercase().starts_with("up ");
            Some(DockerContainerInfo {
                name: name.to_string(),
                status,
                image,
                running,
            })
        })
        .take(12)
        .collect()
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn read_file_tail(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn truncate_inline(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn extract_latest_summary_from_jsonl(tail: &str, source_hint: &str) -> Option<String> {
    for line in tail.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        // Antigravity transcript entries often have toolSummary / summary / message / content / text.
        let candidate = val
            .pointer("/toolSummary")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/args/toolSummary").and_then(Value::as_str))
            .or_else(|| val.pointer("/payload/message").and_then(Value::as_str))
            .or_else(|| val.pointer("/payload/summary").and_then(Value::as_str))
            .or_else(|| val.pointer("/summary").and_then(Value::as_str))
            .or_else(|| val.pointer("/message").and_then(Value::as_str))
            .or_else(|| val.pointer("/content").and_then(Value::as_str))
            .or_else(|| val.pointer("/tool_name").and_then(Value::as_str))
            .or_else(|| val.pointer("/tool").and_then(Value::as_str))
            .or_else(|| val.pointer("/type").and_then(Value::as_str));
        if let Some(raw) = candidate {
            let trimmed_raw = raw.trim();
            if !trimmed_raw.is_empty()
                && trimmed_raw != "session_meta"
                && trimmed_raw != "turn_context"
            {
                return Some(truncate_inline(trimmed_raw, 84));
            }
        }
    }
    Some(format!("{source_hint} session active"))
}

fn scan_antigravity_sessions(home: &Path, now: SystemTime) -> Vec<LiveAgentSession> {
    let brain_dir = home.join(".gemini").join("antigravity").join("brain");
    let Ok(entries) = fs::read_dir(&brain_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(SystemTime, PathBuf, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let transcript = path
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let target = if transcript.is_file() {
            transcript
        } else {
            continue;
        };
        let Ok(meta) = fs::metadata(&target) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let age = now.duration_since(modified).unwrap_or_default();
        if age.as_secs() > 86_400 {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        dirs.push((modified, target, id));
    }
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.into_iter()
        .take(3)
        .map(|(modified, transcript, id)| {
            let secs_ago = now.duration_since(modified).unwrap_or_default().as_secs();
            let summary = read_file_tail(&transcript, 16 * 1024)
                .and_then(|tail| extract_latest_summary_from_jsonl(&tail, "Antigravity"))
                .unwrap_or_else(|| "Session active".to_string());
            let status = if secs_ago <= 90 { "active" } else { "idle" }.to_string();
            LiveAgentSession {
                source: "Antigravity".to_string(),
                session_id: id.chars().take(8).collect(),
                workspace: "Antigravity brain".to_string(),
                status,
                summary,
                updated_secs_ago: secs_ago,
            }
        })
        .collect()
}

fn collect_jsonl_files(dir: &Path, depth: usize, out: &mut Vec<(SystemTime, PathBuf)>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jsonl_files(&path, depth - 1, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("jsonl") {
            if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                out.push((modified, path));
            }
        }
    }
}

fn scan_codex_sessions(home: &Path, now: SystemTime) -> Vec<LiveAgentSession> {
    let root = home.join(".codex").join("sessions");
    let mut files = Vec::new();
    collect_jsonl_files(&root, 4, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .take(2)
        .map(|(modified, path)| {
            let secs_ago = now.duration_since(modified).unwrap_or_default().as_secs();
            let summary = read_file_tail(&path, 16 * 1024)
                .and_then(|tail| extract_latest_summary_from_jsonl(&tail, "Codex"))
                .unwrap_or_else(|| "Codex session".to_string());
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("codex")
                .chars()
                .rev()
                .take(8)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            let status = if secs_ago <= 120 { "active" } else { "idle" }.to_string();
            LiveAgentSession {
                source: "Codex".to_string(),
                session_id: name,
                workspace: ".codex/sessions".to_string(),
                status,
                summary,
                updated_secs_ago: secs_ago,
            }
        })
        .collect()
}

fn query_live_terminal_tasks() -> Vec<LiveTerminalTask> {
    #[cfg(windows)]
    {
        let script = r#"
$now = Get-Date
$names = @('cargo.exe','rustc.exe','npm.cmd','node.exe','vite.exe','python.exe','python3.exe','git.exe','codex.exe','gemini.exe','freebuff.exe','pwsh.exe')
Get-CimInstance Win32_Process | Where-Object {
  $names -contains $_.Name.ToLower() -and $_.CommandLine -and $_.CommandLine -notmatch 'uiflow-studio-tauri'
} | Select-Object -First 10 | ForEach-Object {
  $secs = 0
  if ($_.CreationDate) { $secs = [int](($now - $_.CreationDate).TotalSeconds) }
  [PSCustomObject]@{ pid = [int]$_.ProcessId; name = $_.Name; commandLine = $_.CommandLine; elapsedSecs = $secs }
} | ConvertTo-Json -Compress
"#;
        let Ok(out) = silent_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if raw.is_empty() {
            return Vec::new();
        }
        let parsed: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        };
        let items = match parsed {
            Value::Array(arr) => arr,
            obj @ Value::Object(_) => vec![obj],
            _ => Vec::new(),
        };
        items
            .into_iter()
            .filter_map(|v| {
                let cmd = v.get("commandLine")?.as_str()?.trim();
                let name = v.get("name")?.as_str()?.trim();
                let pid = v.get("pid")?.as_u64()? as u32;
                let elapsed = v.get("elapsedSecs").and_then(Value::as_u64).unwrap_or(0);
                // Skip noisy internal Node/Vite/MCP helper processes with huge flags.
                if cmd.contains("--mcp") || cmd.contains("typescript-language-server") {
                    return None;
                }
                Some(LiveTerminalTask {
                    pid,
                    name: name.trim_end_matches(".exe").to_string(),
                    command_line: truncate_inline(cmd, 78),
                    elapsed_secs: elapsed,
                })
            })
            .take(8)
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Run a quick command (`shell`, `codex`, or `gemini`) from the Edge Drawer with a 20s timeout.
pub fn run_quick_command(
    command: String,
    target: Option<String>,
    cwd: Option<String>,
) -> Result<QuickCommandResult, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Command cannot be empty.".to_string());
    }
    let workdir = cwd
        .filter(|c| !c.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../..")
                .canonicalize()
                .ok()
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let mode = target.unwrap_or_else(|| "shell".to_string()).to_lowercase();
    let mut cmd = match mode.as_str() {
        "codex" => {
            let mut c = silent_command("codex");
            c.args(["exec", trimmed]);
            c
        }
        "gemini" => {
            let mut c = silent_command("gemini");
            c.args(["-p", trimmed]);
            c
        }
        _ => {
            #[cfg(windows)]
            {
                let mut c = silent_command("powershell");
                c.args(["-NoProfile", "-NonInteractive", "-Command", trimmed]);
                c
            }
            #[cfg(not(windows))]
            {
                let mut c = silent_command("sh");
                c.args(["-c", trimmed]);
                c
            }
        }
    };
    cmd.current_dir(&workdir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("Failed launching {mode} command: {err}"))?;
    let timeout = Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(80));
            }
            Ok(None) => {
                let _ = child.kill();
                return Ok(QuickCommandResult {
                    ok: false,
                    stdout: String::new(),
                    stderr: format!("Timed out after {}s.", timeout.as_secs()),
                    exit_code: -1,
                    duration_ms: started.elapsed().as_millis() as u64,
                });
            }
            Err(err) => return Err(format!("Failed waiting for command: {err}")),
        }
    };
    let mut stdout_buf = String::new();
    let mut stderr_buf = String::new();
    if let Some(mut s) = child.stdout.take() {
        let _ = s.read_to_string(&mut stdout_buf);
    }
    if let Some(mut s) = child.stderr.take() {
        let _ = s.read_to_string(&mut stderr_buf);
    }
    let trim_out = |s: String| {
        if s.chars().count() > 2000 {
            let mut cut: String = s.chars().take(2000).collect();
            cut.push_str("\n…(truncated)");
            cut
        } else {
            s.trim_end().to_string()
        }
    };
    Ok(QuickCommandResult {
        ok: status.success(),
        stdout: trim_out(stdout_buf),
        stderr: trim_out(stderr_buf),
        exit_code: status.code().unwrap_or(-1),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Start, stop, or restart a Docker container safely (allowlisted verbs only).
pub fn docker_action(container: String, action: String) -> Result<String, String> {
    let verb = action.trim().to_lowercase();
    if !matches!(verb.as_str(), "start" | "stop" | "restart") {
        return Err(format!(
            "Unsupported docker action '{action}'. Allowed: start, stop, restart."
        ));
    }
    let name = container.trim();
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err("Invalid container name.".to_string());
    }
    let out = silent_command("docker")
        .args([verb.as_str(), name])
        .output()
        .map_err(|err| format!("Failed running docker {verb}: {err}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("docker {verb} {name} failed")
        } else {
            err
        });
    }
    Ok(format!("Container '{name}' {verb}ed."))
}

/// Bring a running developer app window to the foreground (or launch Windows Terminal).
pub fn focus_app(app_name: String) -> Result<String, String> {
    let key = app_name.trim().to_lowercase();
    #[cfg(windows)]
    {
        let proc_hint = match key.as_str() {
            "antigravity" => "Antigravity",
            "vs code" | "vscode" | "code" => "Code",
            "windows terminal" | "terminal" | "wt" => "WindowsTerminal",
            "codex" | "codex cli" => "Codex",
            _ => app_name.trim(),
        };
        let safe = proc_hint.replace('\'', "");
        let script = format!(
            "$ws = New-Object -ComObject WScript.Shell; $p = Get-Process -Name '{safe}' -ErrorAction SilentlyContinue | Where-Object {{ $_.MainWindowHandle -ne 0 }} | Select-Object -First 1; if ($p) {{ [void]$ws.AppActivate($p.Id); 'focused' }} else {{ 'missing' }}"
        );
        let out = silent_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .map_err(|err| format!("Focus command failed: {err}"))?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text == "missing" && proc_hint == "WindowsTerminal" {
            let _ = silent_command("wt.exe").spawn();
            return Ok("Launched Windows Terminal.".to_string());
        }
        return Ok(if text == "focused" {
            format!("Focused {app_name}.")
        } else {
            format!("{app_name} window not currently open.")
        });
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Ok(format!("Window focus is only supported on Windows ({app_name})."))
    }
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
                let has_rune = std::env::var_os("APPDATA")
                    .map(|a| PathBuf::from(a).join("rune-opencode.stable").is_dir())
                    .unwrap_or(false);
                let has_oc_json = user_home_dir()
                    .map(|h| h.join(".config").join("opencode").join("opencode.json").is_file())
                    .unwrap_or(false);
                if has_bin || has_rune || has_oc_json {
                    (
                        true,
                        if has_rune {
                            "Rune / OpenCode Desktop detected · opencode.json & themes synced".to_string()
                        } else {
                            "CLI/config detected · theme & plugin ready".to_string()
                        },
                    )
                } else if raw_detected {
                    (false, "Config folder found, but OpenCode not installed".to_string())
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

    // Append universal native CLI / editor / OS targets (Git, PowerShell, Docker,
    // lazygit, lazydocker, gh, Starship, Aider, Warp, fzf, JetBrains, Obsidian, Windows OS).
    let (universal_tools, electron_apps) = tauri::async_runtime::spawn_blocking(|| {
        (
            crate::universal::detect_universal_tools(),
            crate::electron_cdp::detect_electron_apps(),
        )
    })
    .await
    .map_err(|err| format!("Universal scan failed: {err}"))?;

    for u in universal_tools {
        tools.push(DetectedToolInfo {
            id: u.id,
            display_name: u.display_name,
            kind: u.kind,
            detected: u.detected,
            config_path: u.config_path,
            capabilities: u.capabilities,
            status_detail: u.status_detail,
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
        electron_apps,
        packs,
        recent_tx_ids,
    })
}

/// Live running dev apps, terminal tasks, Antigravity/Codex sessions, Docker containers,
/// Git status, and live hook events for the Edge Drawer & Companion.
pub fn live_activity(runtime: &BridgeRuntime) -> LiveActivitySnapshot {
    let now = SystemTime::now();
    let running_apps: Vec<String> = detect_running_process_names().into_iter().collect();
    let terminal_tasks = query_live_terminal_tasks();
    let mut agent_sessions = Vec::new();
    if let Some(home) = user_home_dir() {
        agent_sessions.extend(scan_antigravity_sessions(&home, now));
        agent_sessions.extend(scan_codex_sessions(&home, now));
    }
    agent_sessions.sort_by_key(|s| s.updated_secs_ago);
    let docker_containers =
        if find_binary_on_path(&["docker"]).is_some() && running_apps.iter().any(|a| a == "Docker")
        {
            query_docker_containers()
        } else {
            Vec::new()
        };
    let git = query_git_status();
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    LiveActivitySnapshot {
        running_apps,
        terminal_tasks,
        agent_sessions,
        docker_containers,
        git,
        recent_events: runtime.recent_events(),
        pending_escalations: runtime.pending_escalations(),
        checked_at: secs.to_string(),
    }
}

fn is_light_hex_bg(hex: &str) -> bool {
    let s = hex.trim().trim_start_matches('#');
    if s.len() < 6 {
        return false;
    }
    let Ok(r) = u8::from_str_radix(&s[0..2], 16) else {
        return false;
    };
    let Ok(g) = u8::from_str_radix(&s[2..4], 16) else {
        return false;
    };
    let Ok(b) = u8::from_str_radix(&s[4..6], 16) else {
        return false;
    };
    let lum = (0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64) / 255.0;
    lum > 0.55
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|err| format!("Failed creating dir {}: {err}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|err| format!("Failed reading dir {}: {err}", src.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if from.is_file() {
            fs::copy(&from, &to)
                .map_err(|err| format!("Failed copying {} -> {}: {err}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

/// Materialize a custom pack JSON from the Editor into a temp pack dir based on
/// the nearest bundled pack manifest so all three manifests (`theme.v1.json`,
/// `workflow.v1.json`, `avatar.v1.json`) share the exact same pack id and every
/// referenced relative asset is present.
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
    theme.appearance = if is_light_hex_bg(&input.bg) {
        uiflow_core::AppearanceMode::Light
    } else {
        uiflow_core::AppearanceMode::Dark
    };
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
    if theme.companion.avatar_id.is_some() {
        theme.companion.avatar_id = Some(input.id.clone());
    }

    // Align workflow & avatar ids with theme.id so StarterPack::load_dir passes.
    let mut workflow = base.workflow.clone();
    workflow.id = input.id.clone();
    workflow.name = input.name.clone();
    for mode in &mut workflow.modes {
        if mode.theme_id.as_deref() == Some(base.id.as_str()) {
            mode.theme_id = Some(input.id.clone());
        }
        if mode.avatar_id.as_deref() == Some(base.id.as_str()) {
            mode.avatar_id = Some(input.id.clone());
        }
        for action in mode.enter_actions.iter_mut().chain(mode.exit_actions.iter_mut()) {
            if let uiflow_core::WorkflowAction::ApplyTheme { theme_id } = action {
                if theme_id == &base.id {
                    *theme_id = input.id.clone();
                }
            }
        }
    }

    // `clawd_theme` avatars validate an exact match against the imported theme.json
    // (including id/name), so when materializing a renamed custom pack based on one,
    // reuse a lightweight non-clawd avatar template (e.g. minimal-ink's vector_lottie).
    let avatar_base = if input.id != base.id
        && matches!(base.avatar.format, uiflow_core::AvatarFormat::ClawdTheme { .. })
    {
        loaded
            .iter()
            .find(|p| !matches!(p.avatar.format, uiflow_core::AvatarFormat::ClawdTheme { .. }))
            .unwrap_or(base)
    } else {
        base
    };
    let mut avatar = avatar_base.avatar.clone();
    avatar.id = input.id.clone();
    avatar.name = input.name.clone();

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

    // Copy asset subdirectories referenced by avatar.v1.json and theme.v1.json.
    let av_src_dir = avatar_base.root.join("avatars");
    if av_src_dir.is_dir() {
        copy_dir_recursive(&av_src_dir, &dir.join("avatars"))?;
    }
    for sub in ["wallpapers", "shaders"] {
        let src = base.root.join(sub);
        if src.is_dir() {
            copy_dir_recursive(&src, &dir.join(sub))?;
        }
    }

    let theme_bytes = serde_json::to_vec_pretty(&theme)
        .map_err(|err| format!("Failed serializing custom theme: {err}"))?;
    fs::write(dir.join("theme.v1.json"), theme_bytes)
        .map_err(|err| format!("Failed writing theme.v1.json: {err}"))?;

    let wf_bytes = serde_json::to_vec_pretty(&workflow)
        .map_err(|err| format!("Failed serializing custom workflow: {err}"))?;
    fs::write(dir.join("workflow.v1.json"), wf_bytes)
        .map_err(|err| format!("Failed writing workflow.v1.json: {err}"))?;

    let av_bytes = serde_json::to_vec_pretty(&avatar)
        .map_err(|err| format!("Failed serializing custom avatar: {err}"))?;
    fs::write(dir.join("avatar.v1.json"), av_bytes)
        .map_err(|err| format!("Failed writing avatar.v1.json: {err}"))?;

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

/// Real transactional apply that actually writes themed configs for selected detected tools,
/// updates universal CLI/OS targets (Git, PowerShell, Docker, gh, lazygit, JetBrains, OS sync),
/// and hot-swaps every CDP-connected Electron desktop app live.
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
        .unwrap_or_else(|| pack_spec.clone());
    let filter_set = enabled_tool_ids
        .as_ref()
        .map(|list| list.iter().cloned().collect::<HashSet<String>>());
    let opts = build_apply_options(false, enabled_tool_ids);

    // Load the resolved theme manifest so universal & CDP layers get identical tokens.
    let active_theme = uiflow_app::packs::resolve_pack(&spec, &env.paths, &env.bundled_packs_dir)
        .ok()
        .map(|p| p.theme);

    let mut result = app_apply_pack(&env, &spec, &opts)
        .await
        .map_err(|err| format!("Apply failed: {err}"));

    if let (Ok(report), Some(theme)) = (&mut result, active_theme.as_ref()) {
        let theme_clone = theme.clone();
        let uni_filter = filter_set.clone();
        let sync_os = uni_filter
            .as_ref()
            .map(|s| s.contains("uni.windows-os"))
            .unwrap_or(true);
        if let Ok((uni_summary, cdp_updated)) = tauri::async_runtime::spawn_blocking(move || {
            let uni = crate::universal::apply_universal_targets(
                &theme_clone,
                uni_filter.as_ref(),
                sync_os,
            );
            let cdp = crate::electron_cdp::inject_all_connected(&theme_clone);
            (uni, cdp)
        })
        .await
        {
            report.files_written.extend(uni_summary.files_written);
            report.files_written.extend(cdp_updated);
            if !report.files_written.is_empty() {
                report.changed = true;
            }
        }
    }

    if let Some(dir) = temp_dir {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

/// Launch an installed Electron desktop app with loopback CDP enabled and inject the active pack.
pub fn launch_themed_app(app_id: String) -> Result<String, String> {
    let env = runtime_env()?;
    let active_id = uiflow_app::state::read_active_pack(&env.paths)
        .ok()
        .flatten()
        .map(|a| a.pack_id)
        .unwrap_or_else(|| "cyberdeck-kuro".to_string());
    let loaded = load_available_packs(&env.bundled_packs_dir, &env.paths.packs_dir());
    let theme = loaded
        .iter()
        .find(|p| p.id == active_id)
        .or_else(|| loaded.first())
        .ok_or_else(|| "No theme pack available to inject.".to_string())?
        .theme
        .clone();
    crate::electron_cdp::launch_electron_app_themed(&app_id, &theme)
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
/// `uiflowd` is already bound there, storing live hook events and forwarding them
/// to all Studio & overlay windows via Tauri events.
pub fn spawn_embedded_event_bridge(app: AppHandle, runtime: BridgeRuntime) {
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../..")
                .canonicalize()
                .ok()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let plane = Arc::new(ControlPlane::local_default(workspace));
            runtime.set_plane(Arc::clone(&plane));
            let mut rx = plane.event_bus.subscribe();

            let Ok(_handle) = uiflow_control::serve_default_control_api(Arc::clone(&plane)).await
            else {
                // Another daemon (e.g. uiflowd) already owns 127.0.0.1:17777 — fine.
                return;
            };

            while let Ok(event) = rx.recv().await {
                let kind_str = serde_json::to_value(&event.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| format!("{:?}", event.kind));
                let summary = event
                    .payload
                    .get("summary")
                    .or_else(|| event.payload.get("message"))
                    .or_else(|| event.payload.get("tool_name"))
                    .and_then(Value::as_str)
                    .map(|s| truncate_inline(s, 80))
                    .unwrap_or_else(|| kind_str.replace(['.', '_'], " "));
                runtime.push_event(LiveHookEvent {
                    id: event.id.clone(),
                    source: event.source.clone(),
                    kind: kind_str,
                    summary,
                    timestamp: event.timestamp_rfc3339.clone(),
                });
                let _ = app.emit("formadeck:live-event", &event);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_custom_input(id: &str, name: &str, bg: &str, surface: &str, accent: &str) -> CustomPackInput {
        CustomPackInput {
            id: id.to_string(),
            name: name.to_string(),
            tagline: Some("Test tagline".to_string()),
            bg: bg.to_string(),
            surface: surface.to_string(),
            accent: accent.to_string(),
            secondary: "#5eead4".to_string(),
            text: if is_light_hex_bg(bg) { "#1e211d" } else { "#e6edf3" }.to_string(),
            muted: "#7a828f".to_string(),
            font_family: "JetBrains Mono".to_string(),
            font_size: 13.5,
            line_height: 1.55,
            density: "balanced".to_string(),
            tab_width: 4,
            terminal_padding: 12,
        }
    }

    fn temp_runtime_env(tag: &str) -> (PathBuf, RuntimeEnv) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("formadeck-bridge-test-{tag}-{stamp}"));
        let uiflow_home = root.join(".uiflow");
        fs::create_dir_all(&uiflow_home).unwrap();
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packs");
        let mut env = RuntimeEnv::discover(Some(&uiflow_home), None, Some(&bundled))
            .expect("discover temp env");
        env.adapter_dirs.home = root.clone();
        env.adapter_dirs.app_data = root.join("AppData").join("Roaming");
        env.adapter_dirs.local_app_data = root.join("AppData").join("Local");
        env.adapter_dirs.config_home = root.join(".config");
        (root, env)
    }

    #[test]
    fn materialize_custom_pack_aligns_all_manifest_ids() {
        let (root, env) = temp_runtime_env("materialize");
        let cases = vec![
            sample_custom_input("cozy-matcha", "Cozy Matcha", "#f4f1ea", "#ebe6da", "#4e7c59"),
            sample_custom_input("nord-frost", "Nord Frost", "#2e3440", "#3b4252", "#88c0d0"),
            sample_custom_input("solar-paper", "Solar Paper", "#fdf6e3", "#eee8d5", "#268bd2"),
            sample_custom_input("custom-neon-test", "Custom Neon", "#0b0d11", "#141824", "#7c8cff"),
        ];
        for input in cases {
            let dir = materialize_custom_pack(&env, &input).expect("materialize");
            let pack = StarterPack::load_dir(&dir).expect("StarterPack::load_dir");
            assert_eq!(pack.id, input.id);
            assert_eq!(pack.theme.id, input.id);
            assert_eq!(pack.workflow.id, input.id);
            assert_eq!(pack.avatar.id, input.id);
            let expected_light = matches!(input.id.as_str(), "cozy-matcha" | "solar-paper");
            assert_eq!(
                pack.theme.appearance == uiflow_core::AppearanceMode::Light,
                expected_light,
                "appearance mismatch for {}",
                input.id
            );
            let _ = fs::remove_dir_all(&dir);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn apply_and_undo_all_bundled_and_custom_packs_isolated() {
        let (root, env) = temp_runtime_env("apply-undo");

        // Set up isolated fake VS Code, Antigravity, Windows Terminal, Codex, and Gemini configs.
        let vscode_settings = env.adapter_dirs.app_data.join("Code").join("User").join("settings.json");
        let ag_settings = env.adapter_dirs.app_data.join("Antigravity").join("User").join("settings.json");
        let wt_settings = env
            .adapter_dirs
            .local_app_data
            .join("Packages")
            .join("Microsoft.WindowsTerminal_8wekyb3d8bbwe")
            .join("LocalState")
            .join("settings.json");
        let codex_cfg = env.adapter_dirs.home.join(".codex").join("config.toml");
        let gemini_cfg = env.adapter_dirs.home.join(".gemini").join("settings.json");

        for p in [&vscode_settings, &ag_settings, &wt_settings, &codex_cfg, &gemini_cfg] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        fs::write(&vscode_settings, "{\n  \"editor.tabSize\": 2\n}\n").unwrap();
        fs::write(&ag_settings, "{\n  \"editor.tabSize\": 2\n}\n").unwrap();
        fs::write(&wt_settings, "{\n  \"profiles\": { \"defaults\": {}, \"list\": [] },\n  \"schemes\": []\n}\n").unwrap();
        fs::write(&codex_cfg, "model = \"gpt-5\"\n").unwrap();
        fs::write(&gemini_cfg, "{\n}\n").unwrap();

        let mut only_isolated_targets = HashSet::new();
        only_isolated_targets.insert("editor.vscode".to_string());
        only_isolated_targets.insert("editor.antigravity".to_string());
        only_isolated_targets.insert("terminal.windows-terminal".to_string());
        let opts = ApplyOptions {
            dry_run: false,
            headless: true,
            target_filter: Some(only_isolated_targets),
        };

        // 1) Apply all bundled packs.
        for pack_id in [
            "cyberdeck-kuro",
            "cozy-matcha-lofi",
            "minimal-ink",
            "anime-sakura",
            "retro-amber-crt",
        ] {
            let report = app_apply_pack(&env, pack_id, &opts).await.expect("bundled apply");
            assert_eq!(report.pack_id, pack_id);
        }

        // 2) Apply custom packs (including the exact cozy-matcha case that failed before).
        let mut last_tx = None;
        for input in [
            sample_custom_input("cozy-matcha", "Cozy Matcha", "#f4f1ea", "#ebe6da", "#4e7c59"),
            sample_custom_input("nord-frost", "Nord Frost", "#2e3440", "#3b4252", "#88c0d0"),
            sample_custom_input("solar-paper", "Solar Paper", "#fdf6e3", "#eee8d5", "#268bd2"),
        ] {
            let dir = materialize_custom_pack(&env, &input).expect("materialize");
            let report = app_apply_pack(&env, &dir.display().to_string(), &opts)
                .await
                .expect("custom apply");
            assert_eq!(report.pack_id, input.id);
            last_tx = report.tx_id;
            let _ = fs::remove_dir_all(&dir);
        }

        // Verify instant colorCustomizations were actually written to Antigravity & VS Code.
        let ag_after = fs::read_to_string(&ag_settings).unwrap();
        let vs_after = fs::read_to_string(&vscode_settings).unwrap();
        let wt_after = fs::read_to_string(&wt_settings).unwrap();
        assert!(ag_after.contains("workbench.colorCustomizations"));
        assert!(ag_after.contains("FormaDeck Solar Paper"));
        assert!(vs_after.contains("workbench.colorCustomizations"));
        assert!(wt_after.contains("\"name\": \"FormaDeck\""));
        assert!(wt_after.to_lowercase().contains("#fdf6e3"));

        // Verify undo rolls back cleanly without error and restores pre-image.
        let audit = uiflow_control::audit::AuditService::with_ledger(env.paths.audit_ledger()).ok();
        let undo = undo_transaction(&env, audit.as_ref(), &cli_actor(), last_tx.as_deref())
            .await
            .expect("undo");
        assert!(undo.tx_id == last_tx.unwrap());
        let ag_undone = fs::read_to_string(&ag_settings).unwrap();
        assert!(ag_undone.contains("FormaDeck Nord Frost") || !ag_undone.contains("FormaDeck Solar Paper"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_antigravity_and_codex_session_tails() {
        let ag_tail = "broken line\n{\"toolSummary\":\"Running unit tests\"}\n   \n";
        assert_eq!(
            extract_latest_summary_from_jsonl(ag_tail, "Antigravity").as_deref(),
            Some("Running unit tests")
        );
        let codex_tail = "{\"type\":\"session_meta\"}\n{\"payload\":{\"message\":\"Updated config\"}}\n{\"type\":\"turn_context\"}\n";
        assert_eq!(
            extract_latest_summary_from_jsonl(codex_tail, "Codex").as_deref(),
            Some("Updated config")
        );
    }

    #[test]
    fn quick_command_and_docker_action_guards() {
        assert!(run_quick_command("   ".to_string(), None, None).is_err());
        let res = run_quick_command("echo formadeck-ok".to_string(), Some("shell".to_string()), None)
            .expect("echo command");
        assert!(res.ok);
        assert!(res.stdout.to_lowercase().contains("formadeck-ok"));

        assert!(docker_action("my-app".to_string(), "rm".to_string()).is_err());
        assert!(docker_action("bad;name".to_string(), "restart".to_string()).is_err());
    }
}
