//! Shared, format-preserving patch planning helpers for FormaDeck terminal and
//! editor adapters.
//!
//! Adapters never mutate user files while planning. They return a
//! [`FilePatchSet`] that contains one primary [`FilePatch`] (the user-facing
//! config) plus zero or more generated artifacts (managed configs, shaders,
//! themes). Callers apply the patches explicitly with [`apply_file_patch_set`]
//! or apply the primary [`PatchPlan`] through the frozen `TargetAdapter` trait.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jsonc_parser::ast::{Array, Object, Value as AstValue};
use jsonc_parser::common::Ranged;
use jsonc_parser::{parse_to_ast, CollectOptions, ParseOptions};
use serde_json::Value as JsonValue;
use toml_edit::{DocumentMut, Item, Table, TableLike};
use uiflow_core::{CoreError, CoreResult, PatchOp, PatchPlan, ShaderKind};

/// Host platform used for default config path resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    /// Platform of the running process.
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Resolved user directories used to build default adapter paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvDirs {
    pub home: PathBuf,
    pub config_home: PathBuf,
    pub app_data: PathBuf,
    pub local_app_data: PathBuf,
    pub platform: Platform,
}

/// Read default directories from the process environment.
pub fn env_dirs_from_env() -> EnvDirs {
    let platform = Platform::current();
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    let xdg_config = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let app_data_env = env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let local_app_data_env = env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);

    let config_home = match platform {
        Platform::Windows => app_data_env
            .clone()
            .unwrap_or_else(|| home.join("AppData").join("Roaming")),
        _ => xdg_config.unwrap_or_else(|| home.join(".config")),
    };
    let app_data = match platform {
        Platform::MacOs => home.join("Library").join("Application Support"),
        Platform::Windows => app_data_env.unwrap_or_else(|| config_home.clone()),
        Platform::Linux => config_home.clone(),
    };
    let local_app_data = match platform {
        Platform::Windows => {
            local_app_data_env.unwrap_or_else(|| home.join("AppData").join("Local"))
        }
        _ => config_home.clone(),
    };

    EnvDirs {
        home,
        config_home,
        app_data,
        local_app_data,
        platform,
    }
}

/// Config syntax understood by [`apply_ops`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    /// Whole-file replacement only.
    Text,
    /// JSON-with-comments patched with surgical text edits.
    Jsonc,
    /// TOML patched with `toml_edit` to keep comments and formatting.
    Toml,
}

/// Planned mutation for one file.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePatch {
    pub path: PathBuf,
    pub format: ConfigFormat,
    pub backup_required: bool,
    pub ops: Vec<PatchOp>,
    pub preview_diff: String,
}

/// Complete plan for one adapter: a primary user config plus generated artifacts.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePatchSet {
    pub adapter_id: String,
    pub primary: FilePatch,
    pub artifacts: Vec<FilePatch>,
}

impl FilePatchSet {
    pub fn new(
        adapter_id: impl Into<String>,
        primary: FilePatch,
        artifacts: Vec<FilePatch>,
    ) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            primary,
            artifacts,
        }
    }

    /// Primary file first, then every generated artifact.
    pub fn all_files(&self) -> impl Iterator<Item = &FilePatch> {
        std::iter::once(&self.primary).chain(self.artifacts.iter())
    }

    /// Convert the primary file into the frozen [`PatchPlan`] returned by
    /// `TargetAdapter::apply_theme`.
    pub fn primary_plan(&self) -> CoreResult<PatchPlan> {
        let target_path = self.primary.path.to_string_lossy().into_owned();
        if target_path.is_empty() {
            return Err(CoreError::Adapter {
                adapter: self.adapter_id.clone(),
                message: "primary patch has an empty target path".into(),
            });
        }
        Ok(PatchPlan {
            adapter_id: self.adapter_id.clone(),
            target_path,
            backup_required: self.primary.backup_required,
            ops: self.primary.ops.clone(),
            preview_diff: self.primary.preview_diff.clone(),
        })
    }

    /// Combined preview of every changed file.
    pub fn combined_preview_diff(&self) -> String {
        let mut out = String::new();
        for file in self.all_files() {
            if !file.preview_diff.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&file.preview_diff);
            }
        }
        out
    }
}

/// Read a UTF-8 file, returning `None` when it does not exist.
pub fn read_optional(path: &Path) -> CoreResult<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(CoreError::Io(err)),
    }
}

/// Build a whole-file replacement patch.
pub fn build_replace_patch(path: impl Into<PathBuf>, content: String) -> CoreResult<FilePatch> {
    let path = path.into();
    let existing = read_optional(&path)?;
    Ok(build_replace_patch_with_existing(
        path,
        existing.as_deref(),
        content,
    ))
}

/// Build a whole-file replacement patch from already-read existing content.
pub fn build_replace_patch_with_existing(
    path: PathBuf,
    existing: Option<&str>,
    content: String,
) -> FilePatch {
    if existing == Some(content.as_str()) {
        return FilePatch {
            path,
            format: ConfigFormat::Text,
            backup_required: false,
            ops: Vec::new(),
            preview_diff: String::new(),
        };
    }
    let old = existing.unwrap_or("");
    let preview = preview_diff(&path, old, &content);
    FilePatch {
        path,
        format: ConfigFormat::Text,
        backup_required: existing.is_some(),
        ops: vec![PatchOp::ReplaceFile { content }],
        preview_diff: preview,
    }
}

/// Build a format-preserving config patch from `ops`.
///
/// When the existing file already produces identical content after applying the
/// ops, the returned patch has no ops (idempotent planning).
pub fn build_config_patch(
    path: impl Into<PathBuf>,
    format: ConfigFormat,
    ops: Vec<PatchOp>,
) -> CoreResult<FilePatch> {
    let path = path.into();
    if ops.is_empty() {
        return Ok(FilePatch {
            path,
            format,
            backup_required: false,
            ops: Vec::new(),
            preview_diff: String::new(),
        });
    }
    let existing = read_optional(&path)?;
    let current = existing.clone().unwrap_or_default();
    let planned = apply_ops(format, &current, &ops)?;
    if existing.is_some() && planned == current {
        return Ok(FilePatch {
            path,
            format,
            backup_required: false,
            ops: Vec::new(),
            preview_diff: String::new(),
        });
    }
    let old = existing.clone().unwrap_or_default();
    let preview = preview_diff(&path, &old, &planned);
    Ok(FilePatch {
        path,
        format,
        backup_required: existing.is_some(),
        ops,
        preview_diff: preview,
    })
}

/// Apply patch operations to in-memory content using the requested format.
pub fn apply_ops(format: ConfigFormat, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    match format {
        ConfigFormat::Text => apply_text_ops(current, ops),
        ConfigFormat::Jsonc => apply_jsonc_ops(current, ops),
        ConfigFormat::Toml => apply_toml_ops(current, ops),
    }
}

fn apply_text_ops(current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    let mut out = current.to_string();
    for op in ops {
        match op {
            PatchOp::ReplaceFile { content } => out = content.clone(),
            other => {
                return Err(CoreError::Unsupported(format!(
                    "text patch does not support operation: {other:?}"
                )));
            }
        }
    }
    Ok(out)
}

/// Apply one planned file patch to disk. Empty patches are a no-op.
pub fn apply_file_patch(patch: &FilePatch) -> CoreResult<()> {
    if patch.ops.is_empty() {
        return Ok(());
    }
    let content = if patch.format == ConfigFormat::Text
        && patch
            .ops
            .iter()
            .all(|op| matches!(op, PatchOp::ReplaceFile { .. }))
    {
        patch
            .ops
            .iter()
            .rev()
            .find_map(|op| match op {
                PatchOp::ReplaceFile { content } => Some(content.clone()),
                _ => None,
            })
            .unwrap_or_default()
    } else {
        let existing = read_optional(&patch.path)?.unwrap_or_default();
        apply_ops(patch.format, &existing, &patch.ops)?
    };
    write_file_atomic(&patch.path, content.as_bytes())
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
    let mut delay = Duration::from_millis(10);
    let mut last_error = None;
    for attempt in 0..ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if is_transient_rename_error(&err) => {
                last_error = Some(err);
                if attempt + 1 < ATTEMPTS {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(Duration::from_millis(500));
                }
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("rename failed after retries")))
}

/// Write `bytes` to `path` atomically: write a sibling temp file, fsync it,
/// preserve the existing Unix mode and symlink target, then rename with retry
/// on transient Windows sharing/lock errors. Never truncates the target in
/// place, so a crash or lock contention cannot leave a half-written config.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    let target = resolve_write_target(path);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    #[cfg(unix)]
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
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
    }
    if let Err(err) = rename_with_retry(&tmp, &target) {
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

/// Apply every file in a patch set. Artifacts are written before the primary
/// user config so config references (shader paths, theme files) exist first.
pub fn apply_file_patch_set(set: &FilePatchSet) -> CoreResult<()> {
    for artifact in &set.artifacts {
        apply_file_patch(artifact)?;
    }
    apply_file_patch(&set.primary)?;
    Ok(())
}

/// Remove a file, ignoring a missing file.
pub fn remove_file_if_exists(path: &Path) -> CoreResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::Io(err)),
    }
}

/// Remove a directory tree, ignoring a missing directory.
pub fn remove_dir_if_exists(path: &Path) -> CoreResult<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::Io(err)),
    }
}

/// Minimal deterministic line diff used for `PatchPlan::preview_diff`.
pub fn preview_diff(path: &Path, old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let path_display = path.to_string_lossy().replace('\\', "/");
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut prefix = 0;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_middle = &old_lines[prefix..old_lines.len() - suffix];
    let new_middle = &new_lines[prefix..new_lines.len() - suffix];

    let mut out = String::new();
    out.push_str(&format!("--- a/{path_display}\n+++ b/{path_display}\n"));
    out.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        prefix + 1,
        old_middle.len(),
        prefix + 1,
        new_middle.len()
    ));
    for line in old_middle {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in new_middle {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// Marker blocks (text configs: Ghostty, WezTerm, Kitty, Neovim)
// ---------------------------------------------------------------------------

/// Where a new marker block is placed when the file has no existing block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerPlacement {
    Top,
    End,
}

pub const MARKER_BEGIN_TAG: &str = ">>> formadeck managed >>>";
pub const MARKER_END_TAG: &str = "<<< formadeck managed <<<";

struct LineSpan {
    start: usize,
    content_end: usize,
    end: usize,
}

fn split_lines_with_offsets(text: &str) -> Vec<LineSpan> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            let mut content_end = index;
            if content_end > start && bytes[content_end - 1] == b'\r' {
                content_end -= 1;
            }
            out.push(LineSpan {
                start,
                content_end,
                end: index + 1,
            });
            start = index + 1;
        }
    }
    if start < text.len() {
        let mut content_end = text.len();
        if content_end > start && bytes[content_end - 1] == b'\r' {
            content_end -= 1;
        }
        out.push(LineSpan {
            start,
            content_end,
            end: text.len(),
        });
    }
    out
}

fn find_marker_lines(text: &str, comment: &str) -> Option<(usize, usize, LineSpan, LineSpan)> {
    let begin_line = format!("{comment} {MARKER_BEGIN_TAG}");
    let end_line = format!("{comment} {MARKER_END_TAG}");
    let spans = split_lines_with_offsets(text);
    let begin_index = spans
        .iter()
        .position(|span| &text[span.start..span.content_end] == begin_line.as_str())?;
    let end_offset = spans[begin_index..]
        .iter()
        .position(|span| &text[span.start..span.content_end] == end_line.as_str())?;
    let end_index = begin_index + end_offset;
    Some((
        begin_index,
        end_index,
        LineSpan {
            start: spans[begin_index].start,
            content_end: spans[begin_index].content_end,
            end: spans[begin_index].end,
        },
        LineSpan {
            start: spans[end_index].start,
            content_end: spans[end_index].content_end,
            end: spans[end_index].end,
        },
    ))
}

/// Render a marker block. The first line starts with `comment` and contains
/// [`MARKER_BEGIN_TAG`]; the last line contains [`MARKER_END_TAG`].
pub fn render_marker_block(comment: &str, body_lines: &[String], newline: &str) -> String {
    let mut lines = Vec::with_capacity(body_lines.len() + 2);
    lines.push(format!("{comment} {MARKER_BEGIN_TAG}"));
    lines.extend(body_lines.iter().cloned());
    lines.push(format!("{comment} {MARKER_END_TAG}"));
    lines.join(newline)
}

/// Insert or replace the FormaDeck marker block without touching other content.
///
/// Re-running this function with the same body is a no-op.
pub fn upsert_marker_block(
    current: &str,
    comment: &str,
    body_lines: &[String],
    placement: MarkerPlacement,
) -> String {
    let newline = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    if let Some((_, _, begin_span, end_span)) = find_marker_lines(current, comment) {
        let had_newline = end_span.end > end_span.content_end;
        let block = render_marker_block(comment, body_lines, newline);
        let replacement = if had_newline {
            format!("{block}{newline}")
        } else {
            block
        };
        let mut out = String::with_capacity(current.len() + replacement.len());
        out.push_str(&current[..begin_span.start]);
        out.push_str(&replacement);
        out.push_str(&current[end_span.end..]);
        return out;
    }

    let block = render_marker_block(comment, body_lines, newline);
    match placement {
        MarkerPlacement::Top => {
            let insert_at = if current.starts_with("#!") {
                match current.find('\n') {
                    Some(index) => index + 1,
                    None => current.len(),
                }
            } else {
                0
            };
            let mut out = String::with_capacity(current.len() + block.len() + newline.len() * 2);
            out.push_str(&current[..insert_at]);
            if insert_at > 0 && !current[..insert_at].ends_with('\n') {
                out.push_str(newline);
            }
            out.push_str(&block);
            out.push_str(newline);
            out.push_str(&current[insert_at..]);
            out
        }
        MarkerPlacement::End => {
            if current.is_empty() {
                format!("{block}{newline}")
            } else if current.ends_with('\n') {
                format!("{current}{block}{newline}")
            } else {
                format!("{current}{newline}{block}{newline}")
            }
        }
    }
}

/// Remove the FormaDeck marker block, leaving every other line untouched.
pub fn strip_marker_block(current: &str, comment: &str) -> String {
    let Some((_, _, begin_span, end_span)) = find_marker_lines(current, comment) else {
        return current.to_string();
    };
    let mut out = String::with_capacity(current.len());
    out.push_str(&current[..begin_span.start]);
    out.push_str(&current[end_span.end..]);
    out
}

/// Quote a config path when it contains whitespace or comment characters.
pub fn quote_config_value(value: &str) -> String {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || c == '#' || c == '"')
    {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

/// Render a Lua double-quoted string literal with escapes.
pub fn lua_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Color helpers
// ---------------------------------------------------------------------------

/// Normalize `#rgbhex` / `#rgbhexaa` to lowercase with a leading `#`.
pub fn normalize_color(color: &str) -> CoreResult<String> {
    let raw = color.trim();
    let hex = raw.strip_prefix('#').unwrap_or(raw);
    if hex.len() != 6 && hex.len() != 8 {
        return Err(CoreError::Validation(format!(
            "invalid hex color '{color}': expected 6 or 8 hex digits"
        )));
    }
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CoreError::Validation(format!(
            "invalid hex color '{color}': non-hex digit"
        )));
    }
    Ok(format!("#{}", hex.to_ascii_lowercase()))
}

fn hex_byte(pair: &str) -> CoreResult<u8> {
    u8::from_str_radix(pair, 16)
        .map_err(|_| CoreError::Validation(format!("invalid hex color byte: {pair}")))
}

/// Parse RGB components, ignoring any alpha digits.
pub fn parse_rgb(color: &str) -> CoreResult<(u8, u8, u8)> {
    let normalized = normalize_color(color)?;
    let hex = &normalized[1..];
    Ok((
        hex_byte(&hex[0..2])?,
        hex_byte(&hex[2..4])?,
        hex_byte(&hex[4..6])?,
    ))
}

/// Parse RGBA components; 6-digit colors get alpha 255.
pub fn parse_rgba(color: &str) -> CoreResult<(u8, u8, u8, u8)> {
    let normalized = normalize_color(color)?;
    let hex = &normalized[1..];
    let alpha = if hex.len() == 8 {
        hex_byte(&hex[6..8])?
    } else {
        255
    };
    Ok((
        hex_byte(&hex[0..2])?,
        hex_byte(&hex[2..4])?,
        hex_byte(&hex[4..6])?,
        alpha,
    ))
}

/// Lowercase 6-digit hex without `#` for terminals that omit it.
pub fn rgb_hex(color: &str) -> CoreResult<String> {
    let (r, g, b) = parse_rgb(color)?;
    Ok(format!("{r:02x}{g:02x}{b:02x}"))
}

/// Blend an (optionally translucent) foreground color over an opaque background.
pub fn composite_over(fg: &str, bg: &str) -> CoreResult<String> {
    let (fr, fg_g, fb, fa) = parse_rgba(fg)?;
    let (br, bg_g, bb) = parse_rgb(bg)?;
    let alpha = f64::from(fa) / 255.0;
    let mix = |f: u8, b: u8| -> u8 {
        ((f64::from(f) * alpha) + (f64::from(b) * (1.0 - alpha)))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Ok(format!(
        "#{:02x}{:02x}{:02x}",
        mix(fr, br),
        mix(fg_g, bg_g),
        mix(fb, bb)
    ))
}

/// Format a number without trailing zeros (`13.0` -> `13`, `1.5` -> `1.5`).
pub fn format_number(value: f64) -> String {
    if (value.fract()).abs() < 1e-9 {
        format!("{}", value as i64)
    } else {
        let formatted = format!("{value:.4}");
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

// ---------------------------------------------------------------------------
// JSONC path parser + surgical applier
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum JsoncSeg {
    Key(String),
    Index(usize),
    NameEquals(String),
}

fn parse_jsonc_path(path: &str) -> CoreResult<Vec<JsoncSeg>> {
    if path.trim().is_empty() {
        return Err(CoreError::Validation("empty JSONC patch path".into()));
    }
    let chars: Vec<char> = path.chars().collect();
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '.' => {
                if current.is_empty() {
                    return Err(CoreError::Validation(format!(
                        "invalid JSONC patch path '{path}': empty segment"
                    )));
                }
                segments.push(JsoncSeg::Key(std::mem::take(&mut current)));
                index += 1;
            }
            '[' => {
                if !current.is_empty() {
                    segments.push(JsoncSeg::Key(std::mem::take(&mut current)));
                }
                let start = index + 1;
                let mut end = start;
                let mut in_string = false;
                let mut escaped = false;
                while end < chars.len() {
                    let ch = chars[end];
                    if in_string {
                        if escaped {
                            escaped = false;
                        } else if ch == '\\' {
                            escaped = true;
                        } else if ch == '"' {
                            in_string = false;
                        }
                    } else if ch == '"' {
                        in_string = true;
                    } else if ch == ']' {
                        break;
                    }
                    end += 1;
                }
                if end >= chars.len() {
                    return Err(CoreError::Validation(format!(
                        "invalid JSONC patch path '{path}': unterminated bracket"
                    )));
                }
                let inner: String = chars[start..end].iter().collect();
                let inner = inner.trim();
                if inner.is_empty() {
                    return Err(CoreError::Validation(format!(
                        "invalid JSONC patch path '{path}': empty bracket segment"
                    )));
                }
                if let Some(rest) = inner.strip_prefix("name=") {
                    let rest = rest.trim();
                    let name = if rest.starts_with('"') {
                        serde_json::from_str::<String>(rest).map_err(|err| {
                            CoreError::Validation(format!(
                                "invalid JSONC name selector in '{path}': {err}"
                            ))
                        })?
                    } else {
                        rest.to_string()
                    };
                    segments.push(JsoncSeg::NameEquals(name));
                } else if inner.starts_with('"') {
                    let name: String = serde_json::from_str(inner).map_err(|err| {
                        CoreError::Validation(format!(
                            "invalid quoted JSONC path key in '{path}': {err}"
                        ))
                    })?;
                    segments.push(JsoncSeg::Key(name));
                } else if let Ok(numeric) = inner.parse::<usize>() {
                    segments.push(JsoncSeg::Index(numeric));
                } else {
                    segments.push(JsoncSeg::Key(inner.to_string()));
                }
                index = end + 1;
                if index < chars.len() && chars[index] == '.' {
                    index += 1;
                }
            }
            other => {
                current.push(other);
                index += 1;
            }
        }
    }
    if !current.is_empty() {
        segments.push(JsoncSeg::Key(current));
    }
    if segments.is_empty() {
        return Err(CoreError::Validation(format!(
            "invalid JSONC patch path '{path}'"
        )));
    }
    Ok(segments)
}

/// Stable snake_case label for a theme shader kind.
pub fn shader_kind_slug(kind: ShaderKind) -> &'static str {
    match kind {
        ShaderKind::Crt => "crt",
        ShaderKind::Bloom => "bloom",
        ShaderKind::Scanlines => "scanlines",
        ShaderKind::Grain => "grain",
        ShaderKind::Blur => "blur",
        ShaderKind::CustomWgsl => "custom_wgsl",
        ShaderKind::CustomGlsl => "custom_glsl",
    }
}

fn with_parsed_root<T>(
    text: &str,
    f: impl FnOnce(&AstValue<'_>) -> CoreResult<T>,
) -> CoreResult<T> {
    let parsed = parse_to_ast(text, &CollectOptions::default(), &ParseOptions::default())
        .map_err(|err| CoreError::Validation(format!("invalid JSONC: {err}")))?;
    let root = parsed
        .value
        .as_ref()
        .ok_or_else(|| CoreError::Validation("invalid JSONC: missing root value".into()))?;
    f(root)
}

enum SetAction {
    Replace {
        start: usize,
        end: usize,
        replacement: String,
    },
    Structural(String),
}

fn ensure_named(value: &JsonValue, name: &str) -> JsonValue {
    match value {
        JsonValue::Object(map) => {
            let mut map = map.clone();
            map.entry("name".to_string())
                .or_insert_with(|| JsonValue::String(name.to_string()));
            JsonValue::Object(map)
        }
        other => other.clone(),
    }
}

fn build_nested_value(segs: &[JsoncSeg], full_value: &JsonValue) -> CoreResult<JsonValue> {
    match segs.split_first() {
        None => Ok(full_value.clone()),
        Some((JsoncSeg::Key(key), rest)) => {
            let mut map = serde_json::Map::new();
            map.insert(key.clone(), build_nested_value(rest, full_value)?);
            Ok(JsonValue::Object(map))
        }
        Some((JsoncSeg::Index(index), rest)) => {
            if *index == 0 {
                Ok(JsonValue::Array(vec![build_nested_value(
                    rest, full_value,
                )?]))
            } else {
                Err(CoreError::Unsupported(format!(
                    "JSONC patch cannot create sparse array index {index}"
                )))
            }
        }
        Some((JsoncSeg::NameEquals(name), rest)) => {
            let nested = build_nested_value(rest, full_value)?;
            let mut map = match nested {
                JsonValue::Object(map) => map,
                other => {
                    let mut map = serde_json::Map::new();
                    map.insert("value".to_string(), other);
                    map
                }
            };
            map.insert("name".to_string(), JsonValue::String(name.clone()));
            Ok(JsonValue::Array(vec![JsonValue::Object(map)]))
        }
    }
}

fn first_nontrivia(slice: &str) -> Option<u8> {
    let bytes = slice.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\r' | b'\n' => index += 1,
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
            }
            other => return Some(other),
        }
    }
    None
}

fn line_start_at(text: &str, position: usize) -> usize {
    text[..position].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn indent_of_line(text: &str, position: usize) -> String {
    let start = line_start_at(text, position);
    text[start..]
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect()
}

fn detect_indent_unit(text: &str) -> String {
    let mut best: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_start_matches(' ');
        let indent_len = line.len() - trimmed.len();
        if indent_len > 0 && !trimmed.is_empty() {
            best = Some(best.map_or(indent_len, |current| current.min(indent_len)));
        }
    }
    match best {
        Some(width) if (2..=8).contains(&width) => " ".repeat(width),
        _ => "  ".to_string(),
    }
}

fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    for (start, end, replacement) in edits {
        if start <= end && end <= out.len() {
            out.replace_range(start..end, &replacement);
        }
    }
    out
}

fn format_json_value(value: &JsonValue, indent: &str, unit: &str) -> String {
    match value {
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
        }
        JsonValue::Array(items) => {
            if items.is_empty() {
                return "[]".to_string();
            }
            let child_indent = format!("{indent}{unit}");
            let mut out = String::from("[\n");
            for (index, item) in items.iter().enumerate() {
                out.push_str(&child_indent);
                out.push_str(&format_json_value(item, &child_indent, unit));
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(indent);
            out.push(']');
            out
        }
        JsonValue::Object(map) => {
            if map.is_empty() {
                return "{}".to_string();
            }
            let child_indent = format!("{indent}{unit}");
            let mut out = String::from("{\n");
            let length = map.len();
            for (index, (key, item)) in map.iter().enumerate() {
                out.push_str(&child_indent);
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()));
                out.push_str(": ");
                out.push_str(&format_json_value(item, &child_indent, unit));
                if index + 1 < length {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(indent);
            out.push('}');
            out
        }
    }
}

fn insert_object_property(
    text: &str,
    object: &Object<'_>,
    key: &str,
    value: &JsonValue,
    unit: &str,
) -> CoreResult<String> {
    let key_json = serde_json::to_string(key)?;
    let open = object.range.start;
    let close = object
        .range
        .end
        .checked_sub(1)
        .ok_or_else(|| CoreError::Internal("invalid JSONC object range".into()))?;
    if !text[close..].starts_with('}') {
        return Err(CoreError::Internal(
            "JSONC object range does not end with '}'".into(),
        ));
    }
    let object_indent = indent_of_line(text, open);

    if let Some(last) = object.properties.last() {
        let last_indent = indent_of_line(text, last.range.start);
        let formatted = format_json_value(value, &last_indent, unit);
        let last_end = last.value.range().end;
        let between = &text[last_end..close];
        let had_comma = first_nontrivia(between).map(|b| b == b',').unwrap_or(false);
        let close_line_start = line_start_at(text, close);
        let close_on_own_line =
            close_line_start > open && text[close_line_start..close].trim().is_empty();

        if close_on_own_line {
            let mut edits = Vec::new();
            if !had_comma {
                edits.push((last_end, last_end, ",".to_string()));
            }
            edits.push((
                close_line_start,
                close_line_start,
                format!("{last_indent}{key_json}: {formatted}\n"),
            ));
            return Ok(apply_edits(text, edits));
        }

        let mut insert_at = close;
        while insert_at > last_end && matches!(text.as_bytes()[insert_at - 1], b' ' | b'\t') {
            insert_at -= 1;
        }
        if insert_at == last_end {
            let combined = if had_comma {
                format!(" {key_json}: {formatted}")
            } else {
                format!(", {key_json}: {formatted}")
            };
            return Ok(apply_edits(text, vec![(last_end, last_end, combined)]));
        }
        let mut edits = Vec::new();
        if !had_comma {
            edits.push((last_end, last_end, ",".to_string()));
        }
        let inserted = if had_comma {
            format!(" {key_json}: {formatted},")
        } else {
            format!(" {key_json}: {formatted}")
        };
        edits.push((insert_at, insert_at, inserted));
        return Ok(apply_edits(text, edits));
    }

    let inner_start = open + 1;
    let inner = &text[inner_start..close];
    if inner.trim().is_empty() {
        let child_indent = format!("{object_indent}{unit}");
        let formatted = format_json_value(value, &child_indent, unit);
        let replacement = format!("\n{child_indent}{key_json}: {formatted}\n{object_indent}");
        return Ok(apply_edits(text, vec![(inner_start, close, replacement)]));
    }
    // Empty object that only contains comments.
    let child_indent = format!("{object_indent}{unit}");
    let formatted = format_json_value(value, &child_indent, unit);
    let close_line_start = line_start_at(text, close);
    if close_line_start > inner_start && text[close_line_start..close].trim().is_empty() {
        return Ok(apply_edits(
            text,
            vec![(
                close_line_start,
                close_line_start,
                format!("{child_indent}{key_json}: {formatted}\n"),
            )],
        ));
    }
    Ok(apply_edits(
        text,
        vec![(
            inner_start,
            inner_start,
            format!("\n{child_indent}{key_json}: {formatted}\n{object_indent}"),
        )],
    ))
}

fn append_array_element(
    text: &str,
    array: &Array<'_>,
    value: &JsonValue,
    unit: &str,
) -> CoreResult<String> {
    let open = array.range.start;
    let close = array
        .range
        .end
        .checked_sub(1)
        .ok_or_else(|| CoreError::Internal("invalid JSONC array range".into()))?;
    if !text[close..].starts_with(']') {
        return Err(CoreError::Internal(
            "JSONC array range does not end with ']'".into(),
        ));
    }
    let array_indent = indent_of_line(text, open);
    let default_child_indent = format!("{array_indent}{unit}");

    if let Some(last) = array.elements.last() {
        let child_indent = indent_of_line(text, last.range().start);
        let formatted = format_json_value(value, &child_indent, unit);
        let last_end = last.range().end;
        let between = &text[last_end..close];
        let had_comma = first_nontrivia(between).map(|b| b == b',').unwrap_or(false);
        let close_line_start = line_start_at(text, close);
        let close_on_own_line =
            close_line_start > open && text[close_line_start..close].trim().is_empty();

        if close_on_own_line {
            let mut edits = Vec::new();
            if !had_comma {
                edits.push((last_end, last_end, ",".to_string()));
            }
            edits.push((
                close_line_start,
                close_line_start,
                format!("{child_indent}{formatted}\n"),
            ));
            return Ok(apply_edits(text, edits));
        }
        let mut insert_at = close;
        while insert_at > last_end && matches!(text.as_bytes()[insert_at - 1], b' ' | b'\t') {
            insert_at -= 1;
        }
        if insert_at == last_end {
            let combined = if had_comma {
                format!(" {formatted}")
            } else {
                format!(", {formatted}")
            };
            return Ok(apply_edits(text, vec![(last_end, last_end, combined)]));
        }
        let mut edits = Vec::new();
        if !had_comma {
            edits.push((last_end, last_end, ",".to_string()));
        }
        let inserted = if had_comma {
            format!(" {formatted},")
        } else {
            format!(" {formatted}")
        };
        edits.push((insert_at, insert_at, inserted));
        return Ok(apply_edits(text, edits));
    }

    let inner_start = open + 1;
    let inner = &text[inner_start..close];
    if inner.trim().is_empty() {
        let formatted = format_json_value(value, &default_child_indent, unit);
        let replacement = format!("\n{default_child_indent}{formatted}\n{array_indent}");
        return Ok(apply_edits(text, vec![(inner_start, close, replacement)]));
    }
    let formatted = format_json_value(value, &default_child_indent, unit);
    let close_line_start = line_start_at(text, close);
    if close_line_start > inner_start && text[close_line_start..close].trim().is_empty() {
        return Ok(apply_edits(
            text,
            vec![(
                close_line_start,
                close_line_start,
                format!("{default_child_indent}{formatted}\n"),
            )],
        ));
    }
    Ok(apply_edits(
        text,
        vec![(
            inner_start,
            inner_start,
            format!("\n{default_child_indent}{formatted}\n{array_indent}"),
        )],
    ))
}

fn resolve_set<'a>(
    text: &'a str,
    value: &AstValue<'a>,
    segs: &[JsoncSeg],
    full_value: &JsonValue,
    unit: &str,
) -> CoreResult<SetAction> {
    if segs.is_empty() {
        let range = value.range();
        let indent = indent_of_line(text, range.start);
        return Ok(SetAction::Replace {
            start: range.start,
            end: range.end,
            replacement: format_json_value(full_value, &indent, unit),
        });
    }
    match &segs[0] {
        JsoncSeg::Key(key) => {
            let Some(object) = value.as_object() else {
                let nested = build_nested_value(segs, full_value)?;
                let range = value.range();
                let indent = indent_of_line(text, range.start);
                return Ok(SetAction::Replace {
                    start: range.start,
                    end: range.end,
                    replacement: format_json_value(&nested, &indent, unit),
                });
            };
            if let Some(prop) = object
                .properties
                .iter()
                .find(|prop| prop.name.as_str() == key.as_str())
            {
                if segs.len() == 1 {
                    let range = prop.value.range();
                    let indent = indent_of_line(text, range.start);
                    return Ok(SetAction::Replace {
                        start: range.start,
                        end: range.end,
                        replacement: format_json_value(full_value, &indent, unit),
                    });
                }
                return resolve_set(text, &prop.value, &segs[1..], full_value, unit);
            }
            let nested = build_nested_value(&segs[1..], full_value)?;
            let new_text = insert_object_property(text, object, key, &nested, unit)?;
            Ok(SetAction::Structural(new_text))
        }
        JsoncSeg::Index(index) => {
            let Some(array) = value.as_array() else {
                let nested = build_nested_value(segs, full_value)?;
                let range = value.range();
                let indent = indent_of_line(text, range.start);
                return Ok(SetAction::Replace {
                    start: range.start,
                    end: range.end,
                    replacement: format_json_value(&nested, &indent, unit),
                });
            };
            if let Some(element) = array.elements.get(*index) {
                if segs.len() == 1 {
                    let range = element.range();
                    let indent = indent_of_line(text, range.start);
                    return Ok(SetAction::Replace {
                        start: range.start,
                        end: range.end,
                        replacement: format_json_value(full_value, &indent, unit),
                    });
                }
                return resolve_set(text, element, &segs[1..], full_value, unit);
            }
            if *index == array.elements.len() {
                let nested = build_nested_value(&segs[1..], full_value)?;
                let new_text = append_array_element(text, array, &nested, unit)?;
                return Ok(SetAction::Structural(new_text));
            }
            Err(CoreError::Validation(format!(
                "JSONC patch index {index} is out of range"
            )))
        }
        JsoncSeg::NameEquals(name) => {
            let Some(array) = value.as_array() else {
                let nested = build_nested_value(segs, full_value)?;
                let range = value.range();
                let indent = indent_of_line(text, range.start);
                return Ok(SetAction::Replace {
                    start: range.start,
                    end: range.end,
                    replacement: format_json_value(&nested, &indent, unit),
                });
            };
            let leaf_value = ensure_named(full_value, name);
            let found = array.elements.iter().find(|element| match element {
                AstValue::Object(object) => object.properties.iter().any(|prop| {
                    prop.name.as_str() == "name"
                        && matches!(&prop.value, AstValue::StringLit(name_lit) if name_lit.value.as_ref() == name.as_str())
                }),
                _ => false,
            });
            if let Some(element) = found {
                if segs.len() == 1 {
                    let range = element.range();
                    let indent = indent_of_line(text, range.start);
                    return Ok(SetAction::Replace {
                        start: range.start,
                        end: range.end,
                        replacement: format_json_value(&leaf_value, &indent, unit),
                    });
                }
                return resolve_set(text, element, &segs[1..], full_value, unit);
            }
            let nested = build_nested_value(&segs[1..], full_value)?;
            let element = match nested {
                JsonValue::Object(mut map) => {
                    map.entry("name".to_string())
                        .or_insert_with(|| JsonValue::String(name.clone()));
                    JsonValue::Object(map)
                }
                other => {
                    let mut map = serde_json::Map::new();
                    map.insert("name".to_string(), JsonValue::String(name.clone()));
                    map.insert("value".to_string(), other);
                    JsonValue::Object(map)
                }
            };
            let new_text = append_array_element(text, array, &element, unit)?;
            Ok(SetAction::Structural(new_text))
        }
    }
}

fn set_jsonc_path(mut text: String, segs: &[JsoncSeg], value: &JsonValue) -> CoreResult<String> {
    if text.trim().is_empty() {
        text = "{}\n".to_string();
    }
    for _ in 0..128 {
        let action = {
            let unit = detect_indent_unit(&text);
            with_parsed_root(&text, |root| {
                if !matches!(root, AstValue::Object(_)) {
                    return Err(CoreError::Validation(
                        "JSONC config root must be an object".into(),
                    ));
                }
                resolve_set(&text, root, segs, value, &unit)
            })?
        };
        match action {
            SetAction::Replace {
                start,
                end,
                replacement,
            } => {
                if start > end || end > text.len() {
                    return Err(CoreError::Internal(
                        "JSONC patch produced an invalid text range".into(),
                    ));
                }
                let mut out = String::with_capacity(text.len() + replacement.len());
                out.push_str(&text[..start]);
                out.push_str(&replacement);
                out.push_str(&text[end..]);
                return Ok(out);
            }
            SetAction::Structural(new_text) => {
                if new_text == text {
                    return Err(CoreError::Internal(
                        "JSONC patch structural edit made no progress".into(),
                    ));
                }
                text = new_text;
            }
        }
    }
    Err(CoreError::Internal(
        "JSONC patch exceeded the structural edit limit".into(),
    ))
}

fn locate_jsonc_prop<'a, 'b>(value: &'b AstValue<'a>, segs: &[JsoncSeg]) -> Option<(usize, usize)> {
    let (last, parents) = segs.split_last()?;
    let JsoncSeg::Key(last_key) = last else {
        return None;
    };
    let mut current = value;
    for seg in parents {
        match seg {
            JsoncSeg::Key(key) => {
                let object = current.as_object()?;
                let prop = object
                    .properties
                    .iter()
                    .find(|prop| prop.name.as_str() == key.as_str())?;
                current = &prop.value;
            }
            JsoncSeg::Index(index) => {
                let array = current.as_array()?;
                current = array.elements.get(*index)?;
            }
            JsoncSeg::NameEquals(name) => {
                let array = current.as_array()?;
                current = array.elements.iter().find(|element| match element {
                    AstValue::Object(object) => object.properties.iter().any(|prop| {
                        prop.name.as_str() == "name"
                            && matches!(&prop.value, AstValue::StringLit(name_lit) if name_lit.value.as_ref() == name.as_str())
                    }),
                    _ => false,
                })?;
            }
        }
    }
    let object = current.as_object()?;
    let prop = object
        .properties
        .iter()
        .find(|prop| prop.name.as_str() == last_key.as_str())?;
    Some((prop.range.start, prop.range.end))
}

fn remove_jsonc_path(text: &str, segs: &[JsoncSeg]) -> CoreResult<String> {
    if text.trim().is_empty() {
        return Ok(text.to_string());
    }
    let range = with_parsed_root(text, |root| Ok(locate_jsonc_prop(root, segs)))?;
    let Some((prop_start, prop_end)) = range else {
        return Ok(text.to_string());
    };
    let line_start = line_start_at(text, prop_start);
    let line_end = text[prop_end..]
        .find('\n')
        .map(|offset| prop_end + offset + 1)
        .unwrap_or(text.len());
    let before_clean = text[line_start..prop_start].trim().is_empty();
    let after = &text[prop_end..line_end];
    let after_trimmed = after.trim();
    let after_clean = after_trimmed.is_empty() || after_trimmed == ",";
    if before_clean && after_clean && !after.contains("//") && !after.contains("/*") {
        return Ok(apply_edits(
            text,
            vec![(line_start, line_end, String::new())],
        ));
    }
    let bytes = text.as_bytes();
    let mut start = prop_start;
    let mut end = prop_end;
    let mut cursor = prop_end;
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if cursor < bytes.len() && bytes[cursor] == b',' {
        end = cursor + 1;
    } else {
        let mut before = prop_start;
        while before > line_start && matches!(bytes[before - 1], b' ' | b'\t') {
            before -= 1;
        }
        if before > 0 && bytes[before - 1] == b',' {
            start = before - 1;
        }
    }
    Ok(apply_edits(text, vec![(start, end, String::new())]))
}

/// Apply `PatchOp`s to JSONC text while preserving all unrelated text and comments.
pub fn apply_jsonc_ops(current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    let mut text = current.to_string();
    for op in ops {
        match op {
            PatchOp::SetKey { path, value } => {
                let segments = parse_jsonc_path(path)?;
                text = set_jsonc_path(text, &segments, value)?;
            }
            PatchOp::RemoveKey { path } => {
                let segments = parse_jsonc_path(path)?;
                text = remove_jsonc_path(&text, &segments)?;
            }
            PatchOp::ReplaceFile { content } => {
                text = content.clone();
            }
        }
    }
    Ok(text)
}

// ---------------------------------------------------------------------------
// TOML applier (toml_edit)
// ---------------------------------------------------------------------------

fn json_to_toml_value(value: &JsonValue) -> CoreResult<toml_edit::Value> {
    match value {
        JsonValue::Bool(flag) => Ok(toml_edit::Value::from(*flag)),
        JsonValue::Number(number) => {
            if let Some(int) = number.as_i64() {
                Ok(toml_edit::Value::from(int))
            } else if let Some(float) = number.as_f64() {
                Ok(toml_edit::Value::from(float))
            } else {
                Err(CoreError::Validation(format!(
                    "unsupported TOML number: {number}"
                )))
            }
        }
        JsonValue::String(text) => Ok(toml_edit::Value::from(text.clone())),
        JsonValue::Array(items) => {
            let mut array = toml_edit::Array::new();
            for item in items {
                array.push(json_to_toml_value(item)?);
            }
            Ok(toml_edit::Value::Array(array))
        }
        JsonValue::Object(map) => {
            let mut inline = toml_edit::InlineTable::new();
            for (key, item) in map {
                inline.insert(key, json_to_toml_value(item)?);
            }
            Ok(toml_edit::Value::InlineTable(inline))
        }
        JsonValue::Null => Err(CoreError::Validation("TOML has no null value".to_string())),
    }
}

fn ensure_toml_table<'a>(
    table: &'a mut dyn TableLike,
    key: &str,
) -> CoreResult<&'a mut dyn TableLike> {
    let item = table.entry(key).or_insert_with(|| {
        let mut created = Table::new();
        created.set_implicit(true);
        Item::Table(created)
    });
    if item.as_table_like_mut().is_none() {
        let mut created = Table::new();
        created.set_implicit(true);
        *item = Item::Table(created);
    }
    item.as_table_like_mut()
        .ok_or_else(|| CoreError::Internal("failed to create TOML table".into()))
}

fn set_toml_leaf(table: &mut dyn TableLike, key: &str, new_item: Item) {
    if let Some(existing) = table.get_mut(key) {
        if let (Some(old_value), Item::Value(new_value)) = (existing.as_value(), &new_item) {
            let mut new_value = new_value.clone();
            *new_value.decor_mut() = old_value.decor().clone();
            *existing = Item::Value(new_value);
            return;
        }
        *existing = new_item;
    } else {
        table.insert(key, new_item);
    }
}

fn remove_toml_leaf(table: &mut dyn TableLike, segments: &[&str]) {
    match segments.split_first() {
        None => {}
        Some((head, [])) => {
            table.remove(head);
        }
        Some((head, rest)) => {
            if let Some(inner) = table
                .get_mut(head)
                .and_then(|item| item.as_table_like_mut())
            {
                remove_toml_leaf(inner, rest);
            }
        }
    }
}

fn split_toml_path(path: &str) -> CoreResult<Vec<&str>> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.is_empty() || segments.iter().any(|segment| segment.is_empty()) {
        return Err(CoreError::Validation(format!(
            "invalid TOML patch path '{path}'"
        )));
    }
    Ok(segments)
}

/// Apply `PatchOp`s to TOML text using `toml_edit`, preserving comments and
/// unrelated settings.
pub fn apply_toml_ops(current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    let mut doc: DocumentMut = if current.trim().is_empty() {
        DocumentMut::new()
    } else {
        current
            .parse::<DocumentMut>()
            .map_err(|err| CoreError::Validation(format!("invalid TOML: {err}")))?
    };
    for op in ops {
        match op {
            PatchOp::SetKey { path, value } => {
                let segments = split_toml_path(path)?;
                let (leaf, parents) = segments.split_last().ok_or_else(|| {
                    CoreError::Validation(format!("invalid TOML patch path '{path}'"))
                })?;
                let item = Item::Value(json_to_toml_value(value)?);
                let mut table: &mut dyn TableLike = doc.as_table_mut();
                for segment in parents {
                    table = ensure_toml_table(table, segment)?;
                }
                set_toml_leaf(table, leaf, item);
            }
            PatchOp::RemoveKey { path } => {
                let segments = split_toml_path(path)?;
                remove_toml_leaf(doc.as_table_mut(), &segments);
            }
            PatchOp::ReplaceFile { content } => {
                doc = content
                    .parse::<DocumentMut>()
                    .map_err(|err| CoreError::Validation(format!("invalid TOML: {err}")))?;
            }
        }
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn marker_block_round_trip() {
        let original = "# user config\nfont_size = 14\n";
        let body = vec!["include /tmp/uiflow.conf".to_string()];
        let once = upsert_marker_block(original, "#", &body, MarkerPlacement::End);
        let twice = upsert_marker_block(&once, "#", &body, MarkerPlacement::End);
        assert_eq!(once, twice);
        assert!(once.starts_with(original));
        assert_eq!(strip_marker_block(&once, "#"), original);
    }

    #[test]
    fn marker_top_preserves_shebang() {
        let original = "#!/usr/bin/env lua\nreturn {}\n";
        let body = vec!["pcall(require, \"uiflow\")".to_string()];
        let once = upsert_marker_block(original, "--", &body, MarkerPlacement::Top);
        assert!(once.starts_with("#!/usr/bin/env lua\n-- >>> formadeck managed >>>"));
        assert!(once.ends_with("return {}\n"));
    }

    #[test]
    fn jsonc_set_into_empty_and_preserve_comments() {
        let current = "// header\n{\n    // keep\n    \"a\": 1, // inline\n}\n";
        let out = apply_jsonc_ops(
            current,
            &[PatchOp::SetKey {
                path: "b".to_string(),
                value: json!(2),
            }],
        )
        .expect("apply");
        assert!(out.contains("// header"));
        assert!(out.contains("// keep"));
        assert!(out.contains("// inline"));
        assert!(out.contains("\"b\": 2"));
        let parsed = parse_to_ast(&out, &CollectOptions::default(), &ParseOptions::default())
            .expect("parse");
        assert!(parsed.value.expect("root").as_object().is_some());
    }

    #[test]
    fn jsonc_inline_object_and_nested_creation() {
        let current = "{ \"a\": 1 }";
        let out = apply_jsonc_ops(
            current,
            &[PatchOp::SetKey {
                path: "profiles.defaults.colorScheme".to_string(),
                value: json!("FormaDeck"),
            }],
        )
        .expect("apply");
        let parsed = parse_to_ast(&out, &CollectOptions::default(), &ParseOptions::default())
            .expect("parse");
        let root = parsed.value.expect("root");
        let value = root
            .as_object()
            .and_then(|object| object.get_object("profiles"))
            .and_then(|object| object.get_object("defaults"))
            .and_then(|object| object.get_string("colorScheme"));
        assert_eq!(value.map(|lit| lit.value.as_ref()), Some("FormaDeck"));
    }

    #[test]
    fn jsonc_named_array_upsert() {
        let current = "{\n  \"schemes\": [\n    { \"name\": \"Mine\", \"background\": \"#000000\" }\n  ]\n}\n";
        let ops = vec![
            PatchOp::SetKey {
                path: "schemes[name=FormaDeck].background".to_string(),
                value: json!("#111111"),
            },
            PatchOp::SetKey {
                path: "schemes[name=FormaDeck].foreground".to_string(),
                value: json!("#eeeeee"),
            },
        ];
        let once = apply_jsonc_ops(current, &ops).expect("apply");
        let twice = apply_jsonc_ops(&once, &ops).expect("apply twice");
        assert_eq!(once, twice);
        assert!(once.contains("\"name\": \"Mine\""));
        assert!(once.contains("\"name\": \"FormaDeck\""));
        assert!(once.contains("\"background\": \"#111111\""));
        assert!(once.contains("\"foreground\": \"#eeeeee\""));
    }

    #[test]
    fn jsonc_remove_key_preserves_neighbors() {
        let current = "{\n    \"a\": 1,\n    // keep me\n    \"b\": 2,\n    \"c\": 3\n}\n";
        let out = apply_jsonc_ops(
            current,
            &[PatchOp::RemoveKey {
                path: "b".to_string(),
            }],
        )
        .expect("remove");
        assert!(out.contains("\"a\": 1,"));
        assert!(out.contains("\"c\": 3"));
        assert!(out.contains("// keep me"));
        assert!(!out.contains("\"b\""));
    }

    #[test]
    fn toml_set_preserves_comments_and_settings() {
        let current = "# top comment\n[window]\n# window comment\nopacity = 1.0 # inline comment\ndecorations = \"Full\"\n";
        let out = apply_toml_ops(
            current,
            &[PatchOp::SetKey {
                path: "window.opacity".to_string(),
                value: json!(0.96),
            }],
        )
        .expect("apply");
        assert!(out.contains("# top comment"));
        assert!(out.contains("# window comment"));
        assert!(out.contains("# inline comment"));
        assert!(out.contains("decorations = \"Full\""));
        assert!(out.contains("opacity = 0.96"));
    }

    #[test]
    fn jsonc_and_toml_create_from_empty() {
        let jsonc = apply_jsonc_ops(
            "",
            &[
                PatchOp::SetKey {
                    path: "[\"workbench.colorTheme\"]".to_string(),
                    value: json!("FormaDeck"),
                },
                PatchOp::SetKey {
                    path: "profiles.defaults.colorScheme".to_string(),
                    value: json!("FormaDeck"),
                },
            ],
        )
        .expect("empty jsonc");
        assert!(jsonc.contains("\"workbench.colorTheme\": \"FormaDeck\""));
        assert!(jsonc.contains("\"profiles\": {"));
        let parsed = parse_to_ast(&jsonc, &CollectOptions::default(), &ParseOptions::default())
            .expect("parse new jsonc");
        assert!(parsed.value.is_some());

        let toml = apply_toml_ops(
            "",
            &[PatchOp::SetKey {
                path: "window.opacity".to_string(),
                value: json!(0.96),
            }],
        )
        .expect("empty toml");
        assert!(toml.contains("[window]"));
        assert!(toml.contains("opacity = 0.96"));
        let doc = toml.parse::<DocumentMut>().expect("parse new toml");
        assert!(doc.as_table().contains_key("window"));
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!(
            "uiflow-patchkit-{label}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn atomic_write_replaces_content_without_temp_leftovers() {
        let dir = temp_dir("atomic");
        let target = dir.join("nested/settings.json");
        write_file_atomic(&target, b"first").expect("first write");
        write_file_atomic(&target, b"second").expect("second write");
        assert_eq!(fs::read(&target).expect("read"), b"second");
        let leftovers: Vec<String> = fs::read_dir(target.parent().expect("parent"))
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_follows_symlink_and_preserves_mode() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = temp_dir("symlink");
        let target = dir.join("real.json");
        fs::write(&target, b"old").expect("seed");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("chmod");
        let link = dir.join("config.json");
        symlink(&target, &link).expect("symlink");
        write_file_atomic(&link, b"new").expect("write via symlink");
        assert!(fs::symlink_metadata(&link)
            .expect("link meta")
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(&target).expect("real read"), b"new");
        let mode = fs::metadata(&target).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn color_helpers() {
        assert_eq!(normalize_color("#ABCDEF").expect("hex"), "#abcdef");
        assert_eq!(rgb_hex("#0b0f14").expect("hex"), "0b0f14");
        assert_eq!(
            composite_over("#ffffff80", "#000000").expect("blend"),
            "#808080"
        );
        assert_eq!(format_number(13.0), "13");
        assert_eq!(format_number(1.50), "1.5");
        assert!(normalize_color("nope").is_err());
    }
}
