//! Unified diff previews powered by `similar`.

use similar::TextDiff;

/// Render a unified diff between `before` and `after` with `a/<label>` and `b/<label>`
/// headers. Returns an empty string when both inputs are byte-identical.
pub fn unified_diff(path_label: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let old_label = format!("a/{path_label}");
    let new_label = format!("b/{path_label}");
    TextDiff::from_lines(before, after)
        .unified_diff()
        .context_radius(3)
        .header(&old_label, &new_label)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_inputs_produce_no_diff() {
        assert!(unified_diff("config.toml", "a = 1\n", "a = 1\n").is_empty());
    }

    #[test]
    fn changed_lines_produce_unified_hunks() {
        let diff = unified_diff("settings.json", "{\n  \"a\": 1\n}\n", "{\n  \"a\": 2\n}\n");
        assert!(diff.contains("--- a/settings.json"));
        assert!(diff.contains("+++ b/settings.json"));
        assert!(diff.contains("-  \"a\": 1"));
        assert!(diff.contains("+  \"a\": 2"));
    }
}
