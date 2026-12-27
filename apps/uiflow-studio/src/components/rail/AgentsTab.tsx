import { useMemo, useState, type RefObject } from "react";
import { statusLabel } from "../../lib/control";
import { focusAppWindow, type QuickCommandTarget, type SessionTranscriptEntry, type SyncedAgentSession } from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { folderName, formatAge, matchesProject, type ChatThread, type RailThemeClasses } from "./types";

interface AgentsTabProps {
  theme: RailThemeClasses;
  activeRepoRoot: string | null;
  activeProjectName: string;
  chatTarget: QuickCommandTarget;
  threads: ChatThread[];
  activeThread: ChatThread | undefined;
  syncedSessions: SyncedAgentSession[];
  selectedSessionKey: string | null;
  selectedSession: SyncedAgentSession | null;
  transcript: SessionTranscriptEntry[];
  transcriptLoading: boolean;
  onNewThread: () => void;
  onSelectThread: (thread: ChatThread) => void;
  onOpenSession: (session: SyncedAgentSession) => void;
  onResumeExternal: (session: SyncedAgentSession) => void;
  chatEndRef: RefObject<HTMLDivElement | null>;
}

export function AgentsTab({
  theme,
  activeRepoRoot,
  activeProjectName,
  chatTarget,
  threads,
  activeThread,
  syncedSessions,
  selectedSessionKey,
  selectedSession,
  transcript,
  transcriptLoading,
  onNewThread,
  onSelectThread,
  onOpenSession,
  onResumeExternal,
  chatEndRef,
}: AgentsTabProps) {
  const { borderCls, divideCls, mutedCls, subtleBg, hoverBg, accentText } = theme;
  const [scope, setScope] = useState<"project" | "all">("all");

  const filteredThreads = useMemo(() => {
    if (scope === "all" || !activeRepoRoot) return threads;
    return threads.filter((t) => !t.cwd || matchesProject(t.cwd, activeRepoRoot));
  }, [scope, activeRepoRoot, threads]);

  const filteredSessions = useMemo(() => {
    if (scope === "all" || !activeRepoRoot) return syncedSessions;
    return syncedSessions.filter((s) => matchesProject(s.projectPath, activeRepoRoot));
  }, [scope, activeRepoRoot, syncedSessions]);

  const groupedSessions = useMemo(() => {
    const map = new Map<string, SyncedAgentSession[]>();
    for (const s of filteredSessions) {
      const label = s.projectName || s.source;
      const list = map.get(label) ?? [];
      list.push(s);
      map.set(label, list);
    }
    return [...map.entries()];
  }, [filteredSessions]);

  return (
    <div className={cn("flex h-full flex-col divide-y", divideCls)}>
      {/* Scope header + grouped list */}
      <div className="max-h-[42%] shrink-0 overflow-y-auto">
        <div className="flex items-center justify-between gap-2 px-3 py-1.5">
          <div className="flex items-center gap-1">
            <button
              type="button"
              data-testid="scope-project"
              onClick={() => setScope("project")}
              className={cn(
                "rounded px-1.5 py-0.5 text-[11px] font-medium transition-colors",
                scope === "project" ? cn(subtleBg, accentText) : mutedCls,
              )}
            >
              This project
            </button>
            <button
              type="button"
              data-testid="scope-all"
              onClick={() => setScope("all")}
              className={cn(
                "rounded px-1.5 py-0.5 text-[11px] font-medium transition-colors",
                scope === "all" ? cn(subtleBg, accentText) : mutedCls,
              )}
            >
              All ({syncedSessions.length + threads.length})
            </button>
          </div>
          <button
            type="button"
            onClick={onNewThread}
            className={cn("flex items-center gap-0.5 text-[12px]", accentText)}
          >
            <Icon name="plus" className="h-3 w-3" />
            <span>New</span>
          </button>
        </div>

        {/* FormaDeck-managed threads */}
        <ul className={cn("divide-y", divideCls)}>
          {filteredThreads.map((th) => {
            const active = !selectedSessionKey && th.id === activeThread?.id;
            return (
              <li key={th.id}>
                <button
                  type="button"
                  onClick={() => onSelectThread(th)}
                  className={cn(
                    "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                    active ? subtleBg : hoverBg,
                  )}
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium">{th.title}</div>
                    {scope === "all" && th.cwd ? (
                      <div className={cn("truncate text-[10.5px]", mutedCls)}>{folderName(th.cwd)}</div>
                    ) : null}
                  </div>
                  <span className={cn("shrink-0 font-mono text-[11px]", mutedCls)}>
                    {th.target} · {th.state ? statusLabel[th.state] : "New"}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>

        {/* External synced sessions grouped by real project */}
        {groupedSessions.map(([projectLabel, sessions]) => (
          <div key={projectLabel} className={cn("border-t", borderCls)}>
            <div className={cn("flex items-center justify-between px-3 py-1 text-[10.5px] font-medium uppercase tracking-wider", mutedCls, subtleBg)}>
              <span className="truncate">{projectLabel}</span>
              <span className="font-mono">{sessions.length}</span>
            </div>
            <ul className={cn("divide-y", divideCls)}>
              {sessions.map((s) => {
                const key = `${s.source}:${s.sessionId}`;
                const active = selectedSessionKey === key;
                const dotColor = s.needsReply
                  ? "bg-[#f5b955]"
                  : s.status === "active"
                    ? "bg-[#4ade80]"
                    : "bg-[#64748b]";
                return (
                  <li key={key}>
                    <button
                      type="button"
                      onClick={() => onOpenSession(s)}
                      className={cn(
                        "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                        active ? subtleBg : hoverBg,
                      )}
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", dotColor)} />
                          <span className="truncate font-medium">{s.source}</span>
                          <span className={cn("font-mono text-[11px]", mutedCls)}>{s.shortId}</span>
                        </div>
                        <div className={cn("truncate pl-3 text-[11.5px]", mutedCls)}>{s.summary}</div>
                      </div>
                      <span className={cn("shrink-0 font-mono text-[11px]", s.needsReply ? "text-[#f5b955]" : mutedCls)}>
                        {s.needsReply ? "reply" : formatAge(s.updatedSecsAgo)}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>

      {/* Chat info + transcript OR active managed thread */}
      <div className="flex-1 overflow-y-auto px-3 py-2">
        {selectedSession ? (
          <div className="space-y-2">
            <div className={cn("flex items-start justify-between gap-2 border-b pb-1.5 text-[12px]", borderCls)}>
              <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                  <span className="font-semibold">{selectedSession.source}</span>
                  <span className={cn("font-mono text-[11px]", mutedCls)}>
                    {selectedSession.status} · {formatAge(selectedSession.updatedSecsAgo)}
                  </span>
                </div>
                <div className={cn("truncate font-mono text-[10.5px]", mutedCls)}>
                  {selectedSession.projectPath || selectedSession.projectName}
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                {selectedSession.resumableCli ? (
                  <button
                    type="button"
                    onClick={() => onResumeExternal(selectedSession)}
                    className={cn("text-[11.5px] font-medium hover:underline", accentText)}
                  >
                    Resume here
                  </button>
                ) : null}
                <button
                  type="button"
                  onClick={() => void focusAppWindow(selectedSession.source)}
                  className={cn("text-[11.5px] hover:underline", mutedCls)}
                >
                  Focus
                </button>
              </div>
            </div>
            {transcriptLoading ? (
              <p className={cn("text-[13px]", mutedCls)}>Loading transcript…</p>
            ) : transcript.length === 0 ? (
              <p className={cn("text-[12.5px]", mutedCls)}>{selectedSession.summary}</p>
            ) : (
              <div className="space-y-1.5">
                {transcript.map((entry, idx) => (
                  <div key={idx} className="text-[12px]">
                    <div className={cn("flex items-center justify-between font-mono text-[10.5px]", mutedCls)}>
                      <span>{entry.role}</span>
                      <span>{entry.time}</span>
                    </div>
                    <p className="leading-snug">{entry.text}</p>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-2">
            {(activeThread?.messages.length ?? 0) === 0 ? (
              <p className={cn("text-[13px]", mutedCls)}>
                Send a message below to run a command or prompt {chatTarget} in {activeProjectName}.
              </p>
            ) : (
              activeThread?.messages.map((m) => (
                <div key={m.id} className={`message ${m.role}`}>
                  <div className={cn("flex items-center justify-between font-mono text-[11px]", mutedCls)}>
                    <span>
                      {m.role === "user" ? `you → ${m.target}` : m.target}
                      {m.cost !== undefined ? ` · $${m.cost.toFixed(4)}` : ""}
                      {m.tokens !== undefined ? ` · ${m.tokens} output tokens` : ""}
                      {m.durationMs !== undefined ? ` · ${m.durationMs}ms` : ""}
                    </span>
                    <span>{m.timestamp}</span>
                  </div>
                  <pre
                    className={cn(
                      "whitespace-pre-wrap break-words rounded border px-2 py-1.5 font-mono text-[12px] leading-relaxed",
                      borderCls,
                      m.role === "user" ? subtleBg : "bg-transparent",
                      m.ok === false && "text-[#ff8f8f]",
                    )}
                  >
                    {m.text}
                  </pre>
                </div>
              ))
            )}
            {activeThread?.state === "running" ? (
              <p className={cn("font-mono text-[12px]", accentText)}>{activeThread.detail}</p>
            ) : null}
            <div ref={chatEndRef} />
          </div>
        )}
      </div>
    </div>
  );
}
