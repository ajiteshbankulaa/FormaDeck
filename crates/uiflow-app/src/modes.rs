//! Workflow mode switching (`uiflow mode <name>` and the `mode.switch` RPC).
//!
//! `mode.switch` is a governed `L2_WORKFLOW` action. It is evaluated against
//! the active org policy before any state changes; denial and escalation are
//! audited.

use std::path::Path;

use serde_json::{json, Map, Value};
use uiflow_assets::StarterPack;
use uiflow_control::audit::{pending_entry, AuditService};
use uiflow_control::policy::PolicyVerdict;
use uiflow_control::util::now_rfc3339;
use uiflow_core::{
    AuditActor, AuditDecision, CapabilityTier, CoreError, CoreResult, WorkflowAction,
};
use uiflow_engine::ModeMachine;

use crate::paths::RuntimeEnv;
use crate::policy::PolicyGate;
use crate::state::{
    avatar_state_label, read_active_pack, read_workspace_state, write_workspace_state,
    WorkspaceStateFile, WORKSPACE_STATE_SCHEMA,
};

/// Switch the active pack's workflow to `mode_name`.
///
/// Returns a JSON summary with the transition, resulting theme/avatar state,
/// applied actions, and the policy evaluation.
pub async fn switch_mode(
    env: &RuntimeEnv,
    gate: &PolicyGate,
    audit: &AuditService,
    actor: &AuditActor,
    mode_name: &str,
) -> CoreResult<Value> {
    let requested = mode_name.trim();
    if requested.is_empty() {
        return Err(CoreError::Validation("mode name must not be empty".into()));
    }
    let active = read_active_pack(&env.paths)?.ok_or_else(|| {
        CoreError::NotFound("no active pack; run `uiflow apply <pack>` first".into())
    })?;
    let pack = StarterPack::load_dir(Path::new(&active.root)).map_err(|err| {
        CoreError::Validation(format!(
            "active pack at '{}' is invalid: {err}",
            active.root
        ))
    })?;
    let workflow = pack.workflow;
    let workspace = read_workspace_state(&env.paths)?;

    let mut machine = ModeMachine::new();
    if let Some(current) = workspace.mode_id.clone() {
        machine = ModeMachine::with_mode(current);
    }
    // Validates the mode id and computes exit/enter actions without side effects.
    let transition = machine.switch(&workflow, requested)?;

    let target = format!("workflow:{}", workflow.id);
    let evaluation = gate.evaluate_action("mode.switch", &target, CapabilityTier::L2Workflow);
    if evaluation.verdict != PolicyVerdict::Allow {
        let mut metadata = Map::new();
        metadata.insert("mode".to_string(), json!(requested));
        metadata.insert("workflow_id".to_string(), json!(workflow.id));
        if let Some(from) = &transition.from {
            metadata.insert("from".to_string(), json!(from));
        }
        let decision = if evaluation.verdict == PolicyVerdict::Deny {
            AuditDecision::Deny
        } else {
            AuditDecision::Escalated
        };
        let entry = pending_entry(
            actor.clone(),
            "mode.switch",
            target.clone(),
            CapabilityTier::L2Workflow,
            decision,
            evaluation.policy_id.clone(),
            evaluation.reason.clone(),
            metadata,
        );
        audit.record(entry).await?;
        return match evaluation.verdict {
            PolicyVerdict::Deny => Err(CoreError::PolicyDenied(format!(
                "mode.switch on {target}: {}",
                evaluation.reason
            ))),
            _ => Err(CoreError::EscalationRequired(format!(
                "mode.switch on {target}: {}",
                evaluation.reason
            ))),
        };
    }

    let now = now_rfc3339();
    let mut avatar_state = workspace.avatar_state;
    let mut theme_id = transition
        .theme_id
        .clone()
        .or_else(|| workspace.theme_id.clone())
        .or_else(|| Some(active.theme_id.clone()));
    let mut applied_actions: Vec<String> = Vec::new();
    for action in &transition.actions {
        match action {
            WorkflowAction::ApplyTheme { theme_id: next } => {
                theme_id = Some(next.clone());
                applied_actions.push("apply_theme".to_string());
            }
            WorkflowAction::SetAvatarState { state: next } => {
                avatar_state = *next;
                applied_actions.push("set_avatar_state".to_string());
            }
            WorkflowAction::Notify { .. } => {
                applied_actions.push("notify".to_string());
            }
            // SwitchMode is rejected at validation time; shims and escalations
            // are never executed implicitly by a mode switch.
            _ => {}
        }
    }

    let state = WorkspaceStateFile {
        schema_version: WORKSPACE_STATE_SCHEMA.to_string(),
        pack_id: Some(pack.id.clone()),
        mode_id: Some(transition.to.clone()),
        theme_id: theme_id.clone(),
        avatar_state,
        updated_at_rfc3339: now,
    };
    write_workspace_state(&env.paths, &state)?;

    let mut metadata = Map::new();
    metadata.insert("mode".to_string(), json!(transition.to));
    metadata.insert("workflow_id".to_string(), json!(workflow.id));
    metadata.insert("from".to_string(), json!(transition.from));
    metadata.insert("applied_actions".to_string(), json!(applied_actions));
    let entry = pending_entry(
        actor.clone(),
        "mode.switch",
        target.clone(),
        CapabilityTier::L2Workflow,
        AuditDecision::Allow,
        evaluation.policy_id.clone(),
        evaluation.reason.clone(),
        metadata,
    );
    audit.record(entry).await?;

    let label = workflow
        .modes
        .iter()
        .find(|mode| mode.id == transition.to)
        .map(|mode| mode.label.clone());
    Ok(json!({
        "pack_id": pack.id,
        "workflow_id": workflow.id,
        "mode_id": transition.to,
        "mode_label": label,
        "from": transition.from,
        "theme_id": theme_id,
        "avatar_state": avatar_state_label(avatar_state),
        "applied_actions": applied_actions,
        "workspace_state": state,
        "policy": evaluation.to_json(),
    }))
}

/// List workflow modes of the active pack with the active flag.
pub fn list_modes(env: &RuntimeEnv) -> CoreResult<Value> {
    let active = read_active_pack(&env.paths)?;
    let workspace = read_workspace_state(&env.paths)?;
    let Some(active) = active else {
        return Ok(json!({
            "active_pack": null,
            "workflow_id": null,
            "current_mode_id": workspace.mode_id,
            "modes": [],
        }));
    };
    let pack = StarterPack::load_dir(Path::new(&active.root)).map_err(|err| {
        CoreError::Validation(format!(
            "active pack at '{}' is invalid: {err}",
            active.root
        ))
    })?;
    let modes: Vec<Value> = pack
        .workflow
        .modes
        .iter()
        .map(|mode| {
            json!({
                "id": mode.id,
                "label": mode.label,
                "theme_id": mode.theme_id,
                "active": workspace.mode_id.as_deref() == Some(mode.id.as_str()),
            })
        })
        .collect();
    Ok(json!({
        "active_pack": active.pack_id,
        "pack_id": pack.id,
        "workflow_id": pack.workflow.id,
        "workflow_name": pack.workflow.name,
        "current_mode_id": workspace.mode_id,
        "modes": modes,
    }))
}
