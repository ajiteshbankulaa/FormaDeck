//! Pack planning (`diff`), application (`apply`), and undo.
//!
//! `apply` evaluates policy for every detected target before any write
//! (all-or-nothing). Terminals and editors expose read-only plans, so their
//! planned bytes are computed up front and committed in one WAL transaction
//! through [`ConfigPatcher::apply_transaction`]. Coding-agent adapters write
//! directly inside `apply_theme`; their known candidate files are snapshotted
//! first, written next, and either compensated on failure or restored on
//! `undo` from the sidecar record in `state/applies/<tx_id>.json`.
//!
//! Pack content is treated as data only. No shell, hook, or shim is executed.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uiflow_adapters::agents::{
    ClaudeCodeAdapter, CodexAdapter, FreebuffAdapter, GeminiAdapter, OpenCodeAdapter,
};
use uiflow_adapters::editors::{NeovimAdapter, VSCodeBrand, VSCodeFamilyAdapter, ZedAdapter};
use uiflow_adapters::terminals::patchkit::{apply_ops, EnvDirs, FilePatch, FilePatchSet};
use uiflow_adapters::terminals::{
    AlacrittyAdapter, GhosttyAdapter, Iterm2Adapter, KittyAdapter, WezTermAdapter,
    WindowsTerminalAdapter,
};
use uiflow_control::audit::{pending_entry, AuditService};
use uiflow_control::policy::{PolicyEvaluation, PolicyVerdict};
use uiflow_control::util::now_rfc3339;
use uiflow_core::{
    sha256_hex, AuditActor, AuditActorKind, AuditDecision, AvatarState, BoxFuture, CapabilityTier,
    CoreError, CoreResult, PatchPlan, TargetAdapter, ThemeManifest,
};
use uiflow_engine::{ConfigPatcher, FileOperation, TxStatus};

use crate::packs::{copy_pack_to, pack_summary, resolve_pack};
use crate::paths::RuntimeEnv;
use crate::policy::PolicyGate;
use crate::state::{
    agent_backup_dir, apply_record_path, read_active_pack, read_apply_record, read_workspace_state,
    write_json, ActivePackState, AgentApplyRecord, AgentFileRecord, ApplyRecord, StatePreImage,
    ACTIVE_PACK_SCHEMA, APPLY_RECORD_SCHEMA, WORKSPACE_STATE_SCHEMA,
};

/// Maximum size of a single coding-agent file captured before a theme apply.
pub const MAX_AGENT_SNAPSHOT_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Options for [`apply_pack_with`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplyOptions {
    pub dry_run: bool,
    /// Skip coding-agent hook/statusline writes (terminals and editors still apply).
    pub headless: bool,
    /// Optional whitelist of adapter IDs to apply; `None` applies all detected targets.
    pub target_filter: Option<HashSet<String>>,
}

/// Per-target outcome shown by `diff`, `apply`, and `daemon` RPC methods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetApplyReport {
    pub adapter_id: String,
    pub display_name: String,
    /// `terminal`, `editor`, or `agent`.
    pub kind: String,
    /// Policy target label (`terminal`, `editor`, or `agent`).
    pub target_label: String,
    pub detected: bool,
    /// `not_detected`, `denied`, `skipped`, `would_apply`, `planned`,
    /// `applied`, `unchanged`, or `error`.
    pub status: String,
    pub files: Vec<String>,
    pub preview: Option<String>,
    pub note: Option<String>,
    pub policy: Option<Value>,
}

/// Result of `uiflow apply <pack>` and the `pack.apply` RPC method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplyReport {
    pub pack_id: String,
    pub pack_name: String,
    pub theme_id: String,
    pub workflow_id: String,
    pub dry_run: bool,
    pub headless: bool,
    pub tx_id: Option<String>,
    pub changed: bool,
    pub files_written: Vec<String>,
    pub files_removed: Vec<String>,
    pub targets: Vec<TargetApplyReport>,
    pub policy: Value,
    pub active_pack: Option<ActivePackState>,
    pub audit_required: bool,
}

/// Result of `uiflow undo [tx-id]` and the `daemon.undo` RPC method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UndoReport {
    pub tx_id: String,
    pub already_rolled_back: bool,
    pub restored: Vec<String>,
    pub removed: Vec<String>,
    pub agent_restored: Vec<String>,
    pub agent_record: bool,
    pub audit: Option<Value>,
}

/// Audit actor for CLI-driven operations.
pub fn cli_actor() -> AuditActor {
    AuditActor {
        kind: AuditActorKind::User,
        id: "uiflow-cli".to_string(),
        session_id: None,
    }
}

/// Audit actor for daemon-driven operations.
pub fn daemon_actor() -> AuditActor {
    AuditActor {
        kind: AuditActorKind::System,
        id: "uiflowd".to_string(),
        session_id: None,
    }
}

/// Render `path` relative to the user home (`~/...`) when possible.
pub fn display_path(user_home: &Path, path: &Path) -> String {
    if let Ok(relative) = path.strip_prefix(user_home) {
        return format!("~/{}", relative.to_string_lossy().replace('\\', "/"));
    }
    path.to_string_lossy().replace('\\', "/")
}

fn pretty_json_bytes<T: Serialize>(value: &T) -> CoreResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn read_file_bytes(path: &Path) -> CoreResult<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

// ---------------------------------------------------------------------------
// Terminal / editor planning adapters
// ---------------------------------------------------------------------------

trait PlanAdapter: Send + Sync {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    fn kind_label(&self) -> &'static str;
    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>>;
    fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet>;
}

macro_rules! plan_adapter {
    ($ty:ty, $label:expr) => {
        impl PlanAdapter for $ty {
            fn id(&self) -> &str {
                TargetAdapter::id(self)
            }

            fn display_name(&self) -> &str {
                TargetAdapter::display_name(self)
            }

            fn kind_label(&self) -> &'static str {
                $label
            }

            fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
                TargetAdapter::detect(self)
            }

            fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
                <$ty>::plan(self, theme)
            }
        }
    };
}

plan_adapter!(GhosttyAdapter, "terminal");
plan_adapter!(WezTermAdapter, "terminal");
plan_adapter!(KittyAdapter, "terminal");
plan_adapter!(AlacrittyAdapter, "terminal");
plan_adapter!(WindowsTerminalAdapter, "terminal");
plan_adapter!(Iterm2Adapter, "terminal");
plan_adapter!(VSCodeFamilyAdapter, "editor");
plan_adapter!(ZedAdapter, "editor");
plan_adapter!(NeovimAdapter, "editor");

fn build_plan_adapters(dirs: &EnvDirs) -> Vec<Box<dyn PlanAdapter>> {
    vec![
        Box::new(GhosttyAdapter::from_env_dirs(dirs)),
        Box::new(WezTermAdapter::from_env_dirs(dirs)),
        Box::new(KittyAdapter::from_env_dirs(dirs)),
        Box::new(AlacrittyAdapter::from_env_dirs(dirs)),
        Box::new(WindowsTerminalAdapter::from_env_dirs(dirs)),
        Box::new(Iterm2Adapter::from_env_dirs(dirs)),
        Box::new(VSCodeFamilyAdapter::from_env_dirs(VSCodeBrand::VsCode, dirs)),
        Box::new(VSCodeFamilyAdapter::from_env_dirs(VSCodeBrand::Cursor, dirs)),
        Box::new(VSCodeFamilyAdapter::from_env_dirs(VSCodeBrand::Windsurf, dirs)),
        Box::new(VSCodeFamilyAdapter::from_env_dirs(VSCodeBrand::Antigravity, dirs)),
        Box::new(ZedAdapter::from_env_dirs(dirs)),
        Box::new(NeovimAdapter::from_env_dirs(dirs)),
    ]
}

fn final_file_bytes(file_patch: &FilePatch) -> CoreResult<Option<PlannedFile>> {
    let existed = match fs::symlink_metadata(&file_patch.path) {
        Ok(metadata) if metadata.file_type().is_file() => true,
        Ok(_) => {
            return Err(CoreError::Validation(format!(
                "planned config path '{}' exists but is not a regular file",
                file_patch.path.display()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(err.into()),
    };
    let current_text = if existed {
        let bytes = fs::read(&file_patch.path)?;
        String::from_utf8(bytes).map_err(|_| {
            CoreError::Validation(format!(
                "config '{}' is not valid UTF-8",
                file_patch.path.display()
            ))
        })?
    } else {
        String::new()
    };
    let previewed = !file_patch.preview_diff.trim().is_empty();
    let after = apply_ops(file_patch.format, &current_text, &file_patch.ops)?;
    let after_bytes = after.into_bytes();
    if existed {
        let existing = fs::read(&file_patch.path)?;
        if existing == after_bytes {
            return Ok(None);
        }
    } else if after_bytes.is_empty() && !previewed {
        return Ok(None);
    }
    // A Jsonc/TOML plan with no operations and no preview is a no-op.
    if !existed && file_patch.ops.is_empty() && !previewed {
        return Ok(None);
    }
    Ok(Some(PlannedFile {
        path: file_patch.path.clone(),
        bytes: after_bytes,
    }))
}

// ---------------------------------------------------------------------------
// Coding-agent targets (write directly, snapshotted for undo)
// ---------------------------------------------------------------------------

enum AgentTarget {
    Claude(ClaudeCodeAdapter),
    OpenCode(OpenCodeAdapter),
    Codex(CodexAdapter),
    Gemini(GeminiAdapter),
    Freebuff(FreebuffAdapter),
}

impl AgentTarget {
    fn discover(user_home: &Path) -> Vec<Self> {
        vec![
            Self::Claude(ClaudeCodeAdapter::with_home(user_home)),
            Self::OpenCode(OpenCodeAdapter::with_home(user_home)),
            Self::Codex(CodexAdapter::with_home(user_home)),
            Self::Gemini(GeminiAdapter::with_home(user_home)),
            Self::Freebuff(FreebuffAdapter::with_home(user_home)),
        ]
    }

    fn id(&self) -> String {
        match self {
            Self::Claude(adapter) => TargetAdapter::id(adapter).to_string(),
            Self::OpenCode(adapter) => TargetAdapter::id(adapter).to_string(),
            Self::Codex(adapter) => TargetAdapter::id(adapter).to_string(),
            Self::Gemini(adapter) => TargetAdapter::id(adapter).to_string(),
            Self::Freebuff(adapter) => TargetAdapter::id(adapter).to_string(),
        }
    }

    fn display_name(&self) -> String {
        match self {
            Self::Claude(adapter) => TargetAdapter::display_name(adapter).to_string(),
            Self::OpenCode(adapter) => TargetAdapter::display_name(adapter).to_string(),
            Self::Codex(adapter) => TargetAdapter::display_name(adapter).to_string(),
            Self::Gemini(adapter) => TargetAdapter::display_name(adapter).to_string(),
            Self::Freebuff(adapter) => TargetAdapter::display_name(adapter).to_string(),
        }
    }

    async fn detect(&self) -> CoreResult<bool> {
        match self {
            Self::Claude(adapter) => adapter.detect().await,
            Self::OpenCode(adapter) => adapter.detect().await,
            Self::Codex(adapter) => adapter.detect().await,
            Self::Gemini(adapter) => adapter.detect().await,
            Self::Freebuff(adapter) => adapter.detect().await,
        }
    }

    async fn apply_theme(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        match self {
            Self::Claude(adapter) => adapter.apply_theme(theme).await,
            Self::OpenCode(adapter) => adapter.apply_theme(theme).await,
            Self::Codex(adapter) => adapter.apply_theme(theme).await,
            Self::Gemini(adapter) => adapter.apply_theme(theme).await,
            Self::Freebuff(adapter) => adapter.apply_theme(theme).await,
        }
    }

    /// Every file the adapter can create, modify, or remove while applying `theme`.
    fn snapshot_paths(&self, theme: &ThemeManifest) -> CoreResult<Vec<PathBuf>> {
        let mut paths = match self {
            Self::Claude(adapter) => vec![
                adapter.settings_path()?,
                adapter.statusline_script_path()?,
            ],
            Self::OpenCode(adapter) => vec![
                adapter.config_path()?,
                adapter.plugin_path()?,
                adapter.theme_path(theme)?,
            ],
            Self::Codex(adapter) => {
                let mut paths = vec![adapter.config_path()?];
                collect_files_recursive(&adapter.pets_active_dir()?, &mut paths, 0)?;
                paths
            }
            Self::Gemini(adapter) => vec![adapter.settings_path()?],
            Self::Freebuff(adapter) => vec![
                adapter.theme_export_path()?,
                adapter.hooks_export_path()?,
                adapter.guide_path()?,
            ],
        };
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) -> CoreResult<()> {
    if depth > 8 || !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_files_recursive(&path, out, depth + 1)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct FilePreImage {
    path: PathBuf,
    existed: bool,
    bytes: Option<Vec<u8>>,
    digest: Option<String>,
}

#[derive(Debug, Clone)]
struct AgentPreSnapshot {
    adapter_id: String,
    files: Vec<FilePreImage>,
}

#[derive(Debug, Clone)]
struct AgentFileChange {
    path: PathBuf,
    pre: FilePreImage,
    post_exists: bool,
    post_digest: Option<String>,
}

fn current_state(path: &Path) -> CoreResult<(bool, Option<String>)> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            let bytes = fs::read(path)?;
            Ok((true, Some(sha256_hex(&bytes))))
        }
        Ok(_) => Err(CoreError::Validation(format!(
            "'{}' is not a regular file",
            path.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok((false, None)),
        Err(err) => Err(err.into()),
    }
}

fn read_pre_image(path: &Path) -> CoreResult<FilePreImage> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            if metadata.len() > MAX_AGENT_SNAPSHOT_FILE_BYTES {
                return Err(CoreError::Validation(format!(
                    "agent file '{}' is {} bytes, above the {} byte snapshot limit",
                    path.display(),
                    metadata.len(),
                    MAX_AGENT_SNAPSHOT_FILE_BYTES
                )));
            }
            let bytes = fs::read(path)?;
            let digest = sha256_hex(&bytes);
            Ok(FilePreImage {
                path: path.to_path_buf(),
                existed: true,
                bytes: Some(bytes),
                digest: Some(digest),
            })
        }
        Ok(_) => Err(CoreError::Validation(format!(
            "agent snapshot target '{}' is not a regular file",
            path.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(FilePreImage {
            path: path.to_path_buf(),
            existed: false,
            bytes: None,
            digest: None,
        }),
        Err(err) => Err(err.into()),
    }
}

// ---------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PlannedFile {
    path: PathBuf,
    bytes: Vec<u8>,
}

struct PlannedTarget {
    adapter_id: String,
    display_name: String,
    kind: &'static str,
    detected: bool,
    status: &'static str,
    files: Vec<PlannedFile>,
    preview: Option<String>,
    note: Option<String>,
    policy: Option<PolicyEvaluation>,
}

impl PlannedTarget {
    fn new(adapter_id: &str, display_name: &str, kind: &'static str) -> Self {
        Self {
            adapter_id: adapter_id.to_string(),
            display_name: display_name.to_string(),
            kind,
            detected: false,
            status: "not_detected",
            files: Vec::new(),
            preview: None,
            note: None,
            policy: None,
        }
    }

    fn to_report(&self, user_home: &Path) -> TargetApplyReport {
        TargetApplyReport {
            adapter_id: self.adapter_id.clone(),
            display_name: self.display_name.clone(),
            kind: self.kind.to_string(),
            target_label: self.kind.to_string(),
            detected: self.detected,
            status: self.status.to_string(),
            files: self
                .files
                .iter()
                .map(|file| display_path(user_home, &file.path))
                .collect(),
            preview: self.preview.clone(),
            note: self.note.clone(),
            policy: self.policy.as_ref().map(PolicyEvaluation::to_json),
        }
    }
}

struct AgentWork {
    target_index: usize,
    agent_index: usize,
    snapshot: AgentPreSnapshot,
    applied: bool,
    changed: Vec<AgentFileChange>,
}

async fn plan_targets(
    env: &RuntimeEnv,
    theme: &ThemeManifest,
    gate: &PolicyGate,
    dry_run: bool,
    headless: bool,
    target_filter: Option<&HashSet<String>>,
) -> CoreResult<(Vec<PlannedTarget>, Vec<AgentWork>)> {
    let mut targets: Vec<PlannedTarget> = Vec::new();
    let mut works: Vec<AgentWork> = Vec::new();

    for adapter in build_plan_adapters(&env.adapter_dirs) {
        let mut target = PlannedTarget::new(adapter.id(), adapter.display_name(), adapter.kind_label());
        target.detected = adapter.detect().await.unwrap_or(false);
        if !target.detected {
            targets.push(target);
            continue;
        }
        if let Some(filter) = target_filter {
            if !filter.contains(&target.adapter_id) {
                target.status = "skipped";
                target.note = Some("disabled in target selection".into());
                targets.push(target);
                continue;
            }
        }
        let policy = gate.evaluate_action(
            "theme.apply",
            adapter.kind_label(),
            CapabilityTier::L1Theme,
        );
        target.policy = Some(policy.clone());
        if policy.verdict != PolicyVerdict::Allow {
            target.status = "denied";
            target.note = Some(policy.reason.clone());
            targets.push(target);
            continue;
        }
        let patch_set = adapter.plan(theme).map_err(|err| CoreError::Adapter {
            adapter: target.adapter_id.clone(),
            message: format!("failed to plan theme: {err}"),
        })?;
        let combined = patch_set.combined_preview_diff();
        target.preview = if combined.trim().is_empty() {
            None
        } else {
            Some(combined)
        };
        let mut files = Vec::new();
        for file_patch in patch_set.all_files() {
            if let Some(planned) = final_file_bytes(file_patch)? {
                files.push(planned);
            }
        }
        target.files = files;
        target.status = if dry_run {
            "would_apply"
        } else if target.files.is_empty() {
            "unchanged"
        } else {
            "planned"
        };
        if target.files.is_empty() && target.note.is_none() {
            target.note = Some("already up to date".into());
        }
        targets.push(target);
    }

    let agents = AgentTarget::discover(env.paths.user_home());
    for (agent_index, agent) in agents.iter().enumerate() {
        let mut target = PlannedTarget::new(&agent.id(), &agent.display_name(), "agent");
        target.detected = agent.detect().await.unwrap_or(false);
        if !target.detected {
            targets.push(target);
            continue;
        }
        if let Some(filter) = target_filter {
            if !filter.contains(&target.adapter_id) {
                target.status = "skipped";
                target.note = Some("disabled in target selection".into());
                targets.push(target);
                continue;
            }
        }
        let policy = gate.evaluate_action("theme.apply", "agent", CapabilityTier::L1Theme);
        target.policy = Some(policy.clone());
        if policy.verdict != PolicyVerdict::Allow {
            target.status = "denied";
            target.note = Some(policy.reason.clone());
            targets.push(target);
            continue;
        }
        if headless {
            target.status = "skipped";
            target.note = Some("headless mode does not modify coding-agent hooks".into());
            targets.push(target);
            continue;
        }
        let snapshot_paths = agent.snapshot_paths(theme).map_err(|err| CoreError::Adapter {
            adapter: target.adapter_id.clone(),
            message: format!("cannot resolve agent files: {err}"),
        })?;
        let mut pre_files = Vec::with_capacity(snapshot_paths.len());
        for path in &snapshot_paths {
            pre_files.push(read_pre_image(path).map_err(|err| CoreError::Adapter {
                adapter: target.adapter_id.clone(),
                message: format!("cannot snapshot agent file: {err}"),
            })?);
        }
        let target_index = targets.len();
        target.status = if dry_run { "would_apply" } else { "planned" };
        if dry_run {
            target.note = Some("dry-run does not preview coding-agent hook writes".into());
        }
        targets.push(target);
        works.push(AgentWork {
            target_index,
            agent_index,
            snapshot: AgentPreSnapshot {
                adapter_id: agent.id(),
                files: pre_files,
            },
            applied: false,
            changed: Vec::new(),
        });
    }
    Ok((targets, works))
}

// ---------------------------------------------------------------------------
// Agent compensation / restore helpers
// ---------------------------------------------------------------------------

fn restore_agents_from_memory(works: &[AgentWork]) -> CoreResult<()> {
    let mut first_error: Option<CoreError> = None;
    for work in works {
        if !work.applied {
            continue;
        }
        for pre in &work.snapshot.files {
            let outcome: CoreResult<()> = if pre.existed {
                match &pre.bytes {
                    Some(bytes) => uiflow_engine::atomic_write(&pre.path, bytes, 8, 15),
                    None => Err(CoreError::Internal(format!(
                        "missing pre-image bytes for '{}'",
                        pre.path.display()
                    ))),
                }
            } else {
                match fs::remove_file(&pre.path) {
                    Ok(()) => Ok(()),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(err) => Err(err.into()),
                }
            };
            if let Err(err) = outcome {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }
    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn persist_agent_record(
    paths: &crate::paths::AppPaths,
    tx_id: &str,
    pack_id: &str,
    applied_at_rfc3339: &str,
    works: &[AgentWork],
    workspace_pre_image: Option<&StatePreImage>,
) -> CoreResult<()> {
    let backup_dir = agent_backup_dir(paths, tx_id);
    let mut agents: Vec<AgentApplyRecord> = Vec::new();
    for work in works {
        if work.changed.is_empty() {
            continue;
        }
        let mut files: Vec<AgentFileRecord> = Vec::new();
        for change in &work.changed {
            let backup_sha256 = if change.pre.existed {
                let bytes = change.pre.bytes.as_ref().ok_or_else(|| {
                    CoreError::Internal(format!(
                        "missing pre-image bytes for '{}'",
                        change.path.display()
                    ))
                })?;
                let digest = sha256_hex(bytes);
                fs::create_dir_all(&backup_dir)?;
                uiflow_engine::atomic_write(&backup_dir.join(format!("{digest}.bak")), bytes, 8, 15)?;
                Some(digest)
            } else {
                None
            };
            files.push(AgentFileRecord {
                path: change.path.to_string_lossy().into_owned(),
                existed: change.pre.existed,
                backup_sha256,
                post_sha256: change.post_digest.clone(),
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        agents.push(AgentApplyRecord {
            adapter_id: work.snapshot.adapter_id.clone(),
            files,
        });
    }
    if agents.is_empty() && workspace_pre_image.is_none() {
        return Ok(());
    }
    let record = ApplyRecord {
        schema_version: APPLY_RECORD_SCHEMA.to_string(),
        tx_id: tx_id.to_string(),
        pack_id: pack_id.to_string(),
        applied_at_rfc3339: applied_at_rfc3339.to_string(),
        agents,
        workspace_pre_image: workspace_pre_image.cloned(),
    };
    write_json(&apply_record_path(paths, tx_id), &record)
}

/// Restore `workspace.json` to the snapshot captured before an apply: write the
/// saved bytes back, or remove the file when it did not exist.
fn restore_workspace_pre_image(
    paths: &crate::paths::AppPaths,
    pre: &StatePreImage,
) -> CoreResult<()> {
    let path = paths.workspace_state_file();
    if pre.existed {
        let bytes = uiflow_core::crypto::hex_decode(&pre.bytes_hex)?;
        uiflow_engine::atomic_write(&path, &bytes, 8, 15)
    } else {
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}

fn cleanup_agent_record(paths: &crate::paths::AppPaths, tx_id: &str) {
    let _ = fs::remove_file(apply_record_path(paths, tx_id));
    let _ = fs::remove_dir_all(agent_backup_dir(paths, tx_id));
}

struct RecordRestoreOutcome {
    agent_restored: Vec<String>,
    /// `(workspace.json path, existed before the apply)` when the apply wrote workspace state.
    workspace_restored: Option<(PathBuf, bool)>,
    had_record: bool,
}

fn restore_agent_record(
    paths: &crate::paths::AppPaths,
    tx_id: &str,
) -> CoreResult<RecordRestoreOutcome> {
    let Some(record) = read_apply_record(paths, tx_id)? else {
        return Ok(RecordRestoreOutcome {
            agent_restored: Vec::new(),
            workspace_restored: None,
            had_record: false,
        });
    };
    let backup_dir = agent_backup_dir(paths, tx_id);

    // Phase 1: verify every file can be safely restored before touching anything.
    let mut restore_ops: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    for agent in &record.agents {
        for file in &agent.files {
            let path = PathBuf::from(&file.path);
            let (exists_now, digest_now) = current_state(&path)?;
            let (post_exists, post_digest) = (file.post_sha256.is_some(), file.post_sha256.clone());
            if exists_now != post_exists || digest_now != post_digest {
                return Err(CoreError::Validation(format!(
                    "cannot undo {tx_id}: '{}' was modified after the apply",
                    path.display()
                )));
            }
            if file.existed {
                let backup_sha = file.backup_sha256.as_deref().ok_or_else(|| {
                    CoreError::Validation(format!(
                        "apply record for {tx_id} is missing a backup digest for '{}'",
                        file.path
                    ))
                })?;
                let blob_path = backup_dir.join(format!("{backup_sha}.bak"));
                let bytes = fs::read(&blob_path).map_err(|err| {
                    CoreError::Validation(format!(
                        "cannot read agent backup '{}': {err}",
                        blob_path.display()
                    ))
                })?;
                let actual = sha256_hex(&bytes);
                if actual != backup_sha {
                    return Err(CoreError::DigestMismatch {
                        expected: backup_sha.to_string(),
                        actual,
                    });
                }
                restore_ops.push((path, Some(bytes)));
            } else {
                restore_ops.push((path, None));
            }
        }
    }

    // Phase 2: apply the restore.
    let mut restored_paths = Vec::with_capacity(restore_ops.len());
    for (path, previous) in restore_ops {
        match previous {
            Some(bytes) => uiflow_engine::atomic_write(&path, &bytes, 8, 15)?,
            None => match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            },
        }
        restored_paths.push(path.to_string_lossy().into_owned());
    }
    // Restore `workspace.json` to its pre-apply snapshot (or remove it).
    let workspace_restored = match &record.workspace_pre_image {
        Some(pre) => {
            restore_workspace_pre_image(paths, pre)?;
            Some((paths.workspace_state_file(), pre.existed))
        }
        None => None,
    };
    cleanup_agent_record(paths, tx_id);
    Ok(RecordRestoreOutcome {
        agent_restored: restored_paths,
        workspace_restored,
        had_record: true,
    })
}

// ---------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------

/// Apply (or dry-run) a pack with a freshly resolved policy and audit ledger.
pub async fn apply_pack(
    env: &RuntimeEnv,
    pack_spec: &str,
    options: &ApplyOptions,
) -> CoreResult<ApplyReport> {
    let gate = PolicyGate::load_resolved(None, &env.paths);
    let patcher = ConfigPatcher::new(env.paths.uiflow_home());
    let audit = AuditService::with_ledger(env.paths.audit_ledger())?;
    apply_pack_with(env, pack_spec, options, &gate, &audit, &patcher, &cli_actor()).await
}

/// Apply (or dry-run) a pack using shared daemon/CLI services.
#[allow(clippy::too_many_arguments)]
pub async fn apply_pack_with(
    env: &RuntimeEnv,
    pack_spec: &str,
    options: &ApplyOptions,
    gate: &PolicyGate,
    audit: &AuditService,
    patcher: &ConfigPatcher,
    actor: &AuditActor,
) -> CoreResult<ApplyReport> {
    let pack = resolve_pack(pack_spec, &env.paths, &env.bundled_packs_dir)?;
    let theme = pack.theme.clone();
    let user_home = env.paths.user_home().to_path_buf();
    let (mut targets, mut works) = plan_targets(
        env,
        &theme,
        gate,
        options.dry_run,
        options.headless,
        options.target_filter.as_ref(),
    )
    .await?;

    // All-or-nothing preflight: any detected target denied by policy aborts before writes.
    let denied: Vec<&PlannedTarget> = targets
        .iter()
        .filter(|target| target.status == "denied")
        .collect();
    if !denied.is_empty() && !options.dry_run {
        for target in &denied {
            let evaluation = target.policy.clone().unwrap_or_else(|| {
                gate.evaluate_action("theme.apply", target.kind, CapabilityTier::L1Theme)
            });
            let reason = target
                .note
                .clone()
                .unwrap_or_else(|| evaluation.reason.clone());
            let mut metadata = Map::new();
            metadata.insert("pack_id".to_string(), json!(pack.id));
            metadata.insert("adapter_id".to_string(), json!(target.adapter_id));
            metadata.insert("phase".to_string(), json!("preflight"));
            let entry = pending_entry(
                actor.clone(),
                "theme.apply",
                target.kind,
                CapabilityTier::L1Theme,
                AuditDecision::Deny,
                evaluation.policy_id.clone(),
                reason.clone(),
                metadata,
            );
            audit.record(entry).await?;
        }
        let details: Vec<String> = denied
            .iter()
            .map(|target| {
                format!(
                    "{} ({})",
                    target.adapter_id,
                    target.note.clone().unwrap_or_default()
                )
            })
            .collect();
        return Err(CoreError::PolicyDenied(format!(
            "pack '{}' was denied by policy for: {}",
            pack.id,
            details.join("; ")
        )));
    }

    let policy_summary = gate.summary();

    if options.dry_run {
        // For dry runs `changed` means "at least one detected target would be written".
        let would_change = targets
            .iter()
            .any(|target| target.detected && target.status == "would_apply");
        let reports = targets
            .iter()
            .map(|target| target.to_report(&user_home))
            .collect();
        return Ok(ApplyReport {
            pack_id: pack.id.clone(),
            pack_name: pack.theme.name.clone(),
            theme_id: pack.theme.id.clone(),
            workflow_id: pack.workflow.id.clone(),
            dry_run: true,
            headless: options.headless,
            tx_id: None,
            changed: would_change,
            files_written: Vec::new(),
            files_removed: Vec::new(),
            targets: reports,
            policy: policy_summary,
            active_pack: None,
            audit_required: gate.audit_required(),
        });
    }

    // Persist a validated copy of the pack so the active pack root survives staging cleanup.
    let installed_root = copy_pack_to(&pack, &env.paths.packs_dir(), false)?;

    // Build WAL operations for terminals/editors + state files before any agent write.
    let now = now_rfc3339();
    let active_state = ActivePackState::new(
        pack.id.clone(),
        installed_root.display().to_string(),
        pack.theme.id.clone(),
        pack.theme.name.clone(),
        pack.workflow.id.clone(),
        pack.avatar.id.clone(),
        now.clone(),
    );
    let mut workspace_state = read_workspace_state(&env.paths)?;
    workspace_state.schema_version = WORKSPACE_STATE_SCHEMA.to_string();
    workspace_state.pack_id = Some(pack.id.clone());
    workspace_state.mode_id = None;
    workspace_state.theme_id = Some(pack.theme.id.clone());
    workspace_state.avatar_state = AvatarState::Idle;
    workspace_state.updated_at_rfc3339 = now.clone();
    let active_bytes = pretty_json_bytes(&active_state)?;
    let workspace_bytes = pretty_json_bytes(&workspace_state)?;

    // Re-applying the already-active pack with the same state is a no-op: compare
    // the semantic fields so refreshed timestamps alone do not force a write.
    let existing_active = read_active_pack(&env.paths)?;
    let active_same = existing_active.as_ref().is_some_and(|existing| {
        existing.schema_version == ACTIVE_PACK_SCHEMA
            && existing.pack_id == pack.id
            && existing.root == installed_root.display().to_string()
            && existing.theme_id == pack.theme.id
            && existing.theme_name == pack.theme.name
            && existing.workflow_id == pack.workflow.id
            && existing.avatar_id == pack.avatar.id
    });
    let existing_workspace = read_workspace_state(&env.paths)?;
    let workspace_same = existing_workspace.schema_version == WORKSPACE_STATE_SCHEMA
        && existing_workspace.pack_id == Some(pack.id.clone())
        && existing_workspace.mode_id.is_none()
        && existing_workspace.theme_id == Some(pack.theme.id.clone())
        && existing_workspace.avatar_state == AvatarState::Idle;
    let workspace_needs_write = !workspace_same;
    // `workspace.json` is written outside the WAL transaction (the daemon
    // legitimately updates it after an apply), so keep its pre-apply bytes in
    // the undo sidecar instead.
    let workspace_pre_image = if workspace_needs_write {
        let pre = read_file_bytes(&env.paths.workspace_state_file())?;
        Some(StatePreImage {
            existed: pre.is_some(),
            bytes_hex: pre
                .as_deref()
                .map(uiflow_core::crypto::hex_encode)
                .unwrap_or_default(),
        })
    } else {
        None
    };
    let active_pack_report = if active_same {
        existing_active
    } else {
        Some(active_state)
    };

    let mut ops: Vec<FileOperation> = Vec::new();
    let mut planned_paths: HashSet<PathBuf> = HashSet::new();
    for target in &targets {
        if target.kind == "agent" {
            continue;
        }
        for file in &target.files {
            if !planned_paths.insert(file.path.clone()) {
                return Err(CoreError::Validation(format!(
                    "multiple targets plan the same file '{}'",
                    file.path.display()
                )));
            }
            ops.push(FileOperation::write(file.path.clone(), file.bytes.clone()));
        }
    }
    if !active_same && read_file_bytes(&env.paths.active_pack_file())? != Some(active_bytes.clone())
    {
        ops.push(FileOperation::write(
            env.paths.active_pack_file(),
            active_bytes.clone(),
        ));
    }

    // Apply coding-agent adapters first; compensate from memory if anything fails later.
    let agents = AgentTarget::discover(&user_home);
    for work in works.iter_mut() {
        let agent = agents.get(work.agent_index).ok_or_else(|| {
            CoreError::Internal("agent target index out of range".to_string())
        })?;
        let plan = match agent.apply_theme(&theme).await {
            Ok(plan) => plan,
            Err(err) => {
                let _ = restore_agents_from_memory(&works);
                return Err(err);
            }
        };
        work.applied = true;
        let mut changed = Vec::new();
        for pre in &work.snapshot.files {
            let (post_exists, post_digest) = match current_state(&pre.path) {
                Ok(state) => state,
                Err(err) => {
                    let _ = restore_agents_from_memory(&works);
                    return Err(err);
                }
            };
            if pre.existed == post_exists && pre.digest == post_digest {
                continue;
            }
            changed.push(AgentFileChange {
                path: pre.path.clone(),
                pre: pre.clone(),
                post_exists,
                post_digest,
            });
        }
        work.changed = changed;
        let target = targets
            .get_mut(work.target_index)
            .ok_or_else(|| CoreError::Internal("target index out of range".to_string()))?;
        target.preview = if plan.preview_diff.trim().is_empty() {
            None
        } else {
            Some(plan.preview_diff.clone())
        };
        if work.changed.is_empty() {
            target.status = "unchanged";
            target.note = Some("already up to date".into());
        } else {
            target.status = "applied";
            target.note = None;
            target.files = work
                .changed
                .iter()
                .filter(|change| change.post_exists)
                .map(|change| PlannedFile {
                    path: change.path.clone(),
                    bytes: Vec::new(),
                })
                .collect();
        }
    }

    let any_agent_changed = works.iter().any(|work| !work.changed.is_empty());
    if (any_agent_changed || workspace_needs_write) && ops.is_empty() {
        // Guarantee a WAL transaction id for the undo sidecar (agents and
        // workspace state are restored through it rather than through the WAL).
        ops.push(FileOperation::write(
            env.paths.active_pack_file(),
            active_bytes.clone(),
        ));
    }

    if ops.is_empty() {
        // Nothing changed anywhere: no transaction, no audit entries.
        let reports = targets
            .iter()
            .map(|target| target.to_report(&user_home))
            .collect();
        return Ok(ApplyReport {
            pack_id: pack.id.clone(),
            pack_name: pack.theme.name.clone(),
            theme_id: pack.theme.id.clone(),
            workflow_id: pack.workflow.id.clone(),
            dry_run: false,
            headless: options.headless,
            tx_id: None,
            changed: false,
            files_written: Vec::new(),
            files_removed: Vec::new(),
            targets: reports,
            policy: policy_summary,
            active_pack: active_pack_report,
            audit_required: gate.audit_required(),
        });
    }

    let receipt = match patcher.apply_transaction(&ops) {
        Ok(receipt) => receipt,
        Err(err) => {
            let _ = restore_agents_from_memory(&works);
            return Err(err);
        }
    };
    let tx_id = receipt.tx_id.clone();
    let receipt_files = receipt.files.clone();
    let receipt_set: BTreeSet<PathBuf> = receipt_files.iter().cloned().collect();

    // Finalize terminal/editor statuses from what the WAL actually wrote.
    for target in targets.iter_mut() {
        if target.kind != "agent" && target.status == "planned" {
            let written = target.files.iter().any(|file| receipt_set.contains(&file.path));
            target.status = if written { "applied" } else { "unchanged" };
        }
    }

    // Write the workspace state outside the WAL (rolled back manually below).
    if workspace_needs_write {
        if let Err(err) = uiflow_engine::atomic_write(
            &env.paths.workspace_state_file(),
            &workspace_bytes,
            8,
            15,
        ) {
            let _ = patcher.rollback(&tx_id);
            let _ = restore_agents_from_memory(&works);
            cleanup_agent_record(&env.paths, &tx_id);
            return Err(err);
        }
    }

    // Persist agent backups + sidecar record; roll back everything if this fails.
    if let Err(err) = persist_agent_record(
        &env.paths,
        &tx_id,
        &pack.id,
        &now,
        &works,
        workspace_pre_image.as_ref(),
    ) {
        let _ = patcher.rollback(&tx_id);
        let _ = restore_agents_from_memory(&works);
        cleanup_agent_record(&env.paths, &tx_id);
        if workspace_needs_write {
            if let Some(pre) = &workspace_pre_image {
                let _ = restore_workspace_pre_image(&env.paths, pre);
            }
        }
        return Err(err);
    }

    // Audit every applied target; roll back everything if the ledger append fails.
    for target in &targets {
        if target.status != "applied" {
            continue;
        }
        let mut metadata = Map::new();
        metadata.insert("pack_id".to_string(), json!(pack.id));
        metadata.insert("tx_id".to_string(), json!(tx_id));
        metadata.insert("adapter_id".to_string(), json!(target.adapter_id));
        let (policy_id, reason) = match &target.policy {
            Some(evaluation) => (evaluation.policy_id.clone(), evaluation.reason.clone()),
            None => (None, "applied".to_string()),
        };
        let entry = pending_entry(
            actor.clone(),
            "theme.apply",
            target.kind,
            CapabilityTier::L1Theme,
            AuditDecision::Allow,
            policy_id,
            reason,
            metadata,
        );
        if let Err(err) = audit.record(entry).await {
            let _ = patcher.rollback(&tx_id);
            let _ = restore_agents_from_memory(&works);
            if workspace_needs_write {
                if let Some(pre) = &workspace_pre_image {
                    let _ = restore_workspace_pre_image(&env.paths, pre);
                }
            }
            cleanup_agent_record(&env.paths, &tx_id);
            return Err(err);
        }
    }

    let mut files_written: Vec<String> = receipt_files
        .iter()
        .map(|path| display_path(&user_home, path))
        .collect();
    if workspace_needs_write {
        let label = display_path(&user_home, &env.paths.workspace_state_file());
        if !files_written.contains(&label) {
            files_written.push(label);
        }
    }
    let mut files_removed: Vec<String> = Vec::new();
    for work in &works {
        for change in &work.changed {
            let label = display_path(&user_home, &change.path);
            if change.post_exists {
                if !files_written.contains(&label) {
                    files_written.push(label);
                }
            } else {
                files_removed.push(label);
            }
        }
    }

    let reports = targets
        .iter()
        .map(|target| target.to_report(&user_home))
        .collect();
    Ok(ApplyReport {
        pack_id: pack.id.clone(),
        pack_name: pack.theme.name.clone(),
        theme_id: pack.theme.id.clone(),
        workflow_id: pack.workflow.id.clone(),
        dry_run: false,
        headless: options.headless,
        tx_id: Some(tx_id),
        changed: true,
        files_written,
        files_removed,
        targets: reports,
        policy: policy_summary,
        active_pack: active_pack_report,
        audit_required: gate.audit_required(),
    })
}

// ---------------------------------------------------------------------------
// Diff
// ---------------------------------------------------------------------------

/// Preview the changes a pack would make without writing anything.
pub async fn diff_pack(env: &RuntimeEnv, pack_spec: &str) -> CoreResult<Value> {
    let gate = PolicyGate::load_resolved(None, &env.paths);
    diff_pack_with(env, pack_spec, &gate).await
}

/// Preview using a shared policy gate.
pub async fn diff_pack_with(
    env: &RuntimeEnv,
    pack_spec: &str,
    gate: &PolicyGate,
) -> CoreResult<Value> {
    let pack = resolve_pack(pack_spec, &env.paths, &env.bundled_packs_dir)?;
    let (targets, _works) = plan_targets(env, &pack.theme, gate, true, false, None).await?;
    let user_home = env.paths.user_home();
    let reports: Vec<TargetApplyReport> = targets
        .iter()
        .map(|target| target.to_report(user_home))
        .collect();
    Ok(json!({
        "pack": pack_summary(&pack),
        "policy": gate.summary(),
        "targets": reports,
    }))
}

/// Expand a `~/...` display path back into an absolute path.
pub fn resolve_display_path(user_home: &Path, label: &str) -> PathBuf {
    if let Some(rest) = label.strip_prefix("~/") {
        user_home.join(rest)
    } else {
        PathBuf::from(label)
    }
}

/// Files owned by detected adapters for the active theme (watcher targets).
pub async fn watch_paths_for_theme(
    env: &RuntimeEnv,
    theme: &ThemeManifest,
) -> CoreResult<Vec<PathBuf>> {
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    for adapter in build_plan_adapters(&env.adapter_dirs) {
        if !adapter.detect().await.unwrap_or(false) {
            continue;
        }
        if let Ok(patch_set) = adapter.plan(theme) {
            for file in patch_set.all_files() {
                paths.insert(file.path.clone());
            }
        }
    }
    for agent in AgentTarget::discover(env.paths.user_home()) {
        if !agent.detect().await.unwrap_or(false) {
            continue;
        }
        if let Ok(list) = agent.snapshot_paths(theme) {
            paths.extend(list);
        }
    }
    Ok(paths.into_iter().collect())
}

// ---------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------

/// Roll back the newest committed transaction, or the transaction named by `tx_id`.
pub async fn undo_transaction(
    env: &RuntimeEnv,
    audit: Option<&AuditService>,
    actor: &AuditActor,
    tx_id: Option<&str>,
) -> CoreResult<UndoReport> {
    let patcher = ConfigPatcher::new(env.paths.uiflow_home());
    let target_tx = match tx_id {
        Some(id) => {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                return Err(CoreError::Validation(
                    "transaction id must not be empty".into(),
                ));
            }
            trimmed.to_string()
        }
        None => {
            let summaries = patcher.list_transactions()?;
            summaries
                .iter()
                .rev()
                .find(|summary| summary.status == TxStatus::Committed)
                .map(|summary| summary.tx_id.clone())
                .ok_or_else(|| CoreError::NotFound("no committed transaction to undo".into()))?
        }
    };

    let outcome = patcher.rollback(&target_tx)?;
    let record_outcome = restore_agent_record(&env.paths, &target_tx)?;
    let user_home = env.paths.user_home();
    let mut restored: Vec<String> = outcome
        .restored
        .iter()
        .map(|path| display_path(user_home, path))
        .collect();
    let mut removed: Vec<String> = outcome
        .removed
        .iter()
        .map(|path| display_path(user_home, path))
        .collect();
    if let Some((path, existed_before)) = &record_outcome.workspace_restored {
        let label = display_path(user_home, path);
        if *existed_before {
            if !restored.contains(&label) {
                restored.push(label);
            }
        } else if !removed.contains(&label) {
            removed.push(label);
        }
    }
    let mut report = UndoReport {
        tx_id: target_tx.clone(),
        already_rolled_back: outcome.already_rolled_back,
        restored,
        removed,
        agent_restored: record_outcome
            .agent_restored
            .iter()
            .map(|path| display_path(user_home, Path::new(path)))
            .collect(),
        agent_record: record_outcome.had_record,
        audit: None,
    };

    if let Some(audit) = audit {
        let mut metadata = Map::new();
        metadata.insert("tx_id".to_string(), json!(target_tx));
        metadata.insert(
            "already_rolled_back".to_string(),
            json!(report.already_rolled_back),
        );
        let entry = pending_entry(
            actor.clone(),
            "transaction.undo",
            format!("tx:{target_tx}"),
            CapabilityTier::L1Theme,
            AuditDecision::Allow,
            None,
            "rolled back user transaction".to_string(),
            metadata,
        );
        let stored = audit.record(entry).await?;
        report.audit = Some(json!({ "seq": stored.seq, "entry_hash": stored.entry_hash }));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_paths_round_trip_through_user_home() {
        let home = Path::new("/home/demo");
        let path = home.join(".config").join("ghostty").join("config");
        let label = display_path(home, &path);
        assert!(label.starts_with("~/.config/"));
        let absolute = home.join(".config").join("ghostty").join("config");
        assert_eq!(display_path(home, &absolute), label);
    }

    #[test]
    fn resolve_display_path_expands_tilde() {
        let home = Path::new("/home/demo");
        assert_eq!(
            resolve_display_path(home, "~/.claude/settings.json"),
            home.join(".claude").join("settings.json")
        );
        assert_eq!(
            resolve_display_path(home, "/etc/other.conf"),
            PathBuf::from("/etc/other.conf")
        );
    }
}
