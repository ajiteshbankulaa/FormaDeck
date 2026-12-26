export type ViewId = "marketplace" | "editor" | "companion";

export type AestheticId = "obsidian" | "paper" | "glass";

export type NavLayout = "sidebar" | "topbar" | "rail";

export type EditorMode = "code" | "visual";

export type CodeFormat = "json" | "toml";

export type PackCategory =
  | "all"
  | "featured"
  | "dark"
  | "light"
  | "minimal"
  | "cozy"
  | "retro"
  | "companion"
  | "games"
  | "anime"
  | "film-tv"
  | "art-style";

export type IconPackId =
  | "default"
  | "pixel-8bit"
  | "cyber-hud"
  | "magi-tech"
  | "comic-zine"
  | "botanical"
  | "hardware-synth";

export interface StudioSkinConfig {
  label?: string;
  appearance?: "dark" | "light";
  clipStyle?: "none" | "chamfer-sm" | "chamfer-md" | "pixel" | "skew";
  texture?: "none" | "scanlines" | "halftone" | "hex-grid" | "paper-grain" | "dots" | "topo";
  shadowStyle?: "soft" | "hard-offset" | "cmyk-offset" | "glow" | "none";
  easing?: "smooth" | "stepped" | "snappy" | "linear";
  hoverFx?: "none" | "lift" | "glitch" | "tilt" | "snap";
  borderWidth?: string;
  radiusPanel?: string;
  radiusButton?: string;
  hazardBars?: boolean;
  iconPack?: IconPackId;
  activeIndicator?: "bar" | "heart" | "bracket" | "diamond" | "dot";
  fontUi?: string;
  fontMono?: string;
}

export type Density = "compact" | "balanced" | "relaxed";

export type CompanionCorner = "bottom-right" | "bottom-left" | "top-right" | "top-left";

export type CompanionPreset = "character" | "drawer" | "both" | "off";

export type EdgeDrawerStyle = "minimal" | "glass" | "strip";

export type EdgeExpandMode = "hover" | "click";

export interface EdgeModulesConfig {
  approvals: boolean;
  antigravity: boolean;
  terminals: boolean;
  agents: boolean;
  docker: boolean;
  git: boolean;
  commandBar: boolean;
  notifications: boolean;
}

export type AvatarState =
  | "idle"
  | "thinking"
  | "working"
  | "success"
  | "warning"
  | "error"
  | "waiting_approval"
  | "sleeping";

export const AVATAR_STATES: AvatarState[] = [
  "idle",
  "thinking",
  "working",
  "success",
  "warning",
  "error",
  "waiting_approval",
  "sleeping",
];

export type SourceKey =
  | "terminals"
  | "ides"
  | "claude_code"
  | "codex"
  | "gemini"
  | "opencode";

export interface ThemeTokens {
  bg: string;
  surface: string;
  accent: string;
  secondary: string;
  text: string;
  muted: string;
}

export interface ThemeTypography {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
}

export interface ThemeErgonomics {
  density: Density;
  tabWidth: number;
  terminalPadding: number;
}

export interface ThemeEffects {
  scanlines: boolean;
  glow: boolean;
  wallpaperTint: boolean;
  blur: boolean;
  intensity: number;
}

export interface ThemePack {
  id: string;
  name: string;
  author: string;
  tagline: string;
  categories: Exclude<PackCategory, "all">[];
  tokens: ThemeTokens;
  typography: ThemeTypography;
  ergonomics: ThemeErgonomics;
  effects: ThemeEffects;
  avatarId?: string;
  wallpaperName?: string;
  shaderName?: string;
  skin?: StudioSkinConfig;
}

export interface SyncedTool {
  id: string;
  name: string;
  kind: "terminal" | "editor" | "agent" | "cli" | "os";
  configPath: string;
  capabilities?: string;
  statusDetail?: string;
  detected: boolean;
  enabled: boolean;
  appliedPackId: string | null;
}

export interface ElectronAppInfo {
  id: string;
  name: string;
  port: number;
  installed: boolean;
  exePath: string;
  cdpConnected: boolean;
  cdpSupported?: boolean;
  note?: string;
}

export interface ExtendedTool {
  id: string;
  name: string;
  kind: string;
  installed: boolean;
  running: boolean;
  detail: string;
}

export interface ToolDiff {
  toolId: string;
  toolName: string;
  path: string;
  before: string[];
  after: string[];
  rawPreview?: string;
}

export interface AvatarOption {
  id: string;
  name: string;
  kind: string;
  accent: string;
  secondary: string;
  style: "bot" | "orb" | "fox" | "crystal" | "custom";
  imported?: boolean;
  previewDataUrl?: string;
}

export interface CompanionBehavior {
  id: string;
  enabled: boolean;
  source: SourceKey;
  trigger: string;
  targetState: AvatarState;
  bubbleText: string;
  chime: boolean;
  notifyDrawer: boolean;
}

export interface CompanionNotification {
  id: string;
  source: string;
  message: string;
  tone: "ok" | "info" | "warn" | "danger";
  time: string;
}

export interface Escalation {
  id: string;
  agent: string;
  question: string;
  detail: string;
  createdAt: string;
  source: "local" | "daemon";
}

export interface CompanionConfig {
  characterEnabled: boolean;
  edgeDrawerEnabled: boolean;
  avatarId: string;
  state: AvatarState;
  statusText: string;
  corner: CompanionCorner;
  size: number;
  opacity: number;
  clickThrough: boolean;
  sources: Record<SourceKey, boolean>;
  behaviors: CompanionBehavior[];
  edgeStyle: EdgeDrawerStyle;
  edgeWidth: number;
  edgeExpandMode: EdgeExpandMode;
  edgeModules: EdgeModulesConfig;
}

export interface ToastMessage {
  id: string;
  tone: "ok" | "warn" | "danger" | "info";
  text: string;
}

export interface DaemonHealth {
  status?: string;
  schema_version?: string;
  version?: string;
}

export interface DaemonSnapshot {
  connected: boolean;
  baseUrl: string;
  checkedAt: string;
  error?: string;
  health?: DaemonHealth;
  pending?: unknown[];
  policy?: unknown;
  audit?: Record<string, unknown>;
  visualSignal?: unknown;
}

export interface AppliedHistoryEntry {
  packId: string;
  packName: string;
  previousPackId: string | null;
  appliedAt: string;
  toolIds: string[];
  txId?: string | null;
}

export interface StudioState {
  view: ViewId;
  aesthetic: AestheticId;
  linkStudioSkin: boolean;
  previewSkinPackId: string | null;
  navLayout: NavLayout;
  settingsOpen: boolean;
  diffOpen: boolean;
  diffPackId: string | null;
  packs: ThemePack[];
  selectedPackId: string;
  activePackId: string;
  draftPack: ThemePack;
  editorMode: EditorMode;
  codeFormat: CodeFormat;
  tools: SyncedTool[];
  extendedTools: ExtendedTool[];
  electronApps: ElectronAppInfo[];
  liveRunningApps: string[];
  nativeHydrated: boolean;
  history: AppliedHistoryEntry[];
  avatars: AvatarOption[];
  companion: CompanionConfig;
  notifications: CompanionNotification[];
  escalations: Escalation[];
  drawerPinned: boolean;
  search: string;
  category: PackCategory;
  daemon: DaemonSnapshot;
  toasts: ToastMessage[];
}

export type StudioAction =
  | { type: "setView"; view: ViewId }
  | { type: "setAesthetic"; aesthetic: AestheticId }
  | { type: "setLinkStudioSkin"; enabled: boolean }
  | { type: "setPreviewSkin"; packId: string | null }
  | { type: "setNavLayout"; navLayout: NavLayout }
  | { type: "setSettingsOpen"; open: boolean }
  | { type: "setDiffOpen"; open: boolean; packId?: string | null }
  | { type: "setSearch"; search: string }
  | { type: "setCategory"; category: PackCategory }
  | { type: "selectPack"; packId: string }
  | { type: "openInEditor"; packId: string }
  | { type: "setEditorMode"; mode: EditorMode }
  | { type: "setCodeFormat"; format: CodeFormat }
  | { type: "updateDraft"; draft: ThemePack }
  | { type: "updateDraftToken"; key: keyof ThemeTokens; value: string }
  | { type: "updateDraftTypography"; patch: Partial<ThemeTypography> }
  | { type: "updateDraftErgonomics"; patch: Partial<ThemeErgonomics> }
  | { type: "updateDraftEffects"; patch: Partial<ThemeEffects> }
  | { type: "attachDraftAsset"; kind: "wallpaper" | "shader" | "avatar"; name: string }
  | { type: "resetDraft" }
  | { type: "saveDraftAsPack"; name: string }
  | { type: "toggleTool"; toolId: string }
  | { type: "resetTool"; toolId: string }
  | {
      type: "hydrateEnvironment";
      tools: SyncedTool[];
      extendedTools: ExtendedTool[];
      electronApps?: ElectronAppInfo[];
      activePackId: string | null;
      recentTxIds: string[];
      bundledPacks?: ThemePack[];
    }
  | { type: "setLiveRunningApps"; apps: string[] }
  | { type: "applyPack"; packId?: string; useDraft?: boolean; txId?: string | null }
  | { type: "undoApply" }
  | { type: "setCompanionPreset"; preset: CompanionPreset }
  | { type: "patchCompanion"; patch: Partial<CompanionConfig> }
  | { type: "toggleCompanionSource"; source: SourceKey }
  | { type: "selectAvatar"; avatarId: string }
  | { type: "importAvatar"; avatar: AvatarOption }
  | { type: "addBehavior"; behavior: CompanionBehavior }
  | { type: "updateBehavior"; id: string; patch: Partial<CompanionBehavior> }
  | { type: "deleteBehavior"; id: string }
  | { type: "testBehavior"; id: string }
  | { type: "setDrawerPinned"; pinned: boolean }
  | { type: "resolveEscalation"; id: string; approved: boolean; note?: string }
  | { type: "dismissNotification"; id: string }
  | { type: "clearNotifications" }
  | { type: "setDaemonSnapshot"; snapshot: DaemonSnapshot }
  | { type: "pushToast"; tone: ToastMessage["tone"]; text: string }
  | { type: "dismissToast"; id: string };
