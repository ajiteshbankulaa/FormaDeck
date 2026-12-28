import { useEffect, useState, type ReactNode } from "react";
import type { StructuredQuestion, SwarmQuestionInfo, SyncedAgentSession } from "../../lib/daemon";
import { cn } from "../../lib/format";
import { ReviewHandoff, type Handoff } from "../Handoff";
import { Icon } from "../icons";
import { formatAge, type ChatThread, type LiveQuestion, type RailThemeClasses } from "./types";

export type AttentionItem =
  | { kind: "approval"; key: string; request: LiveQuestion; projectName: string; chatTitle: string; agent: string }
  | { kind: "managed-question"; key: string; thread: ChatThread; projectName: string; chatTitle: string; agent: string }
  | { kind: "external-question"; key: string; session: SyncedAgentSession; projectName: string; chatTitle: string; agent: string }
  | { kind: "swarm-question"; key: string; question: SwarmQuestionInfo; projectName: string; chatTitle: string; agent: string }
  | { kind: "failure"; key: string; thread: ChatThread; projectName: string; chatTitle: string; agent: string }
  | { kind: "handoff"; key: string; queueKey: string; item: Handoff; parent: ChatThread; projectName: string; chatTitle: string; agent: string };

interface AttentionQueueProps {
  theme: RailThemeClasses;
  items: AttentionItem[];
  focusedKey: string | null;
  onFocusKey: (key: string) => void;
  draftsByKey: Record<string, string>;
  onDraftChange: (key: string, value: string) => void;
  busyKey: string | null;
  onResolvePermission: (q: LiveQuestion, approved: boolean) => void;
  onReplyThread: (thread: ChatThread, answer: string) => void;
  onDismissThread: (id: string) => void;
  onReplyExternal: (session: SyncedAgentSession, answer: string) => void;
  onReplyExternalInFormadeck?: (session: SyncedAgentSession, answer: string) => void;
  onCopyFocusExternal: (session: SyncedAgentSession, answer: string) => void;
  onDismissExternal: (session: SyncedAgentSession) => void;
  onAnswerSwarmQuestion: (id: string, answer: string) => void;
  onDismissSwarmQuestion: (id: string) => void;
  onChangeQueue: (queueKey: string, item: Handoff | null) => void;
  onLaunchHandoff: (queueKey: string, item: Handoff, parent: ChatThread, prompt: string) => void;
  onOpenThread: (thread: ChatThread) => void;
  onOpenSession: (session: SyncedAgentSession) => void;
}

const KIND_META: Record<
  AttentionItem["kind"],
  { label: string; glyph: string; colorCls: string; borderCls: string }
> = {
  failure: {
    label: "Failed · Fix",
    glyph: "▲",
    colorCls: "text-[#ff6b7a]",
    borderCls: "border-l-[#ff6b7a]",
  },
  approval: {
    label: "Approval · Decide",
    glyph: "◆",
    colorCls: "text-[#fbbf24]",
    borderCls: "border-l-[#fbbf24]",
  },
  "managed-question": {
    label: "Question · Reply",
    glyph: "?",
    colorCls: "text-[#38bdf8]",
    borderCls: "border-l-[#38bdf8]",
  },
  "external-question": {
    label: "Question · Reply",
    glyph: "?",
    colorCls: "text-[#38bdf8]",
    borderCls: "border-l-[#38bdf8]",
  },
  "swarm-question": {
    label: "MCP Question · Reply",
    glyph: "?",
    colorCls: "text-[#38bdf8]",
    borderCls: "border-l-[#38bdf8]",
  },
  handoff: {
    label: "Handoff · Launch",
    glyph: "▶",
    colorCls: "text-[#34d399]",
    borderCls: "border-l-[#34d399]",
  },
};

interface QuestionPromptFormProps {
  itemKey: string;
  questions: StructuredQuestion[];
  fallbackText: string;
  draft: string;
  onDraftChange: (value: string) => void;
  placeholder: string;
  primaryLabel: string;
  onSubmit: (formattedAnswer: string) => void;
  secondaryAction?: {
    label: string;
    onClick: (formattedAnswer: string) => void;
  };
  footerLeft?: ReactNode;
  ariaLabel: string;
}

function QuestionPromptForm({
  itemKey,
  questions,
  fallbackText,
  draft,
  onDraftChange,
  placeholder,
  primaryLabel,
  onSubmit,
  secondaryAction,
  footerLeft,
  ariaLabel,
}: QuestionPromptFormProps) {
  const [selectedByIdx, setSelectedByIdx] = useState<Record<number, string[]>>({});

  useEffect(() => {
    setSelectedByIdx({});
  }, [itemKey]);

  const hasOptions = questions.some((q) => q.options.length > 0);
  const selectedCount = Object.values(selectedByIdx).reduce((sum, list) => sum + list.length, 0);
  const canSubmit = selectedCount > 0 || draft.trim().length > 0;

  const toggleOption = (idx: number, option: string, multiSelect: boolean) => {
    setSelectedByIdx((prev) => {
      const current = prev[idx] ?? [];
      if (multiSelect) {
        const next = current.includes(option)
          ? current.filter((item) => item !== option)
          : [...current, option];
        return { ...prev, [idx]: next };
      }
      const next = current.length === 1 && current[0] === option ? [] : [option];
      return { ...prev, [idx]: next };
    });
  };

  const composeAnswer = (): string => {
    const parts: string[] = [];
    questions.forEach((q, idx) => {
      const picked = selectedByIdx[idx] ?? [];
      if (picked.length > 0) {
        const prefix = questions.length > 1 ? `${idx + 1}. ` : "";
        parts.push(`${prefix}${q.question}: ${picked.join(", ")}`);
      }
    });
    const note = draft.trim();
    if (note) {
      parts.push(parts.length > 0 ? `Note: ${note}` : note);
    }
    return parts.join("\n").trim();
  };

  const handlePrimary = () => {
    const formatted = composeAnswer();
    if (!formatted) return;
    setSelectedByIdx({});
    onSubmit(formatted);
  };

  return (
    <form
      className="space-y-2"
      onSubmit={(e) => {
        e.preventDefault();
        handlePrimary();
      }}
    >
      {questions.length > 0 ? (
        <div className="max-h-44 space-y-2 overflow-y-auto pr-0.5" data-testid="structured-questions">
          {questions.map((q, idx) => {
            const picked = selectedByIdx[idx] ?? [];
            return (
              <div key={`${itemKey}-q-${idx}`} className="space-y-1.5">
                <p className="text-[12.5px] leading-snug">
                  {questions.length > 1 ? <span className="mr-1 font-mono text-[11px] opacity-70">{idx + 1}.</span> : null}
                  {q.question}
                </p>
                {q.options.length > 0 ? (
                  <div className="space-y-1">
                    {q.multiSelect ? (
                      <div className="text-[10.5px] text-[var(--fd-muted)]">Select all that apply</div>
                    ) : null}
                    <div className="flex flex-wrap gap-1.5" data-testid="external-question-choices">
                      {q.options.map((choice) => {
                        const active = picked.includes(choice);
                        return (
                          <button
                            key={choice}
                            type="button"
                            aria-pressed={active}
                            onClick={() => toggleOption(idx, choice, q.multiSelect)}
                            className={cn(
                              "fd-pill py-1 text-[11px] font-medium transition-colors",
                              active
                                ? "border-transparent bg-[var(--fd-cta-bg)] text-[var(--fd-cta-fg)]"
                                : undefined,
                            )}
                          >
                            {active ? "✓ " : ""}
                            {choice}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      ) : (
        <p className="max-h-24 overflow-y-auto whitespace-pre-wrap text-[12.5px] leading-snug">
          {fallbackText}
        </p>
      )}
      <textarea
        aria-label={ariaLabel}
        rows={2}
        placeholder={hasOptions ? "Optional note or custom answer…" : placeholder}
        value={draft}
        onChange={(e) => onDraftChange(e.target.value)}
        className="w-full rounded border border-[var(--fd-border)] bg-transparent px-2 py-1.5 text-[12px]"
      />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">{footerLeft}</div>
        <div className="flex items-center gap-1.5">
          {secondaryAction ? (
            <button
              type="button"
              disabled={!canSubmit}
              onClick={() => {
                const formatted = composeAnswer();
                if (!formatted) return;
                setSelectedByIdx({});
                secondaryAction.onClick(formatted);
              }}
              className="rounded border border-[var(--fd-border)] px-2 py-1 text-[11px] text-[var(--fd-muted)] hover:bg-white/[0.06] disabled:opacity-40"
            >
              {secondaryAction.label}
            </button>
          ) : null}
          <button type="submit" className="primary" disabled={!canSubmit}>
            {primaryLabel}
          </button>
        </div>
      </div>
    </form>
  );
}

export function AttentionQueue({
  theme,
  items,
  focusedKey,
  onFocusKey,
  draftsByKey,
  onDraftChange,
  busyKey,
  onResolvePermission,
  onReplyThread,
  onDismissThread,
  onReplyExternal,
  onReplyExternalInFormadeck,
  onCopyFocusExternal,
  onDismissExternal,
  onAnswerSwarmQuestion,
  onDismissSwarmQuestion,
  onChangeQueue,
  onLaunchHandoff,
  onOpenThread,
  onOpenSession,
}: AttentionQueueProps) {
  const [expanded, setExpanded] = useState(true);
  const { borderCls, mutedCls, hoverBg } = theme;

  if (items.length === 0) return null;

  const currentIdx = Math.max(
    0,
    items.findIndex((i) => i.key === focusedKey),
  );
  const current = items[currentIdx] ?? items[0]!;
  const meta = KIND_META[current.kind];
  const draft = draftsByKey[current.key] ?? "";

  const step = (delta: number) => {
    if (items.length < 2) return;
    const nextIdx = (currentIdx + delta + items.length) % items.length;
    onFocusKey(items[nextIdx]!.key);
    setExpanded(true);
  };

  return (
    <section
      data-testid="attention-queue"
      aria-label="Waiting items"
      className={cn("attention-bar shrink-0 border-l-[2.5px]", meta.borderCls)}
    >
      {/* Queue header with explicit count and focus-locked steppers */}
      <div className="flex items-center justify-between gap-2 px-3 py-1.5">
        <button
          type="button"
          onClick={() => setExpanded((v) => !v)}
          className="flex min-w-0 items-center gap-1.5 text-left"
        >
          <span className={cn("font-mono text-[11px] font-bold leading-none", meta.colorCls)}>
            {meta.glyph}
          </span>
          <span className={cn("shrink-0 text-[11.5px] font-semibold", meta.colorCls)}>
            {currentIdx + 1} of {items.length} waiting
          </span>
          <span className={cn("truncate text-[11px]", mutedCls)}>· {meta.label}</span>
        </button>

        <div className="flex shrink-0 items-center gap-0.5">
          {items.length > 1 ? (
            <>
              <button
                type="button"
                aria-label="Previous waiting item"
                onClick={() => step(-1)}
                className={cn("rounded p-1", hoverBg, mutedCls)}
              >
                <Icon name="chevronLeft" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                aria-label="Next waiting item"
                onClick={() => step(1)}
                className={cn("rounded p-1", hoverBg, mutedCls)}
              >
                <Icon name="chevronRight" className="h-3.5 w-3.5" />
              </button>
            </>
          ) : null}
          <button
            type="button"
            aria-label={expanded ? "Collapse attention bar" : "Expand attention bar"}
            onClick={() => setExpanded((v) => !v)}
            className={cn("rounded p-1", hoverBg, mutedCls)}
          >
            <Icon name={expanded ? "chevronDown" : "chevronRight"} className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {expanded ? (
        <div className="space-y-2 px-3 pb-2.5">
          {/* Unmistakable context banner */}
          <div
            data-testid="attention-context"
            className="flex items-center justify-between gap-2 text-[11.5px]"
          >
            <div className="min-w-0 truncate">
              <strong className="font-semibold capitalize">{current.agent}</strong>
              <span className={mutedCls}> · </span>
              <span className="font-medium">{current.projectName}</span>
              <span className={mutedCls}> · {current.chatTitle}</span>
            </div>
            {current.kind === "managed-question" || current.kind === "failure" ? (
              <button
                type="button"
                onClick={() => onDismissThread(current.thread.id)}
                className={cn("shrink-0 text-[11px] hover:underline", mutedCls)}
              >
                Dismiss
              </button>
            ) : current.kind === "external-question" ? (
              <button
                type="button"
                onClick={() => onDismissExternal(current.session)}
                className={cn("shrink-0 text-[11px] hover:underline", mutedCls)}
              >
                Dismiss
              </button>
            ) : current.kind === "swarm-question" ? (
              <button
                type="button"
                onClick={() => onDismissSwarmQuestion(current.question.id)}
                className={cn("shrink-0 text-[11px] hover:underline", mutedCls)}
              >
                Dismiss
              </button>
            ) : null}
          </div>

          {/* Item-specific body */}
          {current.kind === "approval" ? (
            <div className="space-y-1.5">
              <p className="text-[12.5px] leading-snug">{current.request.question}</p>
              <div className={cn("text-[11px]", mutedCls)}>{current.request.detail}</div>
              <input
                type="text"
                aria-label={`Note for ${current.request.agent}`}
                placeholder="Optional note…"
                value={draft}
                onChange={(e) => onDraftChange(current.key, e.target.value)}
                className={cn("w-full rounded border bg-transparent px-2 py-1 text-[12px]", borderCls)}
              />
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={busyKey === current.request.key}
                  onClick={() => onResolvePermission(current.request, true)}
                  className="primary"
                >
                  Approve
                </button>
                <button
                  type="button"
                  disabled={busyKey === current.request.key}
                  onClick={() => onResolvePermission(current.request, false)}
                  className="danger"
                >
                  Deny
                </button>
              </div>
            </div>
          ) : null}

          {current.kind === "managed-question" ? (
            <QuestionPromptForm
              itemKey={current.key}
              questions={current.thread.pendingQuestions ?? []}
              fallbackText={current.thread.messages[current.thread.messages.length - 1]?.text ?? ""}
              draft={draft}
              onDraftChange={(val) => onDraftChange(current.key, val)}
              placeholder={`Replying to ${current.thread.target} in ${current.projectName}…`}
              ariaLabel={`Reply to ${current.thread.target}`}
              primaryLabel="Send reply ↑"
              onSubmit={(answer) => onReplyThread(current.thread, answer)}
              footerLeft={
                <button
                  type="button"
                  onClick={() => onOpenThread(current.thread)}
                  className={cn("text-[11.5px] hover:underline", mutedCls)}
                >
                  Open chat
                </button>
              }
            />
          ) : null}

          {current.kind === "external-question" ? (
            (() => {
              const extQuestions: StructuredQuestion[] =
                current.session.questions && current.session.questions.length > 0
                  ? current.session.questions
                  : current.session.choices && current.session.choices.length > 0
                    ? [
                        {
                          question: current.session.lastMessage || current.session.summary,
                          options: current.session.choices,
                          multiSelect: false,
                        },
                      ]
                    : [];
              const isAntigravityExternal =
                !current.session.resumableCli &&
                current.session.source.toLowerCase() === "antigravity" &&
                Boolean(onReplyExternalInFormadeck);
              return (
                <div className="space-y-1.5">
                  <div className={cn("text-[11px]", mutedCls)}>
                    {current.session.shortId} · {formatAge(current.session.updatedSecsAgo)} ago ·{" "}
                    {current.session.resumableCli
                      ? `Resumes ${current.session.resumableCli} session`
                      : isAntigravityExternal
                        ? "Continues in FormaDeck"
                        : `Copies reply & focuses ${current.session.source}`}
                  </div>
                  <QuestionPromptForm
                    itemKey={current.key}
                    questions={extQuestions}
                    fallbackText={current.session.lastMessage || current.session.summary}
                    draft={draft}
                    onDraftChange={(val) => onDraftChange(current.key, val)}
                    placeholder={
                      current.session.resumableCli
                        ? `Replying to ${current.session.source} in ${current.projectName}…`
                        : isAntigravityExternal
                          ? `Reply to continue in FormaDeck…`
                          : `Write reply to copy & focus ${current.session.source}…`
                    }
                    ariaLabel={`Reply to ${current.session.source}`}
                    primaryLabel={
                      current.session.resumableCli
                        ? "Send reply ↑"
                        : isAntigravityExternal
                          ? "Reply in FormaDeck ↑"
                          : `Copy & focus ${current.session.source}`
                    }
                    onSubmit={(answer) => {
                      if (current.session.resumableCli) {
                        onReplyExternal(current.session, answer);
                      } else if (isAntigravityExternal && onReplyExternalInFormadeck) {
                        onReplyExternalInFormadeck(current.session, answer);
                      } else {
                        onCopyFocusExternal(current.session, answer);
                      }
                    }}
                    secondaryAction={
                      isAntigravityExternal
                        ? {
                            label: "Copy & focus",
                            onClick: (answer) => onCopyFocusExternal(current.session, answer),
                          }
                        : undefined
                    }
                    footerLeft={
                      <button
                        type="button"
                        onClick={() => onOpenSession(current.session)}
                        className={cn("text-[11.5px] hover:underline", mutedCls)}
                      >
                        Open chat
                      </button>
                    }
                  />
                </div>
              );
            })()
          ) : null}

          {current.kind === "swarm-question" ? (
            <QuestionPromptForm
              itemKey={current.key}
              questions={
                current.question.choices.length > 0
                  ? [
                      {
                        question: current.question.question,
                        options: current.question.choices,
                        multiSelect: false,
                      },
                    ]
                  : []
              }
              fallbackText={current.question.question}
              draft={draft}
              onDraftChange={(val) => onDraftChange(current.key, val)}
              placeholder={`Answer ${current.question.agent} in ${current.projectName}…`}
              ariaLabel={`Reply to ${current.question.agent}`}
              primaryLabel="Send reply ↑"
              onSubmit={(answer) => onAnswerSwarmQuestion(current.question.id, answer)}
              footerLeft={
                <span className={cn("text-[11px]", mutedCls)}>
                  {current.question.fallbackIfAway
                    ? `AFK fallback: ${current.question.fallbackIfAway}`
                    : "Structured MCP request"}
                </span>
              }
            />
          ) : null}

          {current.kind === "failure" ? (
            <div className="space-y-1.5">
              <p className="max-h-20 overflow-y-auto whitespace-pre-wrap text-[12.5px] leading-snug">
                {current.thread.messages[current.thread.messages.length - 1]?.text || "Run failed."}
              </p>
              <button
                type="button"
                onClick={() => onOpenThread(current.thread)}
                className="link-action text-[12px]"
              >
                Open chat →
              </button>
            </div>
          ) : null}

          {current.kind === "handoff" ? (
            <ReviewHandoff
              item={current.item}
              parent={current.parent}
              change={(next) => onChangeQueue(current.queueKey, next)}
              launch={(prompt) => onLaunchHandoff(current.queueKey, current.item, current.parent, prompt)}
            />
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
