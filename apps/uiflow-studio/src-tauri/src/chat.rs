// SPDX-License-Identifier: MPL-2.0
//! Stream local CLI events over a private Tauri channel. Never interpolate prompts into a shell.
use crate::supervisor::{Lease, Registry};
use command_group::CommandGroup;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tauri::ipc::Channel;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    id: String,
    timeout: u64,
    writable: bool,
    budget: Option<u32>,
    #[serde(default)]
    plan: bool,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    images: Vec<String>,
}

const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;

fn validate_model(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(m) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "auto") else {
        return Ok(None);
    };
    if m.len() > 80
        || !m
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'/' | b'-'))
    {
        return Err("Invalid model identifier.".into());
    }
    Ok(Some(m.to_string()))
}

fn validate_thinking(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(t) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "auto") else {
        return Ok(None);
    };
    match t {
        "low" | "medium" | "high" => Ok(Some(t.to_string())),
        "xhigh" => Ok(Some("high".to_string())),
        _ => Err("Invalid thinking level.".into()),
    }
}

fn is_allowed_image_ext(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .is_some_and(|ext| IMAGE_EXTS.contains(&ext.as_str()))
}

fn validate_images(paths: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(paths.len());
    for raw in paths.iter().take(6) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = std::path::PathBuf::from(trimmed);
        if !p.is_file() || !is_allowed_image_ext(&p) {
            return Err(format!("Attachment not found or unsupported image: {trimmed}"));
        }
        out.push(trimmed.to_string());
    }
    Ok(out)
}

fn pick_error_line(lines: &[String]) -> Option<String> {
    let non_empty: Vec<&str> = lines
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if non_empty.is_empty() {
        return None;
    }
    let is_stack_frame = |s: &str| {
        s.starts_with("at ")
            || s.starts_with("file:///")
            || s.starts_with("Node.js ")
            || s.starts_with("See: https://")
            || s.starts_with("+ CategoryInfo")
            || s.starts_with("+ FullyQualifiedErrorId")
            || s.starts_with("+ ~")
            || s.starts_with("At line:")
            || s.starts_with("Hook system message:")
            || s.starts_with("Warning: At line:")
    };
    let is_key_error = |s: &str| {
        let l = s.to_ascii_lowercase();
        l.contains("error")
            || l.contains("invalid")
            || l.contains("quota")
            || l.contains("unauthorized")
            || l.contains("401")
            || l.contains("403")
            || l.contains("429")
            || l.contains("not found")
    };
    if let Some(hit) = non_empty
        .iter()
        .find(|s| !is_stack_frame(s) && is_key_error(s))
    {
        return Some((*hit).to_string());
    }
    non_empty
        .iter()
        .find(|s| !is_stack_frame(s))
        .or_else(|| non_empty.first())
        .map(|s| (*s).to_string())
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if clean.len() > (MAX_ATTACHMENT_BYTES * 4) / 3 + 4 {
        return Err("Image attachment exceeds 10 MB limit.".into());
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in clean {
        let v = val(b).ok_or_else(|| "Invalid base64 image data.".to_string())? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn save_attachment(name: String, data_base64: String) -> Result<String, String> {
    let safe_name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let candidate = std::path::Path::new(&safe_name);
    if !is_allowed_image_ext(candidate) {
        return Err("Only PNG, JPG, JPEG, WEBP, and GIF images are supported.".into());
    }
    let bytes = decode_base64(&data_base64)?;
    if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err("Image attachment must be between 1 byte and 10 MB.".into());
    }
    let home = crate::bridge::user_home_dir()
        .ok_or_else(|| "Home directory unavailable.".to_string())?;
    let dir = home.join(".uiflow").join("attachments");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("{ts}-{safe_name}"));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

const AGENTS: [&str; 6] = [
    "codex",
    "gemini",
    "claude",
    "opencode",
    "copilot",
    "cursor-agent",
];

// The desktop host need not inherit the PATH of a developer shell.
#[cfg(windows)]
fn packaged_codex() -> Option<&'static std::path::PathBuf> {
    use std::os::windows::process::CommandExt;
    static EXE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(path) = EXE.get() {
        return Some(path);
    }
    let result = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-AppxPackage -Name OpenAI.Codex).InstallLocation",
        ])
        .output()
        .ok()?;
    let root = std::path::PathBuf::from(String::from_utf8(result.stdout).ok()?.trim());
    let path = root.join("app/resources/codex.exe");
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let _ = EXE.set(path);
    EXE.get()
}

fn resolve(agent: &str) -> Option<Command> {
    if !AGENTS.contains(&agent) {
        return None;
    }
    #[cfg(windows)]
    if agent == "codex" {
        if let Some(path) = packaged_codex() {
            return Some(Command::new(path));
        }
    }
    let path = std::env::var_os("PATH")?;
    let dirs = std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .collect::<Vec<_>>();
    // Prefer native binaries over legacy npm shims, even when npm is earlier on PATH.
    for dir in &dirs {
        let exe = dir.join(format!("{agent}{}", std::env::consts::EXE_SUFFIX));
        if exe.is_file() {
            return Some(Command::new(exe));
        }
    }
    #[cfg(windows)]
    for dir in &dirs {
        let script = dir.join("node_modules").join(match agent {
            "codex" => "@openai/codex/bin/codex.js",
            "gemini" => "@google/gemini-cli/dist/index.js",
            "claude" => "@anthropic-ai/claude-code/cli.js",
            "opencode" => "opencode-ai/bin/opencode",
            _ => continue,
        });
        if script.is_file() {
            let mut cmd = Command::new("node");
            cmd.arg(script);
            return Some(cmd);
        }
    }
    #[cfg(windows)]
    for dir in &dirs {
        for ext in [".cmd", ".bat"] {
            let shim = dir.join(format!("{agent}{ext}"));
            if shim.is_file() {
                let mut cmd = Command::new("cmd.exe");
                cmd.args(["/C"]);
                cmd.arg(shim);
                return Some(cmd);
            }
        }
    }
    None
}

#[tauri::command]
pub async fn installed_agents() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        AGENTS
            .iter()
            .filter(|a| resolve(a).is_some())
            .map(|s| s.to_string())
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn parse(v: &Value) -> Option<Value> {
    let kind = v["type"].as_str()?;
    let text = match kind {
        "session.start" | "session.resume" if v["data"]["sessionId"].is_string() => {
            return Some(json!({"session":v["data"]["sessionId"]}))
        }
        "assistant.message" => v["data"]["content"].as_str()?,
        "session.error" => {
            return Some(
                json!({"error":v["data"]["message"].as_str().unwrap_or("Copilot session failed")}),
            )
        }
        "result" if v["is_error"] == true => {
            return Some(
                json!({"error":v["result"].as_str().unwrap_or("Provider returned an error")}),
            )
        }
        "result" if v["total_cost_usd"].is_number() => {
            return Some(json!({"cost":v["total_cost_usd"],"tokens":v["usage"]["output_tokens"]}))
        }
        "turn.completed" => return Some(json!({"tokens":v["usage"]["output_tokens"]})),
        "thread.started" => return Some(json!({"session":v["thread_id"]})),
        "init" | "system" if v["session_id"].is_string() => {
            return Some(json!({"session":v["session_id"]}))
        }
        "item.completed" if v["item"]["type"] == "agent_message" => v["item"]["text"].as_str()?,
        "message" if v["role"] == "assistant" => v["content"].as_str()?,
        "stream_event" if v["event"]["delta"]["type"] == "text_delta" => {
            v["event"]["delta"]["text"].as_str()?
        }
        "text" => return Some(json!({"delta":v["part"]["text"],"session":v["sessionID"]})),
        "error" | "turn.failed" => {
            let msg = v["message"]
                .as_str()
                .or(v["error"]["message"].as_str())
                .unwrap_or("Agent failed");
            if kind == "error"
                && (msg.starts_with("MCP client for ") || msg.starts_with("Re-connecting"))
            {
                return Some(json!({"status": msg}));
            }
            return Some(json!({"error": msg}));
        }
        "item.started" if v["item"]["type"] == "command_execution" => {
            return Some(json!({"status":"Running a command"}))
        }
        "item.completed" if v["item"]["type"] == "file_change" => {
            return Some(json!({"status":"Updated files"}))
        }
        "tool.execution_start" | "turn.started" | "item.started" | "tool_use" | "step_start" => {
            return Some(json!({"status":"Working…","session":v["sessionID"]}))
        }
        _ => return None,
    };
    Some(json!({"delta":text}))
}

fn extract_assistant_blocks(v: &Value) -> Option<Value> {
    let text = v["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str())
        .collect::<String>();
    (!text.is_empty()).then(|| json!({"delta": text, "session": v["session_id"]}))
}

fn parse_agent_event(agent: &str, v: &Value, answered: bool) -> Option<Value> {
    if v["type"] == "assistant" && (agent == "cursor-agent" || (agent == "claude" && !answered)) {
        if let Some(ev) = extract_assistant_blocks(v) {
            return Some(ev);
        }
    }
    if v["type"] == "result" && v["is_error"] != true && !answered {
        if let Some(text) = v["result"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(json!({"delta": text}));
        }
    }
    parse(v)
}

fn run(
    lease: Lease,
    options: Options,
    agent: String,
    prompt: String,
    session: Option<String>,
    cwd: Option<String>,
    channel: Channel<Value>,
) -> Result<(), String> {
    let mut effective_writable = options.writable;
    let mut effective_timeout = options.timeout.clamp(30, 1800);
    let mut effective_budget = options.budget;
    if let Some(ref dir) = cwd {
        let repo_policy = crate::governance::get_policy_for_repo(dir);
        if repo_policy.profile == "review-only" && effective_writable {
            return Err("Blocked by project policy (review-only). Switch policy to Safe Edit or Auto to allow edits.".into());
        }
        effective_timeout = options.timeout.min(repo_policy.max_runtime_secs).clamp(30, 1800);
        if agent == "claude" && repo_policy.spend_cap_usd > 0.0 {
            let cap = repo_policy.spend_cap_usd.round().clamp(1.0, 100.0) as u32;
            effective_budget = Some(effective_budget.unwrap_or(cap).min(cap));
        }
        if repo_policy.profile == "review-only" {
            effective_writable = false;
        }
    }
    // Apply agent-specific policy fields only to agents that support them so shared
    // multi-agent / Swarm policies never fail unrelated CLIs.
    if agent == "claude" {
        if effective_budget.is_some_and(|dollars| !(1..=100).contains(&dollars)) {
            return Err("Estimated spend limit must be between USD 1 and 100.".into());
        }
    } else {
        effective_budget = None;
    }
    if agent != "codex" {
        effective_writable = false;
    }
    if prompt.trim().is_empty() && options.images.is_empty() {
        return Err("Enter a prompt or attach an image.".into());
    }
    if prompt.len() > 64000 {
        return Err("Enter a prompt under 64 KB.".into());
    }
    let model = validate_model(options.model.as_deref())?;
    let thinking = validate_thinking(options.thinking.as_deref())?;
    let images = validate_images(&options.images)?;
    let mut cmd = resolve(&agent)
        .ok_or_else(|| format!("Install {agent} and sign in from your terminal first."))?;
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let id = session.as_deref();
    if id.is_some_and(|s| {
        s.is_empty()
            || s.len() > 128
            || !s.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    }) {
        return Err("Invalid session identifier.".into());
    }
    let mut effective_prompt = prompt.clone();
    match agent.as_str() {
        "codex" => {
            cmd.args([
                "exec",
                "--json",
                "--sandbox",
                if effective_writable {
                    "workspace-write"
                } else {
                    "read-only"
                },
                "--skip-git-repo-check",
            ]);
            if let Some(ref m) = model {
                cmd.args(["--model", m]);
            }
            if let Some(ref t) = thinking {
                cmd.args(["-c", &format!("model_reasoning_effort={t}")]);
            }
            for img in &images {
                cmd.args(["-i", img]);
            }
            if let Some(s) = id {
                cmd.args(["resume", s]);
            }
            cmd.arg("-");
        }
        "gemini" => {
            if let Some(ref m) = model {
                cmd.args(["-m", m]);
            }
            if !images.is_empty() {
                let refs = images
                    .iter()
                    .map(|p| format!("@{p}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                effective_prompt = format!("{refs}\n\n{prompt}");
            }
            cmd.args([
                "--output-format",
                "stream-json",
                "-p",
                "Respond to the request on stdin.",
            ]);
            if let Some(s) = id {
                cmd.args(["--resume", s]);
            }
        }
        "claude" => {
            if let Some(ref m) = model {
                cmd.args(["--model", m]);
            }
            if let Some(dollars) = effective_budget {
                cmd.arg("--max-budget-usd").arg(dollars.to_string());
            }
            if options.plan {
                cmd.args(["--permission-mode", "plan"]);
            }
            if !images.is_empty() {
                let refs = images
                    .iter()
                    .map(|p| format!("Attached image: {p}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                effective_prompt = format!("{refs}\n\n{prompt}");
            }
            cmd.args([
                "-p",
                "--verbose",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
            ]);
            if let Some(s) = id {
                cmd.args(["--resume", s]);
            }
        }
        "copilot" => {
            if let Some(ref m) = model {
                cmd.args(["--model", m]);
            }
            if !images.is_empty() {
                let refs = images
                    .iter()
                    .map(|p| format!("Attached image: {p}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                effective_prompt = format!("{refs}\n\n{prompt}");
            }
            cmd.arg("--output-format=json");
            if let Some(s) = id {
                cmd.arg(format!("--resume={s}"));
            }
        }
        "cursor-agent" => {
            if let Some(ref m) = model {
                cmd.args(["--model", m]);
            }
            if !images.is_empty() {
                let refs = images
                    .iter()
                    .map(|p| format!("Attached image: {p}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                effective_prompt = format!("{refs}\n\n{prompt}");
            }
            cmd.args(["--print", "--output-format", "stream-json"]);
            if let Some(s) = id {
                cmd.args(["--resume", s]);
            }
        }
        "opencode" => {
            if let Some(ref m) = model {
                cmd.args(["--model", m]);
            }
            if !images.is_empty() {
                let refs = images
                    .iter()
                    .map(|p| format!("Attached image: {p}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                effective_prompt = format!("{refs}\n\n{prompt}");
            }
            cmd.args(["run", "--format", "json"]);
            if let Some(s) = id {
                cmd.args(["--session", s]);
            }
        }
        _ => return Err("Unknown agent".into()),
    }
    if lease.stopped() {
        return Err("Stopped".into());
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut group = cmd.group();
    group.kill_on_drop(true);
    #[cfg(windows)]
    group.creation_flags(0x08000000);
    let mut child = group.spawn().map_err(|e| e.to_string())?;
    let mut input = child.inner().stdin.take().unwrap();
    thread::spawn(move || input.write_all(effective_prompt.as_bytes()));
    let stderr = child.inner().stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let lines: Vec<String> = BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .filter(|l| !l.trim().is_empty())
            .collect();
        pick_error_line(&lines)
    });
    let stdout = child.inner().stdout.take().unwrap();
    let reader_agent = agent.clone();
    let reader = thread::spawn(move || {
        let mut answered = false;
        let mut error = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if let Some(event) = parse_agent_event(&reader_agent, &v, answered) {
                    if let Some(msg) = event["error"].as_str() {
                        error = Some(msg.to_owned());
                        continue;
                    }
                    answered |= event["delta"].is_string();
                    let _ = channel.send(event);
                }
            }
        }
        (answered, error)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let (answered, error) = reader.join().map_err(|_| "Stream interrupted")?;
            let detail = errors.join().ok().flatten();
            if status.success() && answered {
                return Ok(());
            }
            return Err(error
                .or(detail)
                .unwrap_or_else(|| format!("No response. Check {agent} login in a terminal."))
                .chars()
                .take(500)
                .collect());
        }
        if lease.stopped() || start.elapsed() > Duration::from_secs(effective_timeout)
        {
            child.kill().map_err(|e| format!("Stop failed: {e}"))?;
            let _ = child.wait();
            return Err(if lease.stopped() {
                "Stopped by user."
            } else {
                "Agent timed out."
            }
            .into());
        }
        thread::sleep(Duration::from_millis(40));
    }
}

#[tauri::command]
pub async fn stream_chat(
    state: tauri::State<'_, Registry>,
    options: Options,
    agent: String,
    prompt: String,
    session: Option<String>,
    cwd: Option<String>,
    channel: Channel<Value>,
) -> Result<(), String> {
    let lease = state.begin(options.id.clone())?;
    tauri::async_runtime::spawn_blocking(move || {
        run(lease, options, agent, prompt, session, cwd, channel)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copilot_events_and_reported_costs() {
        assert_eq!(
            parse(&json!({"type":"session.start","data":{"sessionId":"123"}})).unwrap()["session"],
            "123"
        );
        assert_eq!(
            parse(&json!({"type":"assistant.message","data":{"content":"hello"}})).unwrap()
                ["delta"],
            "hello"
        );
        assert_eq!(
            parse(&json!({"type":"result","total_cost_usd":0.03})).unwrap()["cost"],
            0.03
        );
        assert!(parse(&json!({"type":"user.message","data":{"content":"secret"}})).is_none());
    }
    #[test]
    fn separates_sessions_and_content() {
        assert_eq!(
            parse(&json!({"type":"thread.started","thread_id":"session"})).unwrap()["session"],
            "session"
        );
        assert_eq!(
            parse(&json!({"type":"item.completed","item":{"type":"agent_message","text":"hello"}}))
                .unwrap()["delta"],
            "hello"
        );
        assert!(parse(&json!({"type":"message","role":"user","content":"private"})).is_none());
        assert!(parse(
            &json!({"type":"item.completed","item":{"type":"reasoning","text":"private"}})
        )
        .is_none());
        assert!(resolve("shell").is_none());
    }

    #[test]
    fn extracts_meaningful_error_ignoring_node_stack_frames() {
        let lines = vec![
            "Invalid configuration in settings.json".to_string(),
            "Error: unrecognized key".to_string(),
            "    at validate (file:///cli.js:10:5)".to_string(),
            "    at process.processTicksAndRejections (node:internal/process/task_queues:105:5)".to_string(),
        ];
        assert_eq!(
            pick_error_line(&lines).as_deref(),
            Some("Invalid configuration in settings.json")
        );
    }

    #[test]
    fn validates_model_thinking_and_attachment_extensions() {
        assert_eq!(validate_model(Some("auto")).unwrap(), None);
        assert_eq!(
            validate_model(Some("gemini-2.5-pro")).unwrap().as_deref(),
            Some("gemini-2.5-pro")
        );
        assert!(validate_model(Some("bad model; rm -rf")).is_err());

        assert_eq!(validate_thinking(Some("high")).unwrap().as_deref(), Some("high"));
        assert!(validate_thinking(Some("extreme")).is_err());

        assert!(is_allowed_image_ext(std::path::Path::new("shot.PNG")));
        assert!(!is_allowed_image_ext(std::path::Path::new("evil.exe")));
    }

    #[test]
    fn treats_mcp_and_reconnect_error_events_as_non_fatal_status() {
        let mcp = parse(&json!({
            "type": "error",
            "message": "MCP client for `unreal-mcp` failed to start"
        }))
        .unwrap();
        assert!(mcp.get("error").is_none());
        assert!(mcp["status"].as_str().unwrap().contains("MCP client for"));

        let retry = parse(&json!({
            "type": "error",
            "message": "Re-connecting... 1/5"
        }))
        .unwrap();
        assert!(retry.get("error").is_none());
        assert!(retry["status"].as_str().unwrap().contains("Re-connecting"));

        let fatal = parse(&json!({
            "type": "turn.failed",
            "error": { "message": "unexpected status 400 Bad Request" }
        }))
        .unwrap();
        assert_eq!(fatal["error"].as_str(), Some("unexpected status 400 Bad Request"));
    }

    #[test]
    fn parses_events_for_all_six_streaming_adapters() {
        // Codex
        assert_eq!(
            parse_agent_event("codex", &json!({"type":"thread.started","thread_id":"cx-1"}), false)
                .unwrap()["session"],
            "cx-1"
        );
        assert_eq!(
            parse_agent_event(
                "codex",
                &json!({"type":"item.completed","item":{"type":"agent_message","text":"codex ok"}}),
                false
            )
            .unwrap()["delta"],
            "codex ok"
        );
        // Claude Code (stream_event + assistant block fallback + result fallback)
        assert_eq!(
            parse_agent_event(
                "claude",
                &json!({"type":"assistant","session_id":"cl-1","message":{"content":[{"type":"text","text":"claude ok"}]}}),
                false
            )
            .unwrap()["delta"],
            "claude ok"
        );
        assert_eq!(
            parse_agent_event(
                "claude",
                &json!({"type":"result","is_error":false,"result":"claude final"}),
                false
            )
            .unwrap()["delta"],
            "claude final"
        );
        // Gemini CLI
        assert_eq!(
            parse_agent_event("gemini", &json!({"type":"init","session_id":"gm-1"}), false)
                .unwrap()["session"],
            "gm-1"
        );
        assert_eq!(
            parse_agent_event("gemini", &json!({"type":"message","role":"assistant","content":"gemini ok"}), false)
                .unwrap()["delta"],
            "gemini ok"
        );
        // OpenCode
        let oc = parse_agent_event(
            "opencode",
            &json!({"type":"text","sessionID":"oc-1","part":{"text":"opencode ok"}}),
            false,
        )
        .unwrap();
        assert_eq!(oc["session"], "oc-1");
        assert_eq!(oc["delta"], "opencode ok");
        // GitHub Copilot
        assert_eq!(
            parse_agent_event(
                "copilot",
                &json!({"type":"session.start","data":{"sessionId":"cp-1"}}),
                false
            )
            .unwrap()["session"],
            "cp-1"
        );
        assert_eq!(
            parse_agent_event(
                "copilot",
                &json!({"type":"assistant.message","data":{"content":"copilot ok"}}),
                false
            )
            .unwrap()["delta"],
            "copilot ok"
        );
        // Cursor Agent
        let ca = parse_agent_event(
            "cursor-agent",
            &json!({"type":"assistant","session_id":"ca-1","message":{"content":[{"type":"text","text":"cursor ok"}]}}),
            false,
        )
        .unwrap();
        assert_eq!(ca["session"], "ca-1");
        assert_eq!(ca["delta"], "cursor ok");
    }
}
