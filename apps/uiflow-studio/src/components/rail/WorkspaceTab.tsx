import type { FormEvent } from "react";
import type { GitDetailsSnapshot, ProjectInfo, SyncedAgentSession } from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { Diff } from "../Review";
import {
  formatAge,
  matchesProject,
  normalizePath,
  type ChatThread,
  type LiveQuestion,
  type RailThemeClasses,
} from "./types";

interface WorkspaceTabProps {
  theme: RailThemeClasses;
  projects: ProjectInfo[];
  activeRepoRoot: string | null;
  onSelectRepo: (path: string) => void;
  gitDetails: GitDetailsSnapshot | null;
  threads: ChatThread[];
  syncedSessions: SyncedAgentSession[];
  questions: LiveQuestion[];
  showInboxLink: boolean;
  showChatsLink: boolean;
  onOpenInbox: () => void;
  onOpenSession: (session: SyncedAgentSession) => void;
  onRefresh: () => void;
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

export function WorkspaceTab({
  theme,
  projects,
  activeRepoRoot,
  onSelectRepo,
  gitDetails,
  threads,
  syncedSessions,
  questions,
  showInboxLink,
  showChatsLink,
  onOpenInbox,
  onOpenSession,
  onRefresh,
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
}: WorkspaceTabProps) {
  const { borderCls, divideCls, mutedCls, subtleBg, hoverBg, accentText, accentLine } = theme;
  const activeSessions = syncedSessions.filter((s) => s.status === "active" || s.needsReply);

  return (
    <div className={cn("divide-y", divideCls)}>
      {showInboxLink && questions.length > 0 ? (
        <button className="attention" onClick={onOpenInbox}>
          Review pending approvals ({questions.length}) →
        </button>
      ) : null}

      {showChatsLink && activeSessions.length > 0 ? (
        <section>
          <h3 className={cn("px-3 py-1.5 text-[11px] font-medium uppercase tracking-wider", mutedCls)}>
            Active &amp; Waiting
          </h3>
          {activeSessions.slice(0, 4).map((a) => (
            <button
              key={`${a.source}:${a.sessionId}`}
              className="agent"
              onClick={() => onOpenSession(a)}
            >
              <b>{a.source}</b>
              <span className={cn("truncate", mutedCls)}>{a.projectName} · {a.summary}</span>
              <span className={cn("shrink-0 font-mono text-[11px]", a.needsReply ? "text-[#f5b955]" : mutedCls)}>
                {a.needsReply ? "?" : formatAge(a.updatedSecsAgo)}
              </span>
            </button>
          ))}
        </section>
      ) : null}

      <section>
        <div className="flex items-center justify-between px-3 py-1.5">
          <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
            Projects
          </span>
          <button
            type="button"
            aria-label="Refresh projects"
            onClick={onRefresh}
            className={cn("rounded p-0.5", hoverBg, mutedCls)}
          >
            <Icon name="refresh" className="h-3 w-3" />
          </button>
        </div>
        {projects.length === 0 ? (
          <p className={cn("px-3 pb-2.5 text-[13px]", mutedCls)}>
            No local git repositories discovered yet.
          </p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {projects.map((p) => {
              const active = normalizePath(activeRepoRoot) === normalizePath(p.path);
              const syncedCount =
                syncedSessions.filter((s) => matchesProject(s.projectPath, p.path)).length +
                threads.filter((t) => matchesProject(t.cwd, p.path)).length;
              return (
                <li key={p.path}>
                  <button
                    type="button"
                    onClick={() => onSelectRepo(p.path)}
                    className={cn(
                      "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                      active ? subtleBg : hoverBg,
                    )}
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", active ? accentLine : "bg-transparent")} />
                        <span className="truncate font-medium">{p.name}</span>
                        {syncedCount > 0 ? (
                          <span className={cn("font-mono text-[10px]", accentText)}>
                            {syncedCount} chat{syncedCount === 1 ? "" : "s"}
                          </span>
                        ) : null}
                      </div>
                      {p.lastCommit ? (
                        <div className={cn("truncate pl-3 text-[12px]", mutedCls)}>
                          {p.lastCommit}
                        </div>
                      ) : null}
                    </div>
                    <div className="flex shrink-0 items-center gap-2 font-mono text-[12px]">
                      <span className={mutedCls}>{p.branch}</span>
                      {p.changedFiles > 0 ? (
                        <span className="text-[#f5b955]">{p.changedFiles}</span>
                      ) : null}
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Worktrees */}
      <section className="px-3 py-2">
        <div className="mb-1.5 flex items-center justify-between">
          <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
            Worktrees ({gitDetails?.worktrees.length ?? 0})
          </span>
          <button
            type="button"
            onClick={onToggleWtForm}
            className={cn("flex items-center gap-0.5 text-[12px]", accentText)}
          >
            <Icon name="plus" className="h-3 w-3" />
            <span>New</span>
          </button>
        </div>
        {showWtForm ? (
          <form onSubmit={onCreateWorktree} className="mb-2 flex gap-1.5">
            <input
              value={newWtBranch}
              onChange={(e) => onNewWtBranchChange(e.target.value)}
              placeholder="feat/my-branch"
              className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 font-mono text-[12px] focus:outline-none", borderCls)}
            />
            <button
              type="submit"
              disabled={busyKey === "wt-new"}
              className={cn("rounded px-2 py-1 text-[12px] font-medium text-[#0b0d11]", accentLine)}
            >
              Add
            </button>
          </form>
        ) : null}
        <div className="space-y-1">
          {(gitDetails?.worktrees ?? []).map((wt) => (
            <div key={wt.path} className="flex items-center justify-between gap-2 text-[13px]">
              <button
                type="button"
                onClick={() => onSelectRepo(wt.path)}
                className="flex min-w-0 items-center gap-1.5 truncate text-left hover:underline"
              >
                <Icon name="branch" className={cn("h-3 w-3 shrink-0", wt.isMain ? accentText : mutedCls)} />
                <span className="truncate font-mono text-[12px]">{wt.branch}</span>
                <span className={cn("font-mono text-[12px]", mutedCls)}>{wt.head}</span>
              </button>
              {!wt.isMain ? (
                <button
                  type="button"
                  aria-label={`Remove ${wt.branch}`}
                  onClick={() => onRemoveWorktree(wt.path, wt.branch)}
                  className={cn("rounded p-0.5 hover:text-[#ff6b6b]", mutedCls)}
                >
                  <Icon name="trash" className="h-3 w-3" />
                </button>
              ) : null}
            </div>
          ))}
        </div>
      </section>

      {/* Changes & commit */}
      <section className="px-3 py-2">
        <div className="mb-1.5 flex items-center justify-between">
          <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
            Changes ({gitDetails?.files.length ?? 0})
          </span>
        </div>
        {(gitDetails?.files.length ?? 0) === 0 ? (
          <p className={cn("text-[13px]", mutedCls)}>
            {gitDetails ? "Working tree clean." : "Git status unavailable."}
          </p>
        ) : (
          <>
            <ul className={cn("divide-y", divideCls)}>
              {(gitDetails?.files ?? []).map((file) => {
                const open = selectedDiffFile === file.path;
                return (
                  <li key={file.path} className="py-1">
                    <button
                      type="button"
                      onClick={() => onViewDiff(file.path)}
                      className="flex w-full items-center justify-between gap-2 text-left"
                    >
                      <span className="min-w-0 truncate font-mono text-[12px]">{file.path}</span>
                      <span className="flex shrink-0 items-center gap-1.5 font-mono text-[12px]">
                        {file.added > 0 ? <span className="text-[#4ade80]">+{file.added}</span> : null}
                        {file.removed > 0 ? <span className="text-[#ff6b6b]">-{file.removed}</span> : null}
                        <span className={mutedCls}>{file.status}</span>
                      </span>
                    </button>
                    {open ? <Diff text={diffLoading ? "Loading diff…" : fileDiffText} /> : null}
                  </li>
                );
              })}
            </ul>
            <form onSubmit={onCommit} className="mt-2 flex gap-1.5">
              <input
                value={commitMsg}
                onChange={(e) => onCommitMsgChange(e.target.value)}
                placeholder="Commit message…"
                className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 text-[13px] focus:outline-none", borderCls)}
              />
              <button
                type="submit"
                disabled={busyKey === "commit" || !commitMsg.trim()}
                className={cn("rounded border px-2 py-1 text-[12px] font-medium disabled:opacity-40", borderCls, hoverBg)}
              >
                Commit all
              </button>
            </form>
          </>
        )}
      </section>
    </div>
  );
}
