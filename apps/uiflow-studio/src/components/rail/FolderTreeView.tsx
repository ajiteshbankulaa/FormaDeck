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

const TARGET_OPTIONS: QuickCommandTarget[] = [
  "codex",
  "claude",
  "gemini",
  "opencode",
  "copilot",
  "cursor-agent",
  "shell",
];

interface FolderItem {
  id: string;
  name: string;
  path: string | null;
  branch: string;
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
  activeRepoRoot: string | null;
  gitDetails: GitDetailsSnapshot | null;
  threads: ChatThread[];
  syncedSessions: SyncedAgentSession[];
  dismissedExternal: Record<string, number>;
  expandedFolders: Record<string, boolean>;
  onToggleFolder: (id: string, path: string | null) => void;
  onSelectRepo: (path: string) => void;
  onNewChatInFolder: (path: string | null) => void;
  onOpenThread: (thread: ChatThread) => void;
  onOpenSession: (session: SyncedAgentSession) => void;
  onOpenReview: () => void;
  onRefresh: () => void;
  // Inline task / parallel review launcher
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

  const { borderCls, divideCls, mutedCls, subtleBg, hoverBg, accentText } = theme;
  const [gitOpenFor, setGitOpenFor] = useState<string | null>(null);
  const [govOpenFor, setGovOpenFor] = useState<string | null>(null);
  const [govData, setGovData] = useState<Record<string, ProjectGovernanceSnapshot>>({});
  const [govMsg, setGovMsg] = useState<string>("");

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
      const f = findFolderForPath(t.cwd);
      f.managedThreads.push(t);
      if (t.state === "failure" && !t.seen) f.failedCount += 1;
      if (t.state === "question" && !t.seen) f.questionCount += 1;
      if (t.state === "running" && t.target !== "shell") f.runningCount += 1;
      f.latestUpdatedMs = Math.max(f.latestUpdatedMs, t.updated ?? 0);
    }

    for (const s of dedupedExternal) {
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
      const aAtt = a.failedCount * 100 + a.questionCount * 10;
      const bAtt = b.failedCount * 100 + b.questionCount * 10;
      if (aAtt !== bAtt) return bAtt - aAtt;
      if (a.runningCount !== b.runningCount) return b.runningCount - a.runningCount;
      if (a.id === "__other__" && b.id !== "__other__") return 1;
      if (b.id === "__other__" && a.id !== "__other__") return -1;
      if (a.latestUpdatedMs !== b.latestUpdatedMs) return b.latestUpdatedMs - a.latestUpdatedMs;
      return a.name.localeCompare(b.name);
    });
  }, [projects, threads, syncedSessions, dismissedExternal]);

  const changes = gitDetails && totals(gitDetails);

  return (
    <div data-testid="folder-tree" className="divide-y" style={{ borderColor: "var(--line)" }}>
      {/* Section header */}
      <div className="flex items-center justify-between gap-2 px-3 py-2">
        <span className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Projects ({folders.length})
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => onToggleSpawn(activeRepoRoot)}
            className={cn("text-[12px] font-medium", accentText)}
          >
            {showSpawn ? "Cancel" : "＋ New task"}
          </button>
          <button
            type="button"
            aria-label="Refresh projects"
            onClick={onRefresh}
            className={cn("rounded p-0.5", hoverBg, mutedCls)}
          >
            <Icon name="refresh" className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Inline task / parallel review launcher */}
      {showSpawn ? (
        <div className="px-3 py-2">
          <form onSubmit={onSpawnTask} className={cn("launcher space-y-2 border p-2.5", borderCls)}>
            <div className="switcher">
              <button
                type="button"
                aria-pressed={!fleetMode}
                onClick={() => onFleetModeChange(false)}
              >
                Single task
              </button>
              <button
                type="button"
                aria-pressed={fleetMode}
                onClick={() => onFleetModeChange(true)}
              >
                Parallel review
              </button>
            </div>
            {fleetMode ? (
              <div className="fleet-options">
                {TARGET_OPTIONS.filter((t) => t !== "shell").map((agent) => (
                  <label key={agent} className="text-[12px]">
                    <input
                      type="checkbox"
                      aria-label={agent}
                      disabled={!installed.includes(agent)}
                      checked={fleet.includes(agent)}
                      onChange={(e) =>
                        onFleetChange(
                          e.target.checked ? [...fleet, agent] : fleet.filter((a) => a !== agent),
                        )
                      }
                    />
                    <span>{agent}</span>
                  </label>
                ))}
              </div>
            ) : (
              <div className="grid grid-cols-2 gap-1.5">
                <select
                  aria-label="Task agent"
                  value={spawnTarget}
                  onChange={(e) => onSpawnTargetChange(e.target.value as QuickCommandTarget)}
                  className={cn("rounded border px-2 py-1 text-[12px]", borderCls)}
                >
                  {TARGET_OPTIONS.map((t) => (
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
                  className={cn("rounded border px-2 py-1 text-[12px]", borderCls)}
                />
              </div>
            )}
            <textarea
              rows={2}
              placeholder="Describe the task…"
              value={spawnPrompt}
              onChange={(e) => onSpawnPromptChange(e.target.value)}
            />
            {!fleetMode ? (
              <div className="grid grid-cols-2 gap-1.5 text-[11.5px]">
                <label className="space-y-0.5">
                  <span className={mutedCls}>Runtime limit</span>
                  <input
                    aria-label="Runtime limit"
                    type="number"
                    min={30}
                    max={3600}
                    value={policy.timeout}
                    onChange={(e) => onPolicyChange({ ...policy, timeout: Number(e.target.value) })}
                  />
                </label>
                <label className="flex items-center gap-1.5 self-end pb-1">
                  <input
                    type="checkbox"
                    checked={policy.writable}
                    onChange={(e) => onPolicyChange({ ...policy, writable: e.target.checked })}
                  />
                  <span>Allow edits</span>
                </label>
              </div>
            ) : null}
            {!fleetMode && threads.some((t) => t.state === "running" || t.state === "complete") ? (
              <select
                aria-label="Queue after thread"
                value={dependency}
                onChange={(e) => onDependencyChange(e.target.value)}
                className={cn("w-full rounded border px-2 py-1 text-[11.5px]", borderCls)}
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

      {/* Collapsible project folders */}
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
          <div key={folder.id} className="folder-group">
            <button
              type="button"
              data-testid={`folder-${folder.id}`}
              aria-expanded={isExpanded}
              onClick={() => onToggleFolder(folder.id, folder.path)}
              className={cn(
                "folder-row flex w-full items-center justify-between gap-2 px-3 py-2 text-left transition-colors",
                hoverBg,
              )}
            >
              <div className="flex min-w-0 items-center gap-1.5">
                <Icon
                  name={isExpanded ? "chevronDown" : "chevronRight"}
                  className={cn("h-3.5 w-3.5 shrink-0", mutedCls)}
                />
                <Icon name="folder" className={cn("h-3.5 w-3.5 shrink-0", accentText)} />
                <span className="truncate font-semibold">{folder.name}</span>
                {folder.branch ? (
                  <span className={cn("truncate font-mono text-[11px]", mutedCls)}>
                    {folder.branch}
                  </span>
                ) : null}
              </div>

              <div className="flex shrink-0 items-center gap-1.5 font-mono text-[11px]">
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
                {folder.failedCount === 0 && folder.questionCount === 0 && folder.runningCount === 0 && chatTotal > 0 ? (
                  <span className={mutedCls}>{chatTotal}</span>
                ) : null}
                {folder.changedFiles > 0 ? (
                  <span className="text-[#fbbf24]" title={`${folder.changedFiles} changed files`}>
                    {folder.changedFiles}f
                  </span>
                ) : null}
              </div>
            </button>

            {isExpanded ? (
              <div className={cn("border-t pb-1.5 pl-6 pr-2 pt-1", borderCls)}>
                {/* Chats inside this folder */}
                {!hasVisibleChats ? (
                  <p className={cn("px-2 py-1.5 text-[12px]", mutedCls)}>
                    No chats yet in {folder.name}.
                  </p>
                ) : (
                  <ul className="space-y-0.5">
                    {folder.managedThreads
                      .filter((t) => t.messages.length > 0 || t.state)
                      .map((t) => {
                        const statusGlyph =
                          t.state === "failure"
                            ? { g: "▲", cls: "text-[#ff6b7a]" }
                            : t.state === "question"
                              ? { g: "?", cls: "text-[#38bdf8]" }
                              : t.state === "running"
                                ? { g: "◌", cls: "text-[#a78bfa]" }
                                : t.state === "complete"
                                  ? { g: "✓", cls: "text-[#34d399]" }
                                  : { g: "●", cls: mutedCls };
                        return (
                          <li key={t.id}>
                            <button
                              type="button"
                              onClick={() => onOpenThread(t)}
                              className={cn(
                                "flex w-full items-start justify-between gap-2 rounded-md px-2 py-1.5 text-left transition-colors",
                                hoverBg,
                              )}
                            >
                              <div className="min-w-0 flex-1">
                                <div className="flex items-center gap-1.5">
                                  <span className={cn("shrink-0 font-mono text-[10.5px] font-bold", statusGlyph.cls)}>
                                    {statusGlyph.g}
                                  </span>
                                  <span className="truncate text-[12.5px] font-medium">{t.title}</span>
                                </div>
                                <div className={cn("truncate pl-3.5 text-[11px]", mutedCls)}>
                                  {t.target} · {t.state ? statusLabel[t.state] : "Ready"}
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
                      const glyph = isPending
                        ? { g: "?", cls: "text-[#38bdf8]" }
                        : s.status === "active"
                          ? { g: "◌", cls: "text-[#a78bfa]" }
                          : { g: "●", cls: mutedCls };
                      return (
                        <li key={extKey}>
                          <button
                            type="button"
                            onClick={() => onOpenSession(s)}
                            className={cn(
                              "flex w-full items-start justify-between gap-2 rounded-md px-2 py-1.5 text-left transition-colors",
                              hoverBg,
                            )}
                          >
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5">
                                <span className={cn("shrink-0 font-mono text-[10.5px] font-bold", glyph.cls)}>
                                  {glyph.g}
                                </span>
                                <span className="truncate text-[12.5px] font-medium">{s.summary}</span>
                              </div>
                              <div className={cn("truncate pl-3.5 text-[11px]", mutedCls)}>
                                {s.source} · {isPending ? "Needs reply" : s.status === "active" ? "Running" : "Idle"}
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

                {/* Compact folder actions */}
                <div className="mt-1 flex flex-wrap items-center gap-3 px-2 py-1 text-[11.5px]">
                  <button
                    type="button"
                    onClick={() => onNewChatInFolder(folder.path)}
                    className={cn("flex items-center gap-0.5 font-medium hover:underline", accentText)}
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
                      className="flex items-center gap-1 hover:underline"
                    >
                      <Icon name="branch" className="h-3 w-3" />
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
                      className={cn("hover:underline", mutedCls)}
                    >
                      {gitOpen ? "Hide Git" : "Git & Worktrees"}
                    </button>
                  ) : null}
                  {folder.path ? (
                    <button
                      type="button"
                      onClick={() => openGovernance(folder.id, folder.path!)}
                      className={cn("hover:underline", mutedCls)}
                    >
                      {govOpenFor === folder.id ? "Hide Tools" : "Tools & Policy"}
                    </button>
                  ) : null}
                </div>

                {/* Collapsible Project Tools & Policy Hub */}
                {govOpenFor === folder.id && folder.path ? (
                  <div className={cn("mt-1.5 space-y-2 rounded-md border p-2 text-[11.5px]", borderCls, subtleBg)}>
                    {(() => {
                      const snap = govData[folder.id];
                      const policy: ProjectPolicy = snap?.policy ?? {
                        profile: "safe-edit",
                        maxRuntimeSecs: 600,
                        spendCapUsd: 5,
                        allowShell: true,
                      };
                      const existingSource = snap?.rules.find((r) =>
                        ["AGENTS.md", "CLAUDE.md", ".cursorrules"].includes(r.name) && r.exists,
                      );
                      return (
                        <>
                          <div className="space-y-1">
                            <div className="flex items-center justify-between">
                              <span className={cn("font-semibold uppercase tracking-wider text-[10.5px]", mutedCls)}>
                                Agent Rules &amp; MCP
                              </span>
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
                                  className={cn("text-[11px] font-medium hover:underline", accentText)}
                                >
                                  Sync {existingSource.name}
                                </button>
                              ) : null}
                            </div>
                            <div className="flex flex-wrap gap-1.5">
                              {(snap?.rules ?? []).map((r) => (
                                <span
                                  key={r.name}
                                  className={cn(
                                    "font-mono text-[10.5px]",
                                    r.exists ? "text-[#34d399]" : mutedCls,
                                  )}
                                >
                                  {r.exists ? "✓" : "○"} {r.name}
                                </span>
                              ))}
                            </div>
                            {snap && snap.mcpServers.length > 0 ? (
                              <div className={cn("text-[11px]", mutedCls)}>
                                MCP: <span className="font-mono">{snap.mcpServers.join(", ")}</span>
                              </div>
                            ) : null}
                          </div>

                          <div className="space-y-1 border-t pt-1.5" style={{ borderColor: "var(--line)" }}>
                            <div className={cn("font-semibold uppercase tracking-wider text-[10.5px]", mutedCls)}>
                              Policy Profile
                            </div>
                            <div className="grid grid-cols-3 gap-1">
                              {(["review-only", "safe-edit", "autonomous"] as ProjectPolicy["profile"][]).map(
                                (prof) => (
                                  <button
                                    key={prof}
                                    type="button"
                                    onClick={() => {
                                      const next = { ...policy, profile: prof };
                                      void saveProjectPolicy(folder.path!, next).then((res) => {
                                        if (res.ok) {
                                          setGovData((prev) =>
                                            prev[folder.id]
                                              ? { ...prev, [folder.id]: { ...prev[folder.id]!, policy: res.policy } }
                                              : prev,
                                          );
                                          setGovMsg(`Policy: ${prof}`);
                                        }
                                      });
                                    }}
                                    className={cn(
                                      "rounded border px-1.5 py-0.5 text-[10.5px]",
                                      policy.profile === prof
                                        ? cn("border-current font-semibold", accentText)
                                        : borderCls,
                                    )}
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
                            <div className={cn("flex items-center justify-between text-[10.5px]", mutedCls)}>
                              <span>Cap: ${policy.spendCapUsd.toFixed(0)}</span>
                              <span>Timeout: {policy.maxRuntimeSecs}s</span>
                            </div>
                          </div>
                          {govMsg ? <div className={cn("text-[11px]", accentText)}>{govMsg}</div> : null}
                        </>
                      );
                    })()}
                  </div>
                ) : null}

                {/* Collapsible Git & Worktrees inside the folder */}
                {gitOpen && folder.path && matchesActiveGit ? (
                  <div className={cn("mt-1.5 space-y-2 rounded-md border p-2", borderCls, subtleBg)}>
                    <div className="flex items-center justify-between text-[11px]">
                      <span className={cn("font-semibold uppercase tracking-wider", mutedCls)}>
                        Worktrees ({gitDetails.worktrees.length})
                      </span>
                      <button
                        type="button"
                        onClick={onToggleWtForm}
                        className={cn("font-medium", accentText)}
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
                          className={cn("min-w-0 flex-1 rounded border px-2 py-1 text-[11.5px]", borderCls)}
                        />
                        <button type="submit" disabled={busyKey === "wt-new"} className="primary">
                          Add
                        </button>
                      </form>
                    ) : null}
                    <ul className={cn("divide-y text-[11.5px]", divideCls)}>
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
                            <span className={mutedCls}>main</span>
                          )}
                        </li>
                      ))}
                    </ul>

                    {gitDetails.files.length > 0 ? (
                      <div className="space-y-1">
                        <div className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
                          Changed files ({gitDetails.files.length})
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
                            className={cn("min-w-0 flex-1 rounded border px-2 py-1 text-[11.5px]", borderCls)}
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
