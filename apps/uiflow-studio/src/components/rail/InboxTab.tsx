import type { FormEvent } from "react";
import { defaultPolicy, statusLabel, type Policy } from "../../lib/control";
import type {
  GitDetailsSnapshot,
  LiveTerminalTask,
  QuickCommandTarget,
  SyncedAgentSession,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { ReviewHandoff, type Handoff } from "../Handoff";
import { Icon } from "../icons";
import { formatAge, type ChatThread, type LiveQuestion, type RailThemeClasses } from "./types";

const TARGET_OPTIONS: QuickCommandTarget[] = [
  "codex",
  "claude",
  "gemini",
  "opencode",
  "copilot",
  "cursor-agent",
  "shell",
];

interface InboxTabProps {
  theme: RailThemeClasses;
  attentionCount: number;
  managed: ChatThread[];
  observed: SyncedAgentSession[];
  waiting: ChatThread[];
  failures: ChatThread[];
  externalQuestions: SyncedAgentSession[];
  questions: LiveQuestion[];
  threads: ChatThread[];
  queue: Record<string, Handoff>;
  replyNotes: Record<string, string>;
  onReplyNoteChange: (key: string, val: string) => void;
  onDismissThread: (id: string) => void;
  onReplyThread: (thread: ChatThread, answer: string) => void;
  onDismissExternal: (session: SyncedAgentSession) => void;
  onReplyExternal: (session: SyncedAgentSession, answer: string) => void;
  onCopyFocusExternal: (session: SyncedAgentSession, answer: string) => void;
  onChangeQueue: (id: string, item: Handoff | null) => void;
  onLaunchHandoff: (key: string, item: Handoff, parent: ChatThread, prompt: string) => void;
  onResolvePermission: (q: LiveQuestion, approved: boolean) => void;
  busyKey: string | null;
  showSpawn: boolean;
  onToggleSpawn: () => void;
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
  onStopRun: (id?: string) => void;
  onOpenThread: (t: ChatThread) => void;
  onOpenSession: (s: SyncedAgentSession) => void;
  onOpenTools: () => void;
  onOpenReview: () => void;
  runningTools: string[];
  gitDetails: GitDetailsSnapshot | null;
  terminalTasks: LiveTerminalTask[];
}

export function InboxTab(props: InboxTabProps) {
  const {
    theme,
    attentionCount,
    managed,
    observed,
    waiting,
    failures,
    externalQuestions,
    questions,
    threads,
    queue,
    replyNotes,
    onReplyNoteChange,
    onDismissThread,
    onReplyThread,
    onDismissExternal,
    onReplyExternal,
    onCopyFocusExternal,
    onChangeQueue,
    onLaunchHandoff,
    onResolvePermission,
    busyKey,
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
    onStopRun,
    onOpenThread,
    onOpenSession,
    onOpenTools,
    onOpenReview,
    runningTools,
    gitDetails,
    terminalTasks,
  } = props;
  const { borderCls, divideCls, mutedCls, subtleBg, accentLine } = theme;

  return (
    <div className={cn("divide-y", divideCls)}>
      <section className="inbox-head">
        <div className="min-w-0">
          <h2>
            {attentionCount
              ? `${attentionCount}${attentionCount === 1 ? " decision" : " decisions"}`
              : managed.length
                ? "In progress"
                : "Inbox clear"}
          </h2>
          <small>
            {managed.length} managed · {observed.length} observed
          </small>
        </div>
        <button className="primary" onClick={onToggleSpawn}>
          {showSpawn ? "Cancel" : "＋ New task"}
        </button>
      </section>

      {/* Managed questions & failures */}
      {!showSpawn &&
        [...waiting, ...failures].map((t) => (
          <section key={t.id} className="request">
            <div className="between">
              <b>
                {t.target} · {t.state === "question" ? "Question" : "Failed"}
              </b>
              <button onClick={() => onDismissThread(t.id)}>Dismiss</button>
            </div>
            <small>{t.cwd ?? t.title}</small>
            <p>{t.messages[t.messages.length - 1]?.text}</p>
            {t.state === "question" ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const answer = replyNotes[t.id]?.trim();
                  if (!answer) return;
                  onReplyThread(t, answer);
                }}
              >
                <textarea
                  aria-label={`Reply to ${t.target}`}
                  placeholder="Write a reply…"
                  value={replyNotes[t.id] ?? ""}
                  onChange={(e) => onReplyNoteChange(t.id, e.target.value)}
                />
                <div className="between">
                  <small>
                    Resume {t.target} ·{" "}
                    {t.policy?.writable
                      ? "Workspace write"
                      : t.target === "codex"
                        ? "Read only"
                        : t.policy?.plan
                          ? "Plan mode"
                          : "CLI policy"}
                  </small>
                  <button className="primary" disabled={!replyNotes[t.id]?.trim()}>
                    Send reply ↑
                  </button>
                </div>
              </form>
            ) : (
              <button onClick={() => onOpenThread(t)}>View conversation →</button>
            )}
          </section>
        ))}

      {/* External synced agent questions */}
      {!showSpawn &&
        externalQuestions.map((s) => {
          const key = `ext:${s.source}:${s.sessionId}`;
          const answer = replyNotes[key] ?? "";
          return (
            <section key={key} className="request">
              <div className="between">
                <b>
                  {s.source} · Question
                </b>
                <button onClick={() => onDismissExternal(s)}>Dismiss</button>
              </div>
              <small>
                {s.projectName} · {s.shortId} · {formatAge(s.updatedSecsAgo)}
              </small>
              <p>{s.lastMessage || s.summary}</p>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!answer.trim()) return;
                  if (s.resumableCli) {
                    onReplyExternal(s, answer.trim());
                  } else {
                    onCopyFocusExternal(s, answer.trim());
                  }
                }}
              >
                <textarea
                  aria-label={`Reply to ${s.source}`}
                  placeholder={
                    s.resumableCli
                      ? `Reply to resume ${s.source}…`
                      : `Write reply to copy & focus ${s.source}…`
                  }
                  value={answer}
                  onChange={(e) => onReplyNoteChange(key, e.target.value)}
                />
                <div className="between">
                  <small>
                    {s.resumableCli
                      ? `Resumes ${s.resumableCli} session`
                      : "Copies reply & focuses app"}
                  </small>
                  <button className="primary" disabled={!answer.trim()}>
                    {s.resumableCli ? "Send reply ↑" : `Copy & focus ${s.source}`}
                  </button>
                </div>
              </form>
            </section>
          );
        })}

      {/* Dependent handoffs */}
      {!showSpawn &&
        Object.entries(queue).map(([key, item]) => {
          const parent = threads.find((t) => t.id === item.parent);
          return (
            <ReviewHandoff
              key={key}
              item={item}
              parent={parent}
              change={(value) => onChangeQueue(key, value)}
              launch={(prompt) => {
                if (!parent) return;
                onLaunchHandoff(key, item, parent, prompt);
              }}
            />
          );
        })}

      {/* Task launcher & permissions */}
      <section className={cn("px-3 py-2", !showSpawn && !questions.length && "sr-only")}>
        <div className="mb-1.5 flex items-center justify-between">
          <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
            {showSpawn ? "Launch a managed task" : "Permissions"}
          </span>
        </div>
        {showSpawn ? (
          <form
            onSubmit={onSpawnTask}
            className={cn("launcher mb-2 space-y-1.5 rounded border p-2", borderCls, subtleBg)}
          >
            <div className="switcher">
              <button
                type="button"
                aria-pressed={!fleetMode}
                onClick={() => onFleetModeChange(false)}
              >
                Single agent
              </button>
              <button
                type="button"
                aria-pressed={fleetMode}
                onClick={() => {
                  onFleetModeChange(true);
                  onDependencyChange("");
                  onSpawnBranchChange("");
                }}
              >
                Parallel review
              </button>
            </div>
            {fleetMode ? (
              <fieldset className="fleet-options">
                {installed.length ? (
                  installed.map((agent) => (
                    <label key={agent}>
                      <input
                        type="checkbox"
                        checked={fleet.includes(agent)}
                        onChange={(e) =>
                          onFleetChange(
                            e.target.checked
                              ? [...fleet, agent]
                              : fleet.filter((a) => a !== agent),
                          )
                        }
                      />{" "}
                      {agent}
                    </label>
                  ))
                ) : (
                  <button type="button" onClick={onOpenTools}>
                    Find installed agents →
                  </button>
                )}
                <p className="detail">
                  Each selected agent receives this task in the same folder. Codex is read only.
                  Other CLIs use their own permissions. Each run has a 3 minute limit and can incur
                  charges.
                </p>
              </fieldset>
            ) : (
              <div className="flex gap-1.5">
                <select
                  value={spawnTarget}
                  onChange={(e) => {
                    onSpawnTargetChange(e.target.value as QuickCommandTarget);
                    onPolicyChange(defaultPolicy);
                  }}
                  className={cn("rounded border bg-transparent px-1.5 py-1 text-[12px]", borderCls)}
                >
                  {TARGET_OPTIONS.filter((t) => t !== "shell").map((opt) => (
                    <option key={opt} value={opt} className="bg-[#12151c] text-white">
                      {opt}
                    </option>
                  ))}
                </select>
                <input
                  disabled={Boolean(dependency)}
                  value={spawnBranch}
                  onChange={(e) => onSpawnBranchChange(e.target.value)}
                  placeholder="Optional new branch"
                  className={cn(
                    "min-w-0 flex-1 rounded border bg-transparent px-2 py-1 font-mono text-[12px]",
                    borderCls,
                  )}
                />
              </div>
            )}
            <textarea
              rows={3}
              value={spawnPrompt}
              onChange={(e) => onSpawnPromptChange(e.target.value)}
              placeholder="Describe the task…"
              className={cn("w-full rounded border bg-transparent px-2 py-1 text-[13px]", borderCls)}
            />
            {!fleetMode ? (
              <>
                <label className="between">
                  Start
                  <select
                    aria-label="Task dependency"
                    value={dependency}
                    onChange={(e) => {
                      onDependencyChange(e.target.value);
                      onPolicyChange(defaultPolicy);
                      onSpawnBranchChange("");
                    }}
                  >
                    <option value="">Now</option>
                    {threads
                      .filter((t) => t.cwd && t.target !== "shell" && (t.state === "running" || t.state === "complete"))
                      .map((t) => (
                        <option key={t.id} value={t.id}>
                          After {t.target}: {t.title}
                        </option>
                      ))}
                  </select>
                </label>
                {!dependency ? (
                  <div className="flex gap-1.5">
                    {spawnTarget === "claude" ? (
                      <select
                        aria-label="Claude permissions"
                        value={policy.plan ? "plan" : "default"}
                        onChange={(e) =>
                          onPolicyChange({ ...policy, plan: e.target.value === "plan" })
                        }
                      >
                        <option value="default">CLI policy</option>
                        <option value="plan">Plan mode</option>
                      </select>
                    ) : (
                      <select
                        aria-label="Task access"
                        disabled={spawnTarget !== "codex"}
                        value={spawnTarget === "codex" ? String(policy.writable) : "cli"}
                        onChange={(e) =>
                          onPolicyChange({ ...policy, writable: e.target.value === "true" })
                        }
                      >
                        {spawnTarget === "codex" ? (
                          <>
                            <option value="false">Read only</option>
                            <option value="true">Workspace write</option>
                          </>
                        ) : (
                          <option value="cli">CLI policy</option>
                        )}
                      </select>
                    )}
                    <select
                      aria-label="Runtime limit"
                      value={policy.timeout}
                      onChange={(e) =>
                        onPolicyChange({ ...policy, timeout: Number(e.target.value) })
                      }
                    >
                      {[1, 3, 10, 30].map((n) => (
                        <option key={n} value={60 * n}>
                          {n} min limit
                        </option>
                      ))}
                    </select>
                  </div>
                ) : null}
                {!dependency && spawnTarget === "claude" ? (
                  <label className="between">
                    Estimated spend per turn
                    <select
                      aria-label="Claude estimated limit"
                      value={policy.budget ?? ""}
                      onChange={(e) =>
                        onPolicyChange({ ...policy, budget: Number(e.target.value) || undefined })
                      }
                    >
                      <option value="">No limit</option>
                      {[1, 3, 5, 10, 25].map((n) => (
                        <option key={n} value={n}>
                          USD {n}
                        </option>
                      ))}
                    </select>
                  </label>
                ) : null}
                <p className="detail">
                  {dependency
                    ? "Review before launch in the parent workspace. No automatic sharing."
                    : spawnTarget === "codex"
                      ? "Applies to this Codex session, including replies."
                      : spawnTarget === "claude"
                        ? "Claude estimates spend. Actual cost can exceed the limit, which resets on each reply."
                        : "File and network access follow your local CLI configuration."}
                </p>
              </>
            ) : null}
            <button
              type="submit"
              disabled={busyKey === "spawn" || !spawnPrompt.trim() || (fleetMode && !fleet.length)}
              className={cn(
                "w-full rounded py-1 text-[12px] font-medium text-[#0b0d11] disabled:opacity-40",
                accentLine,
              )}
            >
              {fleetMode
                ? `Launch ${fleet.length} agents`
                : dependency
                  ? "Queue for review"
                  : "Run Task"}
            </button>
          </form>
        ) : null}

        {questions.length === 0 ? (
          <p className={cn("text-[13px]", mutedCls)}>No pending approvals.</p>
        ) : (
          <div className="space-y-2">
            {questions.map((q) => (
              <div
                key={q.key}
                className={cn("space-y-1.5 rounded border p-2", borderCls, subtleBg)}
              >
                <div className="space-y-1 break-words text-[12px]">
                  <span className="block font-semibold text-[#f5b955]">{q.agent}</span>
                  <span className={cn("font-mono text-[12px]", mutedCls)}>{q.detail}</span>
                </div>
                <p className="text-[13px] leading-snug">{q.question}</p>
                <small>
                  {q.source} · {q.id}
                </small>
                <input
                  value={replyNotes[q.key] ?? ""}
                  onChange={(e) => onReplyNoteChange(q.key, e.target.value)}
                  placeholder="Optional note…"
                  className={cn("w-full rounded border bg-transparent px-2 py-1 text-[12px]", borderCls)}
                />
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    disabled={busyKey === q.key}
                    onClick={() => onResolvePermission(q, true)}
                    className="flex-1 rounded bg-[#4ade80]/20 py-1 text-[12px] font-medium text-[#4ade80] hover:bg-[#4ade80]/30"
                  >
                    Allow once
                  </button>
                  <button
                    type="button"
                    disabled={busyKey === q.key}
                    onClick={() => onResolvePermission(q, false)}
                    className="flex-1 rounded bg-[#ff6b6b]/20 py-1 text-[12px] font-medium text-[#ff6b6b] hover:bg-[#ff6b6b]/30"
                  >
                    Deny
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Live sessions */}
      {managed.length > 0 || observed.length > 0 ? (
        <section className="px-3 py-2">
          <div className="between">
            <h3>Live sessions</h3>
          </div>
          {managed.map((t) => (
            <div className="run-row" key={t.id}>
              <button className="min-w-0 text-left" onClick={() => onOpenThread(t)}>
                <b>
                  {t.target} · {t.detail}
                </b>
                <small>{t.title}</small>
                <small>
                  {t.policy?.writable
                    ? "Workspace write"
                    : t.target === "codex"
                      ? "Read only"
                      : t.policy?.plan
                        ? "Plan mode"
                        : "CLI policy"}{" "}
                  · {(t.policy?.timeout ?? 180) / 60} min
                </small>
              </button>
              <button className="danger" onClick={() => onStopRun(t.id)}>
                Stop
              </button>
            </div>
          ))}
          {observed.slice(0, 5).map((a) => (
            <button
              key={`${a.source}:${a.sessionId}`}
              className="run-row"
              onClick={() => onOpenSession(a)}
            >
              <span>
                <b>
                  {a.source} · {a.projectName}
                </b>
                <small>{a.summary}</small>
              </span>
              <small>View →</small>
            </button>
          ))}
        </section>
      ) : null}

      {!showSpawn ? (
        <section className="inbox-links">
          <button className="quick-link" onClick={onOpenTools}>
            <Icon name="plug" className="size-5" />
            <span>
              <b>Connections</b>
              <small>{runningTools.slice(0, 4).join(" · ") || "Add an app or select an agent"}</small>
            </span>
            <span>{installed.length} CLIs ›</span>
          </button>
          {gitDetails ? (
            <button className="quick-link" onClick={onOpenReview}>
              <Icon name="branch" className="size-5" />
              <span>
                <b>Review changes</b>
                <small>{gitDetails.files[0]?.path || "View recent commits"}</small>
              </span>
              <span>{gitDetails.files.length} files ›</span>
            </button>
          ) : null}
        </section>
      ) : null}

      {!showSpawn && threads.some((t) => t.updated && t.state !== "running") ? (
        <section className="px-3 py-2">
          <h3>Latest results</h3>
          {threads
            .filter((t) => t.updated && t.state !== "running")
            .sort((a, b) => b.updated! - a.updated!)
            .slice(0, 3)
            .map((t) => (
              <button className="run-row" key={t.id} onClick={() => onOpenThread(t)}>
                <span>
                  <b>
                    {t.target} · {t.state && statusLabel[t.state]}
                  </b>
                  <small>{t.messages.at(-1)?.text || t.title}</small>
                </span>
                <small>
                  {new Date(t.updated!).toLocaleTimeString([], {
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </small>
              </button>
            ))}
        </section>
      ) : null}

      <details className="terminal-list">
        <summary>Observed terminals ({terminalTasks.length})</summary>
        <section className="px-3 py-2">
          {terminalTasks.length === 0 ? (
            <p className={cn("text-[13px]", mutedCls)}>No active terminal builds.</p>
          ) : (
            <ul className={cn("divide-y", divideCls)}>
              {terminalTasks.map((task) => (
                <li key={task.pid} className="flex items-start justify-between gap-2 py-1.5">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#4ade80]" />
                      <span className="font-mono text-[12px] font-medium">{task.name}</span>
                      <span className={cn("font-mono text-[12px]", mutedCls)}>
                        {formatAge(task.elapsedSecs)}
                      </span>
                    </div>
                    <div className={cn("truncate pl-3 font-mono text-[12px]", mutedCls)}>
                      {task.commandLine}
                    </div>
                  </div>
                  <small>Observed</small>
                </li>
              ))}
            </ul>
          )}
        </section>
      </details>
    </div>
  );
}
