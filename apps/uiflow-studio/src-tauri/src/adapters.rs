// SPDX-License-Identifier: MPL-2.0
//! Generalist Agent Adapter & Auto-Discovery Engine.
//!
//! Discovers and launches every compatible agentic CLI or API on the machine:
//! - Headless streaming CLIs (`codex`, `gemini`, `claude`, `opencode`, `copilot`, `cursor-agent`)
//! - Antigravity native `ConversationService` HTTP+JSON API (and `agy` CLI)
//! - Interactive TUI CLIs (`freebuff`, `aider`, `goose`, `amp`, `kiro`, `cline`, `q`, `plandex`, `mentat`)
//! - Any user-registered custom CLI binary stored in `~/.uiflow/custom_agents.json`

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::bridge::{find_binary_on_path, user_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAdapterInfo {
    pub id: String,
    pub label: String,
    /// `"stream"` | `"api"` | `"interactive"`
    pub mode: String,
    pub installed: bool,
    pub resumable: bool,
    pub binary: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomAgentSpec {
    pub id: String,
    pub label: String,
    pub binary: String,
    #[serde(default)]
    pub args_template: Option<String>,
}

fn custom_agents_path() -> Option<PathBuf> {
    user_home_dir().map(|h| h.join(".uiflow").join("custom_agents.json"))
}

pub fn load_custom_agents() -> Vec<CustomAgentSpec> {
    custom_agents_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<Vec<CustomAgentSpec>>(&raw).ok())
        .unwrap_or_default()
}

fn persist_custom_agents(list: &[CustomAgentSpec]) -> Result<(), String> {
    let path = custom_agents_path().ok_or_else(|| "Home directory unavailable.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let raw = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| e.to_string())
}

pub fn validate_binary_name(bin: &str) -> Result<String, String> {
    let trimmed = bin.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("Binary name must be 1–64 characters.".to_string());
    }
    if !trimmed
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    {
        return Err("Binary name may only contain letters, numbers, '.', '_', and '-'.".to_string());
    }
    Ok(trimmed.to_string())
}

fn antigravity_api_env() -> Option<(String, String, Option<String>)> {
    let addr = std::env::var("ANTIGRAVITY_LS_ADDRESS")
        .ok()
        .filter(|s| !s.trim().is_empty())?;
    let token = std::env::var("ANTIGRAVITY_CSRF_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())?;
    let project = std::env::var("ANTIGRAVITY_PROJECT_ID")
        .ok()
        .filter(|s| !s.trim().is_empty());
    Some((addr.trim().to_string(), token.trim().to_string(), project))
}

fn has_binary(bin: &str) -> bool {
    find_binary_on_path(&[bin]).is_some()
}

pub fn discover_agents() -> Vec<AgentAdapterInfo> {
    let mut out = Vec::new();

    let stream_specs: &[(&str, &str, &str)] = &[
        ("codex", "Codex", "Streaming headless CLI with session resume"),
        ("gemini", "Gemini CLI", "Streaming headless CLI with session resume"),
        ("claude", "Claude Code", "Streaming headless CLI with session resume"),
        ("opencode", "OpenCode", "Streaming headless CLI with session resume"),
        ("copilot", "GitHub Copilot", "Headless JSON CLI with session resume"),
        ("cursor-agent", "Cursor Agent", "Streaming headless CLI with session resume"),
    ];
    for (id, label, desc) in stream_specs {
        out.push(AgentAdapterInfo {
            id: (*id).to_string(),
            label: (*label).to_string(),
            mode: "stream".to_string(),
            installed: has_binary(id),
            resumable: true,
            binary: Some((*id).to_string()),
            description: (*desc).to_string(),
        });
    }

    let ag_api = antigravity_api_env().is_some();
    let agy_cli = has_binary("agy");
    out.push(AgentAdapterInfo {
        id: "antigravity".to_string(),
        label: "Antigravity".to_string(),
        mode: "api".to_string(),
        installed: ag_api || agy_cli,
        resumable: true,
        binary: agy_cli.then(|| "agy".to_string()),
        description: if ag_api {
            "Connected to Antigravity ConversationService API"
        } else if agy_cli {
            "Connected via agy CLI"
        } else {
            "Needs ANTIGRAVITY_LS_ADDRESS env or agy CLI on PATH"
        }
        .to_string(),
    });

    let interactive_specs: &[(&str, &str, bool, &str)] = &[
        ("freebuff", "Freebuff", true, "Interactive TUI (--cwd / --continue)"),
        ("aider", "Aider", false, "Interactive terminal coding agent"),
        ("goose", "Goose", false, "Interactive terminal coding agent"),
        ("amp", "Amp", false, "Interactive terminal coding agent"),
        ("kiro", "Kiro CLI", false, "Interactive terminal coding agent"),
        ("cline", "Cline CLI", false, "Interactive terminal coding agent"),
        ("q", "Amazon Q", false, "Interactive terminal coding agent"),
        ("plandex", "Plandex", false, "Interactive terminal coding agent"),
        ("mentat", "Mentat", false, "Interactive terminal coding agent"),
    ];
    for (id, label, resumable, desc) in interactive_specs {
        out.push(AgentAdapterInfo {
            id: (*id).to_string(),
            label: (*label).to_string(),
            mode: "interactive".to_string(),
            installed: has_binary(id),
            resumable: *resumable,
            binary: Some((*id).to_string()),
            description: (*desc).to_string(),
        });
    }

    for custom in load_custom_agents() {
        out.push(AgentAdapterInfo {
            id: custom.id,
            label: custom.label,
            mode: "interactive".to_string(),
            installed: has_binary(&custom.binary),
            resumable: false,
            binary: Some(custom.binary),
            description: "Custom CLI agent".to_string(),
        });
    }

    out
}

pub fn save_custom_agent(label: String, binary: String) -> Result<Vec<CustomAgentSpec>, String> {
    let clean_label = label.trim();
    if clean_label.is_empty() {
        return Err("Agent label is required.".to_string());
    }
    let clean_bin = validate_binary_name(&binary)?;
    let id = format!(
        "custom-{}",
        clean_bin.to_ascii_lowercase()
    );
    let mut list = load_custom_agents();
    list.retain(|item| item.id != id);
    list.push(CustomAgentSpec {
        id,
        label: clean_label.to_string(),
        binary: clean_bin,
        args_template: None,
    });
    persist_custom_agents(&list)?;
    Ok(list)
}

pub fn remove_custom_agent(id: String) -> Result<Vec<CustomAgentSpec>, String> {
    let mut list = load_custom_agents();
    list.retain(|item| item.id != id);
    persist_custom_agents(&list)?;
    Ok(list)
}

fn allowed_interactive_binary(agent_id: &str) -> Result<String, String> {
    match agent_id {
        "antigravity" | "agy" => return Ok("agy".to_string()),
        "freebuff" | "aider" | "goose" | "amp" | "kiro" | "cline" | "q" | "plandex" | "mentat" => {
            return Ok(agent_id.to_string());
        }
        _ => {}
    }
    if let Some(custom) = load_custom_agents().into_iter().find(|c| c.id == agent_id) {
        return validate_binary_name(&custom.binary);
    }
    Err(format!("Unknown interactive agent '{agent_id}'."))
}

pub fn launch_interactive_agent(
    agent_id: String,
    cwd: Option<String>,
    session_id: Option<String>,
) -> Result<String, String> {
    let binary = allowed_interactive_binary(&agent_id)?;
    let resolved = find_binary_on_path(&[&binary])
        .ok_or_else(|| format!("'{binary}' was not found on PATH. Install it first."))?;

    let mut args: Vec<String> = Vec::new();
    if binary == "freebuff" {
        if let Some(ref dir) = cwd {
            if !dir.trim().is_empty() {
                args.push("--cwd".to_string());
                args.push(dir.trim().to_string());
            }
        }
        if let Some(ref sid) = session_id {
            if !sid.trim().is_empty()
                && sid
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                args.push("--continue".to_string());
                args.push(sid.trim().to_string());
            }
        }
    }

    let workdir = cwd
        .filter(|d| !d.trim().is_empty() && std::path::Path::new(d.trim()).is_dir())
        .or_else(|| user_home_dir().map(|h| h.display().to_string()))
        .unwrap_or_default();

    #[cfg(windows)]
    {
        let ext = resolved
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if let Some(wt) = find_binary_on_path(&["wt"]) {
            let mut cmd = Command::new(wt);
            if !workdir.is_empty() {
                cmd.args(["-d", &workdir]);
            }
            if matches!(ext.as_str(), "cmd" | "bat") {
                cmd.args(["cmd.exe", "/K"]);
                cmd.arg(&resolved);
                cmd.args(&args);
            } else if ext == "ps1" {
                cmd.args([
                    "powershell.exe",
                    "-NoExit",
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ]);
                cmd.arg(&resolved);
                cmd.args(&args);
            } else {
                cmd.arg(&resolved);
                cmd.args(&args);
            }
            cmd.spawn().map_err(|e| format!("Could not launch terminal: {e}"))?;
        } else {
            // Pass binary and args via env vars so zero shell interpolation occurs.
            let mut cmd = Command::new("powershell.exe");
            if !workdir.is_empty() {
                cmd.current_dir(&workdir);
            }
            cmd.env("FD_AGENT_BIN", &resolved);
            cmd.env("FD_AGENT_ARGS", serde_json::to_string(&args).unwrap_or_else(|_| "[]".into()));
            cmd.args([
                "-NoExit",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "$a = ConvertFrom-Json $env:FD_AGENT_ARGS; & $env:FD_AGENT_BIN @a",
            ]);
            cmd.spawn().map_err(|e| format!("Could not launch PowerShell: {e}"))?;
        }
        Ok(format!("Launched {binary} in terminal"))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.args(["-a", "Terminal", &workdir]);
        let _ = (resolved, args);
        cmd.spawn().map_err(|e| format!("Could not launch Terminal: {e}"))?;
        Ok(format!("Opened Terminal for {binary}"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("x-terminal-emulator");
        if !workdir.is_empty() {
            cmd.current_dir(&workdir);
        }
        cmd.arg("-e").arg(&resolved).args(&args);
        cmd.spawn().map_err(|e| format!("Could not launch terminal: {e}"))?;
        Ok(format!("Launched {binary} in terminal"))
    }
}

fn resolve_antigravity_model(model: Option<&str>, thinking: Option<&str>) -> String {
    let effort = match thinking.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("low") => "low",
        Some("medium") => "medium",
        Some("xhigh") => "xhigh",
        _ => "high",
    };
    let effort_capped = if effort == "xhigh" { "high" } else { effort };
    let raw = model.map(str::trim).filter(|s| !s.is_empty() && *s != "auto");
    match raw {
        Some("Gemini Neon") => format!("gemini-4-neon-{effort}"),
        Some("Gemini Helium") | None => {
            if effort == "xhigh" {
                "gemini-helium-tiered-high".to_string()
            } else {
                format!("gemini-helium-{effort}")
            }
        }
        Some("Gemini Carbon") => format!("gemini-4-carbon-{effort_capped}"),
        Some("Gemini Hydrogen") => format!("gemini-4-hydrogen-{effort}"),
        Some("Claude Opus 5.5") => format!("claude-opus-5-5-{effort_capped}"),
        Some("Claude Sonnet 5.5") => format!("claude-sonnet-5-5-{effort_capped}"),
        Some("Gemini 3.8 Flash") => "gemini-3.8-flash-tiered".to_string(),
        Some("Gemini 3.5 Flash Lite") => "gemini-3.5-flash-lite".to_string(),
        Some(other) => other.to_string(),
    }
}

fn antigravity_rpc(addr: &str, csrf: &str, method: &str, body_obj: &Value) -> Result<Value, String> {
    let body = serde_json::to_string(body_obj).map_err(|e| e.to_string())?;
    let mut stream = TcpStream::connect(addr)
        .map_err(|e| format!("Could not connect to Antigravity server at {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let req = format!(
        "POST /product.v1.ConversationService/{method} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Content-Type: application/json\r\n\
         Connect-Protocol-Version: 1\r\n\
         x-antigravity-csrf-token: {csrf}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {body}",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Failed sending request to Antigravity: {e}"))?;
    let mut resp = String::new();
    stream
        .read_to_string(&mut resp)
        .map_err(|e| format!("Failed reading Antigravity response: {e}"))?;
    let (head, resp_body) = resp
        .split_once("\r\n\r\n")
        .ok_or_else(|| "Malformed HTTP response from Antigravity.".to_string())?;
    let status_ok = head.lines().next().is_some_and(|l| l.contains(" 200 "));
    if !status_ok {
        return Err(format!("Antigravity API rejected request: {}", resp_body.trim()));
    }
    serde_json::from_str::<Value>(resp_body)
        .map_err(|_| "Invalid JSON response from Antigravity.".to_string())
}

/// Creates a real Antigravity conversation inside the Projects sidebar via the
/// official documented `ConversationService` Connect HTTP+JSON API when
/// `ANTIGRAVITY_LS_ADDRESS` & `ANTIGRAVITY_CSRF_TOKEN` are available, or falls
/// back to launching `agy` CLI if installed on `PATH`.
pub fn antigravity_create_conversation(
    project_path: Option<String>,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    prompt: String,
) -> Result<Value, String> {
    if prompt.trim().is_empty() {
        return Err("Prompt cannot be empty.".to_string());
    }
    if let Some((addr, csrf, env_project)) = antigravity_api_env() {
        let model_id = resolve_antigravity_model(model.as_deref(), thinking.as_deref());
        let mut body_obj = json!({
            "model": model_id,
            "prompt": [{ "text": prompt.trim() }],
        });
        if let Some(pid) = env_project {
            body_obj["projectId"] = Value::String(pid);
        }
        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
            body_obj["title"] = Value::String(t.trim().chars().take(64).collect());
        }
        return antigravity_rpc(&addr, &csrf, "CreateConversation", &body_obj);
    }

    if has_binary("agy") {
        let msg = launch_interactive_agent("agy".to_string(), project_path, None)?;
        return Ok(json!({ "launchedCli": true, "message": msg }));
    }

    Err("Antigravity direct creation needs ANTIGRAVITY_LS_ADDRESS + ANTIGRAVITY_CSRF_TOKEN (when launched inside Antigravity) or the `agy` CLI installed on PATH.".to_string())
}

/// Creates an Antigravity conversation AND streams the live model reply back
/// over a Tauri `Channel` by tailing its transcript and polling `GetConversation`.
pub fn antigravity_stream_conversation(
    project_path: Option<String>,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    prompt: String,
    previous_session_id: Option<String>,
    timeout_secs: u64,
    channel: tauri::ipc::Channel<Value>,
) -> Result<(), String> {
    if prompt.trim().is_empty() {
        return Err("Prompt cannot be empty.".to_string());
    }
    if let Some((addr, csrf, env_project)) = antigravity_api_env() {
        let model_id = resolve_antigravity_model(model.as_deref(), thinking.as_deref());
        let mut body_obj = json!({
            "model": model_id,
            "tags": ["formadeck"],
            "prompt": [{ "text": prompt.trim() }],
        });
        if let Some(pid) = env_project {
            body_obj["projectId"] = Value::String(pid);
        }
        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
            body_obj["title"] = Value::String(t.trim().chars().take(64).collect());
        }
        let created = antigravity_rpc(&addr, &csrf, "CreateConversation", &body_obj)?;
        let conv_id = created
            .pointer("/conversation/id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if conv_id.is_empty() {
            let _ = channel.send(json!({ "delta": "Created Antigravity conversation." }));
            return Ok(());
        }
        if let Some(prev) = previous_session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != conv_id)
        {
            let _ = antigravity_rpc(
                &addr,
                &csrf,
                "UpdateConversation",
                &json!({
                    "conversationId": prev,
                    "annotations": { "archived": true }
                }),
            );
        }
        let _ = channel.send(json!({
            "session": conv_id,
            "status": "Running in Antigravity…"
        }));

        let transcript = user_home_dir().map(|h| {
            h.join(".gemini")
                .join("antigravity")
                .join("brain")
                .join(&conv_id)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl")
        });

        let start = std::time::Instant::now();
        let max_wait = Duration::from_secs(timeout_secs.clamp(15, 300));
        let mut last_step_index: i64 = -1;
        let mut got_answer = false;
        let mut last_idle_check = std::time::Instant::now() - Duration::from_secs(2);

        while start.elapsed() < max_wait {
            if let Some(ref path) = transcript {
                if let Ok(raw) = fs::read_to_string(path) {
                    for line in raw.lines() {
                        let trimmed = line.trim();
                        if !trimmed.starts_with('{') {
                            continue;
                        }
                        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                            continue;
                        };
                        let step_idx = val.get("step_index").and_then(Value::as_i64).unwrap_or(-1);
                        if step_idx <= last_step_index {
                            continue;
                        }
                        let source = val.get("source").and_then(Value::as_str).unwrap_or("");
                        let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
                        if source == "MODEL" || kind == "PLANNER_RESPONSE" {
                            last_step_index = step_idx;
                            if let Some(questions) = crate::sessions::extract_structured_question(&val) {
                                let formatted = questions
                                    .iter()
                                    .enumerate()
                                    .map(|(i, q)| {
                                        let prefix = if questions.len() > 1 {
                                            format!("{}. ", i + 1)
                                        } else {
                                            String::new()
                                        };
                                        if q.options.is_empty() {
                                            format!("{prefix}{}", q.question)
                                        } else {
                                            format!(
                                                "{prefix}{}\n{}",
                                                q.question,
                                                q.options
                                                    .iter()
                                                    .map(|o| format!("- {o}"))
                                                    .collect::<Vec<_>>()
                                                    .join("\n")
                                            )
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n\n");
                                let delta = if got_answer {
                                    format!("\n\n{formatted}")
                                } else {
                                    formatted
                                };
                                let _ = channel.send(json!({
                                    "delta": delta,
                                    "session": conv_id,
                                    "questions": questions
                                }));
                                return Ok(());
                            }
                            if let Some(content) = val
                                .get("content")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let delta = if got_answer {
                                    format!("\n\n{content}")
                                } else {
                                    content.to_string()
                                };
                                let tokens = val.get("output_tokens").and_then(Value::as_u64);
                                let mut ev = json!({ "delta": delta, "session": conv_id });
                                if let Some(tok) = tokens {
                                    ev["tokens"] = json!(tok);
                                }
                                let _ = channel.send(ev);
                                got_answer = true;
                            } else if let Some(first_tool) = val
                                .get("tool_calls")
                                .and_then(Value::as_array)
                                .and_then(|a| a.first())
                                .and_then(|t| t.get("name"))
                                .and_then(Value::as_str)
                            {
                                let _ = channel.send(json!({
                                    "session": conv_id,
                                    "status": format!("Running {first_tool}…")
                                }));
                            }
                        } else {
                            last_step_index = step_idx;
                        }
                    }
                }
            }

            if last_idle_check.elapsed() >= Duration::from_secs(1) {
                last_idle_check = std::time::Instant::now();
                if let Ok(info) = antigravity_rpc(
                    &addr,
                    &csrf,
                    "GetConversation",
                    &json!({ "conversationId": conv_id }),
                ) {
                    let run_state = info
                        .pointer("/state/runState")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if run_state == "RUN_STATE_IDLE" {
                        if got_answer {
                            return Ok(());
                        }
                        if start.elapsed() >= Duration::from_secs(3) {
                            let summary = info
                                .pointer("/state/summary")
                                .and_then(Value::as_str)
                                .unwrap_or("Completed in Antigravity.");
                            let _ = channel.send(json!({ "delta": summary, "session": conv_id }));
                            return Ok(());
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(350));
        }

        if !got_answer {
            let short = &conv_id[..conv_id.len().min(8)];
            let _ = channel.send(json!({
                "delta": format!("Antigravity conversation ({short}) is still running in Antigravity."),
                "session": conv_id
            }));
        }
        return Ok(());
    }

    if has_binary("agy") {
        let msg = launch_interactive_agent("agy".to_string(), project_path, None)?;
        let _ = channel.send(json!({ "delta": msg }));
        return Ok(());
    }

    Err("Antigravity direct creation needs ANTIGRAVITY_LS_ADDRESS + ANTIGRAVITY_CSRF_TOKEN (when launched inside Antigravity) or the `agy` CLI installed on PATH.".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredModels {
    pub models_by_agent: HashMap<String, Vec<String>>,
    pub defaults_by_agent: HashMap<String, String>,
}

fn push_unique(list: &mut Vec<String>, model: &str) {
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return;
    }
    if !list.iter().any(|existing| existing == trimmed) {
        list.push(trimmed.to_string());
    }
}

fn parse_toml_model(toml_text: &str) -> Option<String> {
    for line in toml_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("model") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                let cleaned = val.trim().trim_matches('"').trim_matches('\'');
                if !cleaned.is_empty() && cleaned.len() <= 80 {
                    return Some(cleaned.to_string());
                }
            }
        }
    }
    None
}

fn extract_models_from_json_value(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if (k == "model" || k == "slug") && v.is_string() {
                    if let Some(s) = v.as_str() {
                        if !s.contains(' ') && s.len() <= 80 && (s.contains('-') || s.starts_with("gpt") || s.starts_with("o3") || s.starts_with("o4") || s.starts_with("claude") || s.starts_with("gemini")) {
                            push_unique(out, s);
                        }
                    }
                } else if matches!(k.as_str(), "models" | "data" | "payload" | "message") {
                    extract_models_from_json_value(v, out);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter().take(60) {
                extract_models_from_json_value(item, out);
            }
        }
        _ => {}
    }
}

fn scan_recent_jsonl_models(dir: &std::path::Path, depth: usize, max_files: usize, out: &mut Vec<String>) {
    if depth == 0 || max_files == 0 || !dir.is_dir() {
        return;
    }
    let mut files = Vec::new();
    fn walk(d: &std::path::Path, rem: usize, acc: &mut Vec<(std::time::SystemTime, PathBuf)>) {
        if rem == 0 {
            return;
        }
        let Ok(entries) = fs::read_dir(d) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, rem - 1, acc);
            } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    acc.push((m, p));
                }
            }
        }
    }
    walk(dir, depth, &mut files);
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in files.into_iter().take(max_files) {
        let Ok(file) = fs::File::open(&path) else { continue };
        let mut buf = vec![0u8; 16 * 1024];
        let Ok(n) = (&file).read(&mut buf) else { continue };
        let head = String::from_utf8_lossy(&buf[..n]);
        for line in head.lines().take(20) {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                extract_models_from_json_value(&v, out);
            }
        }
    }
}

pub fn discover_models() -> DiscoveredModels {
    let mut models_by_agent: HashMap<String, Vec<String>> = HashMap::new();
    let mut defaults_by_agent: HashMap<String, String> = HashMap::new();

    if let Some(home) = user_home_dir() {
        // Codex: config.toml default + models_cache.json + recent session heads
        let mut codex = Vec::new();
        let codex_dir = home.join(".codex");
        if let Ok(toml_raw) = fs::read_to_string(codex_dir.join("config.toml")) {
            if let Some(def) = parse_toml_model(&toml_raw) {
                push_unique(&mut codex, &def);
                defaults_by_agent.insert("codex".to_string(), def);
            }
        }
        if let Ok(cache_raw) = fs::read_to_string(codex_dir.join("models_cache.json")) {
            if let Ok(val) = serde_json::from_str::<Value>(&cache_raw) {
                extract_models_from_json_value(&val, &mut codex);
            }
        }
        scan_recent_jsonl_models(&codex_dir.join("sessions"), 4, 8, &mut codex);
        if !codex.is_empty() {
            models_by_agent.insert("codex".to_string(), codex);
        }

        // Gemini CLI: settings.json + recent chats
        let mut gemini = Vec::new();
        if let Ok(raw) = fs::read_to_string(home.join(".gemini").join("settings.json")) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(def) = val
                    .pointer("/model/name")
                    .or_else(|| val.get("model"))
                    .and_then(Value::as_str)
                {
                    push_unique(&mut gemini, def);
                    defaults_by_agent.insert("gemini".to_string(), def.to_string());
                }
            }
        }
        push_unique(&mut gemini, "gemini-2.5-pro");
        push_unique(&mut gemini, "gemini-2.5-flash");
        models_by_agent.insert("gemini".to_string(), gemini);

        // Claude Code: settings.json + recent project sessions
        let mut claude = Vec::new();
        let claude_dir = home.join(".claude");
        if let Ok(raw) = fs::read_to_string(claude_dir.join("settings.json")) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(def) = val.get("model").and_then(Value::as_str) {
                    push_unique(&mut claude, def);
                    defaults_by_agent.insert("claude".to_string(), def.to_string());
                }
            }
        }
        scan_recent_jsonl_models(&claude_dir.join("projects"), 3, 8, &mut claude);
        if !claude.is_empty() {
            models_by_agent.insert("claude".to_string(), claude);
        }

        // OpenCode: ~/.config/opencode/opencode.json
        let mut opencode = Vec::new();
        for p in [
            home.join(".config").join("opencode").join("opencode.json"),
            std::env::var_os("APPDATA")
                .map(|a| PathBuf::from(a).join("opencode").join("opencode.json"))
                .unwrap_or_default(),
        ] {
            if p.is_file() {
                if let Ok(raw) = fs::read_to_string(p) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        if let Some(def) = val.get("model").and_then(Value::as_str) {
                            push_unique(&mut opencode, def);
                            defaults_by_agent.insert("opencode".to_string(), def.to_string());
                        }
                    }
                }
            }
        }
        if !opencode.is_empty() {
            models_by_agent.insert("opencode".to_string(), opencode);
        }
    }

    // Antigravity real ConversationService model catalog
    models_by_agent.insert(
        "antigravity".to_string(),
        vec![
            "Gemini Helium".into(),
            "Gemini Neon".into(),
            "Gemini Carbon".into(),
            "Gemini Hydrogen".into(),
            "Claude Opus 5.5".into(),
            "Claude Sonnet 5.5".into(),
            "Gemini 3.8 Flash".into(),
            "Gemini 3.5 Flash Lite".into(),
        ],
    );
    defaults_by_agent.insert("antigravity".to_string(), "Gemini Helium".to_string());

    DiscoveredModels {
        models_by_agent,
        defaults_by_agent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_binary_names_and_rejects_injection() {
        assert_eq!(validate_binary_name("aider").unwrap(), "aider");
        assert_eq!(validate_binary_name("my-agent_2.0").unwrap(), "my-agent_2.0");
        assert!(validate_binary_name("").is_err());
        assert!(validate_binary_name("aider && calc").is_err());
        assert!(validate_binary_name("../evil").is_err());
        assert!(validate_binary_name("C:\\evil.exe").is_err());
    }

    #[test]
    fn discovers_builtin_streaming_api_and_interactive_agents() {
        let list = discover_agents();
        assert!(list.iter().any(|a| a.id == "codex" && a.mode == "stream"));
        assert!(list.iter().any(|a| a.id == "antigravity" && a.mode == "api"));
        assert!(list.iter().any(|a| a.id == "freebuff" && a.mode == "interactive"));
        assert!(list.iter().any(|a| a.id == "aider" && a.mode == "interactive"));
    }

    #[test]
    fn parses_codex_toml_default_model_and_deduplicates() {
        let toml = "personality = \"pragmatic\"\nmodel = \"gpt-6.3-astra\"\n[windows]\nmodel = \"ignored\"\n";
        assert_eq!(parse_toml_model(toml).as_deref(), Some("gpt-6.3-astra"));
        let mut list = Vec::new();
        push_unique(&mut list, "gpt-6.3-astra");
        push_unique(&mut list, "gpt-6.3-astra");
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn maps_antigravity_models_with_thinking_levels() {
        assert_eq!(
            resolve_antigravity_model(Some("Gemini Neon"), Some("xhigh")),
            "gemini-4-neon-xhigh"
        );
        assert_eq!(
            resolve_antigravity_model(Some("Gemini Helium"), Some("low")),
            "gemini-helium-low"
        );
        assert_eq!(
            resolve_antigravity_model(Some("Claude Opus 5.5"), Some("xhigh")),
            "claude-opus-5-5-high"
        );
        assert_eq!(
            resolve_antigravity_model(Some("Gemini 3.8 Flash"), Some("high")),
            "gemini-3.8-flash-tiered"
        );
        assert_eq!(
            resolve_antigravity_model(None, None),
            "gemini-helium-high"
        );
    }
}
