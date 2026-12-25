//! Lossless TOML patcher backed by `toml_edit`.
//!
//! Untouched keys, comments, whitespace, key order, and table layout are preserved
//! by the `toml_edit` document model.

use serde_json::Value as JsonValue;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value as TomlValue};
use uiflow_core::{CoreError, CoreResult, PatchOp};

use super::diff::unified_diff;
use super::format::{parse_key_path, FormatPatcher};

/// TOML configuration engine.
#[derive(Debug, Default, Clone)]
pub struct TomlPatcher;

impl TomlPatcher {
    pub fn new() -> Self {
        Self
    }

    pub fn format_name(&self) -> &'static str {
        "toml"
    }

    /// Apply an ordered list of operations, returning the patched text.
    pub fn apply_ops(&self, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
        apply_ops(current, ops)
    }

    /// Set a single key (dotted or JSON-pointer path) to a JSON value.
    pub fn set_key(&self, current: &str, path: &str, value: &JsonValue) -> CoreResult<String> {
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

impl FormatPatcher for TomlPatcher {
    fn format_name(&self) -> &'static str {
        "toml"
    }

    fn apply_ops(&self, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
        apply_ops(current, ops)
    }
}

fn parse_document(text: &str) -> CoreResult<DocumentMut> {
    text.parse::<DocumentMut>()
        .map_err(|err| CoreError::Validation(format!("invalid TOML: {err}")))
}

fn apply_ops(current: &str, ops: &[PatchOp]) -> CoreResult<String> {
    let mut document = parse_document(current)?;
    for op in ops {
        match op {
            PatchOp::ReplaceFile { content } => document = parse_document(content)?,
            PatchOp::SetKey { path, value } => {
                let segments = parse_key_path(path)?;
                if value.is_null() {
                    return Err(CoreError::Validation(format!(
                        "TOML cannot store null at '{path}'; use RemoveKey instead"
                    )));
                }
                let toml_value = json_to_toml_value(value)?;
                set_at_table(document.as_table_mut(), &segments, toml_value)?;
            }
            PatchOp::RemoveKey { path } => {
                let segments = parse_key_path(path)?;
                remove_at_table(document.as_table_mut(), &segments)?;
            }
        }
    }
    Ok(document.to_string())
}

fn json_to_toml_value(value: &JsonValue) -> CoreResult<TomlValue> {
    match value {
        JsonValue::Null => Err(CoreError::Validation(
            "TOML cannot represent null values".into(),
        )),
        JsonValue::Bool(flag) => Ok(TomlValue::from(*flag)),
        JsonValue::Number(number) => {
            if let Some(integer) = number.as_i64() {
                Ok(TomlValue::from(integer))
            } else if let Some(float) = number.as_f64() {
                if float.is_finite() {
                    Ok(TomlValue::from(float))
                } else {
                    Err(CoreError::Validation("TOML floats must be finite".into()))
                }
            } else {
                Err(CoreError::Validation(format!(
                    "TOML integers must fit in a signed 64-bit integer: {number}"
                )))
            }
        }
        JsonValue::String(text) => Ok(TomlValue::from(text.clone())),
        JsonValue::Array(items) => {
            let mut array = Array::new();
            for item in items {
                array.push(json_to_toml_value(item)?);
            }
            Ok(TomlValue::from(array))
        }
        JsonValue::Object(map) => {
            let mut table = InlineTable::new();
            for (key, item) in map {
                table.insert(key.as_str(), json_to_toml_value(item)?);
            }
            Ok(TomlValue::from(table))
        }
    }
}

fn set_at_table(table: &mut Table, segments: &[String], value: TomlValue) -> CoreResult<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(CoreError::Validation("patch path must not be empty".into()));
    };
    if rest.is_empty() {
        let mut new_item = Item::Value(value);
        if let Some(existing) = table.get(first) {
            if let (Some(old_value), Some(new_value)) =
                (existing.as_value(), new_item.as_value_mut())
            {
                // Keep the original spacing and trailing comment around the value.
                *new_value.decor_mut() = old_value.decor().clone();
            }
        }
        table.insert(first, new_item);
        return Ok(());
    }
    let entry = table.entry(first).or_insert(Item::None);
    if entry.is_none() {
        *entry = Item::Table(Table::new());
    }
    match entry {
        Item::Table(child) => set_at_table(child, rest, value),
        Item::Value(TomlValue::InlineTable(inline)) => set_in_inline_table(inline, rest, value),
        _ => Err(CoreError::Validation(format!(
            "TOML path segment '{first}' is not a table or inline table"
        ))),
    }
}

fn set_in_inline_table(
    table: &mut InlineTable,
    segments: &[String],
    value: TomlValue,
) -> CoreResult<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(CoreError::Validation("patch path must not be empty".into()));
    };
    if rest.is_empty() {
        table.insert(first.as_str(), value);
        return Ok(());
    }
    if table.get(first).is_none() {
        table.insert(first.as_str(), TomlValue::InlineTable(InlineTable::new()));
    }
    match table.get_mut(first) {
        Some(TomlValue::InlineTable(child)) => set_in_inline_table(child, rest, value),
        Some(_) => Err(CoreError::Validation(format!(
            "TOML path segment '{first}' is not an inline table"
        ))),
        None => Err(CoreError::Internal(
            "failed to create inline table path".into(),
        )),
    }
}

fn remove_at_table(table: &mut Table, segments: &[String]) -> CoreResult<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(CoreError::Validation("patch path must not be empty".into()));
    };
    if rest.is_empty() {
        table.remove(first);
        return Ok(());
    }
    let Some(entry) = table.get_mut(first) else {
        return Ok(());
    };
    match entry {
        Item::Table(child) => remove_at_table(child, rest),
        Item::Value(TomlValue::InlineTable(inline)) => remove_in_inline_table(inline, rest),
        _ => Err(CoreError::Validation(format!(
            "TOML path segment '{first}' is not a table or inline table"
        ))),
    }
}

fn remove_in_inline_table(table: &mut InlineTable, segments: &[String]) -> CoreResult<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(CoreError::Validation("patch path must not be empty".into()));
    };
    if rest.is_empty() {
        table.remove(first);
        return Ok(());
    }
    match table.get_mut(first) {
        Some(TomlValue::InlineTable(child)) => remove_in_inline_table(child, rest),
        Some(_) => Err(CoreError::Validation(format!(
            "TOML path segment '{first}' is not an inline table"
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> &'static str {
        r#"# FormaDeck TOML fixture
[editor]
tabSize = 2        # keep this alignment
fontFamily = "JetBrains Mono"

[terminal]
font = "Mono"
opacity = 0.95
inline = { cursor = "bar", blink = true }
"#
    }

    #[test]
    fn set_existing_key_preserves_comments_and_layout() {
        let out = TomlPatcher
            .set_key(sample(), "editor.tabSize", &json!(4))
            .expect("set tabSize");
        assert!(out.contains("# FormaDeck TOML fixture"));
        assert!(out.contains("tabSize = 4"));
        assert!(out.contains("# keep this alignment"));
        assert!(out.contains("fontFamily = \"JetBrains Mono\""));
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert_eq!(parsed["editor"]["tabSize"].as_integer(), Some(4));
    }

    #[test]
    fn adding_new_key_to_existing_table_is_lossless() {
        let before = sample();
        let out = TomlPatcher
            .set_key(before, "terminal.opacity", &json!(0.9))
            .expect("update opacity");
        assert!(out.contains("[terminal]"));
        assert!(out.contains("opacity = 0.9"));
        assert!(out.contains("# FormaDeck TOML fixture"));

        let out = TomlPatcher
            .set_key(sample(), "editor.fontSize", &json!(13))
            .expect("add fontSize");
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert_eq!(parsed["editor"]["fontSize"].as_integer(), Some(13));
        assert_eq!(parsed["terminal"]["font"].as_str(), Some("Mono"));
    }

    #[test]
    fn creates_nested_tables_for_missing_paths() {
        let out = TomlPatcher
            .set_key(sample(), "theme.colors.accent", &json!("#58a6ff"))
            .expect("nested set");
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert_eq!(
            parsed["theme"]["colors"]["accent"].as_str(),
            Some("#58a6ff")
        );
        assert!(out.contains("[theme.colors]"));
    }

    #[test]
    fn supports_inline_tables_arrays_and_json_pointer_paths() {
        let out = TomlPatcher
            .set_key(sample(), "terminal.inline.blink", &json!(false))
            .expect("inline set");
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert_eq!(parsed["terminal"]["inline"]["blink"].as_bool(), Some(false));

        let out = TomlPatcher
            .set_key(sample(), "/editor/fontSize", &json!(15))
            .expect("pointer set");
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert_eq!(parsed["editor"]["fontSize"].as_integer(), Some(15));

        let out = TomlPatcher
            .set_key(sample(), "array", &json!([1, "two", true]))
            .expect("array");
        let reparsed: DocumentMut = out.parse().expect("valid TOML");
        let array = reparsed["array"].as_array().expect("array item");
        assert_eq!(array.len(), 3);
    }

    #[test]
    fn removes_keys_and_is_idempotent() {
        let out = TomlPatcher
            .remove_key(sample(), "terminal.opacity")
            .expect("remove");
        assert!(!out.contains("opacity"));
        assert!(out.contains("# keep this alignment"));
        let parsed: DocumentMut = out.parse().expect("valid TOML");
        assert!(parsed["terminal"].get("opacity").is_none());

        let missing = TomlPatcher
            .remove_key(sample(), "does.not.exist")
            .expect("missing noop");
        let parsed: DocumentMut = sample().parse().expect("valid TOML");
        let same: DocumentMut = missing.parse().expect("valid TOML");
        assert_eq!(parsed.to_string(), same.to_string());
    }

    #[test]
    fn rejects_invalid_toml_and_null_values() {
        assert!(TomlPatcher.set_key("not = [valid", "a", &json!(1)).is_err());
        assert!(TomlPatcher.set_key("a = 1\n", "b", &json!(null)).is_err());
        assert!(TomlPatcher.set_key("a = 1\n", "a.b", &json!(1)).is_err());
    }

    #[test]
    fn replace_file_op_and_preview_work() {
        let out = TomlPatcher
            .apply_ops(
                "a = 1\n",
                &[
                    PatchOp::SetKey {
                        path: "b".into(),
                        value: json!(2),
                    },
                    PatchOp::ReplaceFile {
                        content: "fresh = true\n".into(),
                    },
                ],
            )
            .expect("replace");
        assert_eq!(out, "fresh = true\n");

        let diff = TomlPatcher
            .preview_diff(
                "config.toml",
                "a = 1\n",
                &[PatchOp::SetKey {
                    path: "a".into(),
                    value: json!(2),
                }],
            )
            .expect("preview");
        assert!(diff.contains("-a = 1"));
        assert!(diff.contains("+a = 2"));
    }
}
