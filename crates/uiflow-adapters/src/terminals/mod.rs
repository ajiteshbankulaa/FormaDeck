//! Terminal adapters (Ghostty, WezTerm, Kitty, Alacritty, Windows Terminal, iTerm2).
//! Owned by Agent B (`feat/w1-adapters-term-ed`). Do NOT modify `src/lib.rs`.

use std::sync::Arc;

use uiflow_core::TargetAdapter;

pub mod alacritty;
pub mod ghostty;
pub mod iterm2;
pub mod kitty;
pub mod patchkit;
pub mod wezterm;
pub mod windows_terminal;

pub use alacritty::AlacrittyAdapter;
pub use ghostty::GhosttyAdapter;
pub use iterm2::Iterm2Adapter;
pub use kitty::KittyAdapter;
pub use wezterm::WezTermAdapter;
pub use windows_terminal::WindowsTerminalAdapter;

/// Register every terminal `TargetAdapter` using paths from the current
/// environment. Registration performs no filesystem writes.
pub fn register() -> Vec<Arc<dyn TargetAdapter>> {
    vec![
        Arc::new(GhosttyAdapter::from_env()),
        Arc::new(WezTermAdapter::from_env()),
        Arc::new(KittyAdapter::from_env()),
        Arc::new(AlacrittyAdapter::from_env()),
        Arc::new(WindowsTerminalAdapter::from_env()),
        Arc::new(Iterm2Adapter::from_env()),
    ]
}
