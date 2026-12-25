use uiflow_core::AvatarState;

/// Stub runtime workspace state to be expanded by Agent A (`wave1/agent-a-engine`).
#[derive(Debug, Clone)]
pub struct WorkspaceState {
    pub active_theme_id: Option<String>,
    pub active_mode_id: Option<String>,
    pub avatar_state: AvatarState,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            active_theme_id: None,
            active_mode_id: None,
            avatar_state: AvatarState::Idle,
        }
    }
}
