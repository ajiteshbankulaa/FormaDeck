/** Shared contracts for FormaDeck Studio. Shapes mirror schemas/*.v1.json. */

export type ViewId = "demo" | "avatars" | "workbench" | "mission" | "safety";

export type AvatarState =
  | "idle"
  | "thinking"
  | "working"
  | "success"
  | "warning"
  | "error"
  | "waiting_approval"
  | "sleeping";

export interface AvatarStateMeta {
  id: AvatarState;
  label: string;
  tone: "neutral" | "accent" | "ok" | "warn" | "danger" | "info" | "muted";
  signal: string;
}

export const AVATAR_STATES: AvatarStateMeta[] = [
  { id: "idle", label: "Idle", tone: "neutral", signal: "petdex.idle" },
  { id: "thinking", label: "Thinking", tone: "info", signal: "agent.prompt.thinking" },
  { id: "working", label: "Working", tone: "accent", signal: "build.started" },
  { id: "success", label: "Success", tone: "ok", signal: "build.passed" },
  { id: "warning", label: "Warning", tone: "warn", signal: "agent.warning" },
  { id: "error", label: "Error", tone: "danger", signal: "build.failed" },
  { id: "waiting_approval", label: "Waiting Approval", tone: "warn", signal: "escalation.requested" },
  { id: "sleeping", label: "Sleeping", tone: "muted", signal: "companion.suspended" },
];

export type CapabilityTier = "L1_THEME" | "L2_WORKFLOW" | "L3_SHIM";
export type Severity = "debug" | "info" | "warn" | "error" | "critical";
export type AuditDecision = "allow" | "deny" | "escalated" | "error";
export type ActorKind = "user" | "agent" | "workflow" | "policy_engine" | "system";

/* ----------------------------- Layout ----------------------------- */

export type DockSide = "left" | "right" | "hidden";
export type PanelDock = "bottom" | "right" | "hidden";
export type DockRegion = "activityBar" | "sidebar" | "panel";
export type DockZone = "left" | "right" | "bottom";

export interface LayoutConfig {
  activityBar: DockSide;
  sidebar: DockSide;
  panel: PanelDock;
}

/* --------------------------- Ergonomics --------------------------- */

export interface EditorErgonomics {
  tabWidth: number;
  cursorStyle: "line" | "block" | "underline";
  minimap: boolean;
  wrapLines: boolean;
  paddingPx: number;
}

export interface TerminalErgonomics {
  cursorBlink: boolean;
  cursorStyle: "bar" | "block" | "underline";
  opacity: number;
  paddingXPx: number;
  paddingYPx: number;
  scrollbackLines: number;
}

export interface ChatErgonomics {
  density: "compact" | "comfortable" | "spacious";
  bubbleStyle: "flat" | "bordered" | "elevated";
  showAvatars: boolean;
  codeBlockTheme: string;
}

export interface Ergonomics {
  editor: EditorErgonomics;
  terminal: TerminalErgonomics;
  chat: ChatErgonomics;
}

export type ShaderKind = "crt" | "bloom" | "scanlines" | "grain" | "blur" | "custom_glsl" | "custom_wgsl";

export interface ShaderPass {
  name: string;
  kind: ShaderKind;
  enabled: boolean;
  entryPath: string;
  uniforms: Record<string, number>;
}

/* --------------------------- Demo studio -------------------------- */

export interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system";
  text: string;
  at: string;
}

export interface DemoState {
  avatarState: AvatarState;
  layout: LayoutConfig;
  messages: ChatMessage[];
  lastEvent: { kind: string; source: string; at: string };
  messageCounter: number;
}

/* --------------------------- Avatar hub --------------------------- */

export type AvatarFormatKey =
  | "sprite_8x9"
  | "clawd"
  | "webp"
  | "apng"
  | "lottie"
  | "vrm_3d"
  | "live2d";

export type AvatarFormatFilter = "all" | AvatarFormatKey;

export interface AvatarModel {
  id: string;
  name: string;
  author: string;
  version: string;
  license: string;
  format: AvatarFormatKey;
  source: "local" | "registry";
  registry?: string;
  verified: boolean;
  description: string;
  tags: string[];
  states: AvatarState[];
  sha256: string;
  sizeBytes: number;
  hitBox: { width: number; height: number; anchorX: number; anchorY: number };
  formatDetail: string;
  spec: Record<string, string | number | boolean>;
  imported?: boolean;
}

export interface ImportedTheme {
  id: string;
  name: string;
  variant: string;
  swatches: string[];
}

export interface ImportLogEntry {
  id: string;
  file: string;
  kind: "petdex" | "clawd" | "base16" | "error";
  ok: boolean;
  message: string;
}

export interface DroppedFile {
  name: string;
  text?: string;
  size?: number;
}

export interface AvatarHubState {
  models: AvatarModel[];
  selectedId: string;
  formatFilter: AvatarFormatFilter;
  sourceFilter: "all" | "local" | "registry";
  query: string;
  importedThemes: ImportedTheme[];
  importLog: ImportLogEntry[];
  importSeq: number;
  companionId: string | null;
}

/* ------------------------- Skills & shims ------------------------- */

export type TargetAgent = "claude" | "opencode" | "codex" | "gemini" | "freebuff" | "cursor";

export interface SkillSource {
  kind: "skill" | "command";
  slug: string;
  description: string;
  body: string;
  targets: TargetAgent[];
}

export type ShimStatus = "approved" | "not_approved" | "revoked" | "auto_revoked";
export type RiskLevel = "low" | "medium" | "high" | "critical";

export interface ShimApproval {
  id: string;
  command: string;
  args: string[];
  workingDir: string | null;
  envAllowlist: string[];
  timeoutMs: number;
  optInRequired: boolean;
  risk: RiskLevel;
  sandboxProfile: string;
  status: ShimStatus;
  digest: string;
  note?: string;
}

/* ------------------------- Mission control ------------------------ */

export interface SwarmAgent {
  id: string;
  role: string;
  parentId: string | null;
  capabilities: string[];
  pid: number;
  sessionId: string;
  alive: boolean;
  paused: boolean;
  killed: boolean;
  heartbeatAgeSec: number;
  visualState: AvatarState;
  accent: string;
}

export interface PathLease {
  id: string;
  agentId: string;
  paths: string[];
  reason: string;
  ttlSecs: number;
  initialTtlSecs: number;
}

export interface EscalationDiff {
  path: string;
  before: string[];
  after: string[];
}

export interface Escalation {
  id: string;
  agentId: string;
  action: string;
  target: string;
  tier: CapabilityTier;
  severity: Severity;
  reason: string;
  timeoutSecs: number;
  createdAt: string;
  diff: EscalationDiff;
  source: "demo" | "daemon";
  metadata?: Record<string, unknown>;
}

export interface ResolvedEscalation {
  id: string;
  approved: boolean;
  note?: string;
  at: string;
  timeout?: boolean;
}

export interface SwarmState {
  agents: SwarmAgent[];
  leases: PathLease[];
  selectedAgentId: string;
}

/* -------------------------- Safety & audit ------------------------ */

export interface PatchTarget {
  id: string;
  adapter: string;
  path: string;
  tier: CapabilityTier;
  action: string;
  summary: string;
  before: string[];
  after: string[];
  included: boolean;
  reviewed: boolean;
  status: "pending" | "applied" | "undone";
  txId?: string;
}

export interface UndoTransaction {
  id: string;
  createdAt: string;
  targetIds: string[];
  status: "applied" | "undone";
  undoneAt?: string;
}

export interface PatchState {
  targets: PatchTarget[];
  selectedTargetId: string;
  transactions: UndoTransaction[];
  nextTx: number;
}

export interface AuditEntry {
  schema_version: "1.0.0";
  seq: number;
  timestamp_rfc3339: string;
  actor: { kind: ActorKind; id: string; session_id: string | null };
  action: string;
  target: string;
  capability_tier: CapabilityTier;
  decision: AuditDecision;
  policy_id: string | null;
  reason: string;
  metadata: Record<string, unknown>;
  prev_hash: string;
  entry_hash: string;
  signature_ed25519: string | null;
}

export interface AuditDraft {
  timestamp_rfc3339: string;
  actor: AuditEntry["actor"];
  action: string;
  target: string;
  capability_tier: CapabilityTier;
  decision: AuditDecision;
  policy_id: string | null;
  reason: string;
  metadata?: Record<string, unknown>;
}

/* ----------------------------- Daemon ----------------------------- */

export interface DaemonSnapshot {
  connected: boolean;
  baseUrl: string;
  checkedAt: string;
  error?: string;
  health?: { service: string; status: string; schema_version: string };
  pending?: unknown[];
  policy?: unknown;
  audit?: { latest_hash: string | null; verified: boolean };
  visualSignal?: unknown;
}

export interface Toast {
  id: number;
  tone: "ok" | "warn" | "danger" | "info";
  text: string;
}

/* ----------------------------- State ------------------------------ */

export interface StudioState {
  view: ViewId;
  demo: DemoState;
  config: {
    ergonomics: Ergonomics;
    shaders: ShaderPass[];
    activeShader: string;
  };
  hub: AvatarHubState;
  skill: SkillSource;
  shims: ShimApproval[];
  swarm: SwarmState;
  escalations: Escalation[];
  resolvedEscalations: ResolvedEscalation[];
  patches: PatchState;
  ledger: {
    entries: AuditEntry[];
    lastVerifiedAt: string | null;
  };
  daemon: DaemonSnapshot;
  toasts: Toast[];
  toastCounter: number;
}

export type StudioAction =
  | { type: "setView"; view: ViewId }
  | { type: "setAvatarState"; state: AvatarState; at?: string }
  | { type: "dockRegion"; region: DockRegion; zone: DockZone }
  | { type: "hideRegion"; region: DockRegion }
  | { type: "resetLayout" }
  | { type: "addChat"; text: string; at?: string }
  | { type: "updateEditorErgonomics"; patch: Partial<EditorErgonomics> }
  | { type: "updateTerminalErgonomics"; patch: Partial<TerminalErgonomics> }
  | { type: "updateChatErgonomics"; patch: Partial<ChatErgonomics> }
  | { type: "toggleShader"; name: string }
  | { type: "setActiveShader"; name: string }
  | { type: "setShaderUniform"; name: string; uniform: string; value: number }
  | { type: "setAvatarFormatFilter"; format: AvatarFormatFilter }
  | { type: "setAvatarSourceFilter"; source: "all" | "local" | "registry" }
  | { type: "setAvatarQuery"; query: string }
  | { type: "selectAvatarModel"; id: string }
  | { type: "setCompanion"; id: string }
  | { type: "importDroppedFiles"; files: DroppedFile[]; at?: string }
  | { type: "updateSkill"; patch: Partial<Pick<SkillSource, "kind" | "slug" | "description" | "body">> }
  | { type: "toggleSkillTarget"; target: TargetAgent }
  | { type: "approveShim"; id: string; at?: string }
  | { type: "revokeShim"; id: string; at?: string; reason?: string }
  | { type: "editShim"; id: string; command: string; args: string[]; at?: string }
  | { type: "selectAgent"; id: string }
  | { type: "togglePauseAgent"; id: string; at?: string }
  | { type: "killAgent"; id: string; at?: string }
  | { type: "releaseLease"; id: string; at?: string }
  | { type: "tick"; at?: string }
  | { type: "resolveEscalation"; id: string; approved: boolean; note?: string; at?: string }
  | { type: "selectPatchTarget"; id: string }
  | { type: "togglePatchIncluded"; id: string }
  | { type: "previewAllIncluded" }
  | { type: "applyPatches"; at?: string }
  | { type: "undoTransaction"; txId: string; at?: string }
  | { type: "verifyLedger"; at?: string }
  | { type: "setDaemonSnapshot"; snapshot: DaemonSnapshot }
  | { type: "pushToast"; tone: Toast["tone"]; text: string }
  | { type: "dismissToast"; id: number };
