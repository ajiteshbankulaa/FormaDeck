//! Lean desktop backend bridge for the FormaDeck Edge Command Rail.
//!
//! Provides real local telemetry (projects, agent sessions, terminal tasks,
//! Docker containers, listening localhost ports, Git diffs/worktrees/commits,
//! deployment targets & GitHub Actions runs), quick command dispatch, and an
//! embedded loopback event ingestion bridge for live agent hook escalations.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter};
use uiflow_control::ControlPlane;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
            .resolve(request_id, approved, "formadeck-rail", note)
        {
            Ok(resp) => Some(serde_json::to_value(resp).map_err(|e| e.to_string())),
            Err(uiflow_core::CoreError::NotFound(_)) => None,
            Err(err) => Some(Err(err.to_string())),
        }
    }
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
pub struct ProjectInfo {
    pub name: String,
    pub path: String,
    pub branch: String,
    pub changed_files: usize,
    pub last_commit: String,
    pub is_git: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployTargetInfo {
    pub provider: String,
    pub config_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRunInfo {
    pub id: String,
    pub title: String,
    pub status: String,
    pub conclusion: String,
    pub branch: String,
    pub url: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentsSnapshot {
    pub repo_root: String,
    pub targets: Vec<DeployTargetInfo>,
    pub ci_runs: Vec<CloudRunInfo>,
    pub local_ports: Vec<ListeningPortInfo>,
    pub docker_containers: Vec<DockerContainerInfo>,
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
pub struct ListeningPortInfo {
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
    pub is_main: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileChange {
    pub path: String,
    pub status: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitInfo {
    pub hash: String,
    pub message: String,
    pub relative_time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDetailsSnapshot {
    pub root: String,
    pub branch: String,
    pub worktrees: Vec<GitWorktreeInfo>,
    pub files: Vec<GitFileChange>,
    pub recent_commits: Vec<GitCommitInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTranscriptEntry {
    pub role: String,
    pub text: String,
    pub time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveActivitySnapshot {
    pub running_apps: Vec<String>,
    pub terminal_tasks: Vec<LiveTerminalTask>,
    pub agent_sessions: Vec<LiveAgentSession>,
    pub docker_containers: Vec<DockerContainerInfo>,
    pub listening_ports: Vec<ListeningPortInfo>,
    pub git: Option<GitRepoInfo>,
    pub recent_events: Vec<LiveHookEvent>,
    pub pending_escalations: Vec<Value>,
    pub checked_at: String,
}

pub(crate) fn find_binary_on_path_in_dirs(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ".ps1"]
    } else {
        &[""]
    };
    for dir in dirs {
        for name in names {
            if cfg!(windows) && name.contains('.') {
                let exact = dir.join(name);
                if exact.is_file() {
                    return Some(exact);
                }
            }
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

pub(crate) fn find_binary_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
    find_binary_on_path_in_dirs(&dirs, names)
}

pub(crate) fn silent_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

fn default_repo_root() -> Option<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .map(strip_windows_verbatim)
        .ok()
        .or_else(|| std::env::current_dir().ok().map(strip_windows_verbatim))
}

pub(crate) fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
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

fn read_file_tail(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn detect_running_process_names() -> BTreeSet<String> {
    crate::connections::processes(&[]).into_iter().collect()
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

fn extract_latest_summary_from_jsonl(tail: &str, source_hint: &str) -> Option<String> {
    for line in tail.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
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
        if !transcript.is_file() {
            continue;
        }
        let Ok(modified) = fs::metadata(&transcript).and_then(|m| m.modified()) else {
            continue;
        };
        if now.duration_since(modified).unwrap_or_default().as_secs() > 86_400 {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        dirs.push((modified, transcript, id));
    }
    dirs.sort_by_key(|a| std::cmp::Reverse(a.0));
    dirs.into_iter()
        .take(4)
        .map(|(modified, transcript, id)| {
            let secs_ago = now.duration_since(modified).unwrap_or_default().as_secs();
            let summary = read_file_tail(&transcript, 16 * 1024)
                .and_then(|tail| extract_latest_summary_from_jsonl(&tail, "Antigravity"))
                .unwrap_or_else(|| "Session active".to_string());
            let status = if secs_ago <= 15 { "active" } else { "idle" }.to_string();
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
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files
        .into_iter()
        .take(3)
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
            let status = if secs_ago <= 15 { "active" } else { "idle" }.to_string();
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

fn inspect_project_dir(path: &Path) -> Option<ProjectInfo> {
    if !path.is_dir() {
        return None;
    }
    let clean = strip_windows_verbatim(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()));
    let name = clean
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("project")
        .to_string();
    let is_git = clean.join(".git").exists();
    if !is_git {
        return Some(ProjectInfo {
            name,
            path: clean.display().to_string(),
            branch: String::new(),
            changed_files: 0,
            last_commit: String::new(),
            is_git: false,
        });
    }
    let root_s = clean.to_string_lossy().to_string();
    let branch = silent_command("git")
        .args(["-C", &root_s, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "HEAD".to_string());
    let changed_files = silent_command("git")
        .args(["-C", &root_s, "status", "--short"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        })
        .unwrap_or(0);
    let last_commit = silent_command("git")
        .args(["-C", &root_s, "log", "-n", "1", "--pretty=format:%s"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| truncate_inline(&String::from_utf8_lossy(&o.stdout), 60))
        .unwrap_or_default();
    Some(ProjectInfo {
        name,
        path: clean.display().to_string(),
        branch,
        changed_files,
        last_commit,
        is_git: true,
    })
}

fn discover_projects_in(roots: &[PathBuf], current_root: Option<&Path>) -> Vec<ProjectInfo> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(cur) = current_root {
        if cur.is_dir() && cur.join(".git").exists() {
            candidates.push(cur.to_path_buf());
        }
    }
    for parent in roots {
        let Ok(entries) = fs::read_dir(parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join(".git").exists() {
                candidates.push(p);
            }
        }
    }

    let mut seen = HashSet::new();
    let mut projects = Vec::new();
    for candidate in candidates {
        if projects.len() >= 12 {
            break;
        }
        let norm = strip_windows_verbatim(
            candidate
                .canonicalize()
                .unwrap_or_else(|_| candidate.clone()),
        );
        let key = norm.to_string_lossy().to_lowercase().replace('\\', "/");
        if seen.insert(key) {
            if let Some(info) = inspect_project_dir(&norm) {
                projects.push(info);
            }
        }
    }
    projects
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScriptInfo {
    pub name: String,
    pub command: String,
    /// `"server"` | `"check"`
    pub kind: String,
}

/// Auto-detect up to 4 safe runnable scripts (`package.json` / `Cargo.toml`) for the active repo.
pub fn detect_project_scripts(repo_root: Option<String>) -> Vec<ProjectScriptInfo> {
    let root = repo_root
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(default_repo_root);
    let Some(dir) = root else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let pkg_path = dir.join("package.json");
    if pkg_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&pkg_path) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(scripts) = val.get("scripts").and_then(Value::as_object) {
                    let priority = ["dev", "start", "serve", "preview", "test", "build", "lint", "typecheck"];
                    for name in priority {
                        if scripts.contains_key(name) {
                            let kind = if matches!(name, "dev" | "start" | "serve" | "preview") {
                                "server"
                            } else {
                                "check"
                            };
                            out.push(ProjectScriptInfo {
                                name: name.to_string(),
                                command: format!("npm run {name}"),
                                kind: kind.to_string(),
                            });
                            if out.len() >= 4 {
                                return out;
                            }
                        }
                    }
                }
            }
        }
    }
    if dir.join("Cargo.toml").is_file() && out.len() < 4 {
        for (name, command, kind) in [
            ("test", "cargo test", "check"),
            ("check", "cargo check", "check"),
            ("run", "cargo run", "server"),
        ] {
            if !out.iter().any(|s| s.name == name) {
                out.push(ProjectScriptInfo {
                    name: name.to_string(),
                    command: command.to_string(),
                    kind: kind.to_string(),
                });
                if out.len() >= 4 {
                    break;
                }
            }
        }
    }
    out
}

/// Launch a validated auto-detected project script inside a terminal window.
pub fn launch_project_script_terminal(
    repo_root: String,
    script_name: String,
) -> Result<String, String> {
    let dir = PathBuf::from(repo_root.trim());
    if repo_root.trim().is_empty() || !dir.is_dir() {
        return Err("Select a valid project folder first.".to_string());
    }
    let scripts = detect_project_scripts(Some(repo_root.clone()));
    let Some(script) = scripts.into_iter().find(|s| s.name == script_name) else {
        return Err(format!("Script '{script_name}' was not detected in this project."));
    };
    #[cfg(windows)]
    {
        if let Some(wt) = find_binary_on_path(&["wt"]) {
            let mut cmd = std::process::Command::new(wt);
            cmd.args(["-d", &dir.display().to_string(), "powershell.exe", "-NoExit", "-NoProfile", "-Command", &script.command]);
            cmd.spawn().map_err(|e| format!("Failed launching terminal: {e}"))?;
        } else {
            let mut cmd = std::process::Command::new("powershell.exe");
            cmd.current_dir(&dir);
            cmd.env("FD_SCRIPT_CMD", &script.command);
            cmd.args(["-NoExit", "-NoProfile", "-Command", "Invoke-Expression $env:FD_SCRIPT_CMD"]);
            cmd.spawn().map_err(|e| format!("Failed launching PowerShell: {e}"))?;
        }
        Ok(format!("Started `{}` in terminal", script.command))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .args(["-a", "Terminal", &dir.display().to_string()])
            .spawn()
            .map_err(|e| format!("Failed opening Terminal: {e}"))?;
        Ok(format!("Opened Terminal for `{}`", script.command))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("x-terminal-emulator")
            .current_dir(&dir)
            .args(["-e", "sh", "-c", &format!("{}; exec sh", script.command)])
            .spawn()
            .map_err(|e| format!("Failed opening terminal: {e}"))?;
        Ok(format!("Started `{}` in terminal", script.command))
    }
}

/// Auto-discover local git projects starting with the active workspace.
pub fn list_projects() -> Vec<ProjectInfo> {
    let current = default_repo_root();
    let mut roots = Vec::new();
    if let Some(home) = user_home_dir() {
        for sub in ["Desktop", "Projects", "dev", "code", "src"] {
            let p = home.join(sub);
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    discover_projects_in(&roots, current.as_deref())
}

fn detect_deploy_targets(root: &Path) -> Vec<DeployTargetInfo> {
    let mut out = Vec::new();
    let checks = [
        ("vercel.json", "Vercel"),
        ("wrangler.toml", "Cloudflare Workers"),
        ("wrangler.jsonc", "Cloudflare Workers"),
        ("fly.toml", "Fly.io"),
        ("netlify.toml", "Netlify"),
        ("railway.json", "Railway"),
        ("render.yaml", "Render"),
        ("Dockerfile", "Docker"),
        ("docker-compose.yml", "Docker Compose"),
        ("docker-compose.yaml", "Docker Compose"),
    ];
    let mut seen_providers = HashSet::new();
    for (file, provider) in checks {
        if root.join(file).is_file() && seen_providers.insert(provider) {
            out.push(DeployTargetInfo {
                provider: provider.to_string(),
                config_file: file.to_string(),
            });
        }
    }
    let wf_dir = root.join(".github").join("workflows");
    if wf_dir.is_dir() {
        let count = fs::read_dir(&wf_dir)
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let name = e.file_name().to_string_lossy().to_lowercase();
                        name.ends_with(".yml") || name.ends_with(".yaml")
                    })
                    .count()
            })
            .unwrap_or(0);
        if count > 0 {
            out.push(DeployTargetInfo {
                provider: "GitHub Actions".to_string(),
                config_file: format!("{count} workflow(s)"),
            });
        }
    }
    out
}

fn query_gh_runs(root: &Path) -> Vec<CloudRunInfo> {
    if find_binary_on_path(&["gh"]).is_none() || !root.join(".git").exists() {
        return Vec::new();
    }
    let Ok(out) = silent_command("gh")
        .current_dir(root)
        .args([
            "run",
            "list",
            "--limit",
            "5",
            "--json",
            "databaseId,displayTitle,status,conclusion,headBranch,url,updatedAt",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|v| {
            let id = v
                .get("databaseId")
                .map(|x| x.to_string())
                .unwrap_or_default();
            if id.is_empty() {
                return None;
            }
            Some(CloudRunInfo {
                id,
                title: v
                    .get("displayTitle")
                    .and_then(Value::as_str)
                    .unwrap_or("Workflow")
                    .to_string(),
                status: v
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string(),
                conclusion: v
                    .get("conclusion")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                branch: v
                    .get("headBranch")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: v
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                updated_at: v
                    .get("updatedAt")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

/// Inspect detected deploy providers, recent GitHub Actions runs, localhost ports, and Docker.
pub fn deployments_status(repo_root: Option<String>) -> DeploymentsSnapshot {
    let root = repo_root
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(default_repo_root)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let clean = strip_windows_verbatim(root.canonicalize().unwrap_or(root));
    let targets = detect_deploy_targets(&clean);
    let ci_runs = query_gh_runs(&clean);
    let local_ports = query_listening_dev_ports();
    let running_apps = detect_running_process_names();
    let docker_containers =
        if find_binary_on_path(&["docker"]).is_some() && running_apps.contains("Docker") {
            query_docker_containers()
        } else {
            Vec::new()
        };
    DeploymentsSnapshot {
        repo_root: clean.display().to_string(),
        targets,
        ci_runs,
        local_ports,
        docker_containers,
    }
}

/// Live running dev apps, terminal tasks, Antigravity/Codex sessions, Docker containers,
/// Git status, and live hook events.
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
    let listening_ports = query_listening_dev_ports();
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
        listening_ports,
        git,
        recent_events: runtime.recent_events(),
        pending_escalations: runtime.pending_escalations(),
        checked_at: secs.to_string(),
    }
}

/// Run a quick command (`shell`, `codex`, `gemini`, `claude`, or `opencode`) with a 30s timeout.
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
        .or_else(default_repo_root)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let mode = target.unwrap_or_else(|| "shell".to_string()).to_lowercase();
    if mode == "shell" {
        let repo_policy = crate::governance::get_policy_for_repo(&workdir.display().to_string());
        if !repo_policy.allow_shell || repo_policy.profile == "review-only" {
            return Err(format!(
                "Shell commands blocked by project policy ({}). Update Policy in Projects to allow shell.",
                repo_policy.profile
            ));
        }
    }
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
        "claude" => {
            let mut c = silent_command("claude");
            c.args(["-p", trimmed]);
            c
        }
        "opencode" => {
            let mut c = silent_command("opencode");
            c.args(["run", trimmed]);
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
    let timeout = Duration::from_secs(30);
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
            "freebuff" => "Freebuff",
            "github desktop" => "GitHubDesktop",
            "github copilot" => "Copilot",
            "gemini cli" => "Gemini",
            "antigravity" => "Antigravity",
            "vs code" | "vscode" | "code" => "Code",
            "windows terminal" | "terminal" | "wt" => "WindowsTerminal",
            "codex" | "codex cli" => "Codex",
            _ => app_name.trim(),
        };
        if proc_hint.is_empty() || proc_hint.len() > 100 ||
            !proc_hint.chars().all(|c| c.is_alphanumeric() || " _.-".contains(c)) {
            return Err("Invalid application name.".into());
        }
        let script = r#"
            $ws = New-Object -ComObject WScript.Shell
            $names = @($env:FD_FOCUS_NAME)
            if ($env:FD_FOCUS_NAME -eq 'Freebuff') { $names += @('Freebuff-desktop','codebuff','codebuff-desktop') }
            if ($env:FD_FOCUS_NAME -eq 'Code') { $names += 'Code - Insiders' }
            $p = Get-Process -Name $names -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
            if ($p -and $ws.AppActivate($p.Id)) { 'focused' } else { 'missing' }
        "#;
        let out = silent_command("powershell")
            .env("FD_FOCUS_NAME", proc_hint)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
            .map_err(|err| format!("Focus command failed: {err}"))?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text == "missing" && proc_hint == "WindowsTerminal" {
            let _ = silent_command("wt.exe").spawn();
            return Ok("Launched Windows Terminal.".to_string());
        }
        if text == "focused" { Ok(format!("Focused {app_name}.")) } else { Err(format!("No focusable {app_name} window.")) }
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Err(format!("Window focus is only supported on Windows ({app_name})."))
    }
}

fn resolve_repo_root(repo_root: Option<String>) -> Result<PathBuf, String> {
    let candidate = repo_root
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(default_repo_root)
        .ok_or_else(|| "Could not determine repository root.".to_string())?;
    let clean = strip_windows_verbatim(candidate.canonicalize().unwrap_or(candidate));
    if !clean.is_dir() {
        return Err(format!("Repository directory does not exist: {}", clean.display()));
    }
    let out = silent_command("git")
        .args(["-C", &clean.to_string_lossy(), "rev-parse", "--show-toplevel"])
        .output()
        .map_err(|err| format!("Failed running git: {err}"))?;
    if !out.status.success() {
        return Err(format!("Not a git repository: {}", clean.display()));
    }
    let top = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(strip_windows_verbatim(PathBuf::from(top)))
}

fn is_dev_port(port: u16) -> bool {
    matches!(
        port,
        1420 | 5173 | 5432 | 6379 | 27017 | 3000..=3999 | 4000..=4999 | 5000..=5999 | 8000..=8999 | 9000..=9999
    )
}

pub(crate) fn is_allowed_dev_listener(port: u16, pid: u32, process_name: &str) -> bool {
    if pid == 0 || pid == 4 || pid == std::process::id() {
        return false;
    }
    let lower = process_name.trim().to_ascii_lowercase();
    let base = lower.strip_suffix(".exe").unwrap_or(&lower);
    let excluded = [
        "uiflow-studio-tauri",
        "formadeck",
        "mdnsresponder",
        "applemobiledeviceservice",
        "jhi_service",
        "customcursor",
        "antigravity",
        "svchost",
        "lsass",
        "services",
        "wininit",
        "spoolsv",
        "searchhost",
        "smss",
        "csrss",
        "system",
        "idle",
        "msedge",
        "chrome",
        "firefox",
        "discord",
        "slack",
        "spotify",
        "onedrive",
    ];
    if excluded.contains(&base) || matches!(port, 17777 | 17779) {
        return false;
    }
    let dev_runtimes = [
        "node",
        "bun",
        "deno",
        "vite",
        "next-server",
        "python",
        "python3",
        "uvicorn",
        "gunicorn",
        "ruby",
        "rails",
        "php",
        "java",
        "dotnet",
        "go",
        "cargo",
        "postgres",
        "mysqld",
        "mongod",
        "redis-server",
        "nginx",
        "caddy",
        "docker-proxy",
        "com.docker.backend",
        "ngrok",
        "cloudflared",
    ];
    is_dev_port(port) || dev_runtimes.contains(&base)
}

fn query_listening_dev_ports() -> Vec<ListeningPortInfo> {
    #[cfg(windows)]
    {
        let script = r#"
$skip = @('system','idle','svchost','lsass','services','wininit','spoolsv','searchhost','smss','csrss')
$procs = @{}
Get-Process -ErrorAction SilentlyContinue | ForEach-Object { $procs[$_.Id] = $_.ProcessName }
Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
  Where-Object { $_.LocalPort -ge 1024 -and $_.LocalPort -le 65535 } |
  ForEach-Object {
    $pname = if ($procs.ContainsKey([int]$_.OwningProcess)) { $procs[[int]$_.OwningProcess] } else { 'unknown' }
    if ($skip -notcontains $pname.ToLower()) {
      [PSCustomObject]@{ port = [int]$_.LocalPort; pid = [int]$_.OwningProcess; processName = $pname }
    }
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
        let mut seen = HashSet::new();
        let mut ports: Vec<ListeningPortInfo> = items
            .into_iter()
            .filter_map(|v| {
                let port = v.get("port")?.as_u64()? as u16;
                let pid = v.get("pid")?.as_u64()? as u32;
                let process_name = v.get("processName")?.as_str()?.trim().to_string();
                if !is_allowed_dev_listener(port, pid, &process_name) {
                    return None;
                }
                if !seen.insert((port, pid)) {
                    return None;
                }
                Some(ListeningPortInfo {
                    port,
                    pid,
                    process_name,
                    url: format!("http://127.0.0.1:{port}"),
                })
            })
            .collect();
        ports.sort_by_key(|p| (!is_dev_port(p.port), p.port, p.pid));
        ports.truncate(12);
        ports
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Safely terminate a local dev process (blocks critical system PIDs and self).
pub fn kill_process(pid: u32) -> Result<String, String> {
    if pid == 0 || pid == 4 || pid == std::process::id() {
        return Err(format!("Refusing to terminate protected PID {pid}."));
    }
    #[cfg(windows)]
    {
        let out = silent_command("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output()
            .map_err(|err| format!("Failed running taskkill: {err}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                format!("Could not stop PID {pid}")
            } else {
                err
            });
        }
        Ok(format!("Stopped PID {pid}."))
    }
    #[cfg(not(windows))]
    {
        let out = silent_command("kill")
            .args(["-TERM", &pid.to_string()])
            .output()
            .map_err(|err| format!("Failed running kill: {err}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                format!("Could not stop PID {pid}")
            } else {
                err
            });
        }
        Ok(format!("Stopped PID {pid}."))
    }
}

fn spawn_browser(url: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        silent_command("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .map_err(|err| format!("Failed opening browser: {err}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        silent_command("open")
            .arg(url)
            .spawn()
            .map_err(|err| format!("Failed opening browser: {err}"))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        silent_command("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|err| format!("Failed opening browser: {err}"))?;
    }
    Ok(format!("Opened {url}."))
}

fn has_unsafe_url_chars(url: &str) -> bool {
    url.chars().any(|c| {
        c.is_whitespace() || matches!(c, '&' | '|' | ';' | '"' | '\'' | '`' | '$' | '<' | '>')
    })
}

/// Open a validated localhost URL in the user's default browser.
pub fn open_local_url(url: String) -> Result<String, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://127.0.0.1:") || trimmed.starts_with("http://localhost:")) {
        return Err("Only localhost HTTP URLs (127.0.0.1 or localhost) may be opened.".to_string());
    }
    if has_unsafe_url_chars(trimmed) {
        return Err("URL contains invalid characters.".to_string());
    }
    spawn_browser(trimmed)
}

/// Open a validated HTTPS URL (e.g. GitHub Actions workflow runs) in the default browser.
pub fn open_external_url(url: String) -> Result<String, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Only https:// URLs may be opened.".to_string());
    }
    if has_unsafe_url_chars(trimmed) {
        return Err("URL contains invalid characters.".to_string());
    }
    spawn_browser(trimmed)
}

fn parse_worktrees_porcelain(raw: &str) -> Vec<GitWorktreeInfo> {
    let mut out = Vec::new();
    let mut path = String::new();
    let mut head = String::new();
    let mut branch = String::new();
    let flush = |out: &mut Vec<GitWorktreeInfo>,
                 path: &mut String,
                 head: &mut String,
                 branch: &mut String| {
        if !path.is_empty() {
            let is_main = out.is_empty();
            let short_head: String = head.chars().take(7).collect();
            let clean_branch = branch
                .strip_prefix("refs/heads/")
                .unwrap_or(branch.as_str())
                .to_string();
            out.push(GitWorktreeInfo {
                path: strip_windows_verbatim(PathBuf::from(path.as_str()))
                    .display()
                    .to_string(),
                branch: if clean_branch.is_empty() {
                    if short_head.is_empty() {
                        "detached".to_string()
                    } else {
                        short_head.clone()
                    }
                } else {
                    clean_branch
                },
                head: short_head,
                is_main,
            });
            path.clear();
            head.clear();
            branch.clear();
        }
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut out, &mut path, &mut head, &mut branch);
        } else if let Some(rest) = trimmed.strip_prefix("worktree ") {
            path = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            head = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            branch = rest.trim().to_string();
        }
    }
    flush(&mut out, &mut path, &mut head, &mut branch);
    out
}

fn add_numstat_counts(map: &mut std::collections::HashMap<String, (u32, u32)>, raw: &str) {
    for line in raw.lines() {
        let mut parts = line.split('\t');
        let Some(add_s) = parts.next() else { continue };
        let Some(del_s) = parts.next() else { continue };
        let Some(path) = parts.next() else { continue };
        let added = add_s.trim().parse::<u32>().unwrap_or(0);
        let removed = del_s.trim().parse::<u32>().unwrap_or(0);
        let entry = map.entry(path.trim().replace('\\', "/")).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(added);
        entry.1 = entry.1.saturating_add(removed);
    }
}

/// Inspect Git branch, worktrees, changed files (+add/-del), and recent commits.
pub fn git_details(repo_root: Option<String>) -> Result<GitDetailsSnapshot, String> {
    let root = resolve_repo_root(repo_root)?;
    let root_s = root.to_string_lossy().to_string();

    let branch = silent_command("git")
        .args(["-C", &root_s, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "HEAD".to_string());

    let wt_raw = silent_command("git")
        .args(["-C", &root_s, "worktree", "list", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let worktrees = parse_worktrees_porcelain(&wt_raw);

    let mut numstats = std::collections::HashMap::<String, (u32, u32)>::new();
    for args in [
        vec!["-C", root_s.as_str(), "-c", "core.quotePath=false", "diff", "--numstat"],
        vec!["-C", root_s.as_str(), "-c", "core.quotePath=false", "diff", "--cached", "--numstat"],
    ] {
        if let Ok(o) = silent_command("git").args(args).output() {
            if o.status.success() {
                add_numstat_counts(&mut numstats, &String::from_utf8_lossy(&o.stdout));
            }
        }
    }

    let status_raw = silent_command("git")
        .args(["-C", &root_s, "-c", "core.quotePath=false", "status", "--porcelain", "-uall"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .ok_or_else(|| "Unable to read Git status".to_string())?;
    let files: Vec<GitFileChange> = status_raw
        .lines()
        .filter(|l| l.len() >= 4)
        .map(|l| {
            let code = l[..2].trim();
            let status = if code.is_empty() { "M" } else { code }.to_string();
            let raw_path = l[3..].trim();
            let path = raw_path
                .split(" -> ")
                .last()
                .unwrap_or(raw_path)
                .trim_matches('"')
                .replace('\\', "/");
            let (added, removed) = numstats.get(&path).copied().unwrap_or((0, 0));
            GitFileChange {
                path,
                status,
                added,
                removed,
            }
        })
        .take(80)
        .collect();

    let log_raw = silent_command("git")
        .args(["-C", &root_s, "log", "-n", "5", "--pretty=format:%h|%s|%cr"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let recent_commits = log_raw
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            let hash = parts.next()?.trim().to_string();
            let message = parts.next()?.trim().to_string();
            let relative_time = parts.next().unwrap_or("").trim().to_string();
            if hash.is_empty() {
                return None;
            }
            Some(GitCommitInfo {
                hash,
                message,
                relative_time,
            })
        })
        .collect();

    Ok(GitDetailsSnapshot {
        root: root.display().to_string(),
        branch,
        worktrees,
        files,
        recent_commits,
    })
}

fn cap_diff_output(raw: String) -> String {
    const MAX_CHARS: usize = 12_000;
    if raw.chars().count() <= MAX_CHARS {
        raw
    } else {
        let mut cut: String = raw.chars().take(MAX_CHARS).collect();
        cut.push_str("\n…(diff truncated)");
        cut
    }
}

/// Return a unified diff for a single relative file path (capped to 12 KB).
pub fn git_file_diff(repo_root: Option<String>, file_path: String) -> Result<String, String> {
    let rel = file_path.trim().replace('\\', "/");
    if rel.is_empty()
        || Path::new(&rel).is_absolute()
        || rel.starts_with('/')
        || rel.contains(':')
        || rel.split('/').any(|seg| seg == "..")
    {
        return Err("Invalid file path for diff.".to_string());
    }
    let root = resolve_repo_root(repo_root)?;
    let root_s = root.to_string_lossy().to_string();

    let out_head = silent_command("git")
        .args(["-C", &root_s, "--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "HEAD", "--", &rel])
        .output()
        .map_err(|err| format!("git diff failed: {err}"))?;
    if out_head.status.success() {
        let text = String::from_utf8_lossy(&out_head.stdout).into_owned();
        if !text.trim().is_empty() {
            return Ok(cap_diff_output(text));
        }
    }

    let out_wt = silent_command("git")
        .args(["-C", &root_s, "--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "--", &rel])
        .output()
        .map_err(|err| format!("git diff failed: {err}"))?;
    if out_wt.status.success() {
        let text = String::from_utf8_lossy(&out_wt.stdout).into_owned();
        if !text.trim().is_empty() {
            return Ok(cap_diff_output(text));
        }
    }

    let full = root.join(&rel);
    let untracked = silent_command("git")
        .args(["-C", &root_s, "--literal-pathspecs", "ls-files", "--others", "--exclude-standard", "--", &rel])
        .output().map_err(|err| err.to_string())?;
    if untracked.status.success() && !untracked.stdout.is_empty() && full.is_file() {
        let canonical = full.canonicalize().map_err(|err|err.to_string())?;
        if !canonical.starts_with(root.canonicalize().map_err(|err|err.to_string())?) || full.is_symlink() {
            return Err("External files and symlinks cannot be previewed.".into());
        }
        if full.metadata().map_err(|err|err.to_string())?.len() > 1_000_000 {
            return Err("File exceeds the preview limit.".into());
        }
        let content = fs::read_to_string(&canonical)
            .map_err(|err| format!("Could not read untracked file: {err}"))?;
        let prefixed = content
            .lines()
            .take(250)
            .map(|l| format!("+{l}"))
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(cap_diff_output(format!(
            "--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1 @@\n{prefixed}"
        )));
    }
    Ok("(no diff output)".to_string())
}

fn is_valid_branch_name(branch: &str) -> bool {
    !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.contains("..")
        && !branch.ends_with('/')
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
}

/// Create an isolated sibling Git worktree on a new or existing branch.
pub fn git_create_worktree(
    repo_root: Option<String>,
    branch: String,
) -> Result<GitWorktreeInfo, String> {
    let br = branch.trim();
    if !is_valid_branch_name(br) {
        return Err("Invalid branch name. Use letters, digits, -, _, /, or .".to_string());
    }
    let root = resolve_repo_root(repo_root)?;
    let root_s = root.to_string_lossy().to_string();
    let parent = root
        .parent()
        .ok_or_else(|| "Repository has no parent directory for sibling worktree.".to_string())?;
    let repo_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repo");
    let sanitized: String = br
        .chars()
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect();
    let wt_path = parent.join(format!("{repo_name}-wt-{sanitized}"));
    let wt_s = wt_path.to_string_lossy().to_string();

    let branch_exists = silent_command("git")
        .args(["-C", &root_s, "show-ref", "--verify", "--quiet", &format!("refs/heads/{br}")])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let out = if branch_exists {
        silent_command("git")
            .args(["-C", &root_s, "worktree", "add", &wt_s, br])
            .output()
    } else {
        silent_command("git")
            .args(["-C", &root_s, "worktree", "add", "-b", br, &wt_s])
            .output()
    }
    .map_err(|err| format!("Failed creating worktree: {err}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "git worktree add failed.".to_string()
        } else {
            err
        });
    }

    let head = silent_command("git")
        .args(["-C", &wt_s, "rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    Ok(GitWorktreeInfo {
        path: strip_windows_verbatim(wt_path).display().to_string(),
        branch: br.to_string(),
        head,
        is_main: false,
    })
}

/// Remove a non-main Git worktree listed by `git worktree list --porcelain`.
pub fn git_remove_worktree(
    repo_root: Option<String>,
    worktree_path: String,
) -> Result<String, String> {
    let root = resolve_repo_root(repo_root)?;
    let root_s = root.to_string_lossy().to_string();
    let wt_raw = silent_command("git")
        .args(["-C", &root_s, "worktree", "list", "--porcelain"])
        .output()
        .map_err(|err| format!("Failed listing worktrees: {err}"))?;
    let worktrees = parse_worktrees_porcelain(&String::from_utf8_lossy(&wt_raw.stdout));
    let target_norm = strip_windows_verbatim(
        PathBuf::from(worktree_path.trim())
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(worktree_path.trim())),
    )
    .to_string_lossy()
    .replace('\\', "/")
    .to_lowercase();

    let matched = worktrees.iter().find(|w| {
        let norm = strip_windows_verbatim(
            PathBuf::from(&w.path)
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from(&w.path)),
        )
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase();
        norm == target_norm
    });

    let Some(entry) = matched else {
        return Err("Worktree path is not registered with this repository.".to_string());
    };
    if entry.is_main {
        return Err("Refusing to remove the main repository worktree.".to_string());
    }

    let out = silent_command("git")
        .args(["-C", &root_s, "worktree", "remove", &entry.path])
        .output()
        .map_err(|err| format!("Failed removing worktree: {err}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "git worktree remove failed.".to_string()
        } else {
            err
        });
    }
    Ok(format!("Removed worktree {}.", entry.branch))
}

/// Stage all changes and create a commit in the specified repository/worktree.
pub fn git_commit_all(repo_root: Option<String>, message: String) -> Result<String, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("Commit message cannot be empty.".to_string());
    }
    let root = resolve_repo_root(repo_root)?;
    let root_s = root.to_string_lossy().to_string();
    let add_out = silent_command("git")
        .args(["-C", &root_s, "add", "-A"])
        .output()
        .map_err(|err| format!("git add failed: {err}"))?;
    if !add_out.status.success() {
        return Err(String::from_utf8_lossy(&add_out.stderr).trim().to_string());
    }
    let commit_out = silent_command("git")
        .args(["-C", &root_s, "commit", "-m", msg])
        .output()
        .map_err(|err| format!("git commit failed: {err}"))?;
    if !commit_out.status.success() {
        let err = String::from_utf8_lossy(&commit_out.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&commit_out.stdout).trim().to_string();
        return Err(if !err.is_empty() { err } else { out });
    }
    Ok(format!("Committed: {}", truncate_inline(msg, 60)))
}

fn strip_created_completed_prefix(raw: &str) -> (&str, Option<String>) {
    let mut rest = raw.trim_start();
    let mut extracted_time: Option<String> = None;
    for prefix in ["Created At:", "Completed At:"] {
        if let Some(after) = rest.strip_prefix(prefix) {
            let after = after.trim_start();
            let end = after
                .find(|c: char| c.is_whitespace())
                .unwrap_or(after.len());
            let ts = &after[..end];
            if extracted_time.is_none() {
                if let Some(t_idx) = ts.find('T') {
                    let t: String = ts[t_idx + 1..].chars().take(8).collect();
                    if !t.is_empty() {
                        extracted_time = Some(t);
                    }
                }
            }
            rest = after[end..].trim_start();
        }
    }
    (rest, extracted_time)
}

fn truncate_multiline(text: &str, max_chars: usize) -> String {
    let normalized = text.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn extract_content_blocks_text(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if item.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    let t = t.trim();
                    if !t.is_empty() {
                        parts.push(t);
                    }
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join("\n\n"));
        }
    }
    None
}

/// Parse the tail of an Antigravity, Codex, or Claude JSONL transcript into clean, readable entries.
pub fn parse_transcript_tail(tail: &str, max_entries: usize) -> Vec<SessionTranscriptEntry> {
    let mut entries: Vec<SessionTranscriptEntry> = Vec::new();
    for line in tail.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let kind = val
            .pointer("/type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let source = val
            .pointer("/source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if matches!(
            kind,
            "session_meta"
                | "turn_context"
                | "token_count"
                | "usage"
                | "heartbeat"
                | "SYSTEM_MESSAGE"
                | "CONTEXT_SUMMARY"
        ) || source == "SYSTEM"
        {
            continue;
        }

        let explicit_role = val
            .pointer("/role")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/payload/role").and_then(Value::as_str))
            .or_else(|| val.pointer("/message/role").and_then(Value::as_str))
            .unwrap_or("")
            .trim();
        let tool_name = val
            .pointer("/tool_name")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/tool").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let role = if kind == "USER_INPUT" || source == "USER_EXPLICIT" || explicit_role == "user" {
            "user".to_string()
        } else if kind == "PLANNER_RESPONSE"
            || source == "MODEL" && kind != "GENERIC"
            || matches!(explicit_role, "assistant" | "model" | "agent_message")
        {
            "assistant".to_string()
        } else if kind == "GENERIC" {
            tool_name.unwrap_or("tool").to_string()
        } else if !explicit_role.is_empty() {
            explicit_role.to_string()
        } else if let Some(tn) = tool_name {
            tn.to_string()
        } else if !kind.is_empty() {
            kind.to_string()
        } else {
            "step".to_string()
        };

        let is_chat = role == "user" || role == "assistant";
        let raw_text_owned: Option<String> = val
            .pointer("/toolSummary")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/args/toolSummary").and_then(Value::as_str))
            .or_else(|| val.pointer("/payload/message").and_then(Value::as_str))
            .or_else(|| val.pointer("/payload/summary").and_then(Value::as_str))
            .or_else(|| val.pointer("/summary").and_then(Value::as_str))
            .or_else(|| val.pointer("/message").and_then(Value::as_str))
            .or_else(|| val.pointer("/content").and_then(Value::as_str))
            .or_else(|| val.pointer("/text").and_then(Value::as_str))
            .map(str::to_string)
            .or_else(|| val.pointer("/message/content").and_then(extract_content_blocks_text))
            .or_else(|| val.pointer("/payload/content").and_then(extract_content_blocks_text))
            .or_else(|| val.pointer("/content").and_then(extract_content_blocks_text))
            .or_else(|| tool_name.map(str::to_string));

        let Some(text_raw) = raw_text_owned else {
            continue;
        };
        if text_raw.contains("<SYSTEM_MESSAGE>")
            || text_raw.contains("The following is a <SYSTEM_MESSAGE>")
            || text_raw.contains("[plan review]")
            || text_raw.contains("[plan review due]")
        {
            continue;
        }

        let (cleaned, prefix_time) = if !is_chat || kind == "GENERIC" {
            strip_created_completed_prefix(&text_raw)
        } else {
            (text_raw.trim(), None)
        };
        if !is_chat || kind == "GENERIC" {
            let trimmed_clean = cleaned.trim();
            if trimmed_clean.is_empty()
                || trimmed_clean.eq_ignore_ascii_case("ok")
                || trimmed_clean.starts_with("Tool is running as a background task")
                || trimmed_clean.starts_with("Showing lines ")
            {
                continue;
            }
        }

        let text = if is_chat {
            truncate_multiline(cleaned, 1400)
        } else {
            truncate_inline(cleaned, 140)
        };
        if text.is_empty() || matches!(text.as_str(), "session_meta" | "turn_context") {
            continue;
        }

        let time = val
            .pointer("/timestamp")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/time").and_then(Value::as_str))
            .unwrap_or("")
            .trim()
            .to_string();
        let short_time = if !time.is_empty() {
            if let Some(t_idx) = time.find('T') {
                time[t_idx + 1..].chars().take(8).collect()
            } else {
                time.chars().take(8).collect()
            }
        } else {
            prefix_time.unwrap_or_default()
        };
        if let Some(last) = entries.last() {
            if last.role == role && last.text == text {
                continue;
            }
        }
        entries.push(SessionTranscriptEntry {
            role,
            text,
            time: short_time,
        });
    }
    if entries.len() > max_entries {
        entries.split_off(entries.len() - max_entries)
    } else {
        entries
    }
}

/// Read the last 12 parsed steps from an Antigravity or Codex session JSONL log.
pub fn session_transcript(
    source: String,
    session_id: String,
) -> Result<Vec<SessionTranscriptEntry>, String> {
    let home = user_home_dir().ok_or_else(|| "Could not resolve home directory.".to_string())?;
    let needle = session_id.trim();
    if needle.is_empty() {
        return Err("Session ID cannot be empty.".to_string());
    }
    let src = source.trim().to_lowercase();
    let target_file = if src.contains("antigravity") {
        let brain_dir = home.join(".gemini").join("antigravity").join("brain");
        let entries = fs::read_dir(&brain_dir)
            .map_err(|err| format!("Could not read Antigravity brain directory: {err}"))?;
        let mut found = None;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(needle) {
                let candidate = entry
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if candidate.is_file() {
                    found = Some(candidate);
                    break;
                }
            }
        }
        found
    } else {
        let root = home.join(".codex").join("sessions");
        let mut files = Vec::new();
        collect_jsonl_files(&root, 4, &mut files);
        files.sort_by_key(|a| std::cmp::Reverse(a.0));
        files
            .into_iter()
            .find(|(_, p)| {
                p.file_stem()
                    .and_then(|s| s.to_str())
                    .map(|stem| stem.ends_with(needle) || stem.contains(needle))
                    .unwrap_or(false)
            })
            .map(|(_, p)| p)
    };
    let Some(path) = target_file else {
        return Err(format!("Transcript not found for {source} session '{needle}'."));
    };
    let tail = read_file_tail(&path, 48 * 1024)
        .ok_or_else(|| "Could not read transcript file.".to_string())?;
    Ok(parse_transcript_tail(&tail, 12))
}

fn query_git_status() -> Option<GitRepoInfo> {
    let root = default_repo_root()?;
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

/// Start an embedded loopback control API (`127.0.0.1:17777`) when no external
/// `uiflowd` is already bound there, storing live hook events and forwarding them
/// to the Edge Rail via Tauri events.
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
            let workspace = default_repo_root()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let plane = Arc::new(ControlPlane::local_default(workspace));
            runtime.set_plane(Arc::clone(&plane));
            let mut rx = plane.event_bus.subscribe();

            let Ok(_handle) = uiflow_control::serve_default_control_api(Arc::clone(&plane)).await
            else {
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
                if kind_str.contains("escalation") {
                    crate::escalation::dispatch_if_enabled(
                        "approval",
                        &format!("{} requested approval", event.source),
                        &summary,
                        "",
                    );
                }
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

    #[test]
    fn kill_process_blocks_unsafe_pids() {
        assert!(kill_process(0).is_err());
        assert!(kill_process(4).is_err());
        assert!(kill_process(std::process::id()).is_err());
    }

    #[test]
    fn open_local_and_external_url_guards() {
        assert!(open_local_url("https://example.com".to_string()).is_err());
        assert!(open_local_url("http://127.0.0.1:3000 & calc".to_string()).is_err());
        assert!(open_local_url("file:///c:/windows".to_string()).is_err());
        assert!(open_local_url("http://127.0.0.1:3000;ls".to_string()).is_err());

        assert!(open_external_url("http://github.com".to_string()).is_err());
        assert!(open_external_url("https://github.com/a/b & calc".to_string()).is_err());
        assert!(open_external_url("javascript:alert(1)".to_string()).is_err());
    }

    #[test]
    fn detect_deploy_targets_finds_providers() {
        let base = std::env::temp_dir().join(format!(
            "formadeck-deploy-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(base.join(".github").join("workflows")).unwrap();
        fs::write(base.join("vercel.json"), "{}").unwrap();
        fs::write(base.join("Dockerfile"), "FROM scratch\n").unwrap();
        fs::write(base.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();

        let found = detect_deploy_targets(&base);
        let providers: Vec<&str> = found.iter().map(|t| t.provider.as_str()).collect();
        assert!(providers.contains(&"Vercel"));
        assert!(providers.contains(&"Docker"));
        assert!(providers.contains(&"GitHub Actions"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn list_projects_discovers_git_repos_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "formadeck-projects-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let alpha = base.join("alpha");
        let beta = base.join("beta");
        fs::create_dir_all(alpha.join(".git")).unwrap();
        fs::create_dir_all(&beta).unwrap();

        let found = discover_projects_in(std::slice::from_ref(&base), None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "alpha");
        assert!(found[0].is_git);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_transcript_tail_extracts_recent_steps() {
        let raw = concat!(
            "{\"type\":\"session_meta\",\"summary\":\"ignore me\"}\n",
            "{\"type\":\"turn_context\",\"summary\":\"ignore too\"}\n",
            "{\"role\":\"user\",\"content\":\"Fix the sidebar tabs\",\"timestamp\":\"2026-12-26T14:01:02Z\"}\n",
            "{\"tool_name\":\"edit_file\",\"toolSummary\":\"Updated CommandRail\",\"timestamp\":\"2026-12-26T14:01:15Z\"}\n",
            "{\"tool_name\":\"edit_file\",\"toolSummary\":\"Updated CommandRail\",\"timestamp\":\"2026-12-26T14:01:16Z\"}\n",
            "{\"payload\":{\"role\":\"assistant\",\"message\":\"All checks passing\"},\"timestamp\":\"2026-12-26T14:01:30Z\"}\n"
        );
        let parsed = parse_transcript_tail(raw, 10);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].role, "user");
        assert_eq!(parsed[0].text, "Fix the sidebar tabs");
        assert_eq!(parsed[0].time, "14:01:02");
        assert_eq!(parsed[1].role, "edit_file");
        assert_eq!(parsed[1].text, "Updated CommandRail");
        assert_eq!(parsed[2].role, "assistant");
        assert_eq!(parsed[2].text, "All checks passing");
    }

    #[test]
    fn parse_transcript_tail_cleans_antigravity_generic_and_system_noise() {
        let raw = concat!(
            "{\"source\":\"SYSTEM\",\"type\":\"SYSTEM_MESSAGE\",\"content\":\"The following is a <SYSTEM_MESSAGE> noise\"}\n",
            "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"Clean up the viewer\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"Created At: 2026-12-27T21:52:16-05:00 Completed At: 2026-12-27T21:52:42-05:00 OK\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"Created At: 2026-12-27T21:52:48-05:00 Tool is running as a background task with task id: abc\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"Created At: 2026-12-27T21:53:28-05:00 Completed At: 2026-12-27T21:53:28-05:00 Showing lines 1-20 of 50\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"content\":\"Created At: 2026-12-27T21:52:08-05:00 Completed At: 2026-12-27T21:52:10-05:00 Applied 2 edits in adapters.rs\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"content\":\"Done!\\n\\n- Cleaned logs\\n- Grouped tools\"}\n"
        );
        let parsed = parse_transcript_tail(raw, 10);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].role, "user");
        assert_eq!(parsed[0].text, "Clean up the viewer");
        assert_eq!(parsed[1].role, "tool");
        assert_eq!(parsed[1].text, "Applied 2 edits in adapters.rs");
        assert_eq!(parsed[1].time, "21:52:08");
        assert_eq!(parsed[2].role, "assistant");
        assert!(parsed[2].text.contains("\n\n- Cleaned logs\n- Grouped tools"));
    }

    #[test]
    fn git_details_diff_and_worktree_lifecycle() {
        let base = std::env::temp_dir().join(format!(
            "formadeck-git-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repo_s = repo.to_string_lossy().to_string();

        let run_git = |args: &[&str]| {
            let out = silent_command("git")
                .args(["-C", &repo_s])
                .args(args)
                .output()
                .expect("run git");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.email", "test@formadeck.local"]);
        run_git(&["config", "user.name", "FormaDeck Test"]);

        let file = repo.join("hello.txt");
        fs::write(&file, "line one\nline two\n").unwrap();
        run_git(&["add", "-A"]);
        run_git(&["commit", "-m", "initial commit"]);

        fs::write(&file, "line one\nline two updated\nline three\n").unwrap();
        let details = git_details(Some(repo_s.clone())).expect("git details");
        assert_eq!(details.branch, "main");
        assert_eq!(details.worktrees.len(), 1);
        assert_eq!(details.files.len(), 1);
        assert_eq!(details.files[0].path, "hello.txt");
        assert_eq!(details.files[0].added, 2);
        assert_eq!(details.files[0].removed, 1);
        assert_eq!(details.recent_commits.len(), 1);

        let diff = git_file_diff(Some(repo_s.clone()), "hello.txt".to_string()).expect("diff");
        assert!(diff.contains("-line two"));
        assert!(diff.contains("+line two updated"));
        assert!(diff.contains("+line three"));
        assert!(git_file_diff(Some(repo_s.clone()), "../secret.txt".to_string()).is_err());

        fs::write(repo.join("preview.txt"),"new content").unwrap();
        assert!(git_file_diff(Some(repo_s.clone()),"preview.txt".into()).unwrap().contains("+new content"));
        assert!(!git_file_diff(Some(repo_s.clone()),".git/config".into()).unwrap().contains("formadeck.local"));
        let wt = git_create_worktree(Some(repo_s.clone()), "feat/test-wt".to_string())
            .expect("create worktree");
        assert_eq!(wt.branch, "feat/test-wt");
        assert!(!wt.is_main);
        assert!(PathBuf::from(&wt.path).is_dir());

        assert!(git_remove_worktree(Some(repo_s.clone()), repo_s.clone()).is_err());

        let details_wt = git_details(Some(repo_s.clone())).expect("details with wt");
        assert_eq!(details_wt.worktrees.len(), 2);

        git_remove_worktree(Some(repo_s.clone()), wt.path.clone()).expect("remove worktree");
        assert!(!PathBuf::from(&wt.path).exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn filters_out_system_and_self_processes_from_dev_servers() {
        assert!(is_allowed_dev_listener(1420, 1234, "node"));
        assert!(is_allowed_dev_listener(3000, 1235, "node.exe"));
        assert!(is_allowed_dev_listener(5432, 1236, "postgres"));
        assert!(is_allowed_dev_listener(4321, 1237, "python"));

        assert!(!is_allowed_dev_listener(5354, 2001, "mDNSResponder"));
        assert!(!is_allowed_dev_listener(27015, 2002, "AppleMobileDeviceService"));
        assert!(!is_allowed_dev_listener(49678, 2003, "jhi_service"));
        assert!(!is_allowed_dev_listener(21024, 2004, "CustomCursor"));
        assert!(!is_allowed_dev_listener(49816, 2005, "Antigravity"));
        assert!(!is_allowed_dev_listener(17777, 2006, "uiflow-studio-tauri"));
        assert!(!is_allowed_dev_listener(17779, 2007, "uiflow-studio-tauri"));
        assert!(!is_allowed_dev_listener(3000, std::process::id(), "node"));
    }

    #[test]
    fn detects_node_and_cargo_project_scripts() {
        let base = std::env::temp_dir().join(format!(
            "fd-scripts-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let node_dir = base.join("node-app");
        let rust_dir = base.join("rust-app");
        fs::create_dir_all(&node_dir).unwrap();
        fs::create_dir_all(&rust_dir).unwrap();
        fs::write(
            node_dir.join("package.json"),
            r#"{"scripts":{"dev":"vite","test":"vitest","build":"vite build","lint":"eslint .","ignored":"echo hi"}}"#,
        )
        .unwrap();
        fs::write(rust_dir.join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();

        let node_scripts = detect_project_scripts(Some(node_dir.display().to_string()));
        assert_eq!(node_scripts.len(), 4);
        assert_eq!(node_scripts[0].name, "dev");
        assert_eq!(node_scripts[0].kind, "server");
        assert_eq!(node_scripts[1].name, "test");
        assert_eq!(node_scripts[1].kind, "check");

        let rust_scripts = detect_project_scripts(Some(rust_dir.display().to_string()));
        assert!(rust_scripts.iter().any(|s| s.command == "cargo test" && s.kind == "check"));
        assert!(rust_scripts.iter().any(|s| s.command == "cargo run" && s.kind == "server"));

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn find_binary_prefers_exe_and_cmd_over_extensionless_shim_on_windows() {
        let base = std::env::temp_dir().join(format!(
            "formadeck-bin-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("freebuff"), "#!/bin/sh\n").unwrap();
        fs::write(base.join("freebuff.cmd"), "@echo off\n").unwrap();

        let found_cmd = find_binary_on_path_in_dirs(&[base.clone()], &["freebuff"]).unwrap();
        assert_eq!(
            found_cmd.file_name().and_then(|s| s.to_str()),
            Some("freebuff.cmd")
        );

        fs::write(base.join("freebuff.exe"), "MZ").unwrap();
        let found_exe = find_binary_on_path_in_dirs(&[base.clone()], &["freebuff"]).unwrap();
        assert_eq!(
            found_exe.file_name().and_then(|s| s.to_str()),
            Some("freebuff.exe")
        );

        let _ = fs::remove_dir_all(&base);
    }
}
