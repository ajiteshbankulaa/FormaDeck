use std::path::Path;

use tokio::sync::mpsc;

use crate::error::CoreResult;
use crate::types::{
    AuditEntry, AvatarFrame, AvatarManifest, AvatarState, CapabilityTier, CompiledSkill,
    EscalationRequest, EscalationResponse, Event, PatchPlan, PolicyDecision, RegistryIndex,
    RegistryPackage, SyncEnvelope, TargetKind, ThemeManifest, WorkflowManifest,
};
use crate::BoxFuture;

/// 1. Adapter for a concrete workspace target (terminal, editor, coding agent, overlay).
pub trait TargetAdapter: Send + Sync {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    fn kind(&self) -> TargetKind;
    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>>;
    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>>;
    fn reset(&self) -> BoxFuture<'_, CoreResult<()>>;
}

/// 2. Format-preserving configuration patcher (JSONC, TOML, YAML, etc.).
pub trait ConfigPatcher: Send + Sync {
    fn format_name(&self) -> &str;
    fn plan_patch(&self, current: &str, theme: &ThemeManifest) -> CoreResult<PatchPlan>;
    fn apply_patch(&self, current: &str, plan: &PatchPlan) -> CoreResult<String>;
}

/// 3. Compiles declarative `L2_WORKFLOW` / `L3_SHIM` manifests into agent-native skills/hooks.
pub trait SkillCompiler: Send + Sync {
    fn target_agent(&self) -> &str;
    fn supported_tier(&self) -> CapabilityTier;
    fn compile(&self, workflow: &WorkflowManifest) -> CoreResult<Vec<CompiledSkill>>;
}

/// 4. Streams normalized workspace/agent events into `uiflow-engine`.
pub trait EventSource: Send + Sync {
    fn source_id(&self) -> &str;
    fn start(&self, tx: mpsc::Sender<Event>) -> BoxFuture<'_, CoreResult<()>>;
    fn stop(&self) -> BoxFuture<'_, CoreResult<()>>;
}

/// 5. Renders any Avatar Model Hub format into RGBA frames for the desktop overlay.
pub trait AvatarRenderer: Send + Sync {
    fn supported_format(&self) -> &str;
    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()>;
    fn set_state(&mut self, state: AvatarState) -> CoreResult<()>;
    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame>;
}

/// 6. Evaluates proposed actions against local or Ed25519-signed enterprise HOOTL policies.
pub trait PolicyEvaluator: Send + Sync {
    fn evaluate(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> BoxFuture<'_, CoreResult<PolicyDecision>>;
}

/// 7. Append-only SHA-256 hash-chained audit ledger sink (Freemium extension point).
pub trait AuditSink: Send + Sync {
    fn append(&self, entry: AuditEntry) -> BoxFuture<'_, CoreResult<AuditEntry>>;
    fn latest_hash(&self) -> BoxFuture<'_, CoreResult<String>>;
    fn verify_integrity(&self) -> BoxFuture<'_, CoreResult<()>>;
}

/// 8. GitHub-hosted static registry client verifying SHA-256 + Ed25519 signatures.
pub trait RegistryClient: Send + Sync {
    fn fetch_index(&self) -> BoxFuture<'_, CoreResult<RegistryIndex>>;
    fn download_verified(&self, package: &RegistryPackage) -> BoxFuture<'_, CoreResult<Vec<u8>>>;
}

/// 9. E2E-encrypted profile/workspace sync provider (Freemium extension point; OSS no-op default).
pub trait SyncProvider: Send + Sync {
    fn provider_name(&self) -> &str;
    fn push(&self, envelope: &SyncEnvelope) -> BoxFuture<'_, CoreResult<()>>;
    fn pull(&self, namespace: &str) -> BoxFuture<'_, CoreResult<Option<SyncEnvelope>>>;
}

/// 10. Escalation channel transport for HOOTL approvals (local prompt, webhook, Slack, etc.).
pub trait EscalationTransport: Send + Sync {
    fn channel_id(&self) -> &str;
    fn send_escalation(
        &self,
        request: &EscalationRequest,
    ) -> BoxFuture<'_, CoreResult<EscalationResponse>>;
}
