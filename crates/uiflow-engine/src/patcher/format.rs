//! Shared trait for format-preserving configuration engines.

use uiflow_core::{CoreResult, PatchOp};

use super::diff::unified_diff;

/// A configuration format engine that applies core [`PatchOp`]s without destroying
/// untouched formatting or comments.
pub trait FormatPatcher: Send + Sync {
    /// Stable format name, for example `"jsonc"` or `"toml"`.
    fn format_name(&self) -> &'static str;

    /// Apply an ordered list of operations to `current` and return the new text.
    fn apply_ops(&self, current: &str, ops: &[PatchOp]) -> CoreResult<String>;

    /// Apply the operations and render a unified diff preview against `current`.
    fn preview_diff(&self, path_label: &str, current: &str, ops: &[PatchOp]) -> CoreResult<String> {
        let after = self.apply_ops(current, ops)?;
        Ok(unified_diff(path_label, current, &after))
    }
}

/// Split a patch key path into segments.
///
/// Supports dotted paths (`editor.fontSize`) and JSON-pointer-style paths
/// (`/editor/fontSize`). Empty segments are rejected.
pub(crate) fn parse_key_path(path: &str) -> CoreResult<Vec<String>> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(uiflow_core::CoreError::Validation(
            "patch path must not be empty".into(),
        ));
    }
    let segments: Vec<String> = if let Some(rest) = trimmed.strip_prefix('/') {
        rest.split('/').map(str::to_string).collect()
    } else {
        trimmed.split('.').map(|s| s.trim().to_string()).collect()
    };
    if segments.is_empty() || segments.iter().any(String::is_empty) {
        return Err(uiflow_core::CoreError::Validation(format!(
            "invalid patch path '{path}': path segments must not be empty"
        )));
    }
    if segments.len() > 64 {
        return Err(uiflow_core::CoreError::Validation(format!(
            "invalid patch path '{path}': path is too deep"
        )));
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_dotted_and_pointer_paths() {
        assert_eq!(
            parse_key_path("editor.fontSize").expect("dotted"),
            vec!["editor", "fontSize"]
        );
        assert_eq!(
            parse_key_path("/editor/fontSize").expect("pointer"),
            vec!["editor", "fontSize"]
        );
        assert!(parse_key_path("").is_err());
        assert!(parse_key_path("a..b").is_err());
        assert!(parse_key_path("/a//b").is_err());
    }
}
