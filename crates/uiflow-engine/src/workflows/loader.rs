//! Loading and strict validation of declarative `workflow.v1.json` manifests.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use uiflow_core::{CapabilityTier, CoreError, CoreResult, WorkflowAction, WorkflowManifest};

use crate::util::io_context;

use super::condition::Condition;
use super::interpolate::validate_template;

/// Parse a `workflow.v1.json` manifest from JSON text and apply strict validation.
pub fn parse_workflow(json: &str) -> CoreResult<WorkflowManifest> {
    let manifest: WorkflowManifest = serde_json::from_str(json)
        .map_err(|err| CoreError::Validation(format!("invalid workflow.v1.json: {err}")))?;
    validate_workflow(&manifest)?;
    Ok(manifest)
}

/// Load a workflow manifest from a file or a directory containing `workflow.v1.json`.
pub fn load_workflow(path: impl AsRef<Path>) -> CoreResult<WorkflowManifest> {
    let path = path.as_ref();
    let file = if path.is_dir() {
        path.join("workflow.v1.json")
    } else {
        path.to_path_buf()
    };
    let raw = fs::read_to_string(&file).map_err(|err| io_context(&file, err))?;
    parse_workflow(&raw)
}

/// Load every `<root>/<slug>/workflow.v1.json` manifest in sorted directory order.
///
/// Directories without a `workflow.v1.json` file are skipped; hidden directories are
/// ignored.
pub fn load_workflow_dir(root: impl AsRef<Path>) -> CoreResult<Vec<WorkflowManifest>> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Err(CoreError::NotFound(format!(
            "workflow directory not found: {}",
            root.display()
        )));
    }
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root).map_err(|err| io_context(root, err))? {
        let entry = entry.map_err(|err| io_context(root, err))?;
        let file_name = entry.file_name();
        if file_name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    let mut workflows = Vec::new();
    for dir in dirs {
        let file = dir.join("workflow.v1.json");
        if file.is_file() {
            workflows.push(load_workflow(&file)?);
        }
    }
    Ok(workflows)
}

/// Strict validation beyond [`WorkflowManifest::validate`]:
///
/// * unique mode, rule, and shim ids
/// * `when` expressions parse cleanly
/// * notification/escalation templates only use safe `{{event.*}}` placeholders
/// * mode switches target existing modes and never appear inside mode actions
/// * `run_shim` actions require an `L3_SHIM` rule in an `L3_SHIM` workflow and name
///   a declared shim
/// * shim commands are a single executable token (arguments stay separate)
pub fn validate_workflow(manifest: &WorkflowManifest) -> CoreResult<()> {
    manifest.validate()?;

    let mut shim_ids: HashSet<&str> = HashSet::new();
    for shim in &manifest.shims {
        if shim.id.trim().is_empty() {
            return Err(CoreError::Validation("shim id must not be empty".into()));
        }
        if !shim_ids.insert(shim.id.as_str()) {
            return Err(CoreError::Validation(format!(
                "duplicate shim id '{}'",
                shim.id
            )));
        }
        if shim.command.trim().is_empty() {
            return Err(CoreError::Validation(format!(
                "shim '{}' command must not be empty",
                shim.id
            )));
        }
        if shim.command.contains(char::is_whitespace) || shim.command.contains(['\0', '\n', '\r']) {
            return Err(CoreError::Validation(format!(
                "shim '{}' command must be a single executable token; pass arguments in 'args'",
                shim.id
            )));
        }
    }

    let mut mode_ids: HashSet<&str> = HashSet::new();
    for mode in &manifest.modes {
        if mode.id.trim().is_empty() {
            return Err(CoreError::Validation("mode id must not be empty".into()));
        }
        if !mode_ids.insert(mode.id.as_str()) {
            return Err(CoreError::Validation(format!(
                "duplicate mode id '{}'",
                mode.id
            )));
        }
        if mode.label.trim().is_empty() {
            return Err(CoreError::Validation(format!(
                "mode '{}' label must not be empty",
                mode.id
            )));
        }
        for action in mode.enter_actions.iter().chain(mode.exit_actions.iter()) {
            validate_action_shape(action, &format!("mode '{}'", mode.id))?;
            if matches!(action, WorkflowAction::SwitchMode { .. }) {
                return Err(CoreError::Validation(format!(
                    "mode '{}' enter/exit actions must not contain switch_mode (would recurse)",
                    mode.id
                )));
            }
            if let WorkflowAction::RunShim { shim_id } = action {
                if manifest.capability_tier != CapabilityTier::L3Shim {
                    return Err(CoreError::Validation(format!(
                        "mode '{}' runs L3 shim '{shim_id}' but the workflow tier is {}",
                        mode.id,
                        manifest.capability_tier.as_str()
                    )));
                }
                if !shim_ids.contains(shim_id.as_str()) {
                    return Err(CoreError::Validation(format!(
                        "mode '{}' references unknown shim '{shim_id}'",
                        mode.id
                    )));
                }
            }
        }
    }

    let mut rule_ids: HashSet<&str> = HashSet::new();
    for rule in &manifest.rules {
        if rule.id.trim().is_empty() {
            return Err(CoreError::Validation("rule id must not be empty".into()));
        }
        if !rule_ids.insert(rule.id.as_str()) {
            return Err(CoreError::Validation(format!(
                "duplicate rule id '{}'",
                rule.id
            )));
        }
        if rule.on.event_kind.trim().is_empty() {
            return Err(CoreError::Validation(format!(
                "rule '{}' event_kind must not be empty",
                rule.id
            )));
        }
        if rule.cooldown_ms > 86_400_000 {
            return Err(CoreError::Validation(format!(
                "rule '{}' cooldown_ms must be <= 86400000",
                rule.id
            )));
        }
        if let Some(when) = rule.when.as_deref().filter(|w| !w.trim().is_empty()) {
            Condition::parse(when).map_err(|err| {
                CoreError::Validation(format!(
                    "rule '{}' has an invalid 'when' expression: {err}",
                    rule.id
                ))
            })?;
        }
        for action in &rule.actions {
            validate_action_shape(action, &format!("rule '{}'", rule.id))?;
            match action {
                WorkflowAction::SwitchMode { mode_id } => {
                    if !mode_ids.contains(mode_id.as_str()) {
                        return Err(CoreError::Validation(format!(
                            "rule '{}' switches to unknown mode '{mode_id}'",
                            rule.id
                        )));
                    }
                }
                WorkflowAction::RunShim { shim_id } => {
                    if rule.requires_tier != CapabilityTier::L3Shim
                        || manifest.capability_tier != CapabilityTier::L3Shim
                    {
                        return Err(CoreError::Validation(format!(
                            "rule '{}' runs L3 shim '{shim_id}' but does not declare requires_tier = L3_SHIM in an L3_SHIM workflow",
                            rule.id
                        )));
                    }
                    if !shim_ids.contains(shim_id.as_str()) {
                        return Err(CoreError::Validation(format!(
                            "rule '{}' references unknown shim '{shim_id}'",
                            rule.id
                        )));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn validate_action_shape(action: &WorkflowAction, owner: &str) -> CoreResult<()> {
    match action {
        WorkflowAction::ApplyTheme { theme_id } => {
            if theme_id.trim().is_empty() {
                return Err(CoreError::Validation(format!(
                    "{owner} has apply_theme with an empty theme_id"
                )));
            }
        }
        WorkflowAction::SetAvatarState { .. } => {}
        WorkflowAction::SwitchMode { mode_id } => {
            if mode_id.trim().is_empty() {
                return Err(CoreError::Validation(format!(
                    "{owner} has switch_mode with an empty mode_id"
                )));
            }
        }
        WorkflowAction::Notify { title, message } => {
            if title.trim().is_empty() || message.trim().is_empty() {
                return Err(CoreError::Validation(format!(
                    "{owner} has notify with an empty title or message"
                )));
            }
            validate_template(title).map_err(|err| {
                CoreError::Validation(format!("{owner} notify title template is invalid: {err}"))
            })?;
            validate_template(message).map_err(|err| {
                CoreError::Validation(format!("{owner} notify message template is invalid: {err}"))
            })?;
        }
        WorkflowAction::RunShim { shim_id } => {
            if shim_id.trim().is_empty() {
                return Err(CoreError::Validation(format!(
                    "{owner} has run_shim with an empty shim_id"
                )));
            }
        }
        WorkflowAction::Escalate { reason } => {
            if reason.trim().is_empty() {
                return Err(CoreError::Validation(format!(
                    "{owner} has escalate with an empty reason"
                )));
            }
            validate_template(reason).map_err(|err| {
                CoreError::Validation(format!(
                    "{owner} escalate reason template is invalid: {err}"
                ))
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiflow_core::testing::{sample_event, sample_workflow};

    #[test]
    fn parses_and_validates_the_sample_workflow() {
        let workflow = sample_workflow();
        let json = serde_json::to_string(&workflow).expect("json");
        let parsed = parse_workflow(&json).expect("parse");
        assert_eq!(parsed, workflow);
        validate_workflow(&workflow).expect("valid");
    }

    #[test]
    fn rejects_unsafe_templates_and_bad_conditions() {
        let mut workflow = sample_workflow();
        workflow.rules[0].actions = vec![WorkflowAction::Notify {
            title: "Build failed".into(),
            message: "Exit {{env.SECRET}}".into(),
        }];
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.rules[0].when = Some("event.kind ==".into());
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.rules[0].when = Some("event.payload.exit_code != 0".into());
        validate_workflow(&workflow).expect("valid when");
    }

    #[test]
    fn rejects_unknown_modes_shims_duplicates_and_shim_tier_mismatch() {
        let mut workflow = sample_workflow();
        workflow.rules[0].actions.push(WorkflowAction::SwitchMode {
            mode_id: "missing".into(),
        });
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.rules[0].actions.push(WorkflowAction::RunShim {
            shim_id: "missing".into(),
        });
        workflow.rules[0].requires_tier = CapabilityTier::L3Shim;
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.rules[0].requires_tier = CapabilityTier::L2Workflow;
        workflow.rules[0].actions.push(WorkflowAction::RunShim {
            shim_id: "run-tests".into(),
        });
        assert!(
            validate_workflow(&workflow).is_err(),
            "L2 rule with run_shim must be rejected even in an L3 manifest"
        );

        let mut workflow = sample_workflow();
        workflow.rules.push(workflow.rules[0].clone());
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.modes[0].enter_actions = vec![WorkflowAction::SwitchMode {
            mode_id: "deep-work".into(),
        }];
        assert!(validate_workflow(&workflow).is_err());

        let mut workflow = sample_workflow();
        workflow.modes[0].enter_actions = vec![WorkflowAction::RunShim {
            shim_id: "missing".into(),
        }];
        assert!(
            validate_workflow(&workflow).is_err(),
            "mode action referencing an unknown shim must be rejected"
        );
    }

    #[test]
    fn shim_command_must_be_a_single_token() {
        let mut workflow = sample_workflow();
        workflow.shims[0].command = "cargo test && rm -rf /".into();
        assert!(validate_workflow(&workflow).is_err());
    }

    #[test]
    fn loads_workflow_from_dir_and_ignores_sample_event_helper() {
        let _ = sample_event();
        let root = std::env::temp_dir().join(format!(
            "uiflow-workflows-{}-{}",
            std::process::id(),
            crate::util::now_unix_millis()
        ));
        let dir = root.join("focus");
        fs::create_dir_all(&dir).expect("mkdir");
        let workflow = sample_workflow();
        fs::write(
            dir.join("workflow.v1.json"),
            serde_json::to_string_pretty(&workflow).expect("json"),
        )
        .expect("write");
        let loaded = load_workflow_dir(&root).expect("load dir");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, workflow.id);
        let direct = load_workflow(&dir).expect("load dir directly");
        assert_eq!(direct, workflow);
        let _ = fs::remove_dir_all(&root);
    }
}
