//! Skills projection and L3 shim trust for FormaDeck.
//!
//! * [`SkillCompiler`] projects canonical `~/.uiflow/skills/<slug>/SKILL.md` and
//!   `~/.uiflow/commands/<slug>.md` sources into agent-native files for Claude Code,
//!   OpenCode, Codex CLI, Gemini CLI, Freebuff, and optional Cursor `.mdc` rules.
//! * [`TrustStore`] implements the L3 Shim Trust Store (`~/.uiflow/trust.json`) with
//!   per-command SHA-256 approvals that auto-revoke when a command changes.

mod compiler;
mod frontmatter;
mod trust;

pub use compiler::{
    parse_target, target_layouts, validate_slug, ProjectOptions, ProjectedFile, ProjectionConflict,
    ProjectionReport, SkillCompiler, SkillSource, SourceKind, TargetAgent, TargetLayoutInfo,
};
pub use trust::{
    shim_command_digest, TrustCheck, TrustEntry, TrustStatus, TrustStore, TRUST_SCHEMA_VERSION,
};
