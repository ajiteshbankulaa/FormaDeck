import type { DaemonSnapshot, EdgeRailConfig } from "./types";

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

export interface ResolveResult {
  ok: boolean;
  error?: string;
}

export interface ProjectInfo {
  name: string;
  path: string;
  branch: string;
  changedFiles: number;
  lastCommit: string;
  isGit: boolean;
}

export interface DeployTargetInfo {
  provider: string;
  configFile: string;
}

export interface CloudRunInfo {
  id: string;
  title: string;
  status: string;
  conclusion: string;
  branch: string;
  url: string;
  updatedAt: string;
}

export interface DockerContainerInfo {
  name: string;
  status: string;
  image: string;
  running: boolean;
}

export interface ListeningPortInfo {
  port: number;
  pid: number;
  processName: string;
  url: string;
}

export interface DeploymentsSnapshot {
  repoRoot: string;
  targets: DeployTargetInfo[];
  ciRuns: CloudRunInfo[];
  localPorts: ListeningPortInfo[];
  dockerContainers: DockerContainerInfo[];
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

export type QuickCommandTarget = "shell" | "codex" | "gemini" | "claude" | "opencode" | "copilot" | "cursor-agent";

export interface LiveActivitySnapshot {
  runningApps: string[];
  terminalTasks: LiveTerminalTask[];
  agentSessions: LiveAgentSession[];
  dockerContainers: DockerContainerInfo[];
  listeningPorts: ListeningPortInfo[];
  git: { branch: string; changedFiles: number; root: string } | null;
  recentEvents: LiveHookEvent[];
  pendingEscalations: unknown[];
  checkedAt: string;
}

export async function fetchDaemonSnapshot(): Promise<DaemonSnapshot> {
  if (!isTauriRuntime()) {
    return offlineSnapshot("Browser preview — desktop bridge inactive.");
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const raw = await invoke<unknown>("uiflow_ipc_snapshot");
    return normalizeSnapshot(raw, "Control bridge returned an empty snapshot.");
  } catch (error) {
    return offlineSnapshot(toErrorMessage(error, "Could not reach the FormaDeck bridge."));
  }
}

export async function resolveEscalationViaDaemon(
  source: "embedded" | "daemon",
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
      source,
      requestId,
      approved,
      note: note && note.trim() ? note.trim() : null,
    });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Escalation resolve failed.") };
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

export async function fetchProjects(): Promise<ProjectInfo[]> {
  if (!isTauriRuntime()) return [];
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<ProjectInfo[]>("uiflow_list_projects");
  } catch {
    return [];
  }
}

export async function fetchDeploymentsStatus(
  repoRoot?: string | null,
): Promise<DeploymentsSnapshot | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<DeploymentsSnapshot>("uiflow_deployments_status", {
      repoRoot: repoRoot ?? null,
    });
  } catch {
    return null;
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

export async function openExternalUrlNative(url: string): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required to open URLs." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<string>("uiflow_open_external_url", { url });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed opening URL.") };
  }
}

export async function getRailConfig(): Promise<EdgeRailConfig | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EdgeRailConfig>("uiflow_get_rail_config");
  } catch {
    return null;
  }
}

export async function updateRailConfig(config: EdgeRailConfig): Promise<EdgeRailConfig | null> {
  if (!isTauriRuntime()) return null;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EdgeRailConfig>("uiflow_update_rail_config", { config });
  } catch {
    return null;
  }
}

export async function setRailExpanded(expanded: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_set_rail_expanded", { expanded });
  } catch {
    // ignore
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

export interface CustomSessionSource {
  id: string;
  name: string;
  folderPath: string;
  projectHint?: string | null;
  cliTarget?: string | null;
}

export interface SyncedAgentSession {
  source: string;
  sessionId: string;
  shortId: string;
  projectPath: string | null;
  projectName: string;
  status: "active" | "question" | "idle" | string;
  summary: string;
  lastMessage: string;
  needsReply: boolean;
  resumableCli: string | null;
  updatedSecsAgo: number;
  updatedAtMs: number;
  transcriptPath: string | null;
}

export async function scanAllSessions(
  customSources: CustomSessionSource[] = [],
): Promise<SyncedAgentSession[]> {
  if (!isTauriRuntime()) return [];
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<SyncedAgentSession[]>("uiflow_scan_all_sessions", {
      customSources,
    });
  } catch {
    return [];
  }
}

export async function readSessionFile(
  path: string,
  customRoots: string[] = [],
): Promise<{ ok: true; entries: SessionTranscriptEntry[] } | { ok: false; error: string }> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop app required for transcripts." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const entries = await invoke<SessionTranscriptEntry[]>("uiflow_read_session_file", {
      path,
      customRoots,
    });
    return { ok: true, entries };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Failed reading session file.") };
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

export async function quitAppNative(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_quit_app");
  } catch {
    // ignore
  }
}
