// SPDX-License-Identifier: MPL-2.0
//! Universal read-only session & workspace discovery across coding agents,
//! editors, and user-added custom tool folders.
//!
//! Automatically syncs real project paths, latest summaries, smart question
//! detection (`needs_reply`), and CLI resume capabilities for:
//! Antigravity, Codex (CLI & Desktop), Claude Code, OpenCode, Gemini CLI,
//! Cursor, VS Code, Windsurf, Freebuff, DeepAI Code, plus any custom source.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bridge::{user_home_dir, SessionTranscriptEntry};

const MAX_TOTAL_SESSIONS: usize = 40;
const SEVEN_DAYS_SECS: u64 = 7 * 86_400;
const ONE_DAY_SECS: u64 = 86_400;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSessionSource {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    #[serde(default)]
    pub project_hint: Option<String>,
    #[serde(default)]
    pub cli_target: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StructuredQuestion {
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedAgentSession {
    pub source: String,
    pub session_id: String,
    pub short_id: String,
    pub project_path: Option<String>,
    pub project_name: String,
    pub status: String,
    pub summary: String,
    pub last_message: String,
    pub needs_reply: bool,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub questions: Vec<StructuredQuestion>,
    pub resumable_cli: Option<String>,
    pub updated_secs_ago: u64,
    pub updated_at_ms: u64,
    pub transcript_path: Option<String>,
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn short_id_of(id: &str) -> String {
    let count = id.chars().count();
    if count <= 8 {
        id.to_string()
    } else if id.contains('-') {
        id.chars().take(8).collect()
    } else {
        id.chars().skip(count - 8).collect()
    }
}

fn folder_basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn strip_verbatim(raw: String) -> String {
    #[cfg(windows)]
    {
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    raw
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &input[i + 1..i + 3];
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Convert a `file:///` URI or raw path string into a clean local path string.
fn clean_workspace_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let decoded = if let Some(rest) = trimmed.strip_prefix("file:///") {
        let dec = percent_decode(rest);
        if dec.len() >= 2 && dec.as_bytes()[1] == b':' {
            dec.replace('/', "\\")
        } else {
            format!("/{dec}")
        }
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        percent_decode(rest)
    } else {
        trimmed.to_string()
    };
    let clean = strip_verbatim(decoded);
    if clean.len() < 2 {
        return None;
    }
    Some(clean)
}

fn read_head(path: &Path, max_bytes: usize) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn read_tail(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn modified_times(path: &Path, now: SystemTime) -> Option<(u64, u64)> {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let secs_ago = now.duration_since(modified).unwrap_or_default().as_secs();
    let ms = modified
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    Some((secs_ago, ms))
}

fn strip_code_fences(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn strip_noise_for_question_check(text: &str) -> String {
    let no_fences = strip_code_fences(text);
    let mut out = String::with_capacity(no_fences.len());
    for line in no_fences.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('>') {
            continue;
        }
        // Strip inline code spans (`...`)
        let mut in_code = false;
        let mut cleaned = String::with_capacity(trimmed.len());
        for ch in trimmed.chars() {
            if ch == '`' {
                in_code = !in_code;
                continue;
            }
            if !in_code {
                cleaned.push(ch);
            }
        }
        // Strip URLs (so query strings like `?foo=bar` never false-trigger)
        let without_urls = cleaned
            .split_whitespace()
            .filter(|tok| {
                let l = tok.to_ascii_lowercase();
                !(l.starts_with("http://") || l.starts_with("https://") || l.contains("://"))
            })
            .collect::<Vec<_>>()
            .join(" ");
        if !without_urls.is_empty() {
            out.push_str(&without_urls);
            out.push('\n');
        }
    }
    out
}

/// Tier 2 high-precision question detection across ALL agents:
/// ignores code blocks, inline code, URLs, blockquotes, polite greetings,
/// open-ended offers, and rhetorical closings.
pub fn looks_like_question(text: &str) -> bool {
    let cleaned = strip_noise_for_question_check(text);
    let tail: Vec<&str> = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .rev()
        .take(5)
        .collect();
    if tail.is_empty() {
        return false;
    }
    let non_blocking = [
        "how can i help",
        "what can i help",
        "how may i help",
        "what can i do for you",
        "anything else",
        "what would you like to work on",
        "what should we work on",
        "let me know if",
        "feel free to",
        "ready to help",
        "happy to help",
        "hope that helps",
        "does that make sense",
        "sound good",
        "looks good",
        "what's next",
        "what would you like to do",
        "would you like me to explain",
    ];
    let blocking_phrases = [
        "which option",
        "choose one",
        "select one",
        "please confirm",
        "before i proceed",
        "waiting for your",
        "do you want me to",
        "need your input",
        "should i ",
    ];
    for line in tail {
        let lower = line.to_lowercase();
        if non_blocking.iter().any(|g| lower.contains(g)) {
            continue;
        }
        let end_trimmed = line.trim_end_matches(|c: char| matches!(c, '*' | '_' | '"' | '\'' | ')' | ']'));
        if end_trimmed.ends_with('?') || end_trimmed.ends_with('？') {
            return true;
        }
        if blocking_phrases.iter().any(|p| lower.contains(p)) {
            return true;
        }
    }
    false
}

fn extract_text_from_value(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(t) = item.get("text").and_then(Value::as_str) {
                if !t.trim().is_empty() {
                    parts.push(t.trim());
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join(" "));
        }
    }
    None
}

fn extract_workspace_from_json(val: &Value) -> Option<String> {
    let pointers = [
        "/payload/cwd",
        "/cwd",
        "/workspace",
        "/directory",
        "/projectRoot",
        "/project_path",
        "/projectPath",
        "/folder",
        "/workspacePath",
        "/meta/cwd",
    ];
    for ptr in pointers {
        if let Some(s) = val.pointer(ptr).and_then(Value::as_str) {
            if let Some(clean) = clean_workspace_path(s) {
                return Some(clean);
            }
        }
    }
    if let Some(arr) = val
        .pointer("/workspaceUris")
        .or_else(|| val.pointer("/payload/workspaceUris"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                if let Some(clean) = clean_workspace_path(s) {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn is_internal_artifact_path(path: &str) -> bool {
    let norm = path.replace('\\', "/").to_lowercase();
    norm.contains("/.gemini/antigravity/brain/")
        || norm.contains("/.system_generated/")
        || norm.contains("/browser_sandbox/")
}

fn looks_like_file_path(path: &Path) -> bool {
    if path.exists() {
        return path.is_file();
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| !ext.is_empty() && ext.len() <= 10 && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn resolve_workspace_dir(raw: &str) -> Option<String> {
    let clean = clean_workspace_path(raw)?;
    if is_internal_artifact_path(&clean) {
        return None;
    }
    let mut candidate = PathBuf::from(&clean);
    if looks_like_file_path(&candidate) {
        candidate = candidate.parent()?.to_path_buf();
    }
    let mut cur = candidate.as_path();
    while let Some(parent) = cur.parent() {
        if cur.join(".git").exists() {
            return Some(cur.display().to_string());
        }
        cur = parent;
    }
    let out = candidate.display().to_string();
    if is_internal_artifact_path(&out) || out.len() < 3 {
        return None;
    }
    Some(out)
}

fn extract_workspace_from_head(head: &str) -> Option<String> {
    for line in head.lines().take(24) {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(ws) = extract_workspace_from_json(&val) {
            if let Some(resolved) = resolve_workspace_dir(&ws) {
                return Some(resolved);
            }
        }
    }
    // Lightweight fallback for Antigravity transcripts that embed `file:///...` URIs inline.
    if let Some(idx) = head.find("file:///") {
        let rest = &head[idx..];
        let end = rest
            .find(['"', '\'', ' ', '\n', '\r', ')', ']', '}'])
            .unwrap_or(rest.len());
        if let Some(clean) = resolve_workspace_dir(&rest[..end]) {
            return Some(clean);
        }
    }
    None
}

fn extract_session_id_from_head(head: &str) -> Option<String> {
    for line in head.lines().take(12) {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        for ptr in ["/payload/id", "/sessionId", "/session_id", "/id"] {
            if let Some(s) = val.pointer(ptr).and_then(Value::as_str) {
                let t = s.trim();
                if !t.is_empty() && t.len() <= 128 {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

fn content_ends_with_tool_call(val: &Value) -> bool {
    for ptr in ["/message/content", "/payload/content", "/content"] {
        if let Some(arr) = val.pointer(ptr).and_then(Value::as_array) {
            if let Some(last) = arr.last() {
                if let Some(t) = last.get("type").and_then(Value::as_str) {
                    if matches!(t, "tool_use" | "tool_call" | "function_call") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn extract_options_list(val: Option<&Value>) -> Vec<String> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            item.as_str()
                .or_else(|| item.get("label").and_then(Value::as_str))
        })
        .map(|o| truncate_text(o, 120))
        .filter(|o| !o.is_empty())
        .take(6)
        .collect()
}

fn parse_multi_select(val: &Value) -> bool {
    val.get("is_multi_select")
        .or_else(|| val.get("multiSelect"))
        .or_else(|| val.get("multi_select"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn parse_question_payload(raw_args: &Value) -> Option<Vec<StructuredQuestion>> {
    if let Some(raw_questions) = raw_args.get("questions") {
        let parsed: Value = if let Some(s) = raw_questions.as_str() {
            serde_json::from_str(s).ok()?
        } else {
            raw_questions.clone()
        };
        if let Some(arr) = parsed.as_array() {
            let mut out = Vec::new();
            for item in arr.iter().take(6) {
                let Some(question) = item
                    .get("question")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                else {
                    continue;
                };
                let options = extract_options_list(item.get("options").or_else(|| item.get("choices")));
                let multi_select = parse_multi_select(item);
                out.push(StructuredQuestion {
                    question,
                    options,
                    multi_select,
                });
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    let question = raw_args
        .get("question")
        .or_else(|| raw_args.get("prompt"))
        .or_else(|| raw_args.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let options = extract_options_list(raw_args.get("options").or_else(|| raw_args.get("choices")));
    let multi_select = parse_multi_select(raw_args);
    Some(vec![StructuredQuestion {
        question,
        options,
        multi_select,
    }])
}

fn is_question_tool_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "ask_question"
            | "askuserquestion"
            | "ask_user_question"
            | "ask_human"
            | "ask_user"
            | "request_user_input"
            | "confirm_action"
    )
}

/// Tier 1 structured question extractor across Antigravity, Claude Code, Codex, and MCP tools.
pub(crate) fn extract_structured_question(val: &Value) -> Option<Vec<StructuredQuestion>> {
    // 1. Antigravity / generic `tool_calls` array
    if let Some(calls) = val.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let name = call.get("name").and_then(Value::as_str).unwrap_or("");
            let args = call.get("args").or_else(|| call.get("arguments")).unwrap_or(&Value::Null);
            if is_question_tool_name(name) {
                if let Some(parsed) = parse_question_payload(args) {
                    return Some(parsed);
                }
            }
            if name == "write_file" {
                let req_feedback = args
                    .pointer("/ArtifactMetadata/RequestFeedback")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if req_feedback {
                    let summary = args
                        .pointer("/ArtifactMetadata/Summary")
                        .and_then(Value::as_str)
                        .unwrap_or("Plan/artifact ready for your review.");
                    return Some(vec![StructuredQuestion {
                        question: truncate_text(summary, 220),
                        options: vec!["Approve & proceed".to_string(), "Request changes".to_string()],
                        multi_select: false,
                    }]);
                }
            }
            if name == "notify_user" {
                let blocked = args
                    .get("BlockedOnUser")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if blocked {
                    if let Some(msg) = args.get("Message").and_then(Value::as_str) {
                        return Some(vec![StructuredQuestion {
                            question: truncate_text(msg, 220),
                            options: Vec::new(),
                            multi_select: false,
                        }]);
                    }
                }
            }
        }
    }
    // 2. Claude Code / Anthropic `message.content[]` or `content[]` tool_use blocks
    for ptr in ["/message/content", "/payload/content", "/content"] {
        if let Some(arr) = val.pointer(ptr).and_then(Value::as_array) {
            for item in arr {
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                if !matches!(kind, "tool_use" | "tool_call" | "function_call") {
                    continue;
                }
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                if !is_question_tool_name(name) {
                    continue;
                }
                let input = item
                    .get("input")
                    .or_else(|| item.get("args"))
                    .or_else(|| item.get("arguments"))
                    .unwrap_or(&Value::Null);
                if let Some(parsed) = parse_question_payload(input) {
                    return Some(parsed);
                }
            }
        }
    }
    None
}

fn has_non_question_tool_calls(val: &Value) -> bool {
    let Some(calls) = val.get("tool_calls").and_then(Value::as_array) else {
        return false;
    };
    calls.iter().any(|c| {
        let name = c.get("name").and_then(Value::as_str).unwrap_or("");
        !is_question_tool_name(name)
    })
}

fn extract_latest_from_jsonl(
    tail: &str,
    fallback_source: &str,
) -> (String, String, bool, bool, Vec<String>, Vec<StructuredQuestion>) {
    let mut last_assistant: Option<String> = None;
    let mut fallback_step: Option<String> = None;
    let mut extracted_choices: Vec<String> = Vec::new();
    let mut extracted_questions: Vec<StructuredQuestion> = Vec::new();
    let mut is_assistant_latest = false;
    let mut forced_question = false;
    let mut saw_meaningful = false;
    let mut last_is_final_turn = true;

    for line in tail.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
        let source = val.get("source").and_then(Value::as_str).unwrap_or("");
        let status = val.get("status").and_then(Value::as_str).unwrap_or("");
        if matches!(
            kind,
            "session_meta" | "turn_context" | "token_count" | "usage" | "heartbeat"
        ) || (kind == "GENERIC" && status == "RUNNING")
        {
            continue;
        }
        let role = val
            .get("role")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/payload/role").and_then(Value::as_str))
            .or_else(|| val.pointer("/message/role").and_then(Value::as_str))
            .unwrap_or(kind);

        let is_completion_kind = matches!(
            kind,
            "turn.completed" | "result" | "response_done" | "message_stop"
        );
        let is_user_event = matches!(role, "user")
            || source == "USER_EXPLICIT"
            || kind == "USER_INPUT";
        let is_assistant_event = matches!(role, "assistant" | "model" | "agent_message")
            || kind == "assistant"
            || kind == "PLANNER_RESPONSE"
            || source == "MODEL";
        let ask_q = if is_assistant_event {
            extract_structured_question(&val)
        } else {
            None
        };
        let is_in_progress_event = is_user_event
            || matches!(
                kind,
                "tool_use" | "tool_call" | "function_call" | "tool_result" | "item.started"
            )
            || matches!(role, "tool" | "tool_use" | "tool_call" | "function_call")
            || has_non_question_tool_calls(&val);
        let ends_with_tool_call = content_ends_with_tool_call(&val);

        if let Some(qs) = ask_q {
            if !saw_meaningful {
                let q_text = if qs.len() > 1 {
                    qs.iter()
                        .enumerate()
                        .map(|(i, q)| format!("{}. {}", i + 1, q.question))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    qs[0].question.clone()
                };
                last_assistant = Some(q_text);
                extracted_choices = qs.first().map(|q| q.options.clone()).unwrap_or_default();
                extracted_questions = qs;
                is_assistant_latest = true;
                last_is_final_turn = true;
                forced_question = true;
                break;
            }
        }

        if !saw_meaningful {
            saw_meaningful = true;
            last_is_final_turn = if is_completion_kind {
                true
            } else if is_in_progress_event || ends_with_tool_call {
                false
            } else {
                is_assistant_event
            };
        }

        let text = val
            .pointer("/message/content")
            .and_then(extract_text_from_value)
            .or_else(|| val.pointer("/payload/message").and_then(extract_text_from_value))
            .or_else(|| val.pointer("/payload/content").and_then(extract_text_from_value))
            .or_else(|| val.get("content").and_then(extract_text_from_value))
            .or_else(|| val.get("message").and_then(extract_text_from_value))
            .or_else(|| val.get("summary").and_then(extract_text_from_value))
            .or_else(|| val.get("toolSummary").and_then(extract_text_from_value))
            .or_else(|| val.pointer("/args/toolSummary").and_then(extract_text_from_value))
            .or_else(|| val.get("text").and_then(extract_text_from_value));

        let Some(content) = text else {
            continue;
        };
        if is_assistant_event && last_assistant.is_none() {
            last_assistant = Some(content.clone());
            if fallback_step.is_none() {
                is_assistant_latest = true;
            }
        }
        if fallback_step.is_none() {
            fallback_step = Some(content);
        }
        if last_assistant.is_some() {
            break;
        }
    }

    let full = last_assistant
        .or(fallback_step)
        .unwrap_or_else(|| format!("{fallback_source} session active"));
    let needs_reply =
        forced_question || (is_assistant_latest && last_is_final_turn && looks_like_question(&full));
    let summary = truncate_text(&full, 88);
    let last_message = truncate_text(&full, 400);
    (
        summary,
        last_message,
        needs_reply,
        last_is_final_turn,
        extracted_choices,
        extracted_questions,
    )
}

fn collect_files_by_ext(
    dir: &Path,
    depth: usize,
    exts: &[&str],
    max_age_secs: u64,
    now: SystemTime,
    out: &mut Vec<(u64, u64, PathBuf)>,
) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_by_ext(&path, depth - 1, exts, max_age_secs, now, out);
        } else {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if exts.iter().any(|e| *e == ext) {
                if let Some((secs_ago, ms)) = modified_times(&path, now) {
                    if secs_ago <= max_age_secs {
                        out.push((secs_ago, ms, path));
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_session(
    source: &str,
    session_id: String,
    project_path: Option<String>,
    fallback_project: &str,
    summary: String,
    last_message: String,
    needs_reply: bool,
    last_is_final_turn: bool,
    resumable_cli: Option<String>,
    updated_secs_ago: u64,
    updated_at_ms: u64,
    transcript_path: Option<PathBuf>,
) -> SyncedAgentSession {
    let project_name = project_path
        .as_deref()
        .map(folder_basename)
        .unwrap_or_else(|| fallback_project.to_string());
    let status = if needs_reply {
        "question"
    } else if last_is_final_turn {
        if updated_secs_ago <= 12 {
            "active"
        } else {
            "idle"
        }
    } else if updated_secs_ago <= 45 {
        "active"
    } else {
        "idle"
    }
    .to_string();
    let short_id = short_id_of(&session_id);
    SyncedAgentSession {
        source: source.to_string(),
        session_id,
        short_id,
        project_path,
        project_name,
        status,
        summary,
        last_message,
        needs_reply,
        choices: Vec::new(),
        questions: Vec::new(),
        resumable_cli,
        updated_secs_ago,
        updated_at_ms,
        transcript_path: transcript_path.map(|p| strip_verbatim(p.display().to_string())),
    }
}

fn scan_antigravity(home: &Path, now: SystemTime) -> Vec<SyncedAgentSession> {
    let brain_dir = home.join(".gemini").join("antigravity").join("brain");
    let Ok(entries) = fs::read_dir(&brain_dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let transcript = dir
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if !transcript.is_file() {
            continue;
        }
        if let Some((secs_ago, ms)) = modified_times(&transcript, now) {
            if secs_ago <= SEVEN_DAYS_SECS {
                items.push((secs_ago, ms, transcript, entry.file_name().to_string_lossy().into_owned()));
            }
        }
    }
    items.sort_by_key(|a| a.0);
    items
        .into_iter()
        .take(6)
        .map(|(secs_ago, ms, transcript, id)| {
            let head = read_head(&transcript, 12 * 1024).unwrap_or_default();
            let tail = read_tail(&transcript, 24 * 1024).unwrap_or_default();
            let project_path = extract_workspace_from_head(&head);
            let (summary, last_message, needs_reply, last_is_final_turn, choices, questions) =
                extract_latest_from_jsonl(&tail, "Antigravity");
            let mut session = make_session(
                "Antigravity",
                id,
                project_path,
                "Antigravity",
                summary,
                last_message,
                needs_reply,
                last_is_final_turn,
                None,
                secs_ago,
                ms,
                Some(transcript),
            );
            session.choices = choices;
            session.questions = questions;
            session
        })
        .collect()
}

fn scan_codex(home: &Path, now: SystemTime) -> Vec<SyncedAgentSession> {
    let root = home.join(".codex").join("sessions");
    let mut files = Vec::new();
    collect_files_by_ext(&root, 4, &["jsonl"], SEVEN_DAYS_SECS, now, &mut files);
    files.sort_by_key(|a| a.0);
    files
        .into_iter()
        .take(6)
        .map(|(secs_ago, ms, path)| {
            let head = read_head(&path, 8 * 1024).unwrap_or_default();
            let tail = read_tail(&path, 24 * 1024).unwrap_or_default();
            let project_path = extract_workspace_from_head(&head);
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("codex")
                .to_string();
            let session_id = extract_session_id_from_head(&head).unwrap_or(stem);
            let (summary, last_message, needs_reply, last_is_final_turn, choices, questions) =
                extract_latest_from_jsonl(&tail, "Codex");
            let mut session = make_session(
                "Codex",
                session_id,
                project_path,
                "Codex",
                summary,
                last_message,
                needs_reply,
                last_is_final_turn,
                Some("codex".to_string()),
                secs_ago,
                ms,
                Some(path),
            );
            session.choices = choices;
            session.questions = questions;
            session
        })
        .collect()
}

fn scan_claude(home: &Path, now: SystemTime) -> Vec<SyncedAgentSession> {
    let root = home.join(".claude").join("projects");
    let mut files = Vec::new();
    collect_files_by_ext(&root, 3, &["jsonl"], SEVEN_DAYS_SECS, now, &mut files);
    files.sort_by_key(|a| a.0);
    files
        .into_iter()
        .take(6)
        .map(|(secs_ago, ms, path)| {
            let head = read_head(&path, 8 * 1024).unwrap_or_default();
            let tail = read_tail(&path, 24 * 1024).unwrap_or_default();
            let project_path = extract_workspace_from_head(&head);
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("claude")
                .to_string();
            let session_id = extract_session_id_from_head(&head).unwrap_or(stem);
            let (summary, last_message, needs_reply, last_is_final_turn, choices, questions) =
                extract_latest_from_jsonl(&tail, "Claude Code");
            let mut session = make_session(
                "Claude Code",
                session_id,
                project_path,
                "Claude Code",
                summary,
                last_message,
                needs_reply,
                last_is_final_turn,
                Some("claude".to_string()),
                secs_ago,
                ms,
                Some(path),
            );
            session.choices = choices;
            session.questions = questions;
            session
        })
        .collect()
}

fn scan_opencode(home: &Path, local_appdata: Option<&Path>, now: SystemTime) -> Vec<SyncedAgentSession> {
    let mut files = Vec::new();
    let mut roots = vec![home
        .join(".local")
        .join("share")
        .join("opencode")
        .join("storage")
        .join("session")];
    if let Some(la) = local_appdata {
        roots.push(la.join("opencode").join("storage").join("session"));
    }
    for root in roots {
        collect_files_by_ext(&root, 3, &["json"], SEVEN_DAYS_SECS, now, &mut files);
    }
    files.sort_by_key(|a| a.0);
    files
        .into_iter()
        .take(5)
        .filter_map(|(secs_ago, ms, path)| {
            let raw = fs::read_to_string(&path).ok()?;
            let val: Value = serde_json::from_str(&raw).ok()?;
            let session_id = val
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_string))?;
            let project_path = extract_workspace_from_json(&val);
            let title = val
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("OpenCode session");
            let updated_ms = val
                .pointer("/time/updated")
                .and_then(Value::as_u64)
                .unwrap_or(ms);
            let summary = truncate_text(title, 88);
            Some(make_session(
                "OpenCode",
                session_id,
                project_path,
                "OpenCode",
                summary.clone(),
                summary,
                false,
                true,
                Some("opencode".to_string()),
                secs_ago,
                updated_ms,
                Some(path),
            ))
        })
        .collect()
}

fn scan_gemini(home: &Path, now: SystemTime) -> Vec<SyncedAgentSession> {
    let root = home.join(".gemini").join("tmp");
    let mut files = Vec::new();
    collect_files_by_ext(&root, 4, &["json"], SEVEN_DAYS_SECS, now, &mut files);
    files.retain(|(_, _, p)| {
        p.components()
            .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("chats"))
    });
    files.sort_by_key(|a| a.0);
    files
        .into_iter()
        .take(4)
        .filter_map(|(secs_ago, ms, path)| {
            let raw = fs::read_to_string(&path).ok()?;
            let val: Value = serde_json::from_str(&raw).ok()?;
            let project_path = extract_workspace_from_json(&val);
            let session_id = val
                .get("sessionId")
                .or_else(|| val.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_string))?;
            let last_msg = val
                .get("messages")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter().rev().find_map(|m| {
                        let role = m.get("type").or_else(|| m.get("role")).and_then(Value::as_str)?;
                        if matches!(role, "gemini" | "model" | "assistant") {
                            m.get("content").and_then(extract_text_from_value)
                        } else {
                            None
                        }
                    })
                })
                .unwrap_or_else(|| "Gemini CLI session".to_string());
            let needs_reply = looks_like_question(&last_msg);
            Some(make_session(
                "Gemini CLI",
                session_id,
                project_path,
                "Gemini CLI",
                truncate_text(&last_msg, 88),
                truncate_text(&last_msg, 400),
                needs_reply,
                true,
                Some("gemini".to_string()),
                secs_ago,
                ms,
                Some(path),
            ))
        })
        .collect()
}

fn scan_editor_workspaces(app_data: &Path, now: SystemTime) -> Vec<SyncedAgentSession> {
    let editors = [
        ("Cursor", "Cursor"),
        ("VS Code", "Code"),
        ("Windsurf", "Windsurf"),
    ];
    let mut out = Vec::new();
    for (label, folder) in editors {
        let storage = app_data.join(folder).join("User").join("workspaceStorage");
        let Ok(entries) = fs::read_dir(&storage) else {
            continue;
        };
        let mut ws_files = Vec::new();
        for entry in entries.flatten() {
            let ws_json = entry.path().join("workspace.json");
            if !ws_json.is_file() {
                continue;
            }
            if let Some((secs_ago, ms)) = modified_times(&ws_json, now) {
                if secs_ago <= ONE_DAY_SECS {
                    ws_files.push((secs_ago, ms, ws_json));
                }
            }
        }
        ws_files.sort_by_key(|a| a.0);
        for (secs_ago, ms, ws_json) in ws_files.into_iter().take(4) {
            let Ok(raw) = fs::read_to_string(&ws_json) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let Some(project_path) = extract_workspace_from_json(&val) else {
                continue;
            };
            let name = folder_basename(&project_path);
            let id = ws_json
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("ws")
                .to_string();
            let mut session = make_session(
                label,
                id,
                Some(project_path),
                &name,
                format!("Workspace open in {label}"),
                String::new(),
                false,
                true,
                (label == "Cursor").then(|| "cursor-agent".to_string()),
                secs_ago,
                ms,
                None,
            );
            session.status = "idle".to_string();
            out.push(session);
        }
    }
    out
}

fn scan_desktop_agent_dirs(home: &Path, app_data: Option<&Path>, now: SystemTime) -> Vec<SyncedAgentSession> {
    let mut dirs: Vec<(&str, PathBuf)> = vec![("Freebuff", home.join(".freebuff"))];
    if let Some(ad) = app_data {
        dirs.push(("Freebuff", ad.join("@codebufffreebuff-desktop")));
        dirs.push(("DeepAI Code", ad.join("deepai-code-desktop")));
    }
    let mut out = Vec::new();
    for (label, root) in dirs {
        if !root.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_files_by_ext(&root, 3, &["jsonl", "json"], SEVEN_DAYS_SECS, now, &mut files);
        files.retain(|(_, _, p)| {
            let n = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            n.contains("session") || n.contains("chat") || n.contains("thread") || n.contains("history")
        });
        files.sort_by_key(|a| a.0);
        for (secs_ago, ms, path) in files.into_iter().take(4) {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let head = read_head(&path, 8 * 1024).unwrap_or_default();
            let tail = read_tail(&path, 24 * 1024).unwrap_or_default();
            let project_path = extract_workspace_from_head(&head);
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("session")
                .to_string();
            let (summary, last_message, needs_reply, last_is_final_turn, choices, questions) = if ext == "jsonl" {
                extract_latest_from_jsonl(&tail, label)
            } else {
                let s = serde_json::from_str::<Value>(&head)
                    .ok()
                    .and_then(|v| {
                        v.get("title")
                            .or_else(|| v.get("summary"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| format!("{label} session"));
                let q = looks_like_question(&s);
                (truncate_text(&s, 88), truncate_text(&s, 400), q, true, Vec::new(), Vec::new())
            };
            let mut session = make_session(
                label,
                stem,
                project_path,
                label,
                summary,
                last_message,
                needs_reply,
                last_is_final_turn,
                (label == "Freebuff").then(|| "freebuff".to_string()),
                secs_ago,
                ms,
                Some(path),
            );
            session.choices = choices;
            session.questions = questions;
            out.push(session);
        }
    }
    out
}

/// Adaptive scanner for any user-added tool/agent/chat directory.
pub fn scan_custom_source(src: &CustomSessionSource, now: SystemTime) -> Vec<SyncedAgentSession> {
    let root = PathBuf::from(src.folder_path.trim());
    if !root.is_dir() {
        return Vec::new();
    }
    let label = if src.name.trim().is_empty() {
        "Custom Tool"
    } else {
        src.name.trim()
    };
    let mut files = Vec::new();
    collect_files_by_ext(
        &root,
        3,
        &["jsonl", "json", "log", "md"],
        SEVEN_DAYS_SECS,
        now,
        &mut files,
    );
    files.sort_by_key(|a| a.0);

    let cli_target = src
        .cli_target
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            matches!(
                *s,
                "codex" | "claude" | "gemini" | "opencode" | "cursor-agent" | "copilot"
            )
        })
        .map(str::to_string);

    files
        .into_iter()
        .take(5)
        .map(|(secs_ago, ms, path)| {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let head = read_head(&path, 8 * 1024).unwrap_or_default();
            let tail = read_tail(&path, 24 * 1024).unwrap_or_default();
            let detected_ws = extract_workspace_from_head(&head).or_else(|| {
                src.project_hint
                    .as_deref()
                    .and_then(clean_workspace_path)
            });
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("session")
                .to_string();
            let (summary, last_message, needs_reply, last_is_final_turn, choices, questions) = if ext == "jsonl" {
                extract_latest_from_jsonl(&tail, label)
            } else if ext == "json" {
                if let Ok(val) = serde_json::from_str::<Value>(&tail) {
                    let msg = val
                        .get("title")
                        .or_else(|| val.get("summary"))
                        .or_else(|| val.get("message"))
                        .and_then(extract_text_from_value)
                        .unwrap_or_else(|| format!("{label}: {stem}"));
                    let q = looks_like_question(&msg);
                    (truncate_text(&msg, 88), truncate_text(&msg, 400), q, true, Vec::new(), Vec::new())
                } else {
                    let fallback = format!("{label}: {stem}");
                    (fallback.clone(), fallback, false, true, Vec::new(), Vec::new())
                }
            } else {
                let last_lines: String = tail
                    .lines()
                    .rev()
                    .filter(|l| !l.trim().is_empty())
                    .take(5)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                let text = if last_lines.is_empty() {
                    format!("{label}: {stem}")
                } else {
                    last_lines
                };
                let q = looks_like_question(&text);
                (truncate_text(&text, 88), truncate_text(&text, 400), q, true, Vec::new(), Vec::new())
            };
            let mut session = make_session(
                label,
                stem,
                detected_ws,
                label,
                summary,
                last_message,
                needs_reply,
                last_is_final_turn,
                cli_target.clone(),
                secs_ago,
                ms,
                Some(path),
            );
            session.choices = choices;
            session.questions = questions;
            session
        })
        .collect()
}

/// Scan all built-in agents/editors plus user-configured custom sources.
pub fn scan_all_sessions(custom_sources: Vec<CustomSessionSource>) -> Vec<SyncedAgentSession> {
    let now = SystemTime::now();
    let mut sessions = Vec::new();
    if let Some(home) = user_home_dir() {
        let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
        let local_appdata = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        sessions.extend(scan_antigravity(&home, now));
        sessions.extend(scan_codex(&home, now));
        sessions.extend(scan_claude(&home, now));
        sessions.extend(scan_opencode(&home, local_appdata.as_deref(), now));
        sessions.extend(scan_gemini(&home, now));
        if let Some(ad) = app_data.as_deref() {
            sessions.extend(scan_editor_workspaces(ad, now));
        }
        sessions.extend(scan_desktop_agent_dirs(&home, app_data.as_deref(), now));
    }
    for src in &custom_sources {
        sessions.extend(scan_custom_source(src, now));
    }

    let mut seen = HashSet::new();
    sessions.retain(|s| {
        let key = format!(
            "{}:{}:{}",
            s.source.to_lowercase(),
            s.session_id,
            s.project_path.as_deref().unwrap_or("")
        );
        seen.insert(key)
    });
    sessions.sort_by_key(|s| s.updated_secs_ago);
    sessions.truncate(MAX_TOTAL_SESSIONS);
    sessions
}

/// Safely read the last 16 entries from a synced `.jsonl`, `.json`, `.log`, or `.md` session file.
pub fn read_session_file(
    raw_path: String,
    custom_roots: Vec<String>,
) -> Result<Vec<SessionTranscriptEntry>, String> {
    let path = PathBuf::from(raw_path.trim());
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "jsonl" | "json" | "log" | "md") {
        return Err("Unsupported session file type.".to_string());
    }
    let canon = path
        .canonicalize()
        .map_err(|_| "Session file not found.".to_string())?;
    let mut allowed_roots = Vec::new();
    if let Some(home) = user_home_dir() {
        if let Ok(c) = home.canonicalize() {
            allowed_roots.push(c);
        }
    }
    for key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(key) {
            if let Ok(c) = PathBuf::from(v).canonicalize() {
                allowed_roots.push(c);
            }
        }
    }
    for root in custom_roots {
        if let Ok(c) = PathBuf::from(root.trim()).canonicalize() {
            allowed_roots.push(c);
        }
    }
    if !allowed_roots.iter().any(|r| canon.starts_with(r)) {
        return Err("Session path is outside allowed user and custom folders.".to_string());
    }

    let tail = read_tail(&canon, 128 * 1024)
        .ok_or_else(|| "Could not read session file.".to_string())?;
    if ext == "jsonl" {
        return Ok(crate::bridge::parse_transcript_tail(&tail, 24));
    }
    if ext == "json" {
        if let Ok(val) = serde_json::from_str::<Value>(&tail) {
            if let Some(arr) = val.get("messages").and_then(Value::as_array) {
                let entries: Vec<SessionTranscriptEntry> = arr
                    .iter()
                    .filter_map(|m| {
                        let role = m
                            .get("role")
                            .or_else(|| m.get("type"))
                            .and_then(Value::as_str)
                            .unwrap_or("msg")
                            .to_string();
                        let text = m.get("content").and_then(extract_text_from_value)?;
                        Some(SessionTranscriptEntry {
                            role,
                            text: truncate_text(&text, 220),
                            time: String::new(),
                        })
                    })
                    .collect();
                let start = entries.len().saturating_sub(16);
                return Ok(entries[start..].to_vec());
            }
            if let Some(title) = val
                .get("title")
                .or_else(|| val.get("summary"))
                .and_then(Value::as_str)
            {
                return Ok(vec![SessionTranscriptEntry {
                    role: "session".to_string(),
                    text: truncate_text(title, 220),
                    time: String::new(),
                }]);
            }
        }
    }
    let lines: Vec<SessionTranscriptEntry> = tail
        .lines()
        .filter(|l| !l.trim().is_empty())
        .rev()
        .take(16)
        .map(|l| SessionTranscriptEntry {
            role: "log".to_string(),
            text: truncate_text(l, 220),
            time: String::new(),
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_question_detection_handles_options_and_ignores_code_blocks() {
        assert!(looks_like_question(
            "Which option do you prefer?\n1. Keep monolith\n2. Split tabs"
        ));
        assert!(!looks_like_question("Done updating config. Let me know how it looks."));
        assert!(looks_like_question("Should I push these commits now"));
        assert!(!looks_like_question(
            "Updated helper:\n```ts\nconst x = flag ? 1 : 2;\n```\nAll tests passed."
        ));
        assert!(!looks_like_question("Build finished with 0 warnings."));
    }

    #[test]
    fn scans_codex_claude_antigravity_and_custom_sources_with_real_project_paths() {
        let base = std::env::temp_dir().join(format!(
            "fd-sessions-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let now = SystemTime::now();

        // Codex JSONL with real cwd and question followed by options.
        let codex_dir = base.join(".codex").join("sessions").join("2026");
        fs::create_dir_all(&codex_dir).unwrap();
        fs::write(
            codex_dir.join("rollout-abc123.jsonl"),
            concat!(
                "{\"type\":\"session_meta\",\"payload\":{\"id\":\"codex-99\",\"cwd\":\"C:\\\\dev\\\\alpha\"}}\n",
                "{\"role\":\"assistant\",\"content\":\"Which branch should I target?\\n1. main\\n2. dev\"}\n"
            ),
        )
        .unwrap();

        // Claude Code JSONL with cwd and sessionId.
        let claude_dir = base.join(".claude").join("projects").join("c--dev-beta");
        fs::create_dir_all(&claude_dir).unwrap();
        fs::write(
            claude_dir.join("sess-42.jsonl"),
            concat!(
                "{\"cwd\":\"C:\\\\dev\\\\beta\",\"sessionId\":\"claude-42\"}\n",
                "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"All checks passed.\"}]}}\n"
            ),
        )
        .unwrap();

        // Antigravity transcript with workspaceUris.
        let ag_logs = base
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join("conv-12345678")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&ag_logs).unwrap();
        fs::write(
            ag_logs.join("transcript.jsonl"),
            concat!(
                "{\"workspaceUris\":[\"file:///c%3A/dev/gamma\"]}\n",
                "{\"role\":\"assistant\",\"message\":\"Finished refactor.\"}\n"
            ),
        )
        .unwrap();

        // Custom tool source folder with plain markdown log.
        let custom_dir = base.join("custom-tool");
        fs::create_dir_all(&custom_dir).unwrap();
        fs::write(
            custom_dir.join("notes.md"),
            "Status ok\nWould you like me to deploy?\n",
        )
        .unwrap();

        let codex = scan_codex(&base, now);
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].project_name, "alpha");
        assert_eq!(codex[0].session_id, "codex-99");
        assert_eq!(codex[0].resumable_cli.as_deref(), Some("codex"));
        assert!(codex[0].needs_reply);
        assert_eq!(codex[0].status, "question");

        let claude = scan_claude(&base, now);
        assert_eq!(claude.len(), 1);
        assert_eq!(claude[0].project_name, "beta");
        assert_eq!(claude[0].session_id, "claude-42");
        assert_eq!(claude[0].resumable_cli.as_deref(), Some("claude"));
        assert!(!claude[0].needs_reply);

        let ag = scan_antigravity(&base, now);
        assert_eq!(ag.len(), 1);
        assert_eq!(ag[0].project_name, "gamma");
        assert_eq!(ag[0].project_path.as_deref(), Some(r"c:\dev\gamma"));
        assert_eq!(ag[0].resumable_cli, None);

        let custom = scan_custom_source(
            &CustomSessionSource {
                id: "my-tool".into(),
                name: "MyAgent".into(),
                folder_path: custom_dir.display().to_string(),
                project_hint: Some(r"C:\dev\delta".into()),
                cli_target: Some("opencode".into()),
            },
            now,
        );
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].source, "MyAgent");
        assert_eq!(custom[0].project_name, "delta");
        assert_eq!(custom[0].resumable_cli.as_deref(), Some("opencode"));
        assert!(custom[0].needs_reply);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn completed_assistant_turn_turns_idle_after_12s() {
        let tail = concat!(
            "{\"role\":\"user\",\"content\":\"Fix bug\"}\n",
            "{\"role\":\"assistant\",\"content\":\"All tests passed.\"}\n",
            "{\"type\":\"token_count\",\"usage\":123}\n"
        );
        let (summary, last_message, needs_reply, last_is_final, _, _) =
            extract_latest_from_jsonl(tail, "Codex");
        assert!(last_is_final);
        assert!(!needs_reply);

        let idle = make_session(
            "Codex",
            "s-done".into(),
            Some(r"C:\dev\alpha".into()),
            "Codex",
            summary.clone(),
            last_message.clone(),
            needs_reply,
            last_is_final,
            Some("codex".into()),
            20,
            1000,
            None,
        );
        assert_eq!(idle.status, "idle");

        let just_finished = make_session(
            "Codex",
            "s-now".into(),
            Some(r"C:\dev\alpha".into()),
            "Codex",
            summary,
            last_message,
            needs_reply,
            last_is_final,
            Some("codex".into()),
            5,
            1000,
            None,
        );
        assert_eq!(just_finished.status, "active");
    }

    #[test]
    fn in_progress_tool_call_stays_active_up_to_45s() {
        let tail = concat!(
            "{\"role\":\"assistant\",\"content\":\"Running checks.\"}\n",
            "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"tool_use\",\"name\":\"bash\"}]}}\n"
        );
        let (summary, last_message, needs_reply, last_is_final, _, _) =
            extract_latest_from_jsonl(tail, "Claude Code");
        assert!(!last_is_final);
        assert!(!needs_reply);

        let running = make_session(
            "Claude Code",
            "s-run".into(),
            Some(r"C:\dev\beta".into()),
            "Claude Code",
            summary.clone(),
            last_message.clone(),
            needs_reply,
            last_is_final,
            Some("claude".into()),
            25,
            1000,
            None,
        );
        assert_eq!(running.status, "active");

        let stale = make_session(
            "Claude Code",
            "s-stale".into(),
            Some(r"C:\dev\beta".into()),
            "Claude Code",
            summary,
            last_message,
            needs_reply,
            last_is_final,
            Some("claude".into()),
            50,
            1000,
            None,
        );
        assert_eq!(stale.status, "idle");

        let user_tail = "{\"role\":\"user\",\"content\":\"Run build\"}\n";
        let (_, _, _, user_final, _, _) = extract_latest_from_jsonl(user_tail, "Codex");
        assert!(!user_final);
    }

    #[test]
    fn detects_antigravity_planner_ask_question_and_clears_after_user_input() {
        let waiting_tail = concat!(
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"tool_calls\":[{\"name\":\"ask_question\",\"args\":{\"questions\":\"[{\\\"question\\\":\\\"Pick one?\\\",\\\"options\\\":[\\\"Option A\\\",\\\"Option B\\\"]}]\"}}]}\n",
            "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"status\":\"RUNNING\",\"content\":\"Waiting\"}\n"
        );
        let (_, msg, needs_reply, is_final, choices, questions) =
            extract_latest_from_jsonl(waiting_tail, "Antigravity");
        assert!(needs_reply);
        assert!(is_final);
        assert!(msg.contains("Pick one?"));
        assert_eq!(choices, vec!["Option A", "Option B"]);
        assert_eq!(questions.len(), 1);
        assert!(!questions[0].multi_select);

        let answered_tail = concat!(
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"tool_calls\":[{\"name\":\"ask_question\",\"args\":{\"questions\":\"[{\\\"question\\\":\\\"Pick one?\\\",\\\"options\\\":[\\\"Option A\\\",\\\"Option B\\\"]}]\"}}]}\n",
            "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"content\":\"Option A\"}\n"
        );
        let (_, _, needs_reply2, _, choices2, questions2) =
            extract_latest_from_jsonl(answered_tail, "Antigravity");
        assert!(!needs_reply2);
        assert!(choices2.is_empty());
        assert!(questions2.is_empty());
    }

    #[test]
    fn ignores_polite_greeting_and_signoff_questions() {
        assert!(!looks_like_question(
            "I'm online and ready! How can I help you with **UIFlow**?"
        ));
        assert!(!looks_like_question(
            "Done! Let me know if you need anything else?"
        ));
        assert!(!looks_like_question(
            "All set. What would you like to work on next?"
        ));
        assert!(!looks_like_question(
            "Updated config. Does that make sense?"
        ));
        assert!(!looks_like_question(
            "Sound good?"
        ));
        assert!(!looks_like_question(
            "See https://example.com/search?q=test for details."
        ));
        assert!(!looks_like_question(
            "Check `const ok = flag ? true : false` in App.tsx."
        ));
        assert!(looks_like_question(
            "Should I migrate the database or keep SQLite?"
        ));
    }

    #[test]
    fn detects_claude_code_ask_user_question_tool_use() {
        let line = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"AskUserQuestion","input":{"questions":[{"question":"Which database?","options":[{"label":"Postgres"},{"label":"SQLite"}]}]}}]}}"#;
        let (_, msg, needs_reply, _, choices, questions) = extract_latest_from_jsonl(line, "Claude Code");
        assert!(needs_reply);
        assert!(msg.contains("Which database?"));
        assert_eq!(choices, vec!["Postgres", "SQLite"]);
        assert_eq!(questions.len(), 1);
        assert!(!questions[0].multi_select);
    }

    #[test]
    fn parses_multiple_questions_and_multi_select_flag() {
        let line = r#"{"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"ask_question","args":{"questions":"[{\"question\":\"Which targets?\",\"options\":[\"Web\",\"Desktop\",\"Mobile\"],\"is_multi_select\":true},{\"question\":\"Preferred theme?\",\"options\":[\"Dark\",\"Light\"]}]"}}]}"#;
        let (_, msg, needs_reply, is_final, choices, questions) =
            extract_latest_from_jsonl(line, "Antigravity");
        assert!(needs_reply);
        assert!(is_final);
        assert!(msg.contains("1. Which targets?"));
        assert!(msg.contains("2. Preferred theme?"));
        assert_eq!(choices, vec!["Web", "Desktop", "Mobile"]);
        assert_eq!(questions.len(), 2);
        assert!(questions[0].multi_select);
        assert_eq!(questions[0].options, vec!["Web", "Desktop", "Mobile"]);
        assert!(!questions[1].multi_select);
        assert_eq!(questions[1].options, vec!["Dark", "Light"]);
    }

    #[test]
    fn rejects_artifact_logs_and_resolves_file_uris_to_parent_dir() {
        assert_eq!(
            resolve_workspace_dir(
                "file:///C:/Users/dev/.gemini/antigravity/brain/abc/.system_generated/tasks/task-3.log"
            ),
            None
        );
        let resolved = resolve_workspace_dir("file:///C:/Users/dev/my-app/widget.html");
        assert_eq!(resolved.as_deref(), Some(r"C:\Users\dev\my-app"));
        assert!(!resolved.unwrap().ends_with("widget.html"));
    }
}
