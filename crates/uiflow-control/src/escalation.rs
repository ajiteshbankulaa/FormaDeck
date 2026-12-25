use uiflow_core::{
    BoxFuture, CoreError, CoreResult, EscalationRequest, EscalationResponse, EscalationTransport,
};

/// Stub local escalation transport to be expanded by Agent E (`wave1/agent-e-control`).
#[derive(Debug, Default, Clone)]
pub struct LocalEscalationStub;

impl EscalationTransport for LocalEscalationStub {
    fn channel_id(&self) -> &str {
        "local-prompt-stub"
    }

    fn send_escalation(
        &self,
        _request: &EscalationRequest,
    ) -> BoxFuture<'_, CoreResult<EscalationResponse>> {
        Box::pin(async {
            Err(CoreError::Unsupported(
                "LocalEscalationStub is implemented in Wave 1 by Agent E".into(),
            ))
        })
    }
}
