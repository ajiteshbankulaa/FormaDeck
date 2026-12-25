//! Declarative `workflow.v1.json` mode switcher and event->action rule engine.
//!
//! * [`loader`] parses and strictly validates workflow manifests.
//! * [`interpolate`] implements safe `{{event.*}}` template interpolation.
//! * [`condition`] implements the safe `when` predicate language.
//! * [`mode`] implements the workspace mode state machine.

pub mod condition;
pub mod interpolate;
pub mod loader;
pub mod mode;

pub use condition::{evaluate_when, Condition};
pub use interpolate::{interpolate_template, validate_template};
pub use loader::{load_workflow, load_workflow_dir, parse_workflow, validate_workflow};
pub use mode::{ModeMachine, ModeTransition};

/// Simple glob matcher supporting `*` (any sequence) and `?` (one character).
pub(crate) fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if !pattern.contains(['*', '?']) {
        return pattern == text;
    }
    let pattern_chars: Vec<char> = pattern.chars().collect();
    let text_chars: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_match_ti = 0usize;
    while ti < text_chars.len() {
        if pi < pattern_chars.len()
            && (pattern_chars[pi] == '?' || pattern_chars[pi] == text_chars[ti])
        {
            pi += 1;
            ti += 1;
        } else if pi < pattern_chars.len() && pattern_chars[pi] == '*' {
            star = Some(pi);
            pi += 1;
            star_match_ti = ti;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            star_match_ti += 1;
            ti = star_match_ti;
        } else {
            return false;
        }
    }
    while pi < pattern_chars.len() && pattern_chars[pi] == '*' {
        pi += 1;
    }
    pi == pattern_chars.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching_handles_prefix_suffix_and_question_mark() {
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("build.*", "build.failed"));
        assert!(wildcard_match("build.*", "build.succeeded"));
        assert!(!wildcard_match("build.*", "test.failed"));
        assert!(wildcard_match("build.fail?d", "build.failed"));
        assert!(wildcard_match("*.failed", "build.failed"));
        assert!(wildcard_match("build.failed", "build.failed"));
        assert!(!wildcard_match("build.failed", "build.passed"));
    }
}
