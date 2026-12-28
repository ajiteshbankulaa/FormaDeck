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

export type QuickCommandTarget =
  | "shell"
  | "codex"
  | "gemini"
  | "claude"
  | "opencode"
  | "copilot"
  | "cursor-agent"
  | "antigravity"
  | "freebuff"
  | (string & {});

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

export interface StructuredQuestion {
  question: string;
  options: string[];
  multiSelect: boolean;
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
  choices?: string[];
  questions?: StructuredQuestion[];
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

// ── Swarm MCP Hub ──────────────────────────────────────────────────────────

export interface FileLockInfo {
  id: string;
  projectPath: string;
  files: string[];
  ownerAgent: string;
  reason: string;
  claimedAtMs: number;
  expiresAtMs: number;
}

export interface BlackboardNoteInfo {
  id: string;
  projectPath: string;
  authorAgent: string;
  kind: string;
  body: string;
  tags: string[];
  createdAtMs: number;
}

export interface SwarmQuestionInfo {
  id: string;
  projectPath: string;
  agent: string;
  question: string;
  choices: string[];
  fallbackIfAway?: string | null;
  status: string;
  answer?: string | null;
  createdAtMs: number;
  answeredAtMs?: number | null;
}

export interface VerificationReceiptInfo {
  command: string;
  ok: boolean;
  exitCode: number;
  summary: string;
  hash: string;
  verifiedAtMs: number;
}

export interface SwarmHandoffInfo {
  id: string;
  projectPath: string;
  fromAgent: string;
  toAgent: string;
  spec: string;
  files: string[];
  verifyCmd?: string | null;
  status: string;
  receipt?: VerificationReceiptInfo | null;
  createdAtMs: number;
}

export interface AuditEntryInfo {
  id: string;
  seq: number;
  prevHash: string;
  hash: string;
  timestampMs: number;
  actor: string;
  action: string;
  projectPath: string;
  summary: string;
}

export interface SwarmSnapshot {
  mode: "hitl" | "autonomous";
  endpoint: string;
  connectedAgents: string[];
  lastActivityMs: number;
  locks: FileLockInfo[];
  notes: BlackboardNoteInfo[];
  questions: SwarmQuestionInfo[];
  handoffs: SwarmHandoffInfo[];
  audit: AuditEntryInfo[];
}

export const EMPTY_SWARM_SNAPSHOT: SwarmSnapshot = {
  mode: "hitl",
  endpoint: "http://127.0.0.1:17779/mcp",
  connectedAgents: [],
  lastActivityMs: 0,
  locks: [],
  notes: [],
  questions: [],
  handoffs: [],
  audit: [],
};

export interface ProjectScriptInfo {
  name: string;
  command: string;
  kind: "server" | "check";
}

export async function isRepoMcpConnected(repoRoot: string | null): Promise<boolean> {
  if (!isTauriRuntime() || !repoRoot?.trim()) return false;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<boolean>("uiflow_swarm_repo_connected", { repoRoot });
  } catch {
    return false;
  }
}

export async function connectRepoMcp(
  repoRoot: string,
): Promise<{ ok: true; path: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required to write .mcp.json." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const path = await invoke<string>("uiflow_swarm_connect_repo", { repoRoot });
    return { ok: true, path };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed connecting repo") };
  }
}

export async function fetchProjectScripts(
  repoRoot: string | null,
): Promise<ProjectScriptInfo[]> {
  if (!isTauriRuntime()) return [];
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<ProjectScriptInfo[]>("uiflow_list_project_scripts", { repoRoot });
  } catch {
    return [];
  }
}

export async function launchProjectScript(
  repoRoot: string,
  scriptName: string,
): Promise<{ ok: true; message: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const message = await invoke<string>("uiflow_launch_project_script", {
      repoRoot,
      scriptName,
    });
    return { ok: true, message };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed launching script") };
  }
}

export async function fetchSwarmSnapshot(): Promise<SwarmSnapshot> {
  if (!isTauriRuntime()) return EMPTY_SWARM_SNAPSHOT;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<SwarmSnapshot>("uiflow_swarm_snapshot");
  } catch {
    return EMPTY_SWARM_SNAPSHOT;
  }
}

export async function setSwarmMode(
  mode: "hitl" | "autonomous",
): Promise<{ ok: true; mode: "hitl" | "autonomous" } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: true, mode };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const next = await invoke<"hitl" | "autonomous">("uiflow_swarm_set_mode", { mode });
    return { ok: true, mode: next };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed to update mode") };
  }
}

export async function releaseSwarmLock(lockId: string): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<boolean>("uiflow_swarm_release_lock", { lockId });
  } catch {
    return false;
  }
}

export async function postSwarmNote(
  projectPath: string,
  authorAgent: string,
  kind: string,
  body: string,
): Promise<{ ok: true; note: BlackboardNoteInfo } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required for blackboard." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const note = await invoke<BlackboardNoteInfo>("uiflow_swarm_post_note", {
      projectPath,
      authorAgent,
      kind,
      body,
    });
    return { ok: true, note };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed posting note") };
  }
}

export async function answerSwarmQuestion(
  id: string,
  answer: string,
): Promise<{ ok: true; question: SwarmQuestionInfo } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const question = await invoke<SwarmQuestionInfo>("uiflow_swarm_answer_question", { id, answer });
    return { ok: true, question };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed answering question") };
  }
}

export async function dismissSwarmQuestion(id: string): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<boolean>("uiflow_swarm_dismiss_question", { id });
  } catch {
    return false;
  }
}

export async function verifySwarmTask(
  projectPath: string,
  command: string,
  handoffId?: string,
): Promise<{ ok: true; receipt: VerificationReceiptInfo } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const receipt = await invoke<VerificationReceiptInfo>("uiflow_swarm_verify_task", {
      projectPath,
      command,
      handoffId: handoffId ?? null,
    });
    return { ok: true, receipt };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Verification failed") };
  }
}

export async function exportSwarmAudit(
  format: "json" | "csv",
): Promise<{ ok: true; data: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const data = await invoke<string>("uiflow_swarm_export_audit", { format });
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Export failed") };
  }
}

// ── Project Governance & Policy ────────────────────────────────────────────

export interface RuleFileStatus {
  name: string;
  path: string;
  exists: boolean;
  bytes: number;
  preview: string;
}

export interface ProjectPolicy {
  profile: "review-only" | "safe-edit" | "autonomous";
  maxRuntimeSecs: number;
  spendCapUsd: number;
  allowShell: boolean;
}

export interface ProjectGovernanceSnapshot {
  repoRoot: string;
  rules: RuleFileStatus[];
  mcpServers: string[];
  policy: ProjectPolicy;
}

export async function scanProjectGovernance(
  repoRoot: string,
): Promise<{ ok: true; data: ProjectGovernanceSnapshot } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const data = await invoke<ProjectGovernanceSnapshot>("uiflow_governance_scan", { repoRoot });
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Governance scan failed") };
  }
}

export async function syncProjectRules(
  repoRoot: string,
  sourceName: string,
  targetNames: string[],
): Promise<{ ok: true; count: number } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const count = await invoke<number>("uiflow_governance_sync_rules", {
      repoRoot,
      sourceName,
      targetNames,
    });
    return { ok: true, count };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Rule sync failed") };
  }
}

export async function getProjectPolicy(repoRoot: string): Promise<ProjectPolicy> {
  const fallback: ProjectPolicy = {
    profile: "safe-edit",
    maxRuntimeSecs: 600,
    spendCapUsd: 5,
    allowShell: true,
  };
  if (!isTauriRuntime() || !repoRoot.trim()) return fallback;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<ProjectPolicy>("uiflow_governance_get_policy", { repoRoot });
  } catch {
    return fallback;
  }
}

export async function saveProjectPolicy(
  repoRoot: string,
  policy: ProjectPolicy,
): Promise<{ ok: true; policy: ProjectPolicy } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: true, policy };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const saved = await invoke<ProjectPolicy>("uiflow_governance_save_policy", { repoRoot, policy });
    return { ok: true, policy: saved };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Policy save failed") };
  }
}

// ── Remote Escalation Bridge ───────────────────────────────────────────────

export interface EscalationConfig {
  enabled: boolean;
  provider: "slack" | "discord" | "webhook";
  webhookUrl: string;
  notifyApprovals: boolean;
  notifyQuestions: boolean;
  notifyFailures: boolean;
}

export const DEFAULT_ESCALATION_CONFIG: EscalationConfig = {
  enabled: false,
  provider: "slack",
  webhookUrl: "",
  notifyApprovals: true,
  notifyQuestions: true,
  notifyFailures: true,
};

export async function getEscalationConfig(): Promise<EscalationConfig> {
  if (!isTauriRuntime()) return DEFAULT_ESCALATION_CONFIG;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EscalationConfig>("uiflow_escalation_get_config");
  } catch {
    return DEFAULT_ESCALATION_CONFIG;
  }
}

export async function saveEscalationConfig(
  config: EscalationConfig,
): Promise<{ ok: true; config: EscalationConfig } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: true, config };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const saved = await invoke<EscalationConfig>("uiflow_escalation_save_config", { config });
    return { ok: true, config: saved };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Invalid escalation config") };
  }
}

export async function sendRemoteEscalation(
  kind: string,
  title: string,
  body: string,
  project: string,
): Promise<{ ok: true } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_escalation_send", { kind, title, body, project });
    return { ok: true };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Remote delivery failed") };
  }
}

// ── Open-Core Licensing & Entitlements ─────────────────────────────────────

export interface EntitlementState {
  tier: "free" | "pro" | "team";
  email: string;
  seats: number;
  expiresAtMs: number;
  active: boolean;
  features: string[];
  billingUrl: string;
}

export const FREE_ENTITLEMENTS: EntitlementState = {
  tier: "free",
  email: "",
  seats: 1,
  expiresAtMs: 0,
  active: true,
  features: ["edge_rail", "session_sync", "attention_queue", "mcp_local_locks"],
  billingUrl: "https://billing.formadeck.dev",
};

export async function getEntitlements(): Promise<EntitlementState> {
  if (!isTauriRuntime()) return FREE_ENTITLEMENTS;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EntitlementState>("uiflow_license_get_entitlements");
  } catch {
    return FREE_ENTITLEMENTS;
  }
}

export async function activateLicense(
  token: string,
): Promise<{ ok: true; state: EntitlementState } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const state = await invoke<EntitlementState>("uiflow_license_activate", { token });
    return { ok: true, state };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Invalid license key") };
  }
}

export async function clearLicense(): Promise<EntitlementState> {
  if (!isTauriRuntime()) return FREE_ENTITLEMENTS;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<EntitlementState>("uiflow_license_clear");
  } catch {
    return FREE_ENTITLEMENTS;
  }
}

// ── Generalist Agent Adapters ──────────────────────────────────────────────

export interface AgentAdapterInfo {
  id: string;
  label: string;
  mode: "stream" | "api" | "interactive";
  installed: boolean;
  resumable: boolean;
  binary?: string | null;
  description: string;
}

export interface CustomAgentSpec {
  id: string;
  label: string;
  binary: string;
  argsTemplate?: string | null;
}

export interface DiscoveredModels {
  modelsByAgent: Record<string, string[]>;
  defaultsByAgent: Record<string, string>;
}

export async function discoverModels(): Promise<DiscoveredModels> {
  if (!isTauriRuntime()) return { modelsByAgent: {}, defaultsByAgent: {} };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<DiscoveredModels>("uiflow_discover_models");
  } catch {
    return { modelsByAgent: {}, defaultsByAgent: {} };
  }
}

export async function discoverAgents(): Promise<AgentAdapterInfo[]> {
  if (!isTauriRuntime()) return [];
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<AgentAdapterInfo[]>("uiflow_discover_agents");
  } catch {
    return [];
  }
}

export async function saveCustomAgent(
  label: string,
  binary: string,
): Promise<{ ok: true; list: CustomAgentSpec[] } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const list = await invoke<CustomAgentSpec[]>("uiflow_save_custom_agent", { label, binary });
    return { ok: true, list };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Failed saving custom agent") };
  }
}

export async function removeCustomAgent(id: string): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_remove_custom_agent", { id });
    return true;
  } catch {
    return false;
  }
}

export async function launchInteractiveAgent(
  agentId: string,
  cwd?: string | null,
  sessionId?: string | null,
): Promise<{ ok: true; message: string } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const message = await invoke<string>("uiflow_launch_interactive_agent", {
      agentId,
      cwd: cwd ?? null,
      sessionId: sessionId ?? null,
    });
    return { ok: true, message };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Launch failed") };
  }
}

export async function streamAntigravityConversation(
  projectPath: string | undefined,
  title: string | undefined,
  model: string | undefined,
  thinking: string | undefined,
  prompt: string,
  previousSessionId: string | undefined,
  timeoutSecs: number,
  onEvent: (event: {
    delta?: string;
    session?: string;
    status?: string;
    tokens?: number;
    questions?: StructuredQuestion[];
  }) => void,
): Promise<void> {
  if (!isTauriRuntime()) {
    throw new Error("Desktop app required for Antigravity.");
  }
  const { Channel, invoke } = await import("@tauri-apps/api/core");
  const channel = new Channel<{
    delta?: string;
    session?: string;
    status?: string;
    tokens?: number;
    questions?: StructuredQuestion[];
  }>();
  channel.onmessage = onEvent;
  await invoke("uiflow_antigravity_stream_conversation", {
    projectPath: projectPath ?? null,
    title: title ?? null,
    model: model ?? null,
    thinking: thinking ?? null,
    prompt,
    previousSessionId: previousSessionId ?? null,
    timeoutSecs,
    channel,
  });
}

export async function createAntigravityConversation(
  projectPath: string | undefined,
  title: string | undefined,
  model: string | undefined,
  thinking: string | undefined,
  prompt: string,
): Promise<{ ok: true; data: Record<string, unknown> } | { ok: false; error: string }> {
  if (!isTauriRuntime()) return { ok: false, error: "Desktop app required." };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const data = await invoke<Record<string, unknown>>("uiflow_antigravity_create_conversation", {
      projectPath: projectPath ?? null,
      title: title ?? null,
      model: model ?? null,
      thinking: thinking ?? null,
      prompt,
    });
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: toErrorMessage(err, "Antigravity launch failed") };
  }
}
