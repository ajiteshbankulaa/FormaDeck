//! Editor adapters (VS Code, Cursor, Windsurf, Antigravity, Zed, Neovim).

use std::sync::Arc;

use uiflow_core::TargetAdapter;

pub mod neovim;
pub mod vscode_family;
pub mod zed;

pub use neovim::NeovimAdapter;
pub use vscode_family::{VSCodeBrand, VSCodeFamilyAdapter};
pub use zed::ZedAdapter;

/// Register every editor `TargetAdapter` using paths from the current
/// environment. Registration performs no filesystem writes.
pub fn register() -> Vec<Arc<dyn TargetAdapter>> {
    vec![
        Arc::new(VSCodeFamilyAdapter::from_env(VSCodeBrand::VsCode)),
        Arc::new(VSCodeFamilyAdapter::from_env(VSCodeBrand::Cursor)),
        Arc::new(VSCodeFamilyAdapter::from_env(VSCodeBrand::Windsurf)),
        Arc::new(VSCodeFamilyAdapter::from_env(VSCodeBrand::Antigravity)),
        Arc::new(ZedAdapter::from_env()),
        Arc::new(NeovimAdapter::from_env()),
    ]
}
