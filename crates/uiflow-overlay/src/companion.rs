use uiflow_core::{AvatarState, CompanionConfig};

/// Stub companion controller to be expanded by Agent F (`wave1/agent-f-overlay`).
#[derive(Debug, Clone)]
pub struct CompanionController {
    pub config: Option<CompanionConfig>,
    pub state: AvatarState,
}

impl Default for CompanionController {
    fn default() -> Self {
        Self {
            config: None,
            state: AvatarState::Idle,
        }
    }
}
