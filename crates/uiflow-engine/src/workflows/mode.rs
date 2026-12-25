//! Declarative workspace mode switching (`workflow.v1.json` modes).

use uiflow_core::{CoreError, CoreResult, WorkflowAction, WorkflowManifest};

/// Result of switching from one mode to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeTransition {
    /// Previously active mode id, if any.
    pub from: Option<String>,
    /// Newly active mode id.
    pub to: String,
    /// Theme requested by the new mode, if any.
    pub theme_id: Option<String>,
    /// Avatar requested by the new mode, if any.
    pub avatar_id: Option<String>,
    /// Exit actions of the previous mode followed by enter actions of the new mode.
    pub actions: Vec<WorkflowAction>,
}

/// Stateful mode switcher that validates mode ids and prevents recursive switches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModeMachine {
    current_mode_id: Option<String>,
}

impl ModeMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_mode(mode_id: impl Into<String>) -> Self {
        Self {
            current_mode_id: Some(mode_id.into()),
        }
    }

    pub fn current_mode_id(&self) -> Option<&str> {
        self.current_mode_id.as_deref()
    }

    pub fn is_active(&self, mode_id: &str) -> bool {
        self.current_mode_id.as_deref() == Some(mode_id)
    }

    /// Exit the active mode and return to the default (no mode) state.
    pub fn exit(mut self) -> Self {
        self.current_mode_id = None;
        self
    }

    /// Switch to `target_mode_id`.
    ///
    /// * Returns `NotFound` when the target mode is not declared in `manifest`.
    /// * Rejects re-entrant switches when any mode enter/exit action is itself a
    ///   `switch_mode` (validation also forbids this at load time).
    /// * Switching to the already-active mode returns no exit/enter actions.
    pub fn switch(
        &mut self,
        manifest: &WorkflowManifest,
        target_mode_id: &str,
    ) -> CoreResult<ModeTransition> {
        let target = manifest
            .modes
            .iter()
            .find(|mode| mode.id == target_mode_id)
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "mode '{target_mode_id}' is not defined in workflow '{}'",
                    manifest.id
                ))
            })?;

        let from = self.current_mode_id.clone();
        if from.as_deref() == Some(target.id.as_str()) {
            return Ok(ModeTransition {
                from,
                to: target.id.clone(),
                theme_id: target.theme_id.clone(),
                avatar_id: target.avatar_id.clone(),
                actions: Vec::new(),
            });
        }

        let mut actions = Vec::new();
        if let Some(current_id) = &from {
            if let Some(current) = manifest.modes.iter().find(|mode| &mode.id == current_id) {
                actions.extend(current.exit_actions.iter().cloned());
            }
        }
        actions.extend(target.enter_actions.iter().cloned());
        if actions
            .iter()
            .any(|action| matches!(action, WorkflowAction::SwitchMode { .. }))
        {
            return Err(CoreError::Validation(format!(
                "mode '{target_mode_id}' enter/exit actions must not contain switch_mode"
            )));
        }

        self.current_mode_id = Some(target.id.clone());
        Ok(ModeTransition {
            from,
            to: target.id.clone(),
            theme_id: target.theme_id.clone(),
            avatar_id: target.avatar_id.clone(),
            actions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiflow_core::testing::sample_workflow;
    use uiflow_core::AvatarState;

    fn two_mode_workflow() -> WorkflowManifest {
        let mut workflow = sample_workflow();
        workflow.modes.push(uiflow_core::WorkspaceMode {
            id: "break".into(),
            label: "Break".into(),
            theme_id: Some("paper-light".into()),
            avatar_id: Some("clawd-slate".into()),
            enter_actions: vec![WorkflowAction::Notify {
                title: "Break".into(),
                message: "Stretch".into(),
            }],
            exit_actions: vec![WorkflowAction::SetAvatarState {
                state: AvatarState::Idle,
            }],
        });
        workflow
    }

    #[test]
    fn switches_modes_and_emits_exit_then_enter_actions() {
        let manifest = two_mode_workflow();
        let mut machine = ModeMachine::with_mode("deep-work");
        let transition = machine.switch(&manifest, "break").expect("switch");
        assert_eq!(transition.from.as_deref(), Some("deep-work"));
        assert_eq!(transition.to, "break");
        assert_eq!(transition.theme_id.as_deref(), Some("paper-light"));
        assert_eq!(transition.avatar_id.as_deref(), Some("clawd-slate"));
        assert_eq!(
            transition.actions,
            vec![
                WorkflowAction::SetAvatarState {
                    state: AvatarState::Idle
                },
                WorkflowAction::Notify {
                    title: "Break".into(),
                    message: "Stretch".into()
                }
            ]
        );
        assert!(machine.is_active("break"));

        let repeat = machine.switch(&manifest, "break").expect("same mode");
        assert!(repeat.actions.is_empty());
    }

    #[test]
    fn rejects_unknown_mode_and_recursive_switches() {
        let manifest = two_mode_workflow();
        let mut machine = ModeMachine::new();
        assert!(machine.switch(&manifest, "nope").is_err());

        let mut recursive = manifest.clone();
        recursive.modes[0].enter_actions = vec![WorkflowAction::SwitchMode {
            mode_id: "break".into(),
        }];
        // Run through the sample workflow validation path is covered elsewhere;
        // ModeMachine itself also refuses re-entrant switches.
        let mut machine = ModeMachine::new();
        assert!(machine.switch(&recursive, "deep-work").is_err());
    }
}
