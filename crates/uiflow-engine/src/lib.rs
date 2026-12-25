//! FormaDeck Engine (`uiflow-engine`) — owned by Agent A in Wave 1.
//!
//! Hosts workspace mode state transitions, event->action rule evaluation,
//! and cooldown/execution orchestration over `uiflow-core` contracts.

pub mod rules;
pub mod runner;
pub mod state;

pub use rules::RuleEngine;
pub use runner::WorkflowRunner;
pub use state::WorkspaceState;
