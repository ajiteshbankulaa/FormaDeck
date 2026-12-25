//! FormaDeck Engine (`uiflow-engine`) — owned by Agent A in Wave 1.
//!
//! Provides:
//! * [`patcher`] — two-phase WAL [`ConfigPatcher`] with content-addressed backups,
//!   atomic writes, unified diffs, rollback/undo, format engines for JSONC and TOML,
//!   idempotent marker blocks, and managed files.
//! * [`skills`] — [`SkillCompiler`] for projecting canonical skills/commands to coding
//!   agents, plus the L3 shim [`TrustStore`].
//! * [`workflows`] — declarative `workflow.v1.json` loading/validation, safe
//!   `{{event.*}}` interpolation, the mode switcher, and the safe `when` language.
//! * [`rules`] / [`runner`] — cooldown-aware [`RuleEngine`] and async
//!   [`WorkflowRunner`] that auto-applies L1/L2 actions, raises HOOTL escalations,
//!   and blocks unapproved L3 shims.

mod util;

pub mod patcher;
pub mod rules;
pub mod runner;
pub mod skills;
pub mod state;
pub mod workflows;

pub use patcher::{
    atomic_write, unified_diff, ConfigPatcher, FileOperation, FormatPatcher, HeaderStyle,
    JsoncPatcher, KvEntry, KvValue, ManagedFile, ManagedPlan, ManagedWriteOutcome, MarkerBlock,
    MarkerStyle, RollbackOutcome, TomlPatcher, TransactionReceipt, TxStatus,
};
pub use rules::{RuleEngine, RuleMatch};
pub use runner::{
    ActionDisposition, ActionOutcome, ApprovedShim, DispatchReport, Notification, WorkflowRunner,
};
pub use skills::{
    parse_target, shim_command_digest, target_layouts, validate_slug, ProjectOptions,
    ProjectedFile, ProjectionConflict, ProjectionReport, SkillCompiler, SkillSource, SourceKind,
    TargetAgent, TrustCheck, TrustEntry, TrustStatus, TrustStore,
};
pub use state::WorkspaceState;
pub use workflows::{
    evaluate_when, interpolate_template, load_workflow, load_workflow_dir, parse_workflow,
    validate_template, validate_workflow, Condition, ModeMachine, ModeTransition,
};
