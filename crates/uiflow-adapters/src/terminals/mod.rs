//! Terminal adapters (WezTerm, Alacritty, Kitty, Ghostty, Windows Terminal, PTY).
//! Owned by Agent B (`wave1/agent-b-terminals-editors`). Do NOT modify `src/lib.rs`.

use std::sync::Arc;

use uiflow_core::TargetAdapter;

pub fn register() -> Vec<Arc<dyn TargetAdapter>> {
    Vec::new()
}
