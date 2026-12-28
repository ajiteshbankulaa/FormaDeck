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
              transcript.map((entry, idx) => (
                <div key={`${idx}-${entry.time}`} className={cn("message", entry.role === "user" && "user")}>
                  <div className="message-meta">
                    {entry.role}
                    {entry.time ? ` · ${entry.time}` : ""}
                  </div>
                  <div className="message-body">
                    {entry.role === "user" ? (
                      <pre className="user-pre">{entry.text}</pre>
                    ) : (
                      <MarkdownText text={entry.text} />
                    )}
                  </div>
                </div>
              ))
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
