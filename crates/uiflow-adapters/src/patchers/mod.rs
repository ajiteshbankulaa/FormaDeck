//! Format-preserving config patchers (JSONC, TOML).
//! Owned by Agent B (`wave1/agent-b-terminals-editors`). Do NOT modify `src/lib.rs`.

use uiflow_core::ConfigPatcher;

pub fn register() -> Vec<Box<dyn ConfigPatcher>> {
    Vec::new()
}
