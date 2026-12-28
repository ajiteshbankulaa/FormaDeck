import { useMemo, useState, type FormEvent } from "react";
import { statusLabel, type Policy } from "../../lib/control";
import type {
  GitDetailsSnapshot,
  ProjectGovernanceSnapshot,
  ProjectInfo,
  ProjectPolicy,
  QuickCommandTarget,
  SyncedAgentSession,
} from "../../lib/daemon";
import {
  saveProjectPolicy,
  scanProjectGovernance,
  syncProjectRules,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { Diff, totals } from "../Review";
import {
  folderName,
  formatAge,
  matchesProject,
  normalizePath,
  type ChatThread,
  type RailThemeClasses,
} from "./types";

interface FolderItem {
  id: string;
  name: string;
  path: string | null;
  branch: string;
  pinned: boolean;
  managedThreads: ChatThread[];
  externalSessions: SyncedAgentSession[];
  failedCount: number;
  questionCount: number;
  runningCount: number;
  changedFiles: number;
  latestUpdatedMs: number;
}

interface FolderTreeViewProps {
  theme: RailThemeClasses;
  projects: ProjectInfo[];
  pinnedProjects: string[];
  hiddenProjects: string[];
  onTogglePinProject: (path: string) => void;
  onHideProject: (path: string) => void;
  activeRepoRoot: string | null;
  gitDetails: GitDetailsSnapshot | null;
  threads: ChatThread[];
  syncedSessions: SyncedAgentSession[];
  dismissedExternal: Record<string, number>;
  expandedFolders: Record<string, boolean>;
  onToggleFolder: (id: string, path: string | null, currentlyExpanded: boolean) => void;
  onSelectRepo: (path: string) => void;
  onNewChatInFolder: (path: string | null) => void;
  onOpenThread: (thread: ChatThread) => void;
  onOpenSession: (session: SyncedAgentSession) => void;
  onOpenReview: () => void;
  onRefresh: () => void;
  // Inline task / parallel review launcher
  targetOptions: QuickCommandTarget[];
  showSpawn: boolean;
  onToggleSpawn: (folderPath: string | null) => void;
  fleetMode: boolean;
  onFleetModeChange: (v: boolean) => void;
  fleet: QuickCommandTarget[];
  onFleetChange: (next: QuickCommandTarget[]) => void;
  installed: QuickCommandTarget[];
  spawnTarget: QuickCommandTarget;
  onSpawnTargetChange: (t: QuickCommandTarget) => void;
  spawnBranch: string;
  onSpawnBranchChange: (b: string) => void;
  spawnPrompt: string;
  onSpawnPromptChange: (p: string) => void;
  dependency: string;
  onDependencyChange: (d: string) => void;
  policy: Policy;
  onPolicyChange: (p: Policy) => void;
  onSpawnTask: (e: FormEvent) => void;
  // Git & Worktrees inside the active folder
  selectedDiffFile: string | null;
  diffLoading: boolean;
  fileDiffText: string;
  onViewDiff: (path: string) => void;
  showWtForm: boolean;
  onToggleWtForm: () => void;
  newWtBranch: string;
  onNewWtBranchChange: (val: string) => void;
  busyKey: string | null;
  onCreateWorktree: (e: FormEvent) => void;
  onRemoveWorktree: (path: string, branch: string) => void;
  commitMsg: string;
  onCommitMsgChange: (val: string) => void;
  onCommit: (e: FormEvent) => void;
}

export function FolderTreeView(props: FolderTreeViewProps) {
  const {
    theme,
    projects,
    pinnedProjects,
    hiddenProjects,
    onTogglePinProject,
    onHideProject,
    activeRepoRoot,
    gitDetails,
    threads,
    syncedSessions,
    dismissedExternal,
    expandedFolders,
    onToggleFolder,
    onSelectRepo,
    onNewChatInFolder,
    onOpenThread,
    onOpenSession,
    onOpenReview,
    onRefresh,
    targetOptions,
    showSpawn,
    onToggleSpawn,
    fleetMode,
    onFleetModeChange,
    fleet,
    onFleetChange,
    installed,
    spawnTarget,
    onSpawnTargetChange,
    spawnBranch,
    onSpawnBranchChange,
    spawnPrompt,
    onSpawnPromptChange,
    dependency,
    onDependencyChange,
    policy,
    onPolicyChange,
    onSpawnTask,
    selectedDiffFile,
    diffLoading,
    fileDiffText,
    onViewDiff,
    showWtForm,
    onToggleWtForm,
    newWtBranch,
    onNewWtBranchChange,
    busyKey,
    onCreateWorktree,
    onRemoveWorktree,
    commitMsg,
    onCommitMsgChange,
    onCommit,
  } = props;

  const { mutedCls, hoverBg } = theme;
  const [gitOpenFor, setGitOpenFor] = useState<string | null>(null);
  const [govOpenFor, setGovOpenFor] = useState<string | null>(null);
  const [govData, setGovData] = useState<Record<string, ProjectGovernanceSnapshot>>({});
  const [govMsg, setGovMsg] = useState<string>("");

  const pinnedSet = useMemo(() => new Set(pinnedProjects.map(normalizePath)), [pinnedProjects]);
  const hiddenSet = useMemo(() => new Set(hiddenProjects.map(normalizePath)), [hiddenProjects]);

  const openGovernance = (folderId: string, path: string) => {
    if (govOpenFor === folderId) {
      setGovOpenFor(null);
      return;
    }
    setGovOpenFor(folderId);
    setGovMsg("");
    void scanProjectGovernance(path).then((res) => {
      if (res.ok) setGovData((prev) => ({ ...prev, [folderId]: res.data }));
      else setGovMsg(res.error);
    });
  };

  const persistGovPolicy = (folderId: string, path: string, next: ProjectPolicy) => {
    setGovData((prev) =>
      prev[folderId] ? { ...prev, [folderId]: { ...prev[folderId]!, policy: next } } : prev,
    );
    void saveProjectPolicy(path, next).then((res) => {
      if (res.ok) {
        setGovData((prev) =>
          prev[folderId] ? { ...prev, [folderId]: { ...prev[folderId]!, policy: res.policy } } : prev,
        );
        setGovMsg(`Saved · ${res.policy.profile} (${res.policy.maxRuntimeSecs}s, $${res.policy.spendCapUsd.toFixed(0)})`);
      } else {
        setGovMsg(res.error);
      }
    });
  };

  const folders = useMemo<FolderItem[]>(() => {
    const resumedIds = new Set(threads.map((t) => t.session).filter(Boolean));
    const dedupedExternal = syncedSessions.filter((s) => !resumedIds.has(s.sessionId));

    const map = new Map<string, FolderItem>();
    const ensure = (id: string, name: string, path: string | null, branch = "", changedFiles = 0) => {
      let existing = map.get(id);
      if (!existing) {
        existing = {
          id,
          name,
          path,
          branch,
          pinned: path ? pinnedSet.has(normalizePath(path)) : false,
          managedThreads: [],
          externalSessions: [],
          failedCount: 0,
          questionCount: 0,
          runningCount: 0,
          changedFiles,
          latestUpdatedMs: 0,
        };
        map.set(id, existing);
      }
      return existing;
    };

    for (const p of projects) {
      if (hiddenSet.has(normalizePath(p.path))) continue;
      ensure(normalizePath(p.path), p.name, p.path, p.branch, p.changedFiles);
    }

    const findFolderForPath = (path: string | null | undefined): FolderItem => {
      if (path) {
        for (const p of projects) {
          if (matchesProject(path, p.path)) {
            return ensure(normalizePath(p.path), p.name, p.path, p.branch, p.changedFiles);
          }
        }
        const norm = normalizePath(path);
        return ensure(norm, folderName(path), path);
      }
      return ensure("__other__", projects.length > 0 ? "Other Chats" : "Workspace", null);
    };

    for (const t of threads) {
      if (t.cwd && hiddenSet.has(normalizePath(t.cwd))) continue;
      const f = findFolderForPath(t.cwd);
      f.managedThreads.push(t);
      if (t.state === "failure" && !t.seen) f.failedCount += 1;
      if (t.state === "question" && !t.seen) f.questionCount += 1;
      if (t.state === "running" && t.target !== "shell") f.runningCount += 1;
      f.latestUpdatedMs = Math.max(f.latestUpdatedMs, t.updated ?? 0);
    }

    for (const s of dedupedExternal) {
      if (s.projectPath && hiddenSet.has(normalizePath(s.projectPath))) continue;
      const f = findFolderForPath(s.projectPath);
      f.externalSessions.push(s);
      const extKey = `${s.source}:${s.sessionId}`;
      const isPending = s.needsReply && (dismissedExternal[extKey] ?? 0) < s.updatedAtMs;
      if (isPending) f.questionCount += 1;
      if (s.status === "active") f.runningCount += 1;
      f.latestUpdatedMs = Math.max(f.latestUpdatedMs, s.updatedAtMs);
    }

    if (map.size === 0) {
      ensure("__other__", "Workspace", null);
    }

    return [...map.values()].sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      const aAtt = a.failedCount * 100 + a.questionCount * 10;
      const bAtt = b.failedCount * 100 + b.questionCount * 10;
      if (aAtt !== bAtt) return bAtt - aAtt;
      if (a.runningCount !== b.runningCount) return b.runningCount - a.runningCount;
      if (a.id === "__other__" && b.id !== "__other__") return 1;
      if (b.id === "__other__" && a.id !== "__other__") return -1;
      if (a.latestUpdatedMs !== b.latestUpdatedMs) return b.latestUpdatedMs - a.latestUpdatedMs;
      return a.name.localeCompare(b.name);
    });
  }, [projects, threads, syncedSessions, dismissedExternal, pinnedSet, hiddenSet]);

  const changes = gitDetails && totals(gitDetails);
  const canAllowEdits = spawnTarget === "codex";

  return (
    <div data-testid="folder-tree" className="px-2.5 py-2 space-y-1">
      {/* Quiet section header */}
      <div className="flex items-center justify-between gap-2 px-1.5 pb-1">
        <span className={cn("text-[12px] font-medium", mutedCls)}>
          Projects <span className="font-mono text-[11px] opacity-75">{folders.length}</span>
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => onToggleSpawn(activeRepoRoot)}
            className="fd-pill py-1"
          >
            {showSpawn ? "Cancel" : "+ New task"}
          </button>
          <button
            type="button"
            aria-label="Refresh projects"
            onClick={onRefresh}
            className="fd-icon-btn h-7 w-7"
          >
            <Icon name="refresh" className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Inline task / parallel review launcher */}
      {showSpawn ? (
        <div className="px-0.5 pb-2">
          <form
            onSubmit={onSpawnTask}
            className="space-y-2.5 rounded-xl border p-3"
            style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
          >
            <div className="fd-seg-track">
              <button
                type="button"
                className="fd-seg-item"
                aria-pressed={!fleetMode}
                onClick={() => onFleetModeChange(false)}
              >
                Single task
              </button>
              <button
                type="button"
                className="fd-seg-item"
                aria-pressed={fleetMode}
                onClick={() => onFleetModeChange(true)}
              >
                Parallel review
              </button>
            </div>
            {fleetMode ? (
              <div className="flex flex-wrap gap-1.5">
                {targetOptions.filter((t) => t !== "shell").map((agent) => {
                  const checked = fleet.includes(agent);
                  const disabled = !installed.includes(agent);
                  return (
                    <label
                      key={agent}
                      className={cn(
                        "fd-pill cursor-pointer text-[11.5px]",
                        disabled && "opacity-40 cursor-not-allowed",
                      )}
                      style={
                        checked
                          ? { background: "var(--fd-pill-active)", borderColor: "var(--fd-border-strong)" }
                          : undefined
                      }
                    >
                      <input
                        type="checkbox"
                        aria-label={agent}
                        disabled={disabled}
                        checked={checked}
                        onChange={(e) =>
                          onFleetChange(
                            e.target.checked ? [...fleet, agent] : fleet.filter((a) => a !== agent),
                          )
                        }
                      />
                      <span>{agent}</span>
                    </label>
                  );
                })}
              </div>
            ) : (
              <div className="grid grid-cols-2 gap-1.5">
                <select
                  aria-label="Task agent"
                  value={spawnTarget}
                  onChange={(e) => {
                    const next = e.target.value as QuickCommandTarget;
                    onSpawnTargetChange(next);
                    if (next !== "codex" && policy.writable) {
                      onPolicyChange({ ...policy, writable: false });
                    }
                  }}
                >
                  {targetOptions.map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
                <input
                  aria-label="Worktree branch"
                  placeholder="Branch (optional)"
                  value={spawnBranch}
                  onChange={(e) => onSpawnBranchChange(e.target.value)}
                />
              </div>
            )}
            <textarea
              rows={2}
              placeholder="Describe the task…"
              value={spawnPrompt}
              onChange={(e) => onSpawnPromptChange(e.target.value)}
              className="w-full"
            />
            {!fleetMode ? (
              <div className="grid grid-cols-2 gap-2 text-[11.5px]">
                <label className="space-y-1">
                  <span className={mutedCls}>Runtime limit</span>
                  <input
                    aria-label="Runtime limit"
                    type="number"
                    min={30}
                    max={3600}
                    value={policy.timeout}
                    onChange={(e) => onPolicyChange({ ...policy, timeout: Number(e.target.value) })}
                    className="w-full"
                  />
                </label>
                <label
                  className={cn(
                    "flex items-center gap-1.5 self-end pb-1.5",
                    !canAllowEdits && "opacity-50",
                  )}
                  title={canAllowEdits ? "Allow Codex workspace edits" : "Workspace write mode is supported on Codex only"}
                >
                  <input
                    type="checkbox"
                    disabled={!canAllowEdits}
                    checked={canAllowEdits && policy.writable}
                    onChange={(e) => onPolicyChange({ ...policy, writable: e.target.checked })}
                  />
                  <span>{canAllowEdits ? "Allow edits" : "Allow edits (Codex only)"}</span>
                </label>
              </div>
            ) : null}
            {!fleetMode && threads.some((t) => t.state === "running" || t.state === "complete") ? (
              <select
                aria-label="Queue after thread"
                value={dependency}
                onChange={(e) => onDependencyChange(e.target.value)}
                className="w-full"
              >
                <option value="">Start immediately</option>
                {threads
                  .filter((t) => t.state === "running" || t.state === "complete")
                  .map((t) => (
                    <option key={t.id} value={t.id}>
                      After: {t.title}
                    </option>
                  ))}
              </select>
            ) : null}
            <div className="flex items-center justify-between gap-2">
              <small className={mutedCls}>
                {activeRepoRoot ? folderName(activeRepoRoot) : "Workspace"}
              </small>
              <button
                type="submit"
                disabled={busyKey === "spawn" || !spawnPrompt.trim() || (fleetMode && fleet.length === 0)}
                className="primary"
              >
                {fleetMode
                  ? `Launch ${fleet.length} agents`
                  : dependency
                    ? "Queue handoff"
                    : "Run Task"}
              </button>
            </div>
          </form>
        </div>
      ) : null}

      {/* Boxless collapsible project folders */}
      {folders.map((folder) => {
        const isExpanded =
          expandedFolders[folder.id] ??
          (folders.length === 1 || folder.failedCount > 0 || folder.questionCount > 0 || folder.runningCount > 0);
        const matchesActiveGit =
          gitDetails &&
          folder.path &&
          normalizePath(gitDetails.root) === normalizePath(folder.path);
        const chatTotal = folder.managedThreads.length + folder.externalSessions.length;
        const hasVisibleChats =
          folder.managedThreads.some((t) => t.messages.length > 0 || t.state) ||
          folder.externalSessions.length > 0;
        const gitOpen = gitOpenFor === folder.id;

        return (
          <div key={folder.id} className="folder-group" data-expanded={isExpanded}>
            <div className="folder-row group flex items-center gap-1 px-2 py-1.5 transition-colors">
              <button
                type="button"
                data-testid={`folder-${folder.id}`}
                aria-expanded={isExpanded}
                onClick={() => onToggleFolder(folder.id, folder.path, isExpanded)}
                className="flex min-w-0 flex-1 items-center justify-between gap-2 text-left"
              >
                <div className="flex min-w-0 items-center gap-1.5">
                  <Icon
                    name={isExpanded ? "chevronDown" : "chevronRight"}
                    className={cn("h-3 w-3 shrink-0", mutedCls)}
                  />
                  <Icon name="folder" className={cn("h-3.5 w-3.5 shrink-0", mutedCls)} />
                  <span className="truncate text-[13px] font-medium">{folder.name}</span>
                  {folder.pinned ? (
                    <Icon name="star" className="h-3 w-3 shrink-0 text-[#fbbf24]" />
                  ) : null}
                  {folder.branch ? (
                    <span className="fd-branch-pill shrink-0">{folder.branch}</span>
                  ) : null}
                </div>

                <div className="flex shrink-0 items-center gap-2 font-mono text-[11px]">
                  {folder.failedCount > 0 ? (
                    <span className="text-[#ff6b7a]" title={`${folder.failedCount} failed`}>
                      ▲ {folder.failedCount}
                    </span>
                  ) : null}
                  {folder.questionCount > 0 ? (
                    <span className="text-[#38bdf8]" title={`${folder.questionCount} waiting for reply`}>
                      ? {folder.questionCount}
                    </span>
                  ) : null}
                  {folder.runningCount > 0 ? (
                    <span className="text-[#a78bfa]" title={`${folder.runningCount} running`}>
                      ◌ {folder.runningCount}
                    </span>
                  ) : null}
                  {folder.failedCount === 0 &&
                  folder.questionCount === 0 &&
                  folder.runningCount === 0 &&
                  chatTotal > 0 ? (
                    <span className={mutedCls}>{chatTotal}</span>
                  ) : null}
                  {folder.changedFiles > 0 ? (
                    <span
                      className="inline-flex items-center gap-1"
                      style={{ color: "var(--fd-muted)" }}
                      title={`${folder.changedFiles} changed files`}
                    >
                      <span
                        className="inline-block h-1.5 w-1.5 rounded-full"
                        style={{ background: "var(--fd-warn)" }}
                      />
                      {folder.changedFiles}
                    </span>
                  ) : null}
                </div>
              </button>

              {folder.path ? (
                <div className="hidden shrink-0 items-center gap-0.5 group-hover:flex group-focus-within:flex">
                  <button
                    type="button"
                    aria-label={folder.pinned ? `Unpin ${folder.name}` : `Pin ${folder.name}`}
                    title={folder.pinned ? "Unpin project" : "Pin project"}
                    onClick={(e) => {
                      e.stopPropagation();
                      onTogglePinProject(folder.path!);
                    }}
                    className="fd-icon-btn h-6 w-6"
                  >
                    <Icon
                      name="star"
                      className={cn("h-3 w-3", folder.pinned && "text-[#fbbf24]")}
                    />
                  </button>
                  <button
                    type="button"
                    aria-label={`Hide ${folder.name}`}
                    title="Hide project (restore in Settings)"
                    onClick={(e) => {
                      e.stopPropagation();
                      onHideProject(folder.path!);
                    }}
                    className="fd-icon-btn h-6 w-6"
                  >
                    <Icon name="eyeOff" className="h-3 w-3" />
                  </button>
                </div>
              ) : null}
            </div>

            {isExpanded ? (
              <div className="pb-2 pl-6 pr-1 pt-1">
                {/* Airy boxless chat items */}
                {!hasVisibleChats ? (
                  <p className={cn("px-2 py-1 text-[12px]", mutedCls)}>
                    No chats yet in {folder.name}.
                  </p>
                ) : (
                  <ul className="space-y-0.5">
                    {folder.managedThreads
                      .filter((t) => t.messages.length > 0 || t.state)
                      .map((t) => {
                        const dotColor =
                          t.state === "failure"
                            ? "var(--fd-err)"
                            : t.state === "question"
                              ? "var(--fd-info)"
                              : t.state === "running"
                                ? "var(--fd-working)"
                                : t.state === "complete"
                                  ? "var(--fd-ok)"
                                  : "var(--fd-muted)";
                        return (
                          <li key={t.id}>
                            <button
                              type="button"
                              onClick={() => onOpenThread(t)}
                              className={cn(
                                "flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left transition-colors",
                                hoverBg,
                              )}
                            >
                              <div className="flex min-w-0 flex-1 items-center gap-2">
                                <span
                                  className="inline-block h-1.5 w-1.5 shrink-0 rounded-full"
                                  style={{ background: dotColor }}
                                />
                                <div className="min-w-0 flex-1">
                                  <div className="truncate text-[12.5px] font-medium">{t.title}</div>
                                  <div className={cn("truncate text-[11px]", mutedCls)}>
                                    {t.target} · {t.state ? statusLabel[t.state] : "Ready"}
                                  </div>
                                </div>
                              </div>
                              {t.updated ? (
                                <span className={cn("shrink-0 font-mono text-[10.5px]", mutedCls)}>
                                  {shortAge(t.updated)}
                                </span>
                              ) : null}
                            </button>
                          </li>
                        );
                      })}

                    {folder.externalSessions.map((s) => {
                      const extKey = `${s.source}:${s.sessionId}`;
                      const isPending =
                        s.needsReply && (dismissedExternal[extKey] ?? 0) < s.updatedAtMs;
                      const dotColor = isPending
                        ? "var(--fd-info)"
                        : s.status === "active"
                          ? "var(--fd-working)"
                          : "var(--fd-muted)";
                      return (
                        <li key={extKey}>
                          <button
                            type="button"
                            onClick={() => onOpenSession(s)}
                            className={cn(
                              "flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left transition-colors",
                              hoverBg,
                            )}
                          >
                            <div className="flex min-w-0 flex-1 items-center gap-2">
                              <span
                                className="inline-block h-1.5 w-1.5 shrink-0 rounded-full"
                                style={{ background: dotColor }}
                              />
                              <div className="min-w-0 flex-1">
                                <div className="truncate text-[12.5px] font-medium">{s.summary}</div>
                                <div className={cn("truncate text-[11px]", mutedCls)}>
                                  {s.source} · {isPending ? "Needs reply" : s.status === "active" ? "Running" : "Idle"}
                                </div>
                              </div>
                            </div>
                            <span className={cn("shrink-0 font-mono text-[10.5px]", mutedCls)}>
                              {formatAge(s.updatedSecsAgo)}
                            </span>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                )}

                {/* Compact inline folder actions */}
                <div className={cn("mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 px-2 py-1 text-[11.5px]", mutedCls)}>
                  <button
                    type="button"
                    onClick={() => onNewChatInFolder(folder.path)}
                    className="inline-flex items-center gap-0.5 font-medium hover:opacity-100"
                    style={{ color: "var(--fd-text)" }}
                  >
                    <Icon name="plus" className="h-3 w-3" />
                    <span>New chat</span>
                  </button>
                  {folder.path && matchesActiveGit && changes ? (
                    <button
                      type="button"
                      onClick={() => {
                        onSelectRepo(folder.path!);
                        onOpenReview();
                      }}
                      className="inline-flex items-center gap-1 hover:underline"
                    >
                      <span>Changes ({gitDetails.files.length})</span>
                      <em>+{changes.plus}</em>
                      <i>−{changes.minus}</i>
                    </button>
                  ) : null}
                  {folder.path ? (
                    <button
                      type="button"
                      onClick={() => {
                        onSelectRepo(folder.path!);
                        setGitOpenFor(gitOpen ? null : folder.id);
                      }}
                      className="hover:underline"
                    >
                      {gitOpen ? "Hide Git" : "Git"}
                    </button>
                  ) : null}
                  {folder.path ? (
                    <button
                      type="button"
                      onClick={() => openGovernance(folder.id, folder.path!)}
                      className="hover:underline"
                    >
                      {govOpenFor === folder.id ? "Hide Policy" : "Policy"}
                    </button>
                  ) : null}
                </div>

                {/* Collapsible Project Tools & Editable Policy Hub */}
                {govOpenFor === folder.id && folder.path ? (
                  <div
                    className="mt-1.5 space-y-2.5 rounded-xl border p-2.5 text-[11.5px]"
                    style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
                  >
                    {(() => {
                      const snap = govData[folder.id];
                      const currentPolicy: ProjectPolicy = snap?.policy ?? {
                        profile: "safe-edit",
                        maxRuntimeSecs: 600,
                        spendCapUsd: 5,
                        allowShell: true,
                      };
                      const existingSource = snap?.rules.find(
                        (r) =>
                          ["AGENTS.md", "CLAUDE.md", ".cursorrules"].includes(r.name) && r.exists,
                      );
                      return (
                        <>
                          <div className="space-y-1">
                            <div className="flex items-center justify-between">
                              <span className={cn("font-medium", mutedCls)}>Agent rules &amp; MCP</span>
                              {existingSource ? (
                                <button
                                  type="button"
                                  onClick={() => {
                                    void syncProjectRules(folder.path!, existingSource.name, [
                                      "AGENTS.md",
                                      "CLAUDE.md",
                                      ".cursorrules",
                                      ".github/copilot-instructions.md",
                                    ]).then((res) => {
                                      setGovMsg(
                                        res.ok
                                          ? `Synced ${existingSource.name} → ${res.count} file(s)`
                                          : res.error,
                                      );
                                      void scanProjectGovernance(folder.path!).then((s) => {
                                        if (s.ok) setGovData((prev) => ({ ...prev, [folder.id]: s.data }));
                                      });
                                    });
                                  }}
                                  className="fd-pill py-0.5 text-[10.5px]"
                                >
                                  Sync {existingSource.name}
                                </button>
                              ) : null}
                            </div>
                            <div className="flex flex-wrap gap-1.5">
                              {(snap?.rules ?? []).map((r) => (
                                <span
                                  key={r.name}
                                  className="fd-tag-pill"
                                  style={r.exists ? { color: "var(--fd-ok)" } : undefined}
                                >
                                  {r.exists ? "✓ " : "○ "}
                                  {r.name}
                                </span>
                              ))}
                            </div>
                            {snap && snap.mcpServers.length > 0 ? (
                              <div className={cn("text-[11px]", mutedCls)}>
                                MCP: <span className="font-mono">{snap.mcpServers.join(", ")}</span>
                              </div>
                            ) : null}
                          </div>

                          <div
                            className="space-y-2 border-t pt-2"
                            style={{ borderColor: "var(--fd-border)" }}
                          >
                            <div className={cn("font-medium", mutedCls)}>Enforced policy</div>
                            <div className="fd-seg-track">
                              {(["review-only", "safe-edit", "autonomous"] as ProjectPolicy["profile"][]).map(
                                (prof) => (
                                  <button
                                    key={prof}
                                    type="button"
                                    aria-pressed={currentPolicy.profile === prof}
                                    onClick={() =>
                                      persistGovPolicy(folder.id, folder.path!, {
                                        ...currentPolicy,
                                        profile: prof,
                                        allowShell: prof === "review-only" ? false : currentPolicy.allowShell,
                                      })
                                    }
                                    className="fd-seg-item py-1 text-[11px]"
                                  >
                                    {prof === "review-only"
                                      ? "Review"
                                      : prof === "safe-edit"
                                        ? "Safe Edit"
                                        : "Auto"}
                                  </button>
                                ),
                              )}
                            </div>
                            <div className="grid grid-cols-2 gap-2">
                              <label className="space-y-0.5">
                                <span className={cn("text-[10.5px]", mutedCls)}>Spend cap (USD)</span>
                                <input
                                  aria-label={`Spend cap for ${folder.name}`}
                                  type="number"
                                  min={0}
                                  max={500}
                                  step={1}
                                  value={currentPolicy.spendCapUsd}
                                  onChange={(e) =>
                                    persistGovPolicy(folder.id, folder.path!, {
                                      ...currentPolicy,
                                      spendCapUsd: Number(e.target.value),
                                    })
                                  }
                                  className="w-full py-1 text-[11px]"
                                />
                              </label>
                              <label className="space-y-0.5">
                                <span className={cn("text-[10.5px]", mutedCls)}>Timeout (secs)</span>
                                <input
                                  aria-label={`Timeout for ${folder.name}`}
                                  type="number"
                                  min={30}
                                  max={14400}
                                  step={30}
                                  value={currentPolicy.maxRuntimeSecs}
                                  onChange={(e) =>
                                    persistGovPolicy(folder.id, folder.path!, {
                                      ...currentPolicy,
                                      maxRuntimeSecs: Number(e.target.value),
                                    })
                                  }
                                  className="w-full py-1 text-[11px]"
                                />
                              </label>
                            </div>
                            <label className="between cursor-pointer text-[11.5px]">
                              <span>Allow shell commands</span>
                              <span className="fd-switch">
                                <input
                                  type="checkbox"
                                  checked={currentPolicy.allowShell}
                                  onChange={(e) =>
                                    persistGovPolicy(folder.id, folder.path!, {
                                      ...currentPolicy,
                                      allowShell: e.target.checked,
                                    })
                                  }
                                />
                                <span className="fd-switch-thumb" />
                              </span>
                            </label>
                          </div>
                          {govMsg ? (
                            <div className="text-[11px]" style={{ color: "var(--fd-text)" }}>
                              {govMsg}
                            </div>
                          ) : null}
                        </>
                      );
                    })()}
                  </div>
                ) : null}

                {/* Collapsible Git & Worktrees inside the folder */}
                {gitOpen && folder.path && matchesActiveGit ? (
                  <div
                    className="mt-1.5 space-y-2 rounded-xl border p-2.5"
                    style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
                  >
                    <div className="flex items-center justify-between text-[11.5px]">
                      <span className={cn("font-medium", mutedCls)}>
                        Worktrees ({gitDetails.worktrees.length})
                      </span>
                      <button
                        type="button"
                        onClick={onToggleWtForm}
                        className="fd-pill py-0.5 text-[10.5px]"
                      >
                        {showWtForm ? "Cancel" : "+ Worktree"}
                      </button>
                    </div>
                    {showWtForm ? (
                      <form onSubmit={onCreateWorktree} className="flex gap-1.5">
                        <input
                          value={newWtBranch}
                          onChange={(e) => onNewWtBranchChange(e.target.value)}
                          placeholder="branch-name"
                          className="min-w-0 flex-1"
                        />
                        <button type="submit" disabled={busyKey === "wt-new"} className="primary">
                          Add
                        </button>
                      </form>
                    ) : null}
                    <ul className="space-y-0.5 text-[11.5px]">
                      {gitDetails.worktrees.map((wt) => (
                        <li key={wt.path} className="flex items-center justify-between gap-2 py-1">
                          <span className="truncate font-mono">{wt.branch}</span>
                          {!wt.isMain ? (
                            <button
                              type="button"
                              aria-label={`Remove worktree ${wt.branch}`}
                              onClick={() => onRemoveWorktree(wt.path, wt.branch)}
                              className={cn("hover:text-[#ff6b7a]", mutedCls)}
                            >
                              <Icon name="trash" className="h-3 w-3" />
                            </button>
                          ) : (
                            <span className="fd-tag-pill">main</span>
                          )}
                        </li>
                      ))}
                    </ul>

                    {gitDetails.files.length > 0 ? (
                      <div className="space-y-1 border-t pt-2" style={{ borderColor: "var(--fd-border)" }}>
                        <div className="flex items-center justify-between text-[11px]">
                          <span className={cn("font-medium", mutedCls)}>
                            Changed files ({gitDetails.files.length})
                          </span>
                          {gitDetails.files.length > 6 ? (
                            <button
                              type="button"
                              onClick={onOpenReview}
                              className="hover:underline"
                            >
                              View all
                            </button>
                          ) : null}
                        </div>
                        {gitDetails.files.slice(0, 6).map((f) => (
                          <div key={f.path}>
                            <button
                              type="button"
                              onClick={() => onViewDiff(f.path)}
                              className="file-row text-[11.5px]"
                            >
                              <span className="truncate font-mono">{f.path}</span>
                              <code>{f.status}</code>
                            </button>
                            {selectedDiffFile === f.path ? (
                              diffLoading ? (
                                <p className={cn("py-1 text-[11px]", mutedCls)}>Loading diff…</p>
                              ) : (
                                <Diff text={fileDiffText} />
                              )
                            ) : null}
                          </div>
                        ))}
                        <form onSubmit={onCommit} className="flex gap-1.5 pt-1">
                          <input
                            value={commitMsg}
                            onChange={(e) => onCommitMsgChange(e.target.value)}
                            placeholder="Commit message…"
                            className="min-w-0 flex-1"
                          />
                          <button
                            type="submit"
                            disabled={busyKey === "commit" || !commitMsg.trim()}
                            className="primary"
                          >
                            Commit
                          </button>
                        </form>
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

function shortAge(timestampMs: number): string {
  const secs = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000));
  return formatAge(secs);
}
