import type { RefObject } from "react";
import { statusLabel } from "../../lib/control";
import {
  focusAppWindow,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
  type SyncedAgentSession,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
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
  onStopRun,
  onResumeExternal,
  chatEndRef,
}: ChatDetailViewProps) {
  const { borderCls, mutedCls, subtleBg, hoverBg, accentText } = theme;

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
      {/* Crisp breadcrumb header */}
      <div className={cn("flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2", borderCls, subtleBg)}>
        <div className="flex min-w-0 items-center gap-1.5">
          <button
            type="button"
            onClick={onBack}
            className={cn("flex shrink-0 items-center gap-0.5 rounded px-1.5 py-0.5 text-[12px]", hoverBg, mutedCls)}
          >
            <Icon name="chevronLeft" className="h-3.5 w-3.5" />
            <span>Projects</span>
          </button>
          <span className={mutedCls}>/</span>
          <div className="min-w-0 truncate text-[12.5px]">
            <strong className="font-semibold">{projectLabel}</strong>
            <span className={mutedCls}> · </span>
            <span className="capitalize">{agentLabel}</span>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2 text-[11.5px]">
          <span className={cn("font-medium", statusColor)}>{statusText}</span>
          {!isExternal && activeThread?.state === "running" && activeThread.target !== "shell" ? (
            <button
              type="button"
              onClick={() => onStopRun(activeThread.id)}
              className="text-[#ff6b7a] hover:underline"
            >
              Stop
            </button>
          ) : null}
          {isExternal ? (
            selectedSession!.resumableCli ? (
              <button
                type="button"
                onClick={() => onResumeExternal(selectedSession!)}
                className={cn("font-medium hover:underline", accentText)}
              >
                Resume here
              </button>
            ) : (
              <button
                type="button"
                onClick={() => void focusAppWindow(selectedSession!.source)}
                className={cn("hover:underline", accentText)}
              >
                Focus {selectedSession!.source}
              </button>
            )
          ) : (
            <button
              type="button"
              onClick={onNewThread}
              className={cn("flex items-center gap-0.5 font-medium hover:underline", accentText)}
            >
              <Icon name="plus" className="h-3 w-3" />
              <span>New</span>
            </button>
          )}
        </div>
      </div>

      {/* Scrollable messages or synced transcript */}
      <div className="flex-1 overflow-y-auto px-3 py-2">
        {isExternal ? (
          <div className="space-y-2">
            <div className={cn("text-[11px]", mutedCls)}>
              {selectedSession!.shortId} · updated {formatAge(selectedSession!.updatedSecsAgo)} ago
            </div>
            {transcriptLoading ? (
              <p className={cn("text-[12.5px]", mutedCls)}>Loading transcript…</p>
            ) : transcript.length === 0 ? (
              <p className={cn("text-[12.5px]", mutedCls)}>
                {selectedSession!.lastMessage || selectedSession!.summary || "No transcript messages yet."}
              </p>
            ) : (
              transcript.map((entry, idx) => (
                <div key={`${idx}-${entry.time}`} className={cn("message", entry.role === "user" && "user")}>
                  <div>
                    {entry.role}
                    {entry.time ? ` · ${entry.time}` : ""}
                  </div>
                  <pre className="whitespace-pre-wrap">{entry.text}</pre>
                </div>
              ))
            )}
          </div>
        ) : !activeThread || activeThread.messages.length === 0 ? (
          <div className={cn("px-1 py-6 text-center text-[12.5px]", mutedCls)}>
            Send a message below to start chatting with <strong>{activeThread?.target ?? chatTarget}</strong> in{" "}
            <strong>{projectLabel}</strong>.
          </div>
        ) : (
          <div>
            {activeThread.messages.map((m) => (
              <div key={m.id} className={cn("message", m.role === "user" && "user")}>
                <div>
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
                        className="h-14 w-14 rounded-md border object-cover"
                        style={{ borderColor: "var(--line)" }}
                      />
                    ))}
                  </div>
                ) : null}
                <pre className="whitespace-pre-wrap">
                  {m.text || (activeThread.state === "running" ? activeThread.detail || "Thinking…" : "")}
                </pre>
              </div>
            ))}
            <div ref={chatEndRef} />
          </div>
        )}
      </div>
    </div>
  );
}
