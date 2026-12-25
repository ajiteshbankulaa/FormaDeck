pub mod audit;
pub mod avatar;
pub mod policy;
pub mod registry;
pub mod theme;
pub mod workflow;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use audit::{verify_audit_chain, AuditActor, AuditActorKind, AuditDecision, AuditEntry, GENESIS_HASH};
pub use avatar::{
    AnimatedContainer, AssetIntegrity, AvatarFormat, AvatarManifest, HitBox, LoopMode,
    LottieRendererHint, VrmSpecVersion,
};
pub use policy::{
    AuditPolicyConfig, AutonomyCeiling, EscalationChannel, EscalationChannelKind, HootlMode,
    OrgPolicy, PolicyEffect, PolicyRule, PolicySignature,
};
pub use registry::{PackageKind, RegistryIndex, RegistryPackage, RegistrySigningKey};
pub use theme::{
    AppearanceMode, ChatBubbleStyle, ChatDensity, ChatErgonomics, CompanionAnchor,
    CompanionConfig, EditorCursorStyle, EditorErgonomics, ShaderKind, ShaderPass,
    TerminalCursorStyle, TerminalErgonomics, ThemeErgonomics, ThemeManifest, ThemeTokens,
    ThemeTypography, WallpaperConfig, WallpaperFit, WallpaperKind,
};
pub use workflow::{
    EventMatcher, RiskLevel, ShimCommand, WorkflowAction, WorkflowManifest, WorkflowRule,
    WorkspaceMode,
};

/// Ordered capability tier governing what a theme, workflow, or shim may touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CapabilityTier {
    #[serde(rename = "L1_THEME")]
    L1Theme,
    #[serde(rename = "L2_WORKFLOW")]
    L2Workflow,
    #[serde(rename = "L3_SHIM")]
    L3Shim,
}

impl CapabilityTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::L1Theme => "L1_THEME",
            Self::L2Workflow => "L2_WORKFLOW",
            Self::L3Shim => "L3_SHIM",
        }
    }
}

/// Marketplace monetization / verification tier for registry packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketplaceTier {
    CommunityFree,
    VerifiedOss,
    Pro,
    Enterprise,
}

/// Workspace target categories supported by `TargetAdapter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Terminal,
    Editor,
    Agent,
    Overlay,
    System,
}

/// Event severity levels ordered from lowest to highest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSeverity {
    Debug,
    Info,
    Warn,
    Error,
    Critical,
}

/// Normalized event emitted by terminals, editors, coding agents, or the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub kind: String,
    pub source: String,
    pub severity: EventSeverity,
    pub timestamp_rfc3339: String,
    pub payload: Value,
}

/// High-level companion avatar animation states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvatarState {
    Idle,
    Thinking,
    Working,
    Success,
    Warning,
    Error,
    WaitingApproval,
    Sleeping,
}

/// Rendered RGBA frame handed from an `AvatarRenderer` to the overlay surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarFrame {
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Vec<u8>,
    pub duration_ms: u32,
}

/// Single configuration mutation operation produced by a `ConfigPatcher`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PatchOp {
    SetKey { path: String, value: Value },
    RemoveKey { path: String },
    ReplaceFile { content: String },
}

/// Non-destructive configuration patch plan targeting a single config file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchPlan {
    pub adapter_id: String,
    pub target_path: String,
    pub backup_required: bool,
    pub ops: Vec<PatchOp>,
    pub preview_diff: String,
}

/// Compiled agent skill artifact produced by a `SkillCompiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledSkill {
    pub id: String,
    pub target_agent: String,
    pub filename: String,
    pub content: String,
    pub sha256: String,
    pub capability_tier: CapabilityTier,
}

/// Outcome of evaluating an action against `PolicyEvaluator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDecision {
    pub effect: PolicyEffect,
    pub policy_id: Option<String>,
    pub rule_id: Option<String>,
    pub reason: String,
    pub capability_tier: CapabilityTier,
}

/// Human-out-of-the-loop (HOOTL) / human-in-the-loop escalation request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EscalationRequest {
    pub request_id: String,
    pub action: String,
    pub target: String,
    pub capability_tier: CapabilityTier,
    pub severity: EventSeverity,
    pub reason: String,
    pub metadata: BTreeMap<String, Value>,
    pub timeout_secs: u64,
}

/// Response returned by an `EscalationTransport`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscalationResponse {
    pub request_id: String,
    pub approved: bool,
    pub responder: String,
    pub note: Option<String>,
    pub responded_at_rfc3339: String,
}

/// Encrypted envelope exchanged via `SyncProvider` (OSS default is local no-op).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncEnvelope {
    pub namespace: String,
    pub version: u64,
    pub payload_sha256: String,
    pub encrypted_blob: crate::crypto::EncryptedBlob,
    pub updated_at_rfc3339: String,
}
