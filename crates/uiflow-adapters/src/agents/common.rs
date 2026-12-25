//! Shared helpers for coding-agent adapters: hook commands, atomic writes,
//! patch-plan assembly, and preview diffs.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Map, Value};
use uiflow_core::{hex_decode, sha256_hex, CoreError, CoreResult, PatchOp, PatchPlan, ThemeManifest};

/// Local FormaDeck control-plane endpoint that all generated hooks post to.
pub const EVENT_ENDPOINT: &str = "http://127.0.0.1:17777/v1/event";

/// Tilde path of the bearer token read by every generated hook command.
pub const TOKEN_PATH_TILDE: &str = "~/.uiflow/state/token";

/// Prefix for FormaDeck-managed theme identifiers in JSONC configs.
pub const MANAGED_THEME_PREFIX: &str = "formadeck-";

/// Relative path of the Claude Code status line script below `~`.
pub const STATUSLINE_SCRIPT_REL: &str = ".claude/uiflow-statusline.sh";

pub(crate) const SOURCE_CLAUDE: &str = "claude-code";
pub(crate) const SOURCE_OPENCODE: &str = "opencode";
pub(crate) const SOURCE_CODEX: &str = "codex-cli";
pub(crate) const SOURCE_GEMINI: &str = "gemini-cli";
pub(crate) const SOURCE_FREEBUFF: &str = "freebuff";

pub(crate) fn adapter_err(adapter: &str, message: impl Into<String>) -> CoreError {
    CoreError::Adapter {
        adapter: adapter.to_string(),
        message: message.into(),
    }
}

/// Resolve the user's home directory from the standard environment variables.
pub(crate) fn resolve_home() -> Option<PathBuf> {
    let non_empty = |key: &str| env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(home) = non_empty("HOME") {
        return Some(home);
    }
    if let Some(profile) = non_empty("USERPROFILE") {
        return Some(profile);
    }
    match (env::var_os("HOMEDRIVE"), env::var_os("HOMEPATH")) {
        (Some(drive), Some(path)) if !drive.is_empty() && !path.is_empty() => {
            let mut combined = drive;
            combined.push(path);
            Some(PathBuf::from(combined))
        }
        _ => None,
    }
}

pub(crate) fn require_home<'a>(home: &'a Option<PathBuf>, adapter: &str) -> CoreResult<&'a Path> {
    home.as_deref().ok_or_else(|| {
        adapter_err(
            adapter,
            "cannot resolve the home directory; set HOME or USERPROFILE",
        )
    })
}

pub(crate) fn tilde(rel: &str) -> String {
    format!("~/{rel}")
}

/// Stable theme identifier written into agent configs.
pub fn managed_theme_label(theme: &ThemeManifest) -> String {
    format!("{MANAGED_THEME_PREFIX}{}", theme.id)
}

/// Build the shell hook command that forwards a harness event to the control plane.
///
/// The command reads the harness JSON from stdin and forwards it with the
/// local bearer token. `|| true` keeps a stopped control plane from blocking
/// the agent (some harnesses treat exit code 2 as a deny).
pub fn hook_command(source: &str, event: &str) -> String {
    format!(
        concat!(
            "curl -fsS -m 2 -X POST \"",
            "{endpoint}",
            "\" -H \"Authorization: Bearer $(cat {token} 2>/dev/null)\"",
            " -H \"Content-Type: application/json\"",
            " -H \"X-FormaDeck-Source: {source}\"",
            " -H \"X-FormaDeck-Hook: {event}\"",
            " --data-binary @- || true"
        ),
        endpoint = EVENT_ENDPOINT,
        token = TOKEN_PATH_TILDE,
        source = source,
        event = event
    )
}

/// True when `command` is a FormaDeck-managed hook command for `source`.
pub(crate) fn is_managed_command(command: &str, source: &str) -> bool {
    command.contains(EVENT_ENDPOINT) && command.contains(&format!("X-FormaDeck-Source: {source}"))
}

/// True when `command` is a FormaDeck-managed hook command for `source` and `event`.
pub(crate) fn is_managed_hook_command(command: &str, source: &str, event: &str) -> bool {
    is_managed_command(command, source)
        && command.contains(&format!("X-FormaDeck-Hook: {event}\""))
}

/// Build a single hook handler object (`type = "command"`).
pub(crate) fn hook_handler(
    source: &str,
    event: &str,
    handler_name: Option<&str>,
    timeout_secs: Option<u64>,
) -> Value {
    let mut map = Map::new();
    if let Some(name) = handler_name {
        map.insert("name".into(), Value::String(name.to_string()));
    }
    map.insert("type".into(), Value::String("command".into()));
    map.insert("command".into(), Value::String(hook_command(source, event)));
    if let Some(timeout) = timeout_secs {
        map.insert("timeout".into(), json!(timeout));
    }
    Value::Object(map)
}

/// Build a matcher group containing one FormaDeck hook handler.
pub(crate) fn hook_group(
    source: &str,
    event: &str,
    matcher: Option<&str>,
    handler_name: Option<&str>,
    timeout_secs: Option<u64>,
) -> Value {
    let mut map = Map::new();
    if let Some(matcher) = matcher {
        map.insert("matcher".into(), Value::String(matcher.to_string()));
    }
    map.insert(
        "hooks".into(),
        Value::Array(vec![hook_handler(source, event, handler_name, timeout_secs)]),
    );
    Value::Object(map)
}

pub(crate) fn read_optional_text(path: &Path) -> CoreResult<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Follow symlinks (up to 8 hops) so dotfile links are updated in place instead
/// of being replaced by a regular file.
fn resolve_write_target(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..8 {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match fs::read_link(&current) {
                Ok(link) => {
                    current = if link.is_absolute() {
                        link
                    } else {
                        match current.parent() {
                            Some(parent) => parent.join(&link),
                            None => link,
                        }
                    };
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    current
}

#[cfg(unix)]
fn existing_mode_bits(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn existing_mode_bits(_path: &Path) -> Option<u32> {
    None
}

/// Write `bytes` to `path` atomically, creating parent directories as needed.
///
/// Existing symlinks are followed to their target, and existing Unix permission
/// bits are preserved so user configs stay as private as the user made them.
pub(crate) fn write_bytes_atomic(path: &Path, bytes: &[u8], executable: bool) -> CoreResult<()> {
    let target = resolve_write_target(path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mode = existing_mode_bits(&target);
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("uiflow");
    let sequence = TMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_file_name(format!(
        ".{file_name}.uiflow-{}-{sequence}.tmp",
        std::process::id()
    ));
    let write_result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    if let Err(err) = apply_permissions(&tmp, executable, mode) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = rename_with_retry(&tmp, &target) {
        // Never fall back to an in-place overwrite: a locked or failed rename
        // must leave the previous config untouched.
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    #[cfg(unix)]
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    Ok(())
}

fn is_transient_rename_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Interrupted {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
        matches!(err.raw_os_error(), Some(5 | 32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    const ATTEMPTS: u32 = 8;
    let mut delay = std::time::Duration::from_millis(10);
    let mut last_error = None;
    for attempt in 0..ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if is_transient_rename_error(&err) => {
                last_error = Some(err);
                if attempt + 1 < ATTEMPTS {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(std::time::Duration::from_millis(500));
                }
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("rename failed after retries")))
}

fn apply_permissions(path: &Path, executable: bool, existing_mode: Option<u32>) -> CoreResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let default_mode = if executable { 0o755 } else { 0o644 };
        let mut mode = existing_mode.unwrap_or(default_mode);
        if executable {
            mode |= 0o111;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, executable, existing_mode);
    }
    Ok(())
}

pub(crate) fn ensure_executable(path: &Path) -> CoreResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mode = meta.permissions().mode() | 0o111;
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

pub(crate) fn remove_file_if_exists(path: &Path) -> CoreResult<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub(crate) fn remove_dir_if_exists(path: &Path) -> CoreResult<bool> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

/// Replace control characters so user text is safe inside comments and Markdown.
pub(crate) fn sanitize_inline(input: &str, max_chars: usize) -> String {
    input
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parse `#rrggbb` or `#rrggbbaa` into RGB. Returns `None` for malformed values.
pub(crate) fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    let bytes = hex_decode(digits).ok()?;
    if bytes.len() < 3 {
        return None;
    }
    Some((bytes[0], bytes[1], bytes[2]))
}

/// Accumulates the files changed by an adapter and produces a [`PatchPlan`].
pub(crate) struct PlanBuilder {
    adapter_id: String,
    target_path: String,
    backup_required: bool,
    ops: Vec<PatchOp>,
    diffs: Vec<String>,
}

impl PlanBuilder {
    pub(crate) fn new(adapter_id: &str, target_path: impl Into<String>) -> Self {
        Self {
            adapter_id: adapter_id.to_string(),
            target_path: target_path.into(),
            backup_required: false,
            ops: Vec::new(),
            diffs: Vec::new(),
        }
    }

    /// Write a text file when its content changed and record a `ReplaceFile` op.
    pub(crate) fn apply_text_file(
        &mut self,
        path: &Path,
        display: &str,
        after: &str,
        executable: bool,
    ) -> CoreResult<bool> {
        let before = read_optional_text(path)?;
        if before.as_deref() == Some(after) {
            if executable {
                ensure_executable(path)?;
            }
            return Ok(false);
        }
        write_bytes_atomic(path, after.as_bytes(), executable)?;
        if before.is_some() {
            self.backup_required = true;
        }
        self.ops.push(PatchOp::ReplaceFile {
            content: after.to_string(),
        });
        self.diffs.push(preview_diff(
            display,
            before.as_deref().unwrap_or(""),
            after,
        ));
        Ok(true)
    }

    /// Write a binary file when its bytes changed. Binary writes are described in
    /// `preview_diff` (with SHA-256 digest) because `PatchOp` content is UTF-8 text.
    pub(crate) fn apply_bytes_file(
        &mut self,
        path: &Path,
        display: &str,
        after: &[u8],
    ) -> CoreResult<bool> {
        let before = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        if before.as_deref() == Some(after) {
            return Ok(false);
        }
        write_bytes_atomic(path, after, false)?;
        if before.is_some() {
            self.backup_required = true;
        }
        self.diffs.push(format!(
            "--- a/{display}\n+++ b/{display}\n[binary file written: {} bytes, sha256 {}]\n",
            after.len(),
            sha256_hex(after)
        ));
        Ok(true)
    }

    pub(crate) fn finish(self) -> PatchPlan {
        PatchPlan {
            adapter_id: self.adapter_id,
            target_path: self.target_path,
            backup_required: self.backup_required,
            ops: self.ops,
            preview_diff: self.diffs.join("\n"),
        }
    }
}

/// Line-based preview diff with a little context around changed lines.
pub(crate) fn preview_diff(display: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let mut out = format!("--- a/{display}\n+++ b/{display}\n");
    let old_lines: Vec<&str> = before.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();
    if old_lines.len() > 2_000 || new_lines.len() > 2_000 {
        out.push_str(&format!(
            "[preview omitted: {} -> {} lines]\n",
            old_lines.len(),
            new_lines.len()
        ));
        return out;
    }

    // Longest common subsequence of lines.
    let n = old_lines.len();
    let m = new_lines.len();
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old_lines[i] == new_lines[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }

    let mut script: Vec<(char, &str)> = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            script.push((' ', old_lines[i]));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            script.push(('-', old_lines[i]));
            i += 1;
        } else {
            script.push(('+', new_lines[j]));
            j += 1;
        }
    }
    while i < n {
        script.push(('-', old_lines[i]));
        i += 1;
    }
    while j < m {
        script.push(('+', new_lines[j]));
        j += 1;
    }

    const CONTEXT: usize = 2;
    let mut include = vec![false; script.len()];
    for (index, (tag, _)) in script.iter().enumerate() {
        if *tag != ' ' {
            let start = index.saturating_sub(CONTEXT);
            let end = (index + CONTEXT + 1).min(script.len());
            for flag in &mut include[start..end] {
                *flag = true;
            }
        }
    }

    let mut last_printed: Option<usize> = None;
    for (index, (tag, line)) in script.iter().enumerate() {
        if !include[index] {
            continue;
        }
        if let Some(previous) = last_printed {
            if index > previous + 1 {
                out.push_str("...\n");
            }
        }
        out.push(*tag);
        out.push_str(line);
        out.push('\n');
        last_printed = Some(index);
    }
    out
}
