//! Format-preserving config patchers (JSONC, TOML).

use uiflow_core::ConfigPatcher;

pub fn register() -> Vec<Box<dyn ConfigPatcher>> {
    Vec::new()
}
