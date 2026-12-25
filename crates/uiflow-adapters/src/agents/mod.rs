//! Coding agent adapters, event sources, and skill compilers (Claude Code, Codex, Gemini CLI, etc.).
//! Owned by Agent C (`wave1/agent-c-agents`). Do NOT modify `src/lib.rs`.

use std::sync::Arc;

use uiflow_core::TargetAdapter;

pub fn register() -> Vec<Arc<dyn TargetAdapter>> {
    Vec::new()
}
