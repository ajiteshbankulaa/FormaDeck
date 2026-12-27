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
    for dir in dirs {
        {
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
            return Some(
                json!({"error":v["message"].as_str().or(v["error"]["message"].as_str()).unwrap_or("Agent failed")}),
            )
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

fn run(
    lease: Lease,
    options: Options,
    agent: String,
    prompt: String,
    session: Option<String>,
    cwd: Option<String>,
    channel: Channel<Value>,
) -> Result<(), String> {
    if options
        .budget
        .is_some_and(|dollars| !(1..=100).contains(&dollars))
        || ((options.budget.is_some() || options.plan) && agent != "claude")
    {
        return Err("Plan mode and a USD 1–100 estimated spend limit require Claude Code.".into());
    }
    if options.writable && agent != "codex" {
        return Err("Workspace mode requires Codex".into());
    }
    if prompt.trim().is_empty() || prompt.len() > 64000 {
        return Err("Enter a prompt under 64 KB.".into());
    }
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
    match agent.as_str() {
        "codex" => {
            cmd.args([
                "exec",
                "--json",
                "--sandbox",
                if options.writable {
                    "workspace-write"
                } else {
                    "read-only"
                },
                "--skip-git-repo-check",
            ]);
            if let Some(s) = id {
                cmd.args(["resume", s]);
            }
            cmd.arg("-");
        }
        "gemini" => {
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
            if let Some(dollars) = options.budget {
                cmd.arg("--max-budget-usd").arg(dollars.to_string());
            }
            if options.plan {
                cmd.args(["--permission-mode", "plan"]);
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
            cmd.arg("--output-format=json");
            if let Some(s) = id {
                cmd.arg(format!("--resume={s}"));
            }
        }
        "cursor-agent" => {
            cmd.args(["--print", "--output-format", "stream-json"]);
            if let Some(s) = id {
                cmd.args(["--resume", s]);
            }
        }
        "opencode" => {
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
    thread::spawn(move || input.write_all(prompt.as_bytes()));
    let stderr = child.inner().stderr.take().unwrap();
    let errors = thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .filter(|l| !l.trim().is_empty())
            .last()
    });
    let stdout = child.inner().stdout.take().unwrap();
    let reader_agent = agent.clone();
    let reader = thread::spawn(move || {
        let mut answered = false;
        let mut error = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                let parsed = if reader_agent == "cursor-agent" && v["type"] == "assistant" {
                    let text = v["message"]["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|part| part["type"] == "text")
                        .filter_map(|part| part["text"].as_str())
                        .collect::<String>();
                    (!text.is_empty()).then(|| json!({"delta":text,"session":v["session_id"]}))
                } else {
                    parse(&v)
                };
                if let Some(event) = parsed {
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
            if status.success() && answered && error.is_none() {
                return Ok(());
            }
            return Err(error
                .or(detail)
                .unwrap_or_else(|| format!("No response. Check {agent} login in a terminal."))
                .chars()
                .take(500)
                .collect());
        }
        if lease.stopped() || start.elapsed() > Duration::from_secs(options.timeout.clamp(30, 1800))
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
}
