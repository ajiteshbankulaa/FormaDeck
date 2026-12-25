//! Idempotent marker-block injection for shell/KV style (`# >>> uiflow >>>`) and
//! Lua style (`-- >>> uiflow >>>`) configuration files.
//!
//! The injector only ever touches bytes between the exact marker lines. Everything
//! outside the managed block is preserved verbatim, and running the injector twice
//! with the same block produces byte-identical output.

use uiflow_core::{CoreError, CoreResult};

use crate::util::line_spans;

/// Comment / marker syntax for a managed block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerStyle {
    /// Hash comments (`#`) with `KEY=value` lines.
    Hash,
    /// Lua comments (`--`) with `key = value` assignments.
    Lua,
}

impl MarkerStyle {
    pub fn comment_prefix(self) -> &'static str {
        match self {
            Self::Hash => "#",
            Self::Lua => "--",
        }
    }

    pub fn begin_marker(self) -> &'static str {
        match self {
            Self::Hash => "# >>> uiflow >>>",
            Self::Lua => "-- >>> uiflow >>>",
        }
    }

    pub fn end_marker(self) -> &'static str {
        match self {
            Self::Hash => "# <<< uiflow <<<",
            Self::Lua => "-- <<< uiflow <<<",
        }
    }
}

/// Value assigned to a marker-block entry.
#[derive(Debug, Clone, PartialEq)]
pub enum KvValue {
    String(String),
    Bool(bool),
    Integer(i64),
    Float(f64),
    /// Pre-rendered literal (single line only). Use with care.
    Literal(String),
}

/// A single key/value pair inside a managed marker block.
#[derive(Debug, Clone, PartialEq)]
pub struct KvEntry {
    pub key: String,
    pub value: KvValue,
}

impl KvEntry {
    /// String-valued entry.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: KvValue::String(value.into()),
        }
    }

    /// Explicit alias for [`KvEntry::new`].
    pub fn string(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self::new(key, value)
    }

    pub fn bool(key: impl Into<String>, value: bool) -> Self {
        Self {
            key: key.into(),
            value: KvValue::Bool(value),
        }
    }

    pub fn integer(key: impl Into<String>, value: i64) -> Self {
        Self {
            key: key.into(),
            value: KvValue::Integer(value),
        }
    }

    pub fn float(key: impl Into<String>, value: f64) -> Self {
        Self {
            key: key.into(),
            value: KvValue::Float(value),
        }
    }

    /// Raw, pre-rendered single-line value.
    pub fn literal(key: impl Into<String>, raw: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: KvValue::Literal(raw.into()),
        }
    }

    fn validate_key(&self) -> CoreResult<()> {
        validate_identifier(&self.key)
    }

    fn render_hash(&self) -> CoreResult<String> {
        let rendered = match &self.value {
            KvValue::String(value) => quote_kv(value),
            KvValue::Bool(value) => value.to_string(),
            KvValue::Integer(value) => value.to_string(),
            KvValue::Float(value) => format_float(*value)?,
            KvValue::Literal(raw) => {
                validate_literal(raw)?;
                raw.clone()
            }
        };
        Ok(format!("{}={rendered}", self.key))
    }

    fn render_lua(&self) -> CoreResult<String> {
        let rendered = match &self.value {
            KvValue::String(value) => quote_lua(value),
            KvValue::Bool(value) => value.to_string(),
            KvValue::Integer(value) => value.to_string(),
            KvValue::Float(value) => format_float(*value)?,
            KvValue::Literal(raw) => {
                validate_literal(raw)?;
                raw.clone()
            }
        };
        Ok(format!("{} = {rendered}", self.key))
    }
}

/// A complete managed marker block with ordered entries.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerBlock {
    style: MarkerStyle,
    entries: Vec<KvEntry>,
}

impl MarkerBlock {
    pub fn new(style: MarkerStyle) -> Self {
        Self {
            style,
            entries: Vec::new(),
        }
    }

    pub fn hash() -> Self {
        Self::new(MarkerStyle::Hash)
    }

    pub fn lua() -> Self {
        Self::new(MarkerStyle::Lua)
    }

    pub fn with_entries(style: MarkerStyle, entries: Vec<KvEntry>) -> Self {
        Self { style, entries }
    }

    pub fn style(&self) -> MarkerStyle {
        self.style
    }

    pub fn entries(&self) -> &[KvEntry] {
        &self.entries
    }

    pub fn begin_marker(&self) -> &'static str {
        self.style.begin_marker()
    }

    pub fn end_marker(&self) -> &'static str {
        self.style.end_marker()
    }

    /// Append an entry (builder style).
    pub fn with(mut self, entry: KvEntry) -> Self {
        self.push(entry);
        self
    }

    /// Append an entry; duplicate keys are kept in insertion order.
    pub fn push(&mut self, entry: KvEntry) -> &mut Self {
        self.entries.push(entry);
        self
    }

    /// Insert or replace an entry with the same key, keeping its position.
    pub fn set(&mut self, entry: KvEntry) -> &mut Self {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.key == entry.key) {
            *existing = entry;
        } else {
            self.entries.push(entry);
        }
        self
    }

    /// Render the block using `\n` line endings (no trailing newline).
    pub fn render(&self) -> CoreResult<String> {
        let mut lines = Vec::with_capacity(self.entries.len() + 2);
        lines.push(self.style.begin_marker().to_string());
        for entry in &self.entries {
            entry.validate_key()?;
            let line = match self.style {
                MarkerStyle::Hash => entry.render_hash()?,
                MarkerStyle::Lua => entry.render_lua()?,
            };
            lines.push(line);
        }
        lines.push(self.style.end_marker().to_string());
        Ok(lines.join("\n"))
    }

    /// Whether `text` contains a complete managed block for `style`.
    pub fn has_block(text: &str, style: MarkerStyle) -> bool {
        let lines = line_spans(text);
        let mut seen_begin = false;
        for (_, _, content) in lines {
            let trimmed = content.trim();
            if trimmed == style.begin_marker() {
                seen_begin = true;
            } else if trimmed == style.end_marker() && seen_begin {
                return true;
            }
        }
        false
    }

    /// Inject (or update) this managed block in `original`.
    ///
    /// * No block present: the block is appended, adding a leading newline only when
    ///   the existing file does not already end with one.
    /// * Block present: only the bytes from the begin marker line through the end
    ///   marker line are replaced. The existing block's indentation and the file's
    ///   line-ending style are preserved.
    ///
    /// The operation is idempotent: `inject(&inject(x)?)? == inject(x)?`.
    pub fn inject(&self, original: &str) -> CoreResult<String> {
        let rendered = self.render()?;
        let eol = if original.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let lines = line_spans(original);
        let begin_marker = self.style.begin_marker();
        let end_marker = self.style.end_marker();

        let mut begin_idx: Option<usize> = None;
        let mut end_idx: Option<usize> = None;
        for (idx, (_, _, content)) in lines.iter().enumerate() {
            let trimmed = content.trim();
            if trimmed == begin_marker {
                if begin_idx.is_some() {
                    return Err(CoreError::Validation(
                        "multiple uiflow marker blocks found in file".into(),
                    ));
                }
                if end_idx.is_some() {
                    return Err(CoreError::Validation(
                        "uiflow end marker appears before begin marker".into(),
                    ));
                }
                begin_idx = Some(idx);
            } else if trimmed == end_marker {
                if begin_idx.is_none() {
                    return Err(CoreError::Validation(
                        "uiflow end marker found without a begin marker".into(),
                    ));
                }
                if end_idx.is_some() {
                    return Err(CoreError::Validation(
                        "duplicate uiflow end marker found in file".into(),
                    ));
                }
                end_idx = Some(idx);
            }
        }

        match (begin_idx, end_idx) {
            (None, None) => {
                if original.is_empty() {
                    return Ok(rendered.replace('\n', eol));
                }
                let mut out = String::with_capacity(original.len() + rendered.len() + 2);
                out.push_str(original);
                if !original.ends_with('\n') {
                    out.push_str(eol);
                }
                out.push_str(&rendered.replace('\n', eol));
                Ok(out)
            }
            (Some(begin), Some(end)) if end > begin => {
                let (begin_start, _, begin_content) = lines[begin];
                let (_, end_content_end, _) = lines[end];
                let indent_len = begin_content.len() - begin_content.trim_start().len();
                let indent = &begin_content[..indent_len];
                let block_text = rendered
                    .split('\n')
                    .map(|line| format!("{indent}{line}"))
                    .collect::<Vec<_>>()
                    .join(eol);
                let mut out = String::with_capacity(original.len() + block_text.len());
                out.push_str(&original[..begin_start]);
                out.push_str(&block_text);
                out.push_str(&original[end_content_end..]);
                Ok(out)
            }
            (Some(_), None) => Err(CoreError::Validation(
                "unterminated uiflow marker block: begin marker has no end marker".into(),
            )),
            _ => Err(CoreError::Validation(
                "malformed uiflow marker block".into(),
            )),
        }
    }

    /// Apply the block to `original` and return a unified diff preview.
    pub fn preview_diff(&self, path_label: &str, original: &str) -> CoreResult<String> {
        let after = self.inject(original)?;
        Ok(super::diff::unified_diff(path_label, original, &after))
    }
}

fn validate_identifier(key: &str) -> CoreResult<()> {
    let mut chars = key.chars();
    let valid_start = matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_');
    let valid_rest = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_start || !valid_rest || key.len() > 128 {
        return Err(CoreError::Validation(format!(
            "invalid marker-block key '{key}': expected [A-Za-z_][A-Za-z0-9_]*"
        )));
    }
    Ok(())
}

fn validate_literal(raw: &str) -> CoreResult<()> {
    if raw.is_empty() || raw.contains(['\n', '\r']) {
        return Err(CoreError::Validation(
            "marker-block literal value must be a non-empty single line".into(),
        ));
    }
    Ok(())
}

fn format_float(value: f64) -> CoreResult<String> {
    if !value.is_finite() {
        return Err(CoreError::Validation(
            "marker-block float value must be finite".into(),
        ));
    }
    let mut rendered = value.to_string();
    if !rendered.contains(['.', 'e', 'E']) {
        rendered.push_str(".0");
    }
    Ok(rendered)
}

fn kv_plain_safe(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'.' | b'/' | b':' | b'@' | b'%' | b'+' | b',' | b'-'
                )
        })
}

fn quote_kv(value: &str) -> String {
    if kv_plain_safe(value) {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '`' => out.push_str("\\`"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn quote_lua(value: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_block_is_idempotent_and_preserves_outside_bytes() {
        let block = MarkerBlock::hash()
            .with(KvEntry::new("EDITOR_THEME", "obsidian-slate"))
            .with(KvEntry::integer("PADDING", 12));
        let original = "export PATH=\"$HOME/bin:$PATH\"\n# user comment\nalias ll='ls -la'";
        let once = block.inject(original).expect("first inject");
        assert!(once.starts_with(original));
        assert!(once.contains(
            "# >>> uiflow >>>\nEDITOR_THEME=obsidian-slate\nPADDING=12\n# <<< uiflow <<<"
        ));
        let twice = block.inject(&once).expect("second inject");
        assert_eq!(once, twice);
    }

    #[test]
    fn lua_block_updates_in_place_and_preserves_surrounding_content() {
        let block = MarkerBlock::lua()
            .with(KvEntry::new("theme", "obsidian-slate"))
            .with(KvEntry::bool("transparent", true));
        let original =
            "local M = {}\n\n-- >>> uiflow >>>\n-- old content\n-- <<< uiflow <<<\n\nreturn M\n";
        let updated = block.inject(original).expect("inject");
        assert!(updated.starts_with("local M = {}\n\n-- >>> uiflow >>>\n"));
        assert!(updated.ends_with("-- <<< uiflow <<<\n\nreturn M\n"));
        assert!(updated.contains("theme = \"obsidian-slate\"\ntransparent = true"));
        let twice = block.inject(&updated).expect("second inject");
        assert_eq!(updated, twice);
    }

    #[test]
    fn quotes_values_that_need_shell_escaping() {
        let block =
            MarkerBlock::hash().with(KvEntry::new("GREETING", "hello $USER `id` \"world\""));
        let out = block.inject("").expect("inject");
        assert!(out.contains("GREETING=\"hello \\$USER \\`id\\` \\\"world\\\"\""));
    }

    #[test]
    fn preserves_crlf_line_endings() {
        let block = MarkerBlock::lua().with(KvEntry::new("mode", "focus"));
        let out = block.inject("return {}\r\n").expect("inject");
        assert!(out.contains("-- >>> uiflow >>>\r\nmode = \"focus\"\r\n-- <<< uiflow <<<"));
        assert_eq!(out, block.inject(&out).expect("idempotent"));
    }

    #[test]
    fn rejects_unterminated_or_duplicate_markers() {
        let block = MarkerBlock::hash().with(KvEntry::new("A", "1"));
        assert!(block.inject("# >>> uiflow >>>\nA=0\n").is_err());
        assert!(block
            .inject("# >>> uiflow >>>\nA=0\n# <<< uiflow <<<\n# >>> uiflow >>>\n# <<< uiflow <<<\n")
            .is_err());
        assert!(block.inject("# <<< uiflow <<<\n").is_err());
    }

    #[test]
    fn rejects_invalid_keys_and_multiline_literals() {
        let block = MarkerBlock::hash().with(KvEntry::new("BAD KEY", "1"));
        assert!(block.render().is_err());
        let block = MarkerBlock::hash().with(KvEntry::literal("OK", "1\n2"));
        assert!(block.render().is_err());
    }
}
