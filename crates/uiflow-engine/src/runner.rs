use uiflow_core::{CoreResult, Event, WorkflowManifest};

/// Stub async workflow runner to be expanded by Agent A (`wave1/agent-a-engine`).
#[derive(Debug, Default)]
pub struct WorkflowRunner;

impl WorkflowRunner {
    pub fn new() -> Self {
        Self
    }

    pub async fn dispatch(&self, _manifest: &WorkflowManifest, _event: &Event) -> CoreResult<usize> {
        Ok(0)
    }
}
