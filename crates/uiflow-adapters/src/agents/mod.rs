//! Coding agent adapters for FormaDeck (Claude Code, OpenCode, Codex CLI,
//! Gemini CLI, and Freebuff). Owned by Agent C (`feat/w1-adapters-agents`).
//!
//! Each adapter implements [`uiflow_core::TargetAdapter`], applies `L1_THEME`
//! changes without destroying existing user configuration, and wires lifecycle
//! hooks that post to the local FormaDeck control plane at
//! `http://127.0.0.1:17777/v1/event` using the bearer token stored in
//! `~/.uiflow/state/token`.
//!
//! Do NOT modify `src/lib.rs`: it is pre-wired to call [`register`].

use std::sync::Arc;

use uiflow_core::TargetAdapter;

mod common;
pub mod claude_code;
pub mod codex;
pub mod freebuff;
pub mod gemini;
mod jsonc;
pub mod opencode;
mod png;

pub use claude_code::ClaudeCodeAdapter;
pub use codex::CodexAdapter;
pub use common::{
    hook_command, managed_theme_label, EVENT_ENDPOINT, MANAGED_THEME_PREFIX, STATUSLINE_SCRIPT_REL,
    TOKEN_PATH_TILDE,
};
pub use freebuff::FreebuffAdapter;
pub use gemini::GeminiAdapter;
pub use opencode::OpenCodeAdapter;

/// Return all five coding-agent adapters wired to the current user's home directory.
pub fn register() -> Vec<Arc<dyn TargetAdapter>> {
    vec![
        Arc::new(ClaudeCodeAdapter::new()),
        Arc::new(OpenCodeAdapter::new()),
        Arc::new(CodexAdapter::new()),
        Arc::new(GeminiAdapter::new()),
        Arc::new(FreebuffAdapter::new()),
    ]
}
