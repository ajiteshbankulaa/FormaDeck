//! Managed file writer with `uiflow:managed sha256=<hex>` headers.
//!
//! A managed file starts with a header line such as
//! `<!-- uiflow:managed sha256=... -->` whose digest covers the payload (every byte
//! after the header line). Files that lack a valid managed header are treated as
//! user-owned and are never overwritten.

use std::path::Path;

use uiflow_core::{sha256_hex, CoreError, CoreResult};

use crate::util::frontmatter_bounds;

/// Comment syntax used for the managed header line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderStyle {
    /// `<!-- uiflow:managed sha256=... -->` (Markdown, HTML, `.mdc` payloads)
    HtmlComment,
    /// `# uiflow:managed sha256=...` (TOML, shell, Python, YAML)
    Hash,
    /// `-- uiflow:managed sha256=...` (Lua, SQL)
    Lua,
    /// `; uiflow:managed sha256=...` (INI)
    Semicolon,
}

impl HeaderStyle {
    /// Infer a header style from a file path's extension.
    pub fn for_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("lua") => Self::Lua,
            Some(
                "toml" | "sh" | "bash" | "zsh" | "py" | "rb" | "yaml" | "yml" | "conf" | "cfg"
                | "env" | "properties",
            ) => Self::Hash,
            Some("ini") => Self::Semicolon,
            Some("md" | "mdx" | "markdown" | "html" | "htm" | "mdc") | None => Self::HtmlComment,
            Some(_) => Self::HtmlComment,
        }
    }

    /// Whether the header must be placed after leading YAML frontmatter (`.mdc` rules).
    pub fn uses_frontmatter_first(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mdc"))
    }

    pub fn render(self, sha256: &str) -> String {
        match self {
            Self::HtmlComment => format!("<!-- uiflow:managed sha256={sha256} -->"),
            Self::Hash => format!("# uiflow:managed sha256={sha256}"),
            Self::Lua => format!("-- uiflow:managed sha256={sha256}"),
            Self::Semicolon => format!("; uiflow:managed sha256={sha256}"),
        }
    }

    /// Parse a managed header line and return its lowercase SHA-256 digest.
    ///
    /// Returns `None` for anything that is not exactly a valid managed header.
    pub fn parse_header_line(line: &str) -> Option<String> {
        let trimmed = line.trim();
        let inner = if let Some(rest) = trimmed.strip_prefix("<!--") {
            rest.strip_suffix("-->")?.trim()
        } else if let Some(rest) = trimmed.strip_prefix('#') {
            rest.trim()
        } else if let Some(rest) = trimmed.strip_prefix("--") {
            rest.trim()
        } else {
            trimmed.strip_prefix(';')?.trim()
        };
        let rest = inner.strip_prefix("uiflow:managed")?.trim_start();
        let digest = rest.strip_prefix("sha256=")?.trim();
        if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(digest.to_ascii_lowercase())
        } else {
            None
        }
    }
}

/// Result of inspecting an existing file for a managed header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedInspection {
    /// True when a valid managed header line was found.
    pub managed: bool,
    /// SHA-256 digest declared in the header, when managed.
    pub sha256: Option<String>,
    /// Payload with the header line removed (the whole file when unmanaged).
    pub payload: String,
    /// True when the declared digest matches the payload bytes.
    pub intact: bool,
}

/// What writing a desired managed file would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagedPlan {
    /// Existing file is already byte-identical to the desired content.
    Unchanged { content: String },
    /// Target does not exist yet.
    Create { content: String },
    /// Existing managed file will be replaced.
    Update {
        content: String,
        previous_sha256: String,
    },
}

impl ManagedPlan {
    pub fn content(&self) -> &str {
        match self {
            Self::Unchanged { content }
            | Self::Create { content }
            | Self::Update { content, .. } => content,
        }
    }

    pub fn is_unchanged(&self) -> bool {
        matches!(self, Self::Unchanged { .. })
    }
}

/// A file body (or frontmatter + body) with managed header rendering and checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedFile {
    payload: String,
    header_style: HeaderStyle,
    header_after_frontmatter: bool,
}

impl ManagedFile {
    /// HTML-comment header on line 1.
    pub fn new(payload: impl Into<String>) -> Self {
        Self {
            payload: payload.into(),
            header_style: HeaderStyle::HtmlComment,
            header_after_frontmatter: false,
        }
    }

    pub fn with_style(payload: impl Into<String>, header_style: HeaderStyle) -> Self {
        Self {
            payload: payload.into(),
            header_style,
            header_after_frontmatter: false,
        }
    }

    /// Infer header style from `path` and place the header after frontmatter for `.mdc`.
    pub fn for_path(payload: impl Into<String>, path: &Path) -> Self {
        Self {
            payload: payload.into(),
            header_style: HeaderStyle::for_path(path),
            header_after_frontmatter: HeaderStyle::uses_frontmatter_first(path),
        }
    }

    pub fn with_header_after_frontmatter(mut self, after_frontmatter: bool) -> Self {
        self.header_after_frontmatter = after_frontmatter;
        self
    }

    pub fn payload(&self) -> &str {
        &self.payload
    }

    pub fn payload_sha256(&self) -> String {
        sha256_hex(self.payload.as_bytes())
    }

    pub fn header_line(&self) -> String {
        self.header_style.render(&self.payload_sha256())
    }

    /// Render the complete managed file text.
    pub fn render(&self) -> String {
        let header = self.header_line();
        if self.header_after_frontmatter {
            if let Some((_, _, body_start)) = frontmatter_bounds(&self.payload) {
                let mut out = String::with_capacity(self.payload.len() + header.len() + 2);
                out.push_str(&self.payload[..body_start]);
                out.push_str(&header);
                out.push('\n');
                out.push_str(&self.payload[body_start..]);
                return out;
            }
        }
        let mut out = String::with_capacity(self.payload.len() + header.len() + 2);
        out.push_str(&header);
        out.push('\n');
        out.push_str(&self.payload);
        out
    }

    /// Inspect `existing` for a managed header (line 1 or directly after leading
    /// YAML frontmatter) and verify its digest.
    pub fn inspect(existing: &str) -> ManagedInspection {
        if let Some((_, header_content_end, next_line_start, content)) = first_line_at(existing, 0)
        {
            if let Some(digest) = HeaderStyle::parse_header_line(content) {
                let payload = if next_line_start > header_content_end {
                    existing[next_line_start..].to_string()
                } else {
                    String::new()
                };
                let intact = sha256_hex(payload.as_bytes()) == digest;
                return ManagedInspection {
                    managed: true,
                    sha256: Some(digest),
                    payload,
                    intact,
                };
            }
        }
        if let Some((_, _, body_start)) = frontmatter_bounds(existing) {
            if let Some((header_start, header_content_end, next_line_start, content)) =
                first_line_at(existing, body_start)
            {
                if let Some(digest) = HeaderStyle::parse_header_line(content) {
                    let payload = if next_line_start > header_content_end {
                        format!(
                            "{}{}",
                            &existing[..header_start],
                            &existing[next_line_start..]
                        )
                    } else {
                        existing[..header_start].to_string()
                    };
                    let intact = sha256_hex(payload.as_bytes()) == digest;
                    return ManagedInspection {
                        managed: true,
                        sha256: Some(digest),
                        payload,
                        intact,
                    };
                }
            }
        }
        ManagedInspection {
            managed: false,
            sha256: None,
            payload: existing.to_string(),
            intact: false,
        }
    }

    /// Decide whether `desired` can be written over `existing`.
    ///
    /// Returns `CoreError::PolicyDenied` when the existing file is user-owned (no
    /// managed header) or when a managed file was modified after its last write and
    /// `allow_modified_overwrite` is false.
    pub fn plan_write(
        existing: Option<&str>,
        desired: &ManagedFile,
        allow_modified_overwrite: bool,
    ) -> CoreResult<ManagedPlan> {
        let content = desired.render();
        let Some(existing) = existing else {
            return Ok(ManagedPlan::Create { content });
        };
        if existing == content {
            return Ok(ManagedPlan::Unchanged { content });
        }
        let inspection = Self::inspect(existing);
        if !inspection.managed {
            return Err(CoreError::PolicyDenied(format!(
                "refusing to overwrite user file without a 'uiflow:managed' header (payload sha256 {})",
                desired.payload_sha256()
            )));
        }
        if !inspection.intact && !allow_modified_overwrite {
            return Err(CoreError::PolicyDenied(format!(
                "refusing to overwrite modified managed file: header sha256 {:?} does not match payload sha256 {}",
                inspection.sha256.unwrap_or_default(),
                sha256_hex(inspection.payload.as_bytes())
            )));
        }
        Ok(ManagedPlan::Update {
            content,
            previous_sha256: inspection.sha256.unwrap_or_default(),
        })
    }
}

/// Find a single line starting at `offset`: `(line_start, content_end, next_line_start, content)`.
///
/// `content_end` points just past the line content (before `\r`/`\n`); `next_line_start`
/// points just past the line terminator (or equals `content_end` at EOF without one).
fn first_line_at(text: &str, offset: usize) -> Option<(usize, usize, usize, &str)> {
    if offset >= text.len() {
        return None;
    }
    let rest = &text[offset..];
    let (content_end, next_line_start) = match rest.find('\n') {
        Some(rel) => {
            let raw = &rest[..rel];
            let content = raw.strip_suffix('\r').unwrap_or(raw);
            (offset + content.len(), offset + rel + 1)
        }
        None => {
            let content = rest.strip_suffix('\r').unwrap_or(rest);
            (offset + content.len(), text.len())
        }
    };
    Some((
        offset,
        content_end,
        next_line_start,
        &text[offset..content_end],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_header_and_verifies_roundtrip() {
        let file = ManagedFile::new("hello\nworld\n");
        let rendered = file.render();
        assert!(rendered.starts_with("<!-- uiflow:managed sha256="));
        let inspection = ManagedFile::inspect(&rendered);
        assert!(inspection.managed);
        assert!(inspection.intact);
        assert_eq!(inspection.payload, "hello\nworld\n");
        assert_eq!(inspection.sha256, Some(file.payload_sha256()));
    }

    #[test]
    fn detects_tampered_managed_payload_and_user_files() {
        let rendered = ManagedFile::new("original\n").render();
        let tampered = rendered.replace("original", "changed");
        let inspection = ManagedFile::inspect(&tampered);
        assert!(inspection.managed);
        assert!(!inspection.intact);

        let user = "# my own config\nkey = 1\n";
        let inspection = ManagedFile::inspect(user);
        assert!(!inspection.managed);
        assert_eq!(inspection.payload, user);
    }

    #[test]
    fn plan_refuses_user_and_modified_files_unless_forced() {
        let desired = ManagedFile::new("new\n");
        assert!(matches!(
            ManagedFile::plan_write(None, &desired, false).expect("plan"),
            ManagedPlan::Create { .. }
        ));
        assert!(ManagedFile::plan_write(Some("user content\n"), &desired, false).is_err());

        let rendered = ManagedFile::new("old\n").render();
        assert!(matches!(
            ManagedFile::plan_write(Some(&rendered), &desired, false).expect("plan"),
            ManagedPlan::Update { .. }
        ));
        let tampered = rendered.replace("old", "edited");
        assert!(ManagedFile::plan_write(Some(&tampered), &desired, false).is_err());
        assert!(matches!(
            ManagedFile::plan_write(Some(&tampered), &desired, true).expect("forced plan"),
            ManagedPlan::Update { .. }
        ));
    }

    #[test]
    fn roundtrips_when_unchanged() {
        let desired = ManagedFile::new("same\n");
        let rendered = desired.render();
        let plan = ManagedFile::plan_write(Some(&rendered), &desired, false).expect("plan");
        assert!(plan.is_unchanged());
    }

    #[test]
    fn mdc_header_goes_after_frontmatter_and_inspects_correctly() {
        let payload = "---\ndescription: demo\n---\nBody text\n";
        let desired = ManagedFile::new(payload).with_header_after_frontmatter(true);
        let rendered = desired.render();
        assert!(rendered.starts_with("---\ndescription: demo\n---\n<!-- uiflow:managed sha256="));
        let inspection = ManagedFile::inspect(&rendered);
        assert!(inspection.managed);
        assert!(inspection.intact);
        assert_eq!(inspection.payload, payload);
    }

    #[test]
    fn parses_all_header_styles() {
        let digest = "a".repeat(64);
        for style in [
            HeaderStyle::HtmlComment,
            HeaderStyle::Hash,
            HeaderStyle::Lua,
            HeaderStyle::Semicolon,
        ] {
            let line = style.render(&digest);
            assert_eq!(HeaderStyle::parse_header_line(&line), Some(digest.clone()));
        }
        assert_eq!(HeaderStyle::parse_header_line("# user comment"), None);
        assert_eq!(
            HeaderStyle::parse_header_line("<!-- uiflow:managed sha256=xyz -->"),
            None
        );
    }
}
