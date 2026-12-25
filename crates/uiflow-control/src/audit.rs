use std::sync::Arc;

use uiflow_core::{AuditSink, InMemoryAuditSink};

/// Wrapper around an [`AuditSink`] to be expanded by Agent E (`wave1/agent-e-control`).
#[derive(Clone)]
pub struct AuditService {
    pub sink: Arc<dyn AuditSink>,
}

impl Default for AuditService {
    fn default() -> Self {
        Self {
            sink: Arc::new(InMemoryAuditSink::new()),
        }
    }
}

impl AuditService {
    pub fn new(sink: Arc<dyn AuditSink>) -> Self {
        Self { sink }
    }
}
