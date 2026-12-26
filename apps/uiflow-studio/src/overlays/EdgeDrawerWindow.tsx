import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Icon } from "../components/icons";
import {
  fetchDaemonSnapshot,
  fetchLiveActivity,
  focusAppWindow,
  focusStudioWindow,
  getOverlayState,
  resolveEscalationViaDaemon,
  runDockerAction,
  runQuickCommand,
  setEdgeDrawerExpanded,
  type LiveActivitySnapshot,
  type OverlaySyncPayload,
  type QuickCommandResult,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type { EdgeDrawerStyle, EdgeExpandMode, EdgeModulesConfig } from "../lib/types";

interface LiveQuestion {
  id: string;
  agent: string;
  question: string;
  detail: string;
  source: "embedded" | "daemon";
}

const DEFAULT_MODULES: EdgeModulesConfig = {
  approvals: true,
  antigravity: true,
  terminals: true,
  agents: true,
  docker: true,
  git: true,
  commandBar: true,
  notifications: true,
};

const MODULE_LABELS: Array<{ key: keyof EdgeModulesConfig; label: string }> = [
  { key: "approvals", label: "Approvals" },
  { key: "antigravity", label: "Antigravity" },
  { key: "terminals", label: "Terminals" },
  { key: "agents", label: "Agents" },
  { key: "docker", label: "Docker" },
  { key: "git", label: "Git" },
  { key: "notifications", label: "Feed" },
  { key: "commandBar", label: "Command bar" },
];

function formatAge(secs: number): string {
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m`;
  return `${Math.floor(secs / 3600)}h`;
}

function mapPendingList(raw: unknown[] | undefined, source: "embedded" | "daemon"): LiveQuestion[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item, idx) => {
      if (!item || typeof item !== "object") return null;
      const obj = item as Record<string, unknown>;
      const req = (obj.request && typeof obj.request === "object"
        ? (obj.request as Record<string, unknown>)
        : obj) as Record<string, unknown>;
      const meta = (req.metadata && typeof req.metadata === "object"
        ? (req.metadata as Record<string, unknown>)
        : {}) as Record<string, unknown>;
      const id =
        typeof req.request_id === "string"
          ? req.request_id
          : typeof req.id === "string"
            ? req.id
            : `esc-${source}-${idx}`;
      return {
        id,
        agent:
          typeof meta.agent_id === "string"
            ? meta.agent_id
            : typeof req.source === "string"
              ? req.source
              : "Agent",
        question:
          typeof req.summary === "string"
            ? req.summary
            : typeof req.reason === "string"
              ? req.reason
              : "Approval requested",
        detail: typeof req.action === "string" ? req.action : "Pending action",
        source,
      };
    })
    .filter((x): x is LiveQuestion => x !== null);
}

export function EdgeDrawerWindow() {
  const [expanded, setExpanded] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [customizing, setCustomizing] = useState(false);
  const [aesthetic, setAesthetic] = useState("obsidian");
  const [edgeStyle, setEdgeStyle] = useState<EdgeDrawerStyle>("minimal");
  const [expandMode, setExpandMode] = useState<EdgeExpandMode>("hover");
  const [modules, setModules] = useState<EdgeModulesConfig>(DEFAULT_MODULES);

  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);
  const [questions, setQuestions] = useState<LiveQuestion[]>([]);
  const [replyNotes, setReplyNotes] = useState<Record<string, string>>({});
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const [cmdTarget, setCmdTarget] = useState<"shell" | "codex" | "gemini">("shell");
  const [cmdText, setCmdText] = useState("");
  const [cmdRunning, setCmdRunning] = useState(false);
  const [cmdOutput, setCmdOutput] = useState<QuickCommandResult | null>(null);

  const flashToast = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 2400);
  };

  useEffect(() => {
    document.documentElement.classList.add("overlay-transparent");
    document.documentElement.dataset.aesthetic = aesthetic;
    return () => {
      document.documentElement.classList.remove("overlay-transparent");
    };
  }, [aesthetic]);

  const applyPayload = useCallback((payload: OverlaySyncPayload) => {
    setAesthetic(payload.aesthetic);
    if (payload.edgeStyle === "minimal" || payload.edgeStyle === "glass" || payload.edgeStyle === "strip") {
      setEdgeStyle(payload.edgeStyle);
    }
    if (payload.edgeExpandMode === "hover" || payload.edgeExpandMode === "click") {
      setExpandMode(payload.edgeExpandMode);
    }
    if (payload.edgeModules) {
      setModules({ ...DEFAULT_MODULES, ...payload.edgeModules });
    }
  }, []);

  const setOpen = async (next: boolean) => {
    setExpanded(next);
    if (!next) setCustomizing(false);
    await setEdgeDrawerExpanded(next);
  };

  const poll = useCallback(async () => {
    const live = await fetchLiveActivity();
    let mergedQuestions: LiveQuestion[] = [];
    if (live) {
      setActivity(live);
      mergedQuestions = mapPendingList(live.pendingEscalations, "embedded");
    }
    const snap = await fetchDaemonSnapshot();
    if (snap.connected && Array.isArray(snap.pending)) {
      const seen = new Set(mergedQuestions.map((q) => q.id));
      for (const q of mapPendingList(snap.pending, "daemon")) {
        if (!seen.has(q.id)) mergedQuestions.push(q);
      }
    }
    setQuestions(mergedQuestions);
  }, []);

  useEffect(() => {
    void poll();
    const timer = window.setInterval(() => void poll(), 3500);
    return () => window.clearInterval(timer);
  }, [poll]);

  useEffect(() => {
    let active = true;
    let unlistenState: (() => void) | undefined;
    let unlistenEvent: (() => void) | undefined;
    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenState = await listen<OverlaySyncPayload>("formadeck:overlay-state", (ev) => {
          if (!active) return;
          applyPayload(ev.payload);
        });
        unlistenEvent = await listen<Record<string, unknown>>("formadeck:live-event", () => {
          if (!active) return;
          void poll();
        });
        const initial = await getOverlayState();
        if (active && initial) applyPayload(initial);
      } catch {
        // browser fallback
      }
    })();
    return () => {
      active = false;
      unlistenState?.();
      unlistenEvent?.();
    };
  }, [applyPayload, poll]);

  const handleResolve = async (id: string, approved: boolean) => {
    const note = replyNotes[id]?.trim();
    await resolveEscalationViaDaemon(id, approved, note || undefined);
    setQuestions((prev) => prev.filter((q) => q.id !== id));
    setReplyNotes((prev) => {
      const next = { ...prev };
      delete next[id];
      return next;
    });
    flashToast(approved ? "Approved request" : "Denied request");
    void poll();
  };

  const handleDocker = async (container: string, action: "start" | "stop" | "restart") => {
    setBusyAction(`${container}:${action}`);
    const res = await runDockerAction(container, action);
    setBusyAction(null);
    flashToast(res.ok ? `${container} ${action}ed` : res.error ?? "Docker failed");
    void poll();
  };

  const handleGitFetch = async () => {
    if (!activity?.git?.root) return;
    setBusyAction("git:fetch");
    const res = await runQuickCommand("git fetch --quiet", "shell", activity.git.root);
    setBusyAction(null);
    flashToast(res.ok && res.result.ok ? "Git fetched" : "Git fetch failed");
    void poll();
  };

  const handleFocus = async (appName: string) => {
    await focusAppWindow(appName);
  };

  const handleRunCmd = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = cmdText.trim();
    if (!trimmed || cmdRunning) return;
    setCmdRunning(true);
    const res = await runQuickCommand(trimmed, cmdTarget, activity?.git?.root);
    setCmdRunning(false);
    if (res.ok) {
      setCmdOutput(res.result);
      setCmdText("");
    } else {
      setCmdOutput({ ok: false, stdout: "", stderr: res.error, exitCode: -1, durationMs: 0 });
    }
    void poll();
  };

  const toggleLocalModule = (key: keyof EdgeModulesConfig) => {
    setModules((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const isLight = aesthetic === "paper";
  const hasAlerts = questions.length > 0;
  const agSessions = activity?.agentSessions.filter((s) => s.source === "Antigravity") ?? [];
  const otherSessions = activity?.agentSessions.filter((s) => s.source !== "Antigravity") ?? [];
  const hasActiveWork =
    agSessions.some((s) => s.status === "active") ||
    (activity?.terminalTasks.length ?? 0) > 0;

  const surfaceCls = isLight
    ? "bg-[#f6f4ef]/96 text-[#1e211d] border-[#d6d0c4]"
    : edgeStyle === "glass" || aesthetic === "glass"
      ? "bg-[#0e1424]/78 text-[#e8eef7] border-white/18 backdrop-blur-2xl"
      : "bg-[#0c0f15]/96 text-[#e6edf3] border-white/[0.09]";
  const dividerCls = isLight ? "border-[#e3ddd0]" : "border-white/[0.07]";
  const mutedCls = isLight ? "text-[#676d63]" : "text-[#7d889c]";
  const rowHoverCls = isLight ? "hover:bg-black/[0.035]" : "hover:bg-white/[0.04]";
  const accentTextCls = isLight ? "text-[#4e7c59]" : "text-[#7c8cff]";

  const statusDotColor = hasAlerts
    ? "bg-[#f5b955]"
    : hasActiveWork
      ? "bg-[#4ade80]"
      : isLight
        ? "bg-[#8d9489]"
        : "bg-[#4b5568]";

  return (
    <div
      className="flex h-screen w-screen items-center justify-end bg-transparent"
      onMouseEnter={() => {
        if (expandMode === "hover" && !expanded) void setOpen(true);
      }}
      onMouseLeave={() => {
        if (expandMode === "hover" && !pinned && expanded) void setOpen(false);
      }}
    >
      {/* Collapsed handle — clean, pill-free, 3 switchable aesthetics */}
      <button
        type="button"
        aria-label={expanded ? "Collapse monitor" : "Expand monitor"}
        onClick={() => {
          const next = !pinned;
          setPinned(next);
          void setOpen(next);
        }}
        className={cn(
          "flex shrink-0 flex-col items-center justify-center border border-r-0 transition-colors",
          surfaceCls,
          edgeStyle === "strip"
            ? "h-[168px] w-[34px] gap-3.5 rounded-l-xl py-3"
            : edgeStyle === "glass"
              ? "h-[132px] w-[20px] gap-2.5 rounded-l-lg"
              : "h-[96px] w-[18px] gap-2 rounded-l-md",
        )}
      >
        {edgeStyle === "strip" ? (
          <>
            <Icon name={expanded ? "chevronRight" : "chevronLeft"} className={cn("h-3 w-3", mutedCls)} />
            <span className="relative" title="Antigravity">
              <Icon name="code" className="h-3.5 w-3.5 opacity-80" />
              {agSessions.some((s) => s.status === "active") ? (
                <span className="absolute -right-1 -top-1 h-1.5 w-1.5 rounded-full bg-[#4ade80]" />
              ) : null}
            </span>
            <span className="relative" title="Terminals & Builds">
              <Icon name="terminal" className="h-3.5 w-3.5 opacity-80" />
              {(activity?.terminalTasks.length ?? 0) > 0 ? (
                <span className="absolute -right-1 -top-1 h-1.5 w-1.5 rounded-full bg-[#7c8cff]" />
              ) : null}
            </span>
            <span className="relative" title="Agents & Approvals">
              <Icon name="sparkles" className={cn("h-3.5 w-3.5", hasAlerts ? "text-[#f5b955]" : "opacity-80")} />
              {hasAlerts ? (
                <span className="absolute -right-1.5 -top-1.5 h-2 w-2 rounded-full bg-[#f5b955]" />
              ) : null}
            </span>
            <span className="relative" title="Docker & Git">
              <Icon name="branch" className="h-3.5 w-3.5 opacity-70" />
            </span>
          </>
        ) : (
          <>
            <span className={cn("h-6 w-[2px] rounded-full opacity-55", isLight ? "bg-[#4e7c59]" : "bg-[#9aa3b2]")} />
            <span className={cn("h-1.5 w-1.5 rounded-full", statusDotColor, hasAlerts && "animate-pulse")} />
            {edgeStyle === "glass" ? (
              <Icon name={expanded ? "chevronRight" : "chevronLeft"} className={cn("h-2.5 w-2.5", mutedCls)} />
            ) : null}
          </>
        )}
      </button>

      {/* Expanded unified sheet — single surface, hairline dividers, flat rows */}
      {expanded ? (
        <aside
          className={cn(
            "flex h-[560px] flex-1 flex-col overflow-hidden rounded-l-xl border border-r-0 shadow-[-18px_0_48px_-14px_rgba(0,0,0,0.65)]",
            surfaceCls,
          )}
        >
          {/* Minimal header */}
          <div className={cn("flex items-center justify-between border-b px-4 py-2.5", dividerCls)}>
            <div className="flex items-center gap-2">
              <span className={cn("h-1.5 w-1.5 rounded-full", statusDotColor)} />
              <span className="text-[12px] font-semibold tracking-tight">Live Monitor</span>
              {toast ? (
                <span className={cn("ml-1 text-[10px]", accentTextCls)}>{toast}</span>
              ) : null}
            </div>
            <div className="flex items-center gap-1">
              <button
                type="button"
                title="Customize drawer"
                onClick={() => setCustomizing((v) => !v)}
                className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls, customizing && accentTextCls)}
              >
                <Icon name="sliders" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Pin drawer"
                onClick={() => setPinned((p) => !p)}
                className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls, pinned && accentTextCls)}
              >
                <Icon name="pin" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Open FormaDeck Studio"
                onClick={() => void focusStudioWindow()}
                className={cn("rounded px-1.5 py-0.5 text-[10px] font-medium transition-colors", mutedCls, rowHoverCls)}
              >
                Studio
              </button>
            </div>
          </div>

          {/* Inline customization strip */}
          {customizing ? (
            <div className={cn("space-y-2 border-b px-4 py-2.5 text-[10.5px]", dividerCls, isLight ? "bg-black/[0.025]" : "bg-white/[0.02]")}>
              <div className="flex items-center justify-between">
                <span className={mutedCls}>Handle style</span>
                <div className="flex items-center gap-2">
                  {(["minimal", "glass", "strip"] as EdgeDrawerStyle[]).map((st) => (
                    <button
                      key={st}
                      type="button"
                      onClick={() => setEdgeStyle(st)}
                      className={cn(
                        "capitalize transition-colors",
                        edgeStyle === st ? cn("font-semibold underline underline-offset-4", accentTextCls) : mutedCls,
                      )}
                    >
                      {st}
                    </button>
                  ))}
                </div>
              </div>
              <div className="flex flex-wrap gap-x-3 gap-y-1">
                {MODULE_LABELS.map((m) => (
                  <label key={m.key} className="inline-flex cursor-pointer items-center gap-1 text-[10px]">
                    <input
                      type="checkbox"
                      checked={modules[m.key]}
                      onChange={() => toggleLocalModule(m.key)}
                      className="accent-[#7c8cff]"
                    />
                    <span className={modules[m.key] ? "" : mutedCls}>{m.label}</span>
                  </label>
                ))}
              </div>
            </div>
          ) : null}

          {/* Unified scrollable feed */}
          <div className={cn("flex-1 divide-y overflow-y-auto", dividerCls)}>
            {/* Approvals */}
            {modules.approvals && questions.length > 0 ? (
              <section className="space-y-2.5 px-4 py-3">
                <div className="text-[10px] font-medium uppercase tracking-[0.12em] text-[#f5b955]">
                  Needs input · {questions.length}
                </div>
                {questions.map((q) => (
                  <div key={q.id} className="space-y-1.5 border-l-2 border-[#f5b955] pl-2.5">
                    <div className="flex items-baseline justify-between gap-2">
                      <span className="text-[11px] font-semibold">{q.question}</span>
                      <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>{q.agent}</span>
                    </div>
                    <div className={cn("font-mono text-[10px]", mutedCls)}>{q.detail}</div>
                    <input
                      type="text"
                      placeholder="Optional response or guidance…"
                      value={replyNotes[q.id] ?? ""}
                      onChange={(e) => setReplyNotes((p) => ({ ...p, [q.id]: e.target.value }))}
                      className={cn(
                        "w-full border-b bg-transparent py-1 text-[10.5px] outline-none placeholder:opacity-50",
                        dividerCls,
                      )}
                    />
                    <div className="flex items-center gap-3 pt-0.5 text-[10.5px] font-medium">
                      <button
                        type="button"
                        onClick={() => void handleResolve(q.id, true)}
                        className="text-[#4ade80] hover:underline"
                      >
                        Approve
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleResolve(q.id, false)}
                        className={cn("hover:underline", mutedCls)}
                      >
                        Deny
                      </button>
                    </div>
                  </div>
                ))}
              </section>
            ) : null}

            {/* Antigravity live sessions */}
            {modules.antigravity ? (
              <section className="px-4 py-3">
                <div className="mb-1.5 flex items-center justify-between">
                  <span className={cn("text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                    Antigravity
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleFocus("Antigravity")}
                    className={cn("text-[10px] hover:underline", accentTextCls)}
                  >
                    Focus
                  </button>
                </div>
                {agSessions.length > 0 ? (
                  <div className="space-y-1.5">
                    {agSessions.slice(0, 2).map((s) => (
                      <div key={s.sessionId} className="space-y-0.5">
                        <div className="flex items-center justify-between gap-2 text-[11px]">
                          <span className="flex items-center gap-1.5 font-medium">
                            <span className={cn("h-1.5 w-1.5 rounded-full", s.status === "active" ? "bg-[#4ade80]" : "bg-[#566074]")} />
                            <span className="truncate">{s.summary}</span>
                          </span>
                          <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>
                            {formatAge(s.updatedSecsAgo)}
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className={cn("text-[10.5px]", mutedCls)}>No active session in last 24h</div>
                )}
              </section>
            ) : null}

            {/* Active Terminals & Builds */}
            {modules.terminals ? (
              <section className="px-4 py-3">
                <div className="mb-1.5 flex items-center justify-between">
                  <span className={cn("text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                    Terminals &amp; Builds
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleFocus("Windows Terminal")}
                    className={cn("text-[10px] hover:underline", accentTextCls)}
                  >
                    Focus
                  </button>
                </div>
                {activity?.terminalTasks.length ? (
                  <div className="space-y-1">
                    {activity.terminalTasks.slice(0, 4).map((t) => (
                      <div key={t.pid} className={cn("flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10.5px]", rowHoverCls)}>
                        <span className="min-w-0 truncate font-mono">
                          <span className="mr-1.5 opacity-60">{t.name}</span>
                          {t.commandLine}
                        </span>
                        <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>
                          {formatAge(t.elapsedSecs)}
                        </span>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className={cn("text-[10.5px]", mutedCls)}>No active build commands detected</div>
                )}
              </section>
            ) : null}

            {/* Other Coding Agents (Codex, etc.) */}
            {modules.agents ? (
              <section className="px-4 py-3">
                <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                  Agents
                </div>
                {otherSessions.length > 0 ? (
                  <div className="space-y-1.5">
                    {otherSessions.map((s) => (
                      <div key={s.sessionId} className="flex items-center justify-between gap-2 text-[11px]">
                        <span className="min-w-0 truncate">
                          <span className={cn("mr-1.5 font-medium", accentTextCls)}>{s.source}</span>
                          <span className={mutedCls}>{s.summary}</span>
                        </span>
                        <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>
                          {formatAge(s.updatedSecsAgo)}
                        </span>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className={cn("text-[10.5px]", mutedCls)}>Waiting for Codex / Gemini / Freebuff activity</div>
                )}
              </section>
            ) : null}

            {/* Docker */}
            {modules.docker ? (
              <section className="px-4 py-3">
                <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                  Docker
                </div>
                {activity?.dockerContainers.length ? (
                  <div className="space-y-1">
                    {activity.dockerContainers.slice(0, 5).map((c) => (
                      <div key={c.name} className={cn("group flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10.5px]", rowHoverCls)}>
                        <span className="flex min-w-0 items-center gap-1.5 font-mono">
                          <span className={cn("h-1.5 w-1.5 rounded-full", c.running ? "bg-[#4ade80]" : "bg-[#566074]")} />
                          <span className="truncate">{c.name}</span>
                        </span>
                        <span className="flex shrink-0 items-center gap-2 text-[9.5px]">
                          <span className={cn("group-hover:hidden", mutedCls)}>{c.running ? "running" : "stopped"}</span>
                          {c.running ? (
                            <>
                              <button
                                type="button"
                                disabled={busyAction !== null}
                                onClick={() => void handleDocker(c.name, "stop")}
                                className={cn("hidden hover:underline group-hover:inline", mutedCls)}
                              >
                                Stop
                              </button>
                              <button
                                type="button"
                                disabled={busyAction !== null}
                                onClick={() => void handleDocker(c.name, "restart")}
                                className={cn("hidden hover:underline group-hover:inline", accentTextCls)}
                              >
                                Restart
                              </button>
                            </>
                          ) : (
                            <button
                              type="button"
                              disabled={busyAction !== null}
                              onClick={() => void handleDocker(c.name, "start")}
                              className="hidden text-[#4ade80] hover:underline group-hover:inline"
                            >
                              Start
                            </button>
                          )}
                        </span>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div className={cn("text-[10.5px]", mutedCls)}>Engine idle or no containers</div>
                )}
              </section>
            ) : null}

            {/* Git */}
            {modules.git && activity?.git ? (
              <section className="flex items-center justify-between px-4 py-2.5 text-[11px]">
                <span className="flex items-center gap-1.5 font-mono">
                  <Icon name="branch" className={cn("h-3 w-3", accentTextCls)} />
                  <span>{activity.git.branch}</span>
                  <span className={cn("text-[10px]", mutedCls)}>
                    {activity.git.changedFiles} changed
                  </span>
                </span>
                <button
                  type="button"
                  disabled={busyAction === "git:fetch"}
                  onClick={() => void handleGitFetch()}
                  className={cn("text-[10px] hover:underline", accentTextCls)}
                >
                  {busyAction === "git:fetch" ? "Fetching…" : "Fetch"}
                </button>
              </section>
            ) : null}

            {/* Recent live hook events */}
            {modules.notifications && (activity?.recentEvents.length ?? 0) > 0 ? (
              <section className="px-4 py-3">
                <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                  Recent Events
                </div>
                <div className="space-y-1">
                  {activity!.recentEvents.slice(0, 5).map((ev) => (
                    <div key={ev.id} className="flex items-baseline justify-between gap-2 text-[10.5px]">
                      <span className="min-w-0 truncate">
                        <span className={cn("mr-1.5 font-medium", accentTextCls)}>{ev.source}</span>
                        <span className={mutedCls}>{ev.summary}</span>
                      </span>
                    </div>
                  ))}
                </div>
              </section>
            ) : null}
          </div>

          {/* Command output strip (only when a command was run) */}
          {cmdOutput ? (
            <div className={cn("max-h-24 overflow-y-auto border-t px-4 py-2 font-mono text-[9.5px]", dividerCls, isLight ? "bg-black/[0.03]" : "bg-black/35")}>
              <div className="mb-1 flex items-center justify-between">
                <span className={cmdOutput.ok ? "text-[#4ade80]" : "text-[#ff6b6b]"}>
                  exit {cmdOutput.exitCode} · {cmdOutput.durationMs}ms
                </span>
                <button type="button" onClick={() => setCmdOutput(null)} className={mutedCls}>
                  clear
                </button>
              </div>
              <pre className="whitespace-pre-wrap break-words opacity-85">
                {cmdOutput.stdout || cmdOutput.stderr || "(no output)"}
              </pre>
            </div>
          ) : null}

          {/* Quick command & agent dispatch bar */}
          {modules.commandBar ? (
            <form onSubmit={(e) => void handleRunCmd(e)} className={cn("flex items-center gap-2 border-t px-3 py-2", dividerCls)}>
              <select
                aria-label="Command target"
                value={cmdTarget}
                onChange={(e) => setCmdTarget(e.target.value as "shell" | "codex" | "gemini")}
                className={cn("bg-transparent text-[10px] font-medium outline-none", accentTextCls)}
              >
                <option value="shell" className="bg-[#12151c] text-[#e6edf3]">Shell</option>
                <option value="codex" className="bg-[#12151c] text-[#e6edf3]">Codex</option>
                <option value="gemini" className="bg-[#12151c] text-[#e6edf3]">Gemini</option>
              </select>
              <input
                type="text"
                value={cmdText}
                onChange={(e) => setCmdText(e.target.value)}
                placeholder={cmdTarget === "shell" ? "Run command…" : `Message ${cmdTarget}…`}
                className="min-w-0 flex-1 bg-transparent font-mono text-[10.5px] outline-none placeholder:opacity-45"
              />
              <button
                type="submit"
                disabled={cmdRunning || !cmdText.trim()}
                className={cn("text-[10px] font-semibold disabled:opacity-35", accentTextCls)}
              >
                {cmdRunning ? "…" : "Run"}
              </button>
            </form>
          ) : null}
        </aside>
      ) : null}
    </div>
  );
}
