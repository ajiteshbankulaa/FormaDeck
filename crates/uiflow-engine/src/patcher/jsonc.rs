//! Format-preserving JSONC patcher using surgical byte-range edits.
//!
//! The document is parsed with `jsonc-parser` to obtain exact byte ranges for object
//! properties and values. Every operation then replaces, inserts, or removes only the
//! affected byte range in the original text, leaving comments, whitespace, key order,
//! and trailing commas untouched.

use jsonc_parser::ast::{Object, Value as JsoncValue};
use jsonc_parser::common::Ranged;
use jsonc_parser::{parse_to_ast, CollectOptions, ParseOptions};
use serde_json::Value;
use uiflow_core::{CoreError, CoreResult, PatchOp};

use super::diff::unified_diff;
use super::format::{parse_key_path, FormatPatcher};

/// JSONC (JSON with comments and trailing commas) configuration engine.
#[derive(Debug, Default, Clone)]
pub struct JsoncPatcher;

impl JsoncPatcher {
    pub fn new() -> Self {
        Self
    }

    pub fn format_name(&self) -> &'static str {
        "jsonc"
    }

    /// Apply an ordered list of operations, returning the patched text.
    pub fn apply_ops(&self, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
        apply_ops(current, ops)
    }

    /// Set a single key (dotted or JSON-pointer path) to a JSON value.
    pub fn set_key(&self, current: &str, path: &str, value: &Value) -> CoreResult<String> {
        apply_ops(
            current,
            &[PatchOp::SetKey {
                path: path.to_string(),
                value: value.clone(),
            }],
        )
    }

    /// Remove a single key. Removing a missing key is a no-op.
    pub fn remove_key(&self, current: &str, path: &str) -> CoreResult<String> {
        apply_ops(
            current,
            &[PatchOp::RemoveKey {
                path: path.to_string(),
            }],
        )
    }

    /// Render a unified diff preview for the operations against `current`.
    pub fn preview_diff(
        &self,
        path_label: &str,
        current: &str,
        ops: &[PatchOp],
    ) -> CoreResult<String> {
        let after = apply_ops(current, ops)?;
        Ok(unified_diff(path_label, current, &after))
    }
}

impl FormatPatcher for JsoncPatcher {
    fn format_name(&self) -> &'static str {
        "jsonc"
    }

    fn apply_ops(&self, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
        apply_ops(current, ops)
    }
}

fn apply_ops(current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    let mut text = current.to_string();
    for op in ops {
        text = match op {
            PatchOp::ReplaceFile { content } => content.clone(),
            PatchOp::SetKey { path, value } => set_key(&text, path, value)?,
            PatchOp::RemoveKey { path } => remove_key(&text, path)?,
        };
    }
    Ok(text)
}

fn parse_root(text: &str) -> CoreResult<Option<JsoncValue<'_>>> {
    parse_to_ast(text, &CollectOptions::default(), &ParseOptions::default())
        .map(|result| result.value)
        .map_err(|err| CoreError::Validation(format!("invalid JSONC: {err}")))
}

fn verify_parse(text: &str) -> CoreResult<()> {
    parse_to_ast(text, &CollectOptions::default(), &ParseOptions::default())
        .map(|_| ())
        .map_err(|err| CoreError::Internal(format!("JSONC edit produced invalid document: {err}")))
}

fn set_key(text: &str, path: &str, value: &Value) -> CoreResult<String> {
    let segments = parse_key_path(path)?;
    if text.trim().is_empty() {
        let root = build_nested(&segments, value);
        let mut out = serde_json::to_string_pretty(&root)?;
        out.push('\n');
        return Ok(out);
    }
    let root = parse_root(text)?
        .ok_or_else(|| CoreError::Validation("JSONC document has no root value".into()))?;
    let root_obj = match &root {
        JsoncValue::Object(object) => object,
        _ => {
            return Err(CoreError::Validation(
                "JSONC root must be an object to apply key patches".into(),
            ))
        }
    };
    set_in_object(text, root_obj, &segments, value)
}

fn set_in_object(
    text: &str,
    root: &Object<'_>,
    segments: &[String],
    value: &Value,
) -> CoreResult<String> {
    let mut current = root;
    let (leaf_segments, parents) = match segments.split_last() {
        Some(parts) => parts,
        None => return Err(CoreError::Validation("patch path must not be empty".into())),
    };
    for (idx, segment) in parents.iter().enumerate() {
        let remaining_flat = segments[idx..].join(".");
        match current.get(segment) {
            Some(prop) => match &prop.value {
                JsoncValue::Object(child) => current = child,
                _ => {
                    // Flat dotted keys (for example VS Code's `"editor.tabSize": 2`)
                    // take priority over recreating a conflicting scalar parent.
                    if remaining_flat != *segment {
                        if let Some(flat) = current.get(&remaining_flat) {
                            let range = flat.value.range();
                            return replace_value_at(text, range.start, range.end, value);
                        }
                    }
                    return Err(CoreError::Validation(format!(
                        "JSONC path segment '{}' is not an object",
                        segments[..=idx].join(".")
                    )));
                }
            },
            None => {
                // If no nested object exists but a flat dotted key does, update that key
                // in place instead of inserting a duplicate nested object.
                if let Some(flat) = current.get(&remaining_flat) {
                    let range = flat.value.range();
                    return replace_value_at(text, range.start, range.end, value);
                }
                let nested = build_nested(&segments[idx + 1..], value);
                return insert_property(text, current, segment, &nested);
            }
        }
    }

    if let Some(prop) = current.get(leaf_segments) {
        let range = prop.value.range();
        return replace_value_at(text, range.start, range.end, value);
    }

    insert_property(text, current, leaf_segments, value)
}

fn replace_value_at(text: &str, start: usize, end: usize, value: &Value) -> CoreResult<String> {
    let serialized = serde_json::to_string(value)?;
    if text.get(start..end) == Some(serialized.as_str()) {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len() + serialized.len());
    out.push_str(&text[..start]);
    out.push_str(&serialized);
    out.push_str(&text[end..]);
    verify_parse(&out)?;
    Ok(out)
}

fn build_nested(segments: &[String], leaf: &Value) -> Value {
    let mut current = leaf.clone();
    for segment in segments.iter().rev() {
        let mut map = serde_json::Map::new();
        map.insert(segment.clone(), current);
        current = Value::Object(map);
    }
    current
}

fn insert_property(
    text: &str,
    object: &Object<'_>,
    key: &str,
    value: &Value,
) -> CoreResult<String> {
    let object_span = object.range;
    let slice = text
        .get(object_span.start..object_span.end)
        .ok_or_else(|| CoreError::Internal("JSONC object range is out of bounds".into()))?;
    if !slice.starts_with('{') {
        return Err(CoreError::Internal(
            "JSONC object range does not start with '{'".into(),
        ));
    }
    let close_rel = slice
        .rfind('}')
        .ok_or_else(|| CoreError::Internal("JSONC object range has no closing brace".into()))?;
    let open_idx = object_span.start;
    let close_idx = object_span.start + close_rel;
    let key_json = serde_json::to_string(key)?;
    let value_json = serde_json::to_string(value)?;
    let multiline = text[open_idx..close_idx].contains('\n');

    let Some(last_prop) = object.properties.last() else {
        // Empty object: replace whitespace-only contents with the new property, or
        // insert before the closing brace when comments are present.
        let inner = &text[open_idx + 1..close_idx];
        let key_value = format!("{key_json}: {value_json}");
        if inner.trim().is_empty() {
            let replacement = if multiline {
                let object_indent = line_indent(text, open_idx);
                let prop_indent = format!("{object_indent}  ");
                format!("\n{prop_indent}{key_value}\n{object_indent}")
            } else {
                format!(" {key_value} ")
            };
            let mut out = String::with_capacity(text.len() + replacement.len());
            out.push_str(&text[..open_idx + 1]);
            out.push_str(&replacement);
            out.push_str(&text[close_idx..]);
            verify_parse(&out)?;
            return Ok(out);
        }
        let insertion = if multiline {
            let object_indent = line_indent(text, open_idx);
            format!("\n{object_indent}  {key_value}")
        } else {
            format!(" {key_value} ")
        };
        let mut out = String::with_capacity(text.len() + insertion.len());
        out.push_str(&text[..close_idx]);
        out.push_str(&insertion);
        out.push_str(&text[close_idx..]);
        verify_parse(&out)?;
        return Ok(out);
    };

    let trailing_comma = matches!(
        next_significant_char(text, last_prop.range.end, close_idx),
        Some((_, b','))
    );
    let indent = if multiline {
        property_indent(text, last_prop.range.start, open_idx)
    } else {
        String::new()
    };

    let (insert_at, insertion) = if trailing_comma {
        let closing_line_start = text[..close_idx]
            .rfind('\n')
            .map(|idx| idx + 1)
            .unwrap_or(0);
        let close_on_own_line = closing_line_start <= close_idx
            && text[closing_line_start..close_idx]
                .chars()
                .all(|c| c == ' ' || c == '\t');
        if multiline && close_on_own_line {
            (
                closing_line_start,
                format!("{indent}{key_json}: {value_json},\n"),
            )
        } else {
            let needs_space = !text[..close_idx]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
            let prefix = if needs_space { " " } else { "" };
            (close_idx, format!("{prefix}{key_json}: {value_json}, "))
        }
    } else if multiline {
        (
            last_prop.range.end,
            format!(",\n{indent}{key_json}: {value_json}"),
        )
    } else {
        (last_prop.range.end, format!(", {key_json}: {value_json}"))
    };

    let mut out = String::with_capacity(text.len() + insertion.len());
    out.push_str(&text[..insert_at]);
    out.push_str(&insertion);
    out.push_str(&text[insert_at..]);
    verify_parse(&out)?;
    Ok(out)
}

fn remove_key(text: &str, path: &str) -> CoreResult<String> {
    let segments = parse_key_path(path)?;
    if text.trim().is_empty() {
        return Ok(text.to_string());
    }
    let root = parse_root(text)?
        .ok_or_else(|| CoreError::Validation("JSONC document has no root value".into()))?;
    let root_obj = match &root {
        JsoncValue::Object(object) => object,
        _ => {
            return Err(CoreError::Validation(
                "JSONC root must be an object to apply key patches".into(),
            ))
        }
    };
    let mut current = root_obj;
    let (leaf, parents) = match segments.split_last() {
        Some(parts) => parts,
        None => return Err(CoreError::Validation("patch path must not be empty".into())),
    };
    for (idx, segment) in parents.iter().enumerate() {
        let remaining_flat = segments[idx..].join(".");
        match current.get(segment) {
            Some(prop) => match &prop.value {
                JsoncValue::Object(child) => current = child,
                _ => {
                    if remaining_flat != *segment {
                        if let Some(index) = current
                            .properties
                            .iter()
                            .position(|prop| prop.name.as_str() == remaining_flat)
                        {
                            return remove_property(text, current, index);
                        }
                    }
                    return Err(CoreError::Validation(format!(
                        "JSONC path segment '{}' is not an object",
                        segments[..=idx].join(".")
                    )));
                }
            },
            None => {
                if remaining_flat != *segment {
                    if let Some(index) = current
                        .properties
                        .iter()
                        .position(|prop| prop.name.as_str() == remaining_flat)
                    {
                        return remove_property(text, current, index);
                    }
                }
                return Ok(text.to_string());
            }
        }
    }
    let Some(index) = current
        .properties
        .iter()
        .position(|prop| prop.name.as_str() == leaf)
    else {
        return Ok(text.to_string());
    };
    remove_property(text, current, index)
}

fn remove_property(text: &str, current: &Object<'_>, index: usize) -> CoreResult<String> {
    let prop = &current.properties[index];
    let prev = index.checked_sub(1).and_then(|i| current.properties.get(i));
    let object_span = current.range;
    let slice = text
        .get(object_span.start..object_span.end)
        .ok_or_else(|| CoreError::Internal("JSONC object range is out of bounds".into()))?;
    // Locate the closing brace of this object in the original text.
    let close_idx = object_span.start
        + slice
            .rfind('}')
            .ok_or_else(|| CoreError::Internal("JSONC object range has no closing brace".into()))?;
    let next_boundary = current
        .properties
        .get(index + 1)
        .map(|next| next.range.start)
        .unwrap_or(close_idx);
    let trailing_comma_pos = match next_significant_char(text, prop.range.end, next_boundary) {
        Some((pos, b',')) => Some(pos),
        _ => None,
    };

    // Work out whether the property occupies its own line and can be removed with its
    // line terminator (and its trailing comma, if that comma is on the same line).
    let line_start = text[..prop.range.start]
        .rfind('\n')
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let before = &text[line_start..prop.range.start];
    let tail = &text[prop.range.end..next_boundary];
    let mut cursor = tail
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let mut consumed_trailing_comma = false;
    if trailing_comma_pos.is_some() && tail[cursor..].starts_with(',') {
        consumed_trailing_comma = true;
        cursor += 1;
        cursor += tail[cursor..]
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
    }
    let rest_is_line_end = tail[cursor..].is_empty()
        || tail[cursor..].starts_with('\n')
        || tail[cursor..].starts_with("\r\n");
    let own_line = before.chars().all(|c| c == ' ' || c == '\t') && rest_is_line_end;

    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    if own_line {
        let del_start = line_start;
        let mut del_end = prop.range.end + cursor;
        if text[del_end..].starts_with("\r\n") {
            del_end += 2;
        } else if text[del_end..].starts_with('\n') {
            del_end += 1;
        }
        edits.push((del_start, del_end, String::new()));
    } else {
        edits.push((prop.range.start, prop.range.end, String::new()));
    }

    if let Some(pos) = trailing_comma_pos {
        let removed_by_line_cleanup = own_line && consumed_trailing_comma;
        if !removed_by_line_cleanup {
            edits.push((pos, pos + 1, String::new()));
        }
    } else if let Some(prev) = prev {
        if let Some((comma_pos, b',')) =
            next_significant_char(text, prev.range.end, prop.range.start)
        {
            edits.push((comma_pos, comma_pos + 1, String::new()));
        }
    }

    let out = apply_edits(text, edits)?;
    verify_parse(&out)?;
    Ok(out)
}

fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> CoreResult<String> {
    edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for pair in edits.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(CoreError::Internal(
                "overlapping JSONC byte-range edits".into(),
            ));
        }
    }
    let mut out = text.to_string();
    for (start, end, replacement) in edits.into_iter().rev() {
        if start > end || end > out.len() {
            return Err(CoreError::Internal(
                "JSONC byte-range edit is out of bounds".into(),
            ));
        }
        out.replace_range(start..end, &replacement);
    }
    Ok(out)
}

fn line_indent(text: &str, offset: usize) -> String {
    let line_start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    text[line_start..offset]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

fn property_indent(text: &str, prop_start: usize, object_start: usize) -> String {
    let line_start = text[..prop_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let prefix = &text[line_start..prop_start];
    if prefix.chars().all(|c| c == ' ' || c == '\t') {
        prefix.to_string()
    } else {
        format!("{}  ", line_indent(text, object_start))
    }
}

/// Scan forward from `from` to `to`, skipping whitespace and `//` / `/* */` comments,
/// and return the first significant byte and its offset.
fn next_significant_char(text: &str, from: usize, to: usize) -> Option<(usize, u8)> {
    let bytes = text.as_bytes();
    let to = to.min(bytes.len());
    let mut pos = from;
    while pos < to {
        let byte = bytes[pos];
        if byte.is_ascii_whitespace() {
            pos += 1;
            continue;
        }
        if byte == b'/' && pos + 1 < to {
            if bytes[pos + 1] == b'/' {
                pos += 2;
                while pos < to && bytes[pos] != b'\n' {
                    pos += 1;
                }
                continue;
            }
            if bytes[pos + 1] == b'*' {
                pos += 2;
                while pos + 1 < to && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                    pos += 1;
                }
                pos = (pos + 2).min(to);
                continue;
            }
        }
        return Some((pos, byte));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uiflow_core::PatchOp;

    fn sample() -> &'static str {
        r#"{
  // user theme selection
  "theme": "old-theme", // keep this note
  "editor": {
    "tabSize": 2,
    "fontFamily": "JetBrains Mono",
  },
  "enabled": true
}
"#
    }

    #[test]
    fn set_existing_key_is_surgical_and_preserves_comments() {
        let out = JsoncPatcher
            .set_key(sample(), "theme", &json!("obsidian-slate"))
            .expect("set theme");
        assert!(out.contains("// user theme selection"));
        assert!(out.contains("\"theme\": \"obsidian-slate\", // keep this note"));
        assert!(out.contains("\"tabSize\": 2,"));
        assert!(out.ends_with("\"enabled\": true\n}\n"));
        verify_parse(&out).expect("valid JSONC");
    }

    #[test]
    fn set_existing_key_is_idempotent() {
        let once = JsoncPatcher
            .set_key(sample(), "editor.tabSize", &json!(4))
            .expect("set");
        let twice = JsoncPatcher
            .set_key(&once, "editor.tabSize", &json!(4))
            .expect("set again");
        assert_eq!(once, twice);
    }

    #[test]
    fn adds_new_keys_inside_existing_objects_with_trailing_commas() {
        let out = JsoncPatcher
            .set_key(sample(), "editor.fontSize", &json!(13))
            .expect("add key");
        assert!(out.contains(
            "\"tabSize\": 2,\n    \"fontFamily\": \"JetBrains Mono\",\n    \"fontSize\": 13,"
        ));
        verify_parse(&out).expect("valid JSONC");
        assert!(out.contains("// user theme selection"));
    }

    #[test]
    fn creates_missing_intermediate_objects_and_top_level_keys() {
        let out = JsoncPatcher
            .set_key(sample(), "terminal.cursor.blink", &json!(false))
            .expect("nested add");
        assert!(out.contains("\"terminal\": {\"cursor\":{\"blink\":false}}"));
        verify_parse(&out).expect("valid JSONC");

        let out = JsoncPatcher
            .set_key(sample(), "enabled", &json!(false))
            .expect("replace last key without comma");
        assert!(out.contains("\"enabled\": false"));
        verify_parse(&out).expect("valid JSONC");
    }

    #[test]
    fn updates_and_removes_existing_flat_dotted_keys_surgically() {
        let flat = "{\n  // user setting\n  \"editor.tabSize\": 2,\n  \"theme\": \"old\"\n}\n";
        let updated = JsoncPatcher
            .set_key(flat, "editor.tabSize", &json!(4))
            .expect("flat update");
        assert!(updated.contains("// user setting"));
        assert!(updated.contains("\"editor.tabSize\": 4,"));
        assert!(!updated.contains("\"editor\": {"));
        assert!(updated.contains("\"theme\": \"old\""));
        verify_parse(&updated).expect("valid JSONC");

        let removed = JsoncPatcher
            .remove_key(flat, "editor.tabSize")
            .expect("flat remove");
        assert!(removed.contains("// user setting"));
        assert!(!removed.contains("editor.tabSize"));
        assert!(removed.contains("\"theme\": \"old\""));
        verify_parse(&removed).expect("valid JSONC");
    }

    #[test]
    fn single_line_object_inserts_cleanly() {
        let out = JsoncPatcher
            .set_key("{\"a\": 1}", "b", &json!(2))
            .expect("single line insert");
        assert_eq!(out, "{\"a\": 1, \"b\": 2}");
        let out = JsoncPatcher
            .set_key("{\"a\": 1, }", "b", &json!(2))
            .expect("single line trailing comma insert");
        verify_parse(&out).expect("valid JSONC");
        assert!(out.contains("\"b\": 2"));
    }

    #[test]
    fn empty_and_comment_only_objects_are_supported() {
        let out = JsoncPatcher
            .set_key("{\n}\n", "mode", &json!("focus"))
            .expect("empty object");
        assert_eq!(out, "{\n  \"mode\": \"focus\"\n}\n");

        let out = JsoncPatcher
            .set_key("{\n  // keep me\n}\n", "mode", &json!("focus"))
            .expect("comment only object");
        assert!(out.contains("// keep me"));
        verify_parse(&out).expect("valid JSONC");
    }

    #[test]
    fn empty_document_creates_root_object() {
        let out = JsoncPatcher
            .set_key("", "editor.tabSize", &json!(2))
            .expect("empty file");
        verify_parse(&out).expect("valid JSONC");
        let parsed: Value = serde_json::from_str(&out).expect("plain JSON");
        assert_eq!(parsed, json!({"editor": {"tabSize": 2}}));
    }

    #[test]
    fn remove_key_handles_middle_last_and_only_keys() {
        let out = JsoncPatcher
            .remove_key(sample(), "theme")
            .expect("remove first");
        assert!(!out.contains("\"theme\""));
        assert!(out.contains("// user theme selection"));
        assert!(out.contains("\"editor\": {"));
        verify_parse(&out).expect("valid JSONC");

        let out = JsoncPatcher
            .remove_key(sample(), "enabled")
            .expect("remove last");
        assert!(!out.contains("\"enabled\""));
        assert!(out.contains("\"fontFamily\": \"JetBrains Mono\","));
        verify_parse(&out).expect("valid JSONC");

        let out = JsoncPatcher
            .remove_key(sample(), "editor.tabSize")
            .expect("remove nested");
        assert!(!out.contains("\"tabSize\""));
        verify_parse(&out).expect("valid JSONC");

        let only = JsoncPatcher
            .remove_key("{\n  \"only\": 1\n}\n", "only")
            .expect("remove only");
        verify_parse(&only).expect("valid JSONC");
        let parsed: Value = serde_json::from_str(&only).expect("json");
        assert_eq!(parsed, json!({}));
    }

    #[test]
    fn remove_missing_key_is_noop_and_pointer_paths_work() {
        let out = JsoncPatcher
            .remove_key(sample(), "missing.key")
            .expect("noop");
        assert_eq!(out, sample());
        let out = JsoncPatcher
            .set_key(sample(), "/editor/tabSize", &json!(8))
            .expect("pointer path");
        assert!(out.contains("\"tabSize\": 8,"));
    }

    #[test]
    fn supports_replace_file_and_preview_diff() {
        let after = JsoncPatcher
            .apply_ops(
                sample(),
                &[
                    PatchOp::SetKey {
                        path: "editor.tabSize".into(),
                        value: json!(4),
                    },
                    PatchOp::ReplaceFile {
                        content: "{\"fresh\": true}\n".into(),
                    },
                ],
            )
            .expect("replace file op");
        assert_eq!(after, "{\"fresh\": true}\n");

        let diff = JsoncPatcher
            .preview_diff(
                "settings.jsonc",
                sample(),
                &[PatchOp::SetKey {
                    path: "theme".into(),
                    value: json!("new"),
                }],
            )
            .expect("preview");
        assert!(diff.contains("--- a/settings.jsonc"));
        assert!(diff.contains("+  \"theme\": \"new\", // keep this note"));
    }

    #[test]
    fn invalid_jsonc_and_non_object_roots_are_rejected() {
        assert!(JsoncPatcher.set_key("{ invalid", "a", &json!(1)).is_err());
        assert!(JsoncPatcher.set_key("[1, 2]", "a", &json!(1)).is_err());
        assert!(JsoncPatcher.set_key("{\"a\": 1}", "", &json!(1)).is_err());
    }
}
