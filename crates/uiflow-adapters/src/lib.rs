//! FormaDeck Adapters (`uiflow-adapters`).
//!
//! IMPORTANT — PRE-WIRED FOR ZERO MERGE CONFLICTS:
//! - Agent B owns `src/terminals/**`, `src/editors/**`, and `src/patchers/**`.
//! - Agent C owns `src/agents/**`.
//! - NEITHER Agent B nor Agent C may edit `src/lib.rs` during Wave 1.

use std::sync::Arc;

use uiflow_core::TargetAdapter;

pub mod agents;
pub mod editors;
pub mod patchers;
pub mod terminals;

/// Aggregated target adapters assembled from each isolated submodule.
#[derive(Default)]
pub struct AdapterBundle {
    pub terminals: Vec<Arc<dyn TargetAdapter>>,
    pub editors: Vec<Arc<dyn TargetAdapter>>,
    pub agents: Vec<Arc<dyn TargetAdapter>>,
}

impl AdapterBundle {
    /// Collect all adapters registered by `terminals`, `editors`, and `agents`.
    pub fn discover_all() -> Self {
        Self {
            terminals: terminals::register(),
            editors: editors::register(),
            agents: agents::register(),
        }
    }

    pub fn total_count(&self) -> usize {
        self.terminals.len() + self.editors.len() + self.agents.len()
    }
}
