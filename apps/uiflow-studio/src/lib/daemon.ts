import type { DaemonSnapshot, ThemePack } from "./types";

export const DEFAULT_DAEMON_URL = "http://127.0.0.1:17777";

export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") return false;
  const candidate = window as unknown as Record<string, unknown>;
  return "__TAURI_INTERNALS__" in candidate || "__TAURI__" in candidate;
}

export function offlineSnapshot(message: string): DaemonSnapshot {
  return {
    connected: false,
    baseUrl: DEFAULT_DAEMON_URL,
    checkedAt: new Date().toISOString(),
    error: message,
  };
}

function toErrorMessage(error: unknown, fallback: string): string {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
}

function normalizeSnapshot(raw: unknown, fallbackError: string): DaemonSnapshot {
  if (!raw || typeof raw !== "object") {
    return offlineSnapshot(fallbackError);
  }
  const record = raw as Record<string, unknown>;
  const connected = record.connected === true;
  return {
    connected,
    baseUrl: typeof record.baseUrl === "string" ? record.baseUrl : DEFAULT_DAEMON_URL,
    checkedAt: typeof record.checkedAt === "string" ? record.checkedAt : new Date().toISOString(),
    error: typeof record.error === "string" ? record.error : connected ? undefined : fallbackError,
    health:
      record.health && typeof record.health === "object"
        ? (record.health as DaemonSnapshot["health"])
        : undefined,
    pending: Array.isArray(record.pending) ? record.pending : undefined,
    policy: record.policy,
    audit:
      record.audit && typeof record.audit === "object"
        ? (record.audit as DaemonSnapshot["audit"])
        : undefined,
    visualSignal: record.visualSignal,
  };
}

export async function fetchDaemonSnapshot(): Promise<DaemonSnapshot> {
  if (!isTauriRuntime()) {
    return offlineSnapshot("Browser preview — desktop bridge inactive, using local preview data.");
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const raw = await invoke<unknown>("uiflow_ipc_snapshot");
    return normalizeSnapshot(raw, "uiflowd returned an empty snapshot.");
  } catch (error) {
    return offlineSnapshot(toErrorMessage(error, "Could not reach the Studio bridge."));
  }
}

export interface ResolveResult {
  ok: boolean;
  error?: string;
}

export async function resolveEscalationViaDaemon(
  requestId: string,
  approved: boolean,
  note?: string,
): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop bridge is not attached." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_resolve_escalation", {
      requestId,
      approved,
      note: note && note.trim() ? note.trim() : null,
    });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Escalation resolve failed.") };
  }
}

/* ------------------------------------------------------------------ */
/* Real in-process Tauri desktop commands                              */
/* ------------------------------------------------------------------ */

export interface NativeDetectedTool {
  id: string;
  displayName: string;
  kind: "terminal" | "editor" | "agent" | string;
  detected: boolean;
  configPath: string;
  capabilities: string;
  statusDetail: string;
}

export interface NativeExtendedTool {
  id: string;
  name: string;
  kind: string;
  installed: boolean;
  running: boolean;
  detail: string;
}

export interface NativeElectronAppInfo {
  id: string;
  name: string;
  port: number;
  installed: boolean;
  exePath: string;
  cdpConnected: boolean;
  cdpSupported?: boolean;
  note?: string;
}

export interface EnvironmentSnapshot {
  uiflowHome: string;
  bundledPacksDir: string;
  activePackId: string | null;
  detectedCount: number;
  totalCount: number;
  tools: NativeDetectedTool[];
  extendedTools: NativeExtendedTool[];
  electronApps: NativeElectronAppInfo[];
  packs: Array<Record<string, unknown>>;
  recentTxIds: string[];
}

export interface NativeTargetApplyReport {
  adapter_id: string;
  display_name: string;
  kind: string;
  detected: boolean;
  status: string;
  files: string[];
  preview: string | null;
  note: string | null;
}

export interface NativeApplyReport {
  pack_id: string;
  pack_name: string;
  dry_run: boolean;
  tx_id: string | null;
  changed: boolean;
  files_written: string[];
  files_removed: string[];
  targets: NativeTargetApplyReport[];
}

export interface NativeUndoReport {
  tx_id: string;
  already_rolled_back: boolean;
  restored: string[];
  removed: string[];
  agent_restored: string[];
}

export interface LiveTerminalTask {
  pid: number;
  name: string;
  commandLine: string;
  elapsedSecs: number;
}

export interface LiveAgentSession {
  source: string;
  sessionId: string;
  workspace: string;
  status: string;
  summary: string;
  updatedSecsAgo: number;
}

export interface LiveHookEvent {
  id: string;
  source: string;
  kind: string;
  summary: string;
  timestamp: string;
}

export interface QuickCommandResult {
  ok: boolean;
  stdout: string;
  stderr: string;
  exitCode: number;
  durationMs: number;
}

export interface ListeningPortInfo {
  port: number;
  pid: number;
  processName: string;
  url: string;
}

export interface GitWorktreeInfo {
  path: string;
  branch: string;
  head: string;
  isMain: boolean;
}

export interface GitFileChange {
  path: string;
  status: string;
  added: number;
  removed: number;
}

export interface GitCommitInfo {
  hash: string;
  message: string;
  relativeTime: string;
}

export interface GitDetailsSnapshot {
  root: string;
  branch: string;
  worktrees: GitWorktreeInfo[];
  files: GitFileChange[];
  recentCommits: GitCommitInfo[];
}

export interface SessionTranscriptEntry {
  role: string;
  text: string;
  time: string;
}

export type QuickCommandTarget = "shell" | "codex" | "gemini" | "claude" | "opencode";

export interface LiveActivitySnapshot {
  runningApps: string[];
  terminalTasks: LiveTerminalTask[];
  agentSessions: LiveAgentSession[];
  dockerContainers: Array<{ name: string; status: string; image: string; running: boolean }>;
  listeningPorts?: ListeningPortInfo[];
  git: { branch: string; changedFiles: number; root: string } | null;
  recentEvents: LiveHookEvent[];
  pendingEscalations: unknown[];
  checkedAt: string;
}

export interface OverlaySyncPayload {
  characterEnabled: boolean;
  edgeDrawerEnabled: boolean;
  avatarId: string;
  avatarStyle: string;
  avatarAccent: string;
  avatarSecondary: string;
  avatarName: string;
  avatarPreviewDataUrl?: string | null;
  state: string;
  statusText: string;
  corner: string;
  size: number;
  opacity: number;
  clickThrough: boolean;
  aesthetic: string;
  edgeStyle?: "minimal" | "glass" | "strip";
  edgeWidth?: number;
  edgeExpandMode?: "hover" | "click";
  edgeModules?: {
    approvals: boolean;
    antigravity: boolean;
    terminals: boolean;
    agents: boolean;
    docker: boolean;
    git: boolean;
    commandBar: boolean;
    notifications: boolean;
  };
}

function toCustomPackInput(pack: ThemePack) {
  return {
    id: pack.id,
    name: pack.name,
    tagline: pack.tagline,
    bg: pack.tokens.bg,
    surface: pack.tokens.surface,
    accent: pack.tokens.accent,
    secondary: pack.tokens.secondary,
    text: pack.tokens.text,
    muted: pack.tokens.muted,
    fontFamily: pack.typography.fontFamily,
    fontSize: pack.typography.fontSize,
    lineHeight: pack.typography.lineHeight,
    density: pack.ergonomics.density,
    tabWidth: pack.ergonomics.tabWidth,
    terminalPadding: pack.ergonomics.terminalPadding,
  };
}

export async function detectEnvironment(): Promise<EnvironmentSnapshot | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EnvironmentSnapshot>("uiflow_detect_environment");
  } catch {
    return null;
  }
}

export async function previewPackDiffNative(
  packId: string,
  customPack: ThemePack | null,
  enabledToolIds: string[],
): Promise<{ ok: true; report: NativeApplyReport } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop runtime required for real file diffs." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const report = await invoke<NativeApplyReport>("uiflow_preview_diff", {
      packId,
      customPack: customPack ? toCustomPackInput(customPack) : null,
      enabledToolIds,
    });
    return { ok: true, report };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Preview diff failed.") };
  }
}

export async function applyPackNative(
  packId: string,
  customPack: ThemePack | null,
  enabledToolIds: string[],
): Promise<{ ok: true; report: NativeApplyReport } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop runtime required to write config files." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const report = await invoke<NativeApplyReport>("uiflow_apply_pack", {
      packId,
      customPack: customPack ? toCustomPackInput(customPack) : null,
      enabledToolIds,
    });
    return { ok: true, report };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Apply failed.") };
  }
}

export async function undoApplyNative(
  txId?: string | null,
): Promise<{ ok: true; report: NativeUndoReport } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop runtime required to undo." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const report = await invoke<NativeUndoReport>("uiflow_undo_apply", {
      txId: txId ?? null,
    });
    return { ok: true, report };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Undo failed.") };
  }
}

export async function resetToolNative(toolId: string): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop runtime required to reset tool." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_reset_tool", { toolId });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Reset failed.") };
  }
}

export async function fetchLiveActivity(): Promise<LiveActivitySnapshot | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<LiveActivitySnapshot>("uiflow_live_activity");
  } catch {
    return null;
  }
}

export async function syncDesktopOverlays(payload: OverlaySyncPayload): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_sync_overlays", { payload });
  } catch {
    // ignore in tests
  }
}

export async function getOverlayState(): Promise<OverlaySyncPayload | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const state = await invoke<OverlaySyncPayload | null>("uiflow_get_overlay_state");
    return state ?? null;
  } catch {
    return null;
  }
}

export async function setEdgeDrawerExpanded(expanded: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_set_edge_drawer_expanded", { expanded });
  } catch {
    // ignore
  }
}

export async function focusStudioWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_focus_studio_window");
  } catch {
    // ignore
  }
}

export async function runQuickCommand(
  command: string,
  target: QuickCommandTarget = "shell",
  cwd?: string,
): Promise<{ ok: true; result: QuickCommandResult } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to execute commands." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const result = await invoke<QuickCommandResult>("uiflow_run_quick_command", {
      command,
      target,
      cwd: cwd ?? null,
    });
    return { ok: true, result };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Command failed.") };
  }
}

export async function runDockerAction(
  container: string,
  action: "start" | "stop" | "restart",
): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required for Docker controls." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_docker_action", { container, action });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Docker action failed.") };
  }
}

export async function focusAppWindow(appName: string): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to focus windows." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_focus_app", { appName });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Could not focus app.") };
  }
}

export async function launchThemedApp(
  appId: string,
): Promise<{ ok: true; message: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to launch themed Electron apps." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const message = await invoke<string>("uiflow_launch_themed_app", { appId });
    return { ok: true, message };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Launch failed.") };
  }
}

export async function getCodexThemeString(): Promise<
  { ok: true; value: string } | { ok: false; error: string }
> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to export Codex theme string." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const value = await invoke<string>("uiflow_get_codex_theme_string");
    return { ok: true, value };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Export failed.") };
  }
}

export async function resetElectronTheme(port: number): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_reset_electron_theme", { port });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Reset failed.") };
  }
}

export async function fetchGitDetails(
  repoRoot?: string | null,
): Promise<{ ok: true; data: GitDetailsSnapshot } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required for Git details." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const data = await invoke<GitDetailsSnapshot>("uiflow_git_details", {
      repoRoot: repoRoot ?? null,
    });
    return { ok: true, data };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed loading Git details.") };
  }
}

export async function fetchGitFileDiff(
  repoRoot: string | null | undefined,
  filePath: string,
): Promise<{ ok: true; diff: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required for diffs." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const diff = await invoke<string>("uiflow_git_file_diff", {
      repoRoot: repoRoot ?? null,
      filePath,
    });
    return { ok: true, diff };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed loading diff.") };
  }
}

export async function createGitWorktree(
  repoRoot: string | null | undefined,
  branch: string,
): Promise<{ ok: true; worktree: GitWorktreeInfo } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to create worktrees." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const worktree = await invoke<GitWorktreeInfo>("uiflow_git_create_worktree", {
      repoRoot: repoRoot ?? null,
      branch,
    });
    return { ok: true, worktree };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed creating worktree.") };
  }
}

export async function removeGitWorktree(
  repoRoot: string | null | undefined,
  worktreePath: string,
): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to remove worktrees." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_git_remove_worktree", {
      repoRoot: repoRoot ?? null,
      worktreePath,
    });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed removing worktree.") };
  }
}

export async function commitGitAll(
  repoRoot: string | null | undefined,
  message: string,
): Promise<{ ok: true; summary: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to commit." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const summary = await invoke<string>("uiflow_git_commit_all", {
      repoRoot: repoRoot ?? null,
      message,
    });
    return { ok: true, summary };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Commit failed.") };
  }
}

export async function killProcessNative(pid: number): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to stop processes." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_kill_process", { pid });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed stopping process.") };
  }
}

export async function openLocalUrlNative(url: string): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to open localhost URLs." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_open_local_url", { url });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed opening URL.") };
  }
}

export async function fetchSessionTranscript(
  source: string,
  sessionId: string,
): Promise<{ ok: true; entries: SessionTranscriptEntry[] } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required for transcripts." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const entries = await invoke<SessionTranscriptEntry[]>("uiflow_session_transcript", {
      source,
      sessionId,
    });
    return { ok: true, entries };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed reading transcript.") };
  }
}

export async function toggleEdgeDrawer(): Promise<boolean | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<boolean>("uiflow_toggle_edge_drawer");
  } catch {
    return null;
  }
}

export async function openPopoutWindow(tab?: string): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_open_popout", { tab: tab ?? null });
  } catch {
    // ignore
  }
}

export interface WindowSkinState {
  enabled: boolean;
  borderEnabled: boolean;
  tintOpacity: number;
  scanlines: boolean;
  accent: string;
  bg: string;
  surface: string;
  packName: string;
  targetApps: string[];
  activeApp: string | null;
}

export async function getWindowSkinState(): Promise<WindowSkinState | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<WindowSkinState>("uiflow_get_window_skin_state");
  } catch {
    return null;
  }
}

export async function updateWindowSkinConfig(config: {
  enabled: boolean;
  borderEnabled: boolean;
  tintOpacity: number;
  targetApps: string[];
}): Promise<WindowSkinState | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<WindowSkinState>("uiflow_update_window_skin_config", {
      enabled: config.enabled,
      borderEnabled: config.borderEnabled,
      tintOpacity: config.tintOpacity,
      targetApps: config.targetApps,
    });
  } catch {
    return null;
  }
}

export interface ColorRemapState {
  enabled: boolean;
  strength: number;
  accent: string;
  bg: string;
  surface: string;
  fg: string;
  muted: string;
  isLight: boolean;
  packName: string;
  targetApps: string[];
  activeApp: string | null;
}

export async function getColorRemapState(): Promise<ColorRemapState | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<ColorRemapState>("uiflow_get_color_remap_state");
  } catch {
    return null;
  }
}

export async function updateColorRemapConfig(config: {
  enabled: boolean;
  strength: number;
  targetApps: string[];
}): Promise<ColorRemapState | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<ColorRemapState>("uiflow_update_color_remap_config", {
      enabled: config.enabled,
      strength: config.strength,
      targetApps: config.targetApps,
    });
  } catch {
    return null;
  }
}

export async function setPopoutAlwaysOnTop(pinned: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_set_popout_always_on_top", { pinned });
  } catch {
    // ignore
  }
}
