use uiflow_core::AvatarState;

/// Runtime workspace state tracked by the workflow runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceState {
    pub active_theme_id: Option<String>,
    pub active_mode_id: Option<String>,
    pub avatar_state: AvatarState,
}

impl WorkspaceState {
    pub fn new() -> Self {
        Self::default()
    }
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
