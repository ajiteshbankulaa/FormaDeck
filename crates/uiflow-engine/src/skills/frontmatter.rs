//! Minimal, lossless-enough YAML frontmatter handling for skill and command files.
//!
//! The compiler only needs single-line `key: value` fields (name, description,
//! globs, alwaysApply, capability_tier). Unknown lines are preserved verbatim.

use crate::util::frontmatter_bounds;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FrontmatterLine {
    Field { key: String, value: String },
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Frontmatter {
    pub lines: Vec<FrontmatterLine>,
}

impl Frontmatter {
    pub fn parse(inner: &str) -> Self {
        let mut lines = Vec::new();
        for raw_line in inner.lines() {
            let line = raw_line.trim_end_matches('\r');
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                lines.push(FrontmatterLine::Raw(line.to_string()));
                continue;
            }
            match split_field(line) {
                Some((key, value)) => lines.push(FrontmatterLine::Field { key, value }),
                None => lines.push(FrontmatterLine::Raw(line.to_string())),
            }
        }
        Self { lines }
    }

    /// Raw (still YAML-encoded) value for `key`, using the last occurrence.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|line| match line {
            FrontmatterLine::Field { key: k, value } if k == key => Some(value.as_str()),
            _ => None,
        })
    }

    /// Set (replace) a field value. `value` must already be YAML-encoded.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        for line in self.lines.iter_mut().rev() {
            if let FrontmatterLine::Field {
                key: k,
                value: slot,
            } = line
            {
                if k == key {
                    *slot = value;
                    return;
                }
            }
        }
        let field = FrontmatterLine::Field {
            key: key.to_string(),
            value,
        };
        match key {
            "name" => self.lines.insert(0, field),
            "description" => {
                let position = self
                    .lines
                    .iter()
                    .position(
                        |line| matches!(line, FrontmatterLine::Field { key: k, .. } if k == "name"),
                    )
                    .map(|idx| idx + 1)
                    .unwrap_or(0);
                self.lines.insert(position, field);
            }
            _ => self.lines.push(field),
        }
    }

    /// Render as a complete `--- ... ---` block with `\n` line endings.
    pub fn render(&self) -> String {
        let mut out = String::from("---\n");
        for line in &self.lines {
            match line {
                FrontmatterLine::Field { key, value } => {
                    out.push_str(key);
                    if value.is_empty() {
                        out.push_str(":\n");
                    } else {
                        out.push_str(": ");
                        out.push_str(value);
                        out.push('\n');
                    }
                }
                FrontmatterLine::Raw(raw) => {
                    out.push_str(raw);
                    out.push('\n');
                }
            }
        }
        out.push_str("---\n");
        out
    }
}

fn split_field(line: &str) -> Option<(String, String)> {
    if line.starts_with(' ') || line.starts_with('\t') {
        return None;
    }
    let idx = line.find(':')?;
    let key = line[..idx].trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return None;
    }
    let value = line[idx + 1..].trim();
    Some((key.to_string(), value.to_string()))
}

pub(crate) struct SourceParts {
    pub frontmatter: Option<Frontmatter>,
    pub body: String,
}

/// Split a markdown source into optional frontmatter and body.
pub(crate) fn split_source(text: &str) -> SourceParts {
    match frontmatter_bounds(text) {
        Some((inner_start, inner_end, body_start)) => SourceParts {
            frontmatter: Some(Frontmatter::parse(&text[inner_start..inner_end])),
            body: text[body_start..].to_string(),
        },
        None => SourceParts {
            frontmatter: None,
            body: text.to_string(),
        },
    }
}

/// Decode a simple single-line YAML scalar (double-quoted, single-quoted, or plain).
pub(crate) fn unquote_yaml_scalar(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        if let Ok(decoded) = serde_json::from_str::<String>(trimmed) {
            return decoded;
        }
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].replace("''", "'");
    }
    trimmed.to_string()
}

/// Encode a string as a safe single-line YAML scalar.
pub(crate) fn yaml_scalar(value: &str) -> String {
    let safe_chars = value.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                ' ' | '-' | '_' | '.' | '/' | '(' | ')' | ',' | '+' | '@' | '=' | '\'' | ';'
            )
    });
    let first = value.chars().next();
    let safe = !value.is_empty()
        && safe_chars
        && !matches!(
            first,
            Some(
                '-' | '?'
                    | ':'
                    | ','
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '#'
                    | '&'
                    | '*'
                    | '!'
                    | '|'
                    | '>'
                    | '\''
                    | '"'
                    | '%'
                    | '@'
                    | '`'
            )
        )
        && !value.ends_with(' ')
        && !value.contains(": ")
        && !value.contains('#');
    if safe {
        value.to_string()
    } else {
        serde_json::to_string(value)
            .unwrap_or_else(|_| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
    }
}

/// Collapse whitespace to single spaces and truncate on a character boundary.
pub(crate) fn clean_single_line(input: &str, max_chars: usize) -> String {
    let cleaned = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    let keep = max_chars.saturating_sub(3);
    let mut truncated: String = cleaned.chars().take(keep).collect();
    while truncated.ends_with(' ') {
        truncated.pop();
    }
    truncated.push_str("...");
    truncated
}

/// Derive a one-line description from frontmatter or the first prose line of the body.
pub(crate) fn extract_description(
    frontmatter: Option<&Frontmatter>,
    body: &str,
    fallback: &str,
) -> String {
    if let Some(description) = frontmatter
        .and_then(|fm| fm.get("description"))
        .map(unquote_yaml_scalar)
    {
        let cleaned = clean_single_line(&description, 1024);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("```")
            || line.starts_with("~~~")
            || line.starts_with("<!--")
            || line.starts_with("---")
            || line.starts_with('>')
            || line.starts_with('|')
        {
            continue;
        }
        let candidate = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
            .unwrap_or(line);
        let candidate = match candidate.find(". ") {
            Some(idx) if idx > 0 && candidate[..idx].chars().all(|c| c.is_ascii_digit()) => {
                &candidate[idx + 2..]
            }
            _ => candidate,
        };
        let cleaned = clean_single_line(candidate, 200);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    fallback.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_updates_frontmatter_fields() {
        let parts = split_source(
            "---\nname: old\ndescription: \"A demo: skill\"\n# note\ncustom: 1\n---\nBody\n",
        );
        assert_eq!(parts.body, "Body\n");
        let mut fm = parts.frontmatter.expect("frontmatter");
        assert_eq!(
            fm.get("description").map(unquote_yaml_scalar).as_deref(),
            Some("A demo: skill")
        );
        fm.set("name", "new-name");
        fm.set("description", yaml_scalar("Line one with: colon"));
        let rendered = fm.render();
        assert!(rendered.contains("name: new-name\n"));
        assert!(rendered.contains("# note\n"));
        assert!(rendered.contains("custom: 1\n"));
        assert!(rendered.contains("description: \"Line one with: colon\"\n"));
        let reparsed =
            Frontmatter::parse("name: new-name\ndescription: \"Line one with: colon\"\n");
        assert_eq!(
            reparsed
                .get("description")
                .map(unquote_yaml_scalar)
                .as_deref(),
            Some("Line one with: colon")
        );
    }

    #[test]
    fn description_falls_back_to_first_prose_line() {
        let body = "# Title\n\n- Use this skill to focus.\nMore text\n";
        assert_eq!(
            extract_description(None, body, "fallback"),
            "Use this skill to focus."
        );
        assert_eq!(
            extract_description(None, "# only heading\n", "fallback"),
            "fallback"
        );
    }

    #[test]
    fn truncates_long_descriptions_on_char_boundaries() {
        let long = "ä".repeat(300);
        let cleaned = clean_single_line(&long, 200);
        assert!(cleaned.ends_with("..."));
        assert_eq!(cleaned.chars().count(), 200);
    }
}
