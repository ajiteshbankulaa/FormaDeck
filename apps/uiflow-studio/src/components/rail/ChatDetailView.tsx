import { useState, type RefObject } from "react";
import { statusLabel } from "../../lib/control";
import {
  focusAppWindow,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
  type SyncedAgentSession,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { MarkdownText } from "./MarkdownText";
import { folderName, formatAge, type ChatThread, type RailThemeClasses } from "./types";

interface ChatDetailViewProps {
  theme: RailThemeClasses;
  activeProjectName: string;
  chatTarget: QuickCommandTarget;
  activeThread: ChatThread | undefined;
  selectedSession: SyncedAgentSession | null;
  transcript: SessionTranscriptEntry[];
  transcriptLoading: boolean;
  onBack: () => void;
  onNewThread: () => void;
  onDeleteThread: (id: string) => void;
  onStopRun: (id: string) => void;
  onResumeExternal: (session: SyncedAgentSession) => void;
  chatEndRef: RefObject<HTMLDivElement | null>;
}

type TranscriptGroup =
  | { kind: "message"; entry: SessionTranscriptEntry }
  | { kind: "tools"; entries: SessionTranscriptEntry[] };

function groupTranscriptEntries(entries: SessionTranscriptEntry[]): TranscriptGroup[] {
  const groups: TranscriptGroup[] = [];
  for (const entry of entries) {
    const isChat = entry.role === "user" || entry.role === "assistant";
    if (isChat) {
      groups.push({ kind: "message", entry });
    } else {
      const prev = groups[groups.length - 1];
      if (prev && prev.kind === "tools") {
        prev.entries.push(entry);
      } else {
        groups.push({ kind: "tools", entries: [entry] });
      }
    }
  }
  return groups;
}

export function ChatDetailView({
  theme,
  activeProjectName,
  chatTarget,
  activeThread,
  selectedSession,
  transcript,
  transcriptLoading,
  onBack,
  onNewThread,
  onDeleteThread,
  onStopRun,
  onResumeExternal,
  chatEndRef,
}: ChatDetailViewProps) {
  const { mutedCls } = theme;
  const [confirmDelete, setConfirmDelete] = useState(false);

  const isExternal = Boolean(selectedSession);
  const projectLabel = isExternal
    ? selectedSession!.projectName
    : activeThread?.cwd
      ? folderName(activeThread.cwd)
      : activeProjectName;
  const agentLabel = isExternal
    ? selectedSession!.source
    : activeThread && activeThread.messages.length === 0
      ? chatTarget
      : (activeThread?.target ?? chatTarget);
  const statusText = isExternal
    ? selectedSession!.needsReply
      ? "Needs reply"
      : selectedSession!.status === "active"
        ? "Running"
        : "Idle"
    : activeThread?.state
      ? statusLabel[activeThread.state]
      : "Ready";
  const statusColor = isExternal
    ? selectedSession!.needsReply
      ? "text-[#38bdf8]"
      : selectedSession!.status === "active"
        ? "text-[#a78bfa]"
        : mutedCls
    : activeThread?.state === "failure"
      ? "text-[#ff6b7a]"
      : activeThread?.state === "question"
        ? "text-[#38bdf8]"
        : activeThread?.state === "running"
          ? "text-[#a78bfa]"
          : activeThread?.state === "complete"
            ? "text-[#34d399]"
            : mutedCls;

  return (
    <div data-testid="chat-detail" className="flex h-full flex-col">
      {/* Clean boxless breadcrumb header */}
      <div className="flex shrink-0 items-center justify-between gap-2 px-3 py-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <button
            type="button"
            onClick={onBack}
            className="fd-pill shrink-0 px-2 py-0.5 text-[11.5px]"
          >
            <Icon name="chevronLeft" className="h-3 w-3" />
            <span>Projects</span>
          </button>
          <div className="min-w-0 truncate text-[12px]">
            <strong className="font-semibold">{projectLabel}</strong>
            <span className={mutedCls}> · {agentLabel}</span>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5 text-[11.5px]">
          <span className={cn("font-medium", statusColor)}>{statusText}</span>
          {!isExternal && activeThread?.state === "running" && activeThread.target !== "shell" ? (
            <button
              type="button"
              onClick={() => onStopRun(activeThread.id)}
              className="fd-pill text-[#ff6b7a]"
            >
              Stop
            </button>
          ) : null}
          {isExternal ? (
            selectedSession!.resumableCli ? (
              <button
                type="button"
                onClick={() => onResumeExternal(selectedSession!)}
                className="fd-pill"
              >
                Resume
              </button>
            ) : (
              <button
                type="button"
                onClick={() => void focusAppWindow(selectedSession!.source)}
                className="fd-pill"
              >
                Focus
              </button>
            )
          ) : (
            <>
              {activeThread && activeThread.messages.length > 0 ? (
                confirmDelete ? (
                  <span className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() => {
                        setConfirmDelete(false);
                        onDeleteThread(activeThread.id);
                      }}
                      className="fd-pill border-[#ff6b7a]/40 text-[#ff6b7a]"
                    >
                      Delete?
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmDelete(false)}
                      className={cn("text-[11px] hover:underline", mutedCls)}
                    >
                      Cancel
                    </button>
                  </span>
                ) : (
                  <button
                    type="button"
                    aria-label="Delete thread"
                    title="Delete chat"
                    onClick={() => setConfirmDelete(true)}
                    className="fd-icon-btn h-6 w-6"
                  >
                    <Icon name="trash" className="h-3.5 w-3.5" />
                  </button>
                )
              ) : null}
              <button
                type="button"
                onClick={onNewThread}
                className="fd-pill px-2 py-0.5"
              >
                <Icon name="plus" className="h-3 w-3" />
                <span>New</span>
              </button>
            </>
          )}
        </div>
      </div>

      {/* Scrollable messages or synced transcript */}
      <div className="flex-1 overflow-y-auto px-3.5 py-1">
        {isExternal ? (
          <div className="space-y-2">
            <div className={cn("text-[11px]", mutedCls)}>
              {selectedSession!.shortId} · updated {formatAge(selectedSession!.updatedSecsAgo)} ago
            </div>
            {transcriptLoading ? (
              <p className={cn("text-[12.5px]", mutedCls)}>Loading transcript…</p>
            ) : transcript.length === 0 ? (
              <MarkdownText
                text={selectedSession!.lastMessage || selectedSession!.summary || "No transcript messages yet."}
              />
            ) : (
              groupTranscriptEntries(transcript).map((group, idx) => {
                if (group.kind === "tools") {
                  const count = group.entries.length;
                  const lastTool = group.entries[count - 1];
                  return (
                    <details
                      key={`tools-${idx}`}
                      className="my-1.5 rounded-lg border border-[var(--fd-border)] bg-[var(--fd-surface)] px-2.5 py-1.5 text-[11.5px]"
                    >
                      <summary className="flex cursor-pointer list-none items-center justify-between gap-2 select-none">
                        <span className="flex min-w-0 items-center gap-1.5">
                          <span className="fd-pill shrink-0 px-1.5 py-0.5 text-[10.5px] font-medium">
                            {count === 1 ? "1 action" : `${count} actions`}
                          </span>
                          {lastTool?.text ? (
                            <span className={cn("truncate text-[11px]", mutedCls)}>
                              {lastTool.text}
                            </span>
                          ) : null}
                        </span>
                        <Icon name="chevronRight" className="h-3 w-3 shrink-0 opacity-60" />
                      </summary>
                      <ul className="mt-2 space-y-1 border-t border-[var(--fd-border)] pt-1.5 font-mono text-[10.5px] leading-snug">
                        {group.entries.map((step, sIdx) => (
                          <li key={`step-${idx}-${sIdx}`} className="flex items-start justify-between gap-2">
                            <span className="min-w-0 break-words">
                              <span className={cn("mr-1.5 font-semibold", mutedCls)}>{step.role}</span>
                              <span className="opacity-90">{step.text}</span>
                            </span>
                            {step.time ? (
                              <span className={cn("shrink-0 opacity-70", mutedCls)}>{step.time}</span>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </details>
                  );
                }
                const { entry } = group;
                const isUser = entry.role === "user";
                return (
                  <div key={`msg-${idx}-${entry.time}`} className={cn("message", isUser && "user")}>
                    <div className="message-meta">
                      {isUser ? "You" : selectedSession!.source}
                      {entry.time ? ` · ${entry.time}` : ""}
                    </div>
                    <div className="message-body">
                      {isUser ? (
                        <pre className="user-pre">{entry.text}</pre>
                      ) : (
                        <MarkdownText text={entry.text} />
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        ) : !activeThread || activeThread.messages.length === 0 ? (
          <div className={cn("px-2 py-8 text-center text-[12.5px]", mutedCls)}>
            Send a message below to start chatting with <strong>{activeThread?.target ?? chatTarget}</strong> in{" "}
            <strong>{projectLabel}</strong>.
          </div>
        ) : (
          <div>
            {activeThread.messages.map((m) => (
              <div key={m.id} className={cn("message", m.role === "user" && "user")}>
                <div className="message-meta">
                  {m.role === "user" ? "You" : m.target} · {m.timestamp}
                  {m.tokens != null ? ` · ${m.tokens.toLocaleString()} tok` : ""}
                  {m.durationMs != null ? ` · ${(m.durationMs / 1000).toFixed(1)}s` : ""}
                </div>
                {m.images && m.images.length > 0 ? (
                  <div className="mb-1.5 flex flex-wrap gap-1.5">
                    {m.images.map((img, i) => (
                      <img
                        key={`${m.id}-img-${i}`}
                        src={img.previewUrl}
                        alt={img.name}
                        className="h-14 w-14 rounded-lg border object-cover"
                        style={{ borderColor: "var(--fd-border)" }}
                      />
                    ))}
                  </div>
                ) : null}
                <div className="message-body">
                  {m.role === "user" ? (
                    <pre className="user-pre">{m.text}</pre>
                  ) : m.text ? (
                    <MarkdownText text={m.text} />
                  ) : (
                    <span className={mutedCls}>
                      {activeThread.state === "running" ? activeThread.detail || "Thinking…" : ""}
                    </span>
                  )}
                </div>
              </div>
            ))}
            <div ref={chatEndRef} />
          </div>
        )}
      </div>
    </div>
  );
}
