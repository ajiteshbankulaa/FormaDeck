//! FormaDeck Adapters (`uiflow-adapters`).
//!
//! Aggregates target adapters for terminals, editors, patchers, and coding agents.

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
