use uiflow_core::{Event, WorkflowAction, WorkflowManifest};

/// Stub rule evaluator to be expanded by Agent A (`wave1/agent-a-engine`).
#[derive(Debug, Default)]
pub struct RuleEngine;

impl RuleEngine {
    pub fn new() -> Self {
        Self
    }

    pub fn match_event(&self, _manifest: &WorkflowManifest, _event: &Event) -> Vec<WorkflowAction> {
        Vec::new()
    }
}
