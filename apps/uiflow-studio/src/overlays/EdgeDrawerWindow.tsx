import { useEffect, useState } from "react";
import { Icon } from "../components/icons";
import {
  fetchDaemonSnapshot,
  fetchLiveActivity,
  focusStudioWindow,
  getOverlayState,
  resolveEscalationViaDaemon,
  setEdgeDrawerExpanded,
  type LiveActivitySnapshot,
  type OverlaySyncPayload,
} from "../lib/daemon";
import { cn } from "../lib/format";

interface LiveNote {
  id: string;
  source: string;
  message: string;
  tone: "ok" | "info" | "warn" | "danger";
  time: string;
}

interface LiveQuestion {
  id: string;
  agent: string;
  question: string;
  detail: string;
}

export function EdgeDrawerWindow() {
  const [expanded, setExpanded] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [aesthetic, setAesthetic] = useState("obsidian");
  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);
  const [questions, setQuestions] = useState<LiveQuestion[]>([]);
  const [notes, setNotes] = useState<LiveNote[]>([
    {
      id: "init-1",
      source: "FormaDeck",
      message: "Edge drawer connected to live hooks & processes",
      tone: "ok",
      time: "now",
    },
  ]);

  useEffect(() => {
    document.documentElement.classList.add("overlay-transparent");
    document.documentElement.dataset.aesthetic = aesthetic;
    return () => {
      document.documentElement.classList.remove("overlay-transparent");
    };
  }, [aesthetic]);

  const setOpen = async (next: boolean) => {
    setExpanded(next);
    await setEdgeDrawerExpanded(next);
  };

  // Poll real running apps, Docker, Git, and pending agent escalations.
  useEffect(() => {
    let active = true;
    const poll = async () => {
      const live = await fetchLiveActivity();
      if (active && live) setActivity(live);

      const snap = await fetchDaemonSnapshot();
      if (active && snap.connected && Array.isArray(snap.pending)) {
        const mapped: LiveQuestion[] = snap.pending
          .map((item, idx) => {
            if (!item || typeof item !== "object") return null;
            const obj = item as Record<string, unknown>;
            const req = (obj.request && typeof obj.request === "object"
              ? (obj.request as Record<string, unknown>)
              : obj) as Record<string, unknown>;
            const meta = (req.metadata && typeof req.metadata === "object"
              ? (req.metadata as Record<string, unknown>)
              : {}) as Record<string, unknown>;
            return {
              id: typeof req.id === "string" ? req.id : `esc-${idx}`,
              agent: typeof meta.agent_id === "string" ? meta.agent_id : "Agent",
              question: typeof req.summary === "string" ? req.summary : "Approval requested",
              detail: typeof req.action === "string" ? req.action : "Pending action",
            };
          })
          .filter((x): x is LiveQuestion => x !== null);
        setQuestions(mapped);
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 4000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  // Listen to live hook events from embedded control API & aesthetic sync.
  useEffect(() => {
    let active = true;
    let unlistenState: (() => void) | undefined;
    let unlistenEvent: (() => void) | undefined;
    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenState = await listen<OverlaySyncPayload>("formadeck:overlay-state", (ev) => {
          if (!active) return;
          setAesthetic(ev.payload.aesthetic);
        });
        unlistenEvent = await listen<Record<string, unknown>>("formadeck:live-event", (ev) => {
          if (!active) return;
          const payload = ev.payload;
          const kind = typeof payload.kind === "string" ? payload.kind : "event";
          const source = typeof payload.source === "string" ? payload.source : "Agent";
          setNotes((prev) => [
            {
              id: `ev-${Date.now().toString(36)}`,
              source,
              message: kind.replace(/[._]/g, " "),
              tone: kind.includes("error")
                ? "danger"
                : kind.includes("approval")
                  ? "warn"
                  : kind.includes("stop") || kind.includes("complete")
                    ? "ok"
                    : "info",
              time: "now",
            },
            ...prev.slice(0, 11),
          ]);
        });
        const initial = await getOverlayState();
        if (active && initial) {
          setAesthetic(initial.aesthetic);
        }
      } catch {
        // browser fallback
      }
    })();
    return () => {
      active = false;
      unlistenState?.();
      unlistenEvent?.();
    };
  }, []);

  const handleResolve = async (id: string, approved: boolean) => {
    await resolveEscalationViaDaemon(id, approved);
    setQuestions((prev) => prev.filter((q) => q.id !== id));
    setNotes((prev) => [
      {
        id: `res-${Date.now().toString(36)}`,
        source: "You",
        message: approved ? "Approved agent request" : "Denied agent request",
        tone: approved ? "ok" : "warn",
        time: "now",
      },
      ...prev.slice(0, 11),
    ]);
  };

  const hasAlerts = questions.length > 0;

  return (
    <div
      className="flex h-screen w-screen items-center justify-end bg-transparent"
      onMouseEnter={() => {
        if (!expanded) void setOpen(true);
      }}
      onMouseLeave={() => {
        if (!pinned && expanded) void setOpen(false);
      }}
    >
      {/* Collapsed edge chevron handle */}
      <button
        type="button"
        aria-label={expanded ? "Collapse drawer" : "Expand drawer"}
        onClick={() => {
          const nextPinned = !pinned;
          setPinned(nextPinned);
          void setOpen(nextPinned);
        }}
        className="flex h-28 w-[32px] shrink-0 flex-col items-center justify-center gap-1.5 rounded-l-xl border border-r-0 border-white/15 bg-[#101420]/88 text-[#b0bdd6] shadow-[-8px_0_24px_-8px_rgba(0,0,0,0.65)] backdrop-blur-xl transition-colors hover:text-white"
      >
        <Icon name={expanded ? "chevronRight" : "chevronLeft"} className="h-4 w-4" />
        <span
          className={cn(
            "h-1.5 w-1.5 rounded-full",
            hasAlerts ? "animate-pulse bg-[#f5b955]" : "bg-[#5eead4]",
          )}
        />
      </button>

      {/* Expanded frosted-glass orchestration drawer */}
      {expanded ? (
        <aside className="flex h-[500px] w-[316px] shrink-0 flex-col overflow-hidden rounded-l-2xl border border-r-0 border-white/15 bg-[#0e121c]/92 text-[#e6edf3] shadow-[-16px_0_48px_-14px_rgba(0,0,0,0.75)] backdrop-blur-2xl">
          {/* Header */}
          <div className="flex items-center justify-between border-b border-white/10 px-3.5 py-2.5">
            <div className="flex items-center gap-2">
              <span className="h-2 w-2 rounded-full bg-[#5eead4]" />
              <span className="text-xs font-semibold">FormaDeck Live</span>
            </div>
            <div className="flex items-center gap-1">
              <button
                type="button"
                title="Pin drawer"
                onClick={() => setPinned((p) => !p)}
                className={cn(
                  "rounded-md p-1 text-[#9aa3b2] hover:bg-white/10 hover:text-white",
                  pinned && "text-[#7c8cff]",
                )}
              >
                <Icon name="pin" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Open FormaDeck Studio"
                onClick={() => void focusStudioWindow()}
                className="rounded-md border border-white/12 bg-white/6 px-2 py-0.5 text-[10px] font-medium text-[#d5dce8] hover:bg-white/12"
              >
                Studio
              </button>
            </div>
          </div>

          <div className="flex-1 space-y-3 overflow-y-auto p-3">
            {/* Live running dev apps */}
            <section className="space-y-1.5">
              <div className="text-[9.5px] font-semibold uppercase tracking-[0.14em] text-[#7888a8]">
                Active Apps ({activity?.runningApps.length ?? 0})
              </div>
              <div className="flex flex-wrap gap-1">
                {activity?.runningApps.length ? (
                  activity.runningApps.map((app) => (
                    <span
                      key={app}
                      className="inline-flex items-center gap-1 rounded-full border border-white/10 bg-white/6 px-2 py-0.5 text-[10px] text-[#e6edf3]"
                    >
                      <span className="h-1.5 w-1.5 rounded-full bg-[#4ade80]" />
                      {app}
                    </span>
                  ))
                ) : (
                  <span className="text-[10.5px] text-[#6e7b94]">Scanning…</span>
                )}
              </div>
            </section>

            {/* Git + Docker quick status */}
            {(activity?.git || (activity?.dockerContainers.length ?? 0) > 0) ? (
              <section className="grid gap-1.5">
                {activity?.git ? (
                  <div className="flex items-center justify-between rounded-lg border border-white/10 bg-white/[0.04] px-2.5 py-1.5 text-[10.5px]">
                    <span className="flex items-center gap-1.5 font-medium text-[#e6edf3]">
                      <Icon name="branch" className="h-3 w-3 text-[#7c8cff]" />
                      {activity.git.branch}
                    </span>
                    <span className="font-mono text-[10px] text-[#9aa3b2]">
                      {activity.git.changedFiles} changed
                    </span>
                  </div>
                ) : null}
                {activity?.dockerContainers.map((c) => (
                  <div
                    key={c.name}
                    className="flex items-center justify-between rounded-lg border border-white/10 bg-white/[0.04] px-2.5 py-1.5 text-[10.5px]"
                  >
                    <span className="truncate font-mono text-[#7dd3fc]">{c.name}</span>
                    <span className="truncate text-[9.5px] text-[#9aa3b2]">{c.status}</span>
                  </div>
                ))}
              </section>
            ) : null}

            {/* Interactive Agent Questions */}
            {questions.length > 0 ? (
              <section className="space-y-1.5">
                <div className="text-[9.5px] font-semibold uppercase tracking-[0.14em] text-[#f5b955]">
                  Needs Approval ({questions.length})
                </div>
                {questions.map((q) => (
                  <div
                    key={q.id}
                    className="rounded-xl border border-[#f5b955]/40 bg-[#1a1710]/90 p-2.5"
                  >
                    <div className="text-[10px] font-semibold uppercase text-[#f5b955]">
                      {q.agent} asks
                    </div>
                    <div className="mt-0.5 text-[11.5px] font-medium text-white">{q.question}</div>
                    <div className="mt-0.5 text-[10px] text-[#b8b0a0]">{q.detail}</div>
                    <div className="mt-2 flex gap-1.5">
                      <button
                        type="button"
                        onClick={() => void handleResolve(q.id, true)}
                        className="rounded-md bg-[#7c8cff] px-2.5 py-1 text-[10px] font-semibold text-[#0b0d11] hover:brightness-110"
                      >
                        Approve
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleResolve(q.id, false)}
                        className="rounded-md border border-white/15 bg-white/8 px-2.5 py-1 text-[10px] font-medium text-white hover:bg-white/14"
                      >
                        Deny
                      </button>
                    </div>
                  </div>
                ))}
              </section>
            ) : null}

            {/* Live event stream */}
            <section className="space-y-1.5">
              <div className="text-[9.5px] font-semibold uppercase tracking-[0.14em] text-[#7888a8]">
                Activity
              </div>
              <div className="space-y-1.5">
                {notes.map((n) => (
                  <div
                    key={n.id}
                    className="flex items-start gap-2 rounded-lg border border-white/8 bg-white/[0.03] px-2.5 py-1.5"
                  >
                    <span
                      className={cn(
                        "mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full",
                        n.tone === "ok"
                          ? "bg-[#4ade80]"
                          : n.tone === "warn"
                            ? "bg-[#f5b955]"
                            : n.tone === "danger"
                              ? "bg-[#ff6b6b]"
                              : "bg-[#67b7ff]",
                      )}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-1 text-[10px]">
                        <span className="font-semibold text-[#e6edf3]">{n.source}</span>
                        <span className="text-[#6e7b94]">{n.time}</span>
                      </div>
                      <p className="text-[10.5px] text-[#9aa3b2]">{n.message}</p>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          </div>
        </aside>
      ) : null}
    </div>
  );
}
