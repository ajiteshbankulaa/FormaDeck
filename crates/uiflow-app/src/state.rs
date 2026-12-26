//! Persisted daemon/workspace state records (`state/*.json`) and atomic JSON helpers.

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uiflow_core::{AvatarState, CoreError, CoreResult};

use crate::paths::AppPaths;

pub const ACTIVE_PACK_SCHEMA: &str = "uiflow.active-pack.v1";
pub const WORKSPACE_STATE_SCHEMA: &str = "uiflow.workspace-state.v1";
pub const DAEMON_STATE_SCHEMA: &str = "uiflow.daemon-state.v1";
pub const APPLY_RECORD_SCHEMA: &str = "uiflow.agent-apply.v1";

/// Record of the pack whose theme/workflow is currently active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivePackState {
    pub schema_version: String,
    pub pack_id: String,
    pub root: String,
    pub theme_id: String,
    pub theme_name: String,
    pub workflow_id: String,
    pub avatar_id: String,
    pub applied_at_rfc3339: String,
}

impl ActivePackState {
    pub fn new(
        pack_id: impl Into<String>,
        root: impl Into<String>,
        theme_id: impl Into<String>,
        theme_name: impl Into<String>,
        workflow_id: impl Into<String>,
        avatar_id: impl Into<String>,
        applied_at_rfc3339: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: ACTIVE_PACK_SCHEMA.to_string(),
            pack_id: pack_id.into(),
            root: root.into(),
            theme_id: theme_id.into(),
            theme_name: theme_name.into(),
            workflow_id: workflow_id.into(),
            avatar_id: avatar_id.into(),
            applied_at_rfc3339: applied_at_rfc3339.into(),
        }
    }
}

/// Mutable workspace state shared by `mode`, `emit`, and workflow dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceStateFile {
    pub schema_version: String,
    pub pack_id: Option<String>,
    pub mode_id: Option<String>,
    pub theme_id: Option<String>,
    pub avatar_state: AvatarState,
    pub updated_at_rfc3339: String,
}

impl Default for WorkspaceStateFile {
    fn default() -> Self {
        Self {
            schema_version: WORKSPACE_STATE_SCHEMA.to_string(),
            pack_id: None,
            mode_id: None,
            theme_id: None,
            avatar_state: AvatarState::Idle,
            updated_at_rfc3339: String::new(),
        }
    }
}

/// Daemon metadata written to `<uiflow_home>/state/daemon.json` while `uiflowd` runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStateFile {
    pub schema_version: String,
    pub pid: u32,
    pub version: String,
    pub headless: bool,
    pub endpoint: String,
    pub control_api: Option<String>,
    pub started_at_rfc3339: String,
}

/// One agent-owned file captured before an agent adapter applied a theme.
///
/// `post_sha256` is the digest the file had right after the apply (`None` when
/// the agent removed it); undo refuses to overwrite files that changed since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFileRecord {
    pub path: String,
    pub existed: bool,
    pub backup_sha256: Option<String>,
    #[serde(default)]
    pub post_sha256: Option<String>,
}

/// Snapshot record for one agent adapter inside an [`ApplyRecord`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentApplyRecord {
    pub adapter_id: String,
    pub files: Vec<AgentFileRecord>,
}

/// Snapshot of a daemon-managed state file taken immediately before an apply.
///
/// `workspace.json` is written outside the WAL transaction because the daemon
/// updates it legitimately after an apply (mode switches, avatar emits); the
/// sidecar keeps the pre-apply bytes so `undo` can restore the exact state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StatePreImage {
    pub existed: bool,
    pub bytes_hex: String,
}

/// Undo sidecar for writes that happen outside the WAL patcher (agent adapter
/// files and the daemon-managed workspace state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyRecord {
    pub schema_version: String,
    pub tx_id: String,
    pub pack_id: String,
    pub applied_at_rfc3339: String,
    pub agents: Vec<AgentApplyRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_pre_image: Option<StatePreImage>,
}

/// Atomically write pretty-printed JSON with a trailing newline.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> CoreResult<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    uiflow_engine::atomic_write(path, &bytes, 8, 15)
}

/// Read an optional JSON document; a missing file is `Ok(None)`, malformed JSON is an error.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> CoreResult<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|err| CoreError::Validation(format!("invalid JSON at '{}': {err}", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn read_active_pack(paths: &AppPaths) -> CoreResult<Option<ActivePackState>> {
    read_json(&paths.active_pack_file())
}

pub fn write_active_pack(paths: &AppPaths, state: &ActivePackState) -> CoreResult<()> {
    write_json(&paths.active_pack_file(), state)
}

pub fn read_workspace_state(paths: &AppPaths) -> CoreResult<WorkspaceStateFile> {
    Ok(read_json::<WorkspaceStateFile>(&paths.workspace_state_file())?.unwrap_or_default())
}

pub fn write_workspace_state(paths: &AppPaths, state: &WorkspaceStateFile) -> CoreResult<()> {
    write_json(&paths.workspace_state_file(), state)
}

pub fn read_daemon_state(paths: &AppPaths) -> CoreResult<Option<DaemonStateFile>> {
    read_json(&paths.daemon_state_file())
}

pub fn write_daemon_state(paths: &AppPaths, state: &DaemonStateFile) -> CoreResult<()> {
    write_json(&paths.daemon_state_file(), state)
}

pub fn apply_record_path(paths: &AppPaths, tx_id: &str) -> PathBuf {
    paths.applies_dir().join(format!("{tx_id}.json"))
}

pub fn agent_backup_dir(paths: &AppPaths, tx_id: &str) -> PathBuf {
    paths.agent_backups_dir().join(tx_id)
}

pub fn read_apply_record(paths: &AppPaths, tx_id: &str) -> CoreResult<Option<ApplyRecord>> {
    read_json(&apply_record_path(paths, tx_id))
}

/// Parse a CLI/event avatar state label.
pub fn parse_avatar_state(raw: &str) -> CoreResult<AvatarState> {
    let normalized = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match normalized.as_str() {
        "idle" => Ok(AvatarState::Idle),
        "thinking" => Ok(AvatarState::Thinking),
        "working" => Ok(AvatarState::Working),
        "success" => Ok(AvatarState::Success),
        "warning" => Ok(AvatarState::Warning),
        "error" => Ok(AvatarState::Error),
        "waiting_approval" | "waitingapproval" | "waiting" => Ok(AvatarState::WaitingApproval),
        "sleeping" | "sleep" => Ok(AvatarState::Sleeping),
        other => Err(CoreError::Validation(format!(
            "invalid avatar state '{other}' (expected idle, thinking, working, success, warning, error, waiting_approval, or sleeping)"
        ))),
    }
}

pub fn avatar_state_label(state: AvatarState) -> &'static str {
    match state {
        AvatarState::Idle => "idle",
        AvatarState::Thinking => "thinking",
        AvatarState::Working => "working",
        AvatarState::Success => "success",
        AvatarState::Warning => "warning",
        AvatarState::Error => "error",
        AvatarState::WaitingApproval => "waiting_approval",
        AvatarState::Sleeping => "sleeping",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_state_labels_round_trip() {
        for state in [
            AvatarState::Idle,
            AvatarState::Thinking,
            AvatarState::Working,
            AvatarState::Success,
            AvatarState::Warning,
            AvatarState::Error,
            AvatarState::WaitingApproval,
            AvatarState::Sleeping,
        ] {
            let label = avatar_state_label(state);
            assert_eq!(parse_avatar_state(label).expect("parse label"), state);
        }
        assert!(parse_avatar_state("dancing").is_err());
    }

    #[test]
    fn json_helpers_treat_missing_as_none() {
        let dir = std::env::temp_dir().join(format!("uiflow-state-test-{}", std::process::id()));
        let path = dir.join("nested").join("value.json");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(read_json::<WorkspaceStateFile>(&path).expect("missing ok"), None);
        let value = WorkspaceStateFile::default();
        write_json(&path, &value).expect("write");
        assert_eq!(read_json::<WorkspaceStateFile>(&path).expect("read"), Some(value));
        fs::write(&path, b"{not json").expect("corrupt");
        assert!(read_json::<WorkspaceStateFile>(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
