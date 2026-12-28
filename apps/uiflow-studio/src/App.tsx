import { useCallback, useEffect, useRef, useState } from "react";
import { CommandRail } from "./components/CommandRail";

import { getRailConfig, setRailExpanded, updateRailConfig } from "./lib/daemon";
import { isTauriRuntime } from "./lib/daemon";
import { cn } from "./lib/format";
import {
  loadRailPreferences,
  saveRailPreferences,
  type RailPreferences,
  type RailTabId,
} from "./lib/types";

export function App() {
  const [prefs, setPrefs] = useState<RailPreferences>(() => loadRailPreferences());
  const [stage, setStage] = useState<"collapsed" | "closing" | "expanded">("collapsed");
  const expanded = stage === "expanded";
  const [pinned, setPinned] = useState(false);
  const [activeTab, setActiveTab] = useState<RailTabId>("tasks");
  const [attention, setAttention] = useState({
    waiting: 0,
    approvals: 0,
    questions: 0,
    handoffs: 0,
    running: 0,
    failed: 0,
  });
  const count = attention.waiting + attention.failed;
  const hasAlerts = count > 0;
  const leaveTimer = useRef<number | null>(null);

  const { config } = prefs;

  useEffect(() => {
    document.documentElement.dataset.theme = config.theme;
  }, [config.theme]);

  // Sync saved local preferences to the native Tauri window on startup.
  useEffect(() => {
    void (async () => {
      const local = loadRailPreferences();
      await updateRailConfig(local.config);
      const remote = await getRailConfig();
      if (remote) {
        setPrefs((prev) => ({ ...prev, config: remote }));
      }
    })();
  }, []);

  const clearLeaveTimer = () => {
    if (leaveTimer.current !== null) {
      window.clearTimeout(leaveTimer.current);
      leaveTimer.current = null;
    }
  };

  useEffect(() => () => clearLeaveTimer(), []);

  const openRail = useCallback((tab?: RailTabId) => {
    clearLeaveTimer();
    if (tab) setActiveTab(tab);
    setStage("expanded");
    void setRailExpanded(true);
  }, []);

  const closeRail = useCallback(() => {
    clearLeaveTimer();
    setStage("closing");
    setPinned(false);
    leaveTimer.current = window.setTimeout(() => {
      setStage("collapsed");
      void setRailExpanded(false);
    }, window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? 0 : 150);
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void import("@tauri-apps/api/event").then(async ({listen}) => {
      const off = await listen("formadeck:summon", () => {
        if (disposed) return;
        openRail();
        window.dispatchEvent(new Event("fd:summon"));
      });
      if (disposed) off();
      else unlisten = off;
    });
    return () => {disposed = true; unlisten?.();};
  }, [openRail]);

  const handlePrefsChange = (next: RailPreferences) => {
    setPrefs(next);
    saveRailPreferences(next);
  };

  const isLeft = config.side === "left";

  const signal = attention.failed
    ? "failure"
    : hasAlerts
      ? "decision"
      : attention.running
        ? "working"
        : "idle";
  const action = attention.failed
    ? "failure"
    : attention.approvals
      ? "approval"
      : attention.questions
        ? "question"
        : attention.handoffs
          ? "handoff"
          : attention.running
            ? "working"
            : "idle";

  const hints: string[] = [];
  if (attention.failed) hints.push(`Fix ${attention.failed} failed task${attention.failed === 1 ? "" : "s"}`);
  if (attention.approvals) hints.push(`Approve ${attention.approvals} permission${attention.approvals === 1 ? "" : "s"}`);
  if (attention.questions) hints.push(`Reply to ${attention.questions} question${attention.questions === 1 ? "" : "s"}`);
  if (attention.handoffs) hints.push(`Review ${attention.handoffs} ready handoff${attention.handoffs === 1 ? "" : "s"}`);
  if (attention.running) hints.push(`${attention.running} agent${attention.running === 1 ? "" : "s"} running`);
  const summary = hints.length > 0 ? hints.join(" · ") : "All clear · hover to open";

  const secondaryDots: Array<{ key: string; color: string }> = [];
  if (attention.failed && action !== "failure") secondaryDots.push({ key: "failure", color: "#ff6b7a" });
  if (attention.approvals && action !== "approval") secondaryDots.push({ key: "approval", color: "#fbbf24" });
  if (attention.questions && action !== "question") secondaryDots.push({ key: "question", color: "#38bdf8" });
  if (attention.handoffs && action !== "handoff") secondaryDots.push({ key: "handoff", color: "#34d399" });
  if (attention.running && action !== "working") secondaryDots.push({ key: "working", color: "#a78bfa" });

  const handleEl = (
    <button
      type="button"
      data-testid="edge-handle"
      data-signal={signal}
      data-action={action}
      title={summary}
      aria-description={summary}
      aria-label={expanded && pinned ? "Collapse FormaDeck" : "Open FormaDeck"}
      onClick={() => {
        if (expanded && pinned) {
          closeRail();
        } else {
          setPinned(true);
          openRail();
        }
      }}
      className={cn(
        "flex shrink-0 flex-col items-center justify-center border transition-colors",
        isLeft ? "rounded-r-md border-l-0" : "rounded-l-md border-r-0",
        "edge min-h-[68px] py-2 gap-1.5",
        config.handleStyle === "strip" ? "w-[36px] min-h-[104px]" : "w-[18px]",
      )}
    >
      {config.handleStyle === "strip" ? (
        <>
          <span className="strip-mini-mark" aria-hidden="true" />
          <span className="signal-shape" aria-hidden="true">
            {action === "question" ? "?" : null}
          </span>
          {hasAlerts ? <b className="signal-count">{count > 9 ? "9+" : count}</b> : null}
          <span className="signal-dots" aria-hidden="true">
            <span
              style={{
                background: attention.failed
                  ? "var(--fd-err)"
                  : hasAlerts
                    ? "var(--fd-info)"
                    : "var(--fd-muted)",
                opacity: attention.failed || hasAlerts ? 1 : 0.45,
              }}
            />
            <span
              style={{
                background: attention.running ? "var(--fd-working)" : "var(--fd-muted)",
                opacity: attention.running ? 1 : 0.4,
              }}
            />
            <span
              style={{
                background: attention.handoffs ? "var(--fd-ok)" : "var(--fd-muted)",
                opacity: attention.handoffs ? 1 : 0.35,
              }}
            />
          </span>
          <span className="grip" />
        </>
      ) : (
        <>
          {hasAlerts ? <b className="signal-count">{count > 9 ? "9+" : count}</b> : null}
          <span className="signal-shape" aria-hidden="true">
            {action === "question" ? "?" : null}
          </span>
          <span className="grip" />
          {secondaryDots.length > 0 ? (
            <span className="signal-dots" aria-hidden="true">
              {secondaryDots.slice(0, 3).map((d) => (
                <span key={d.key} style={{ background: d.color }} />
              ))}
            </span>
          ) : null}
        </>
      )}
    </button>
  );

  return (
    <div
      className={cn(
        "flex h-screen w-fit items-center bg-transparent",
        isLeft ? "flex-row-reverse" : "ml-auto",
      )}
      onKeyDown={e => { if (e.key === "Escape" && !e.defaultPrevented) closeRail(); }}
      onMouseEnter={() => {
        clearLeaveTimer();
        if (stage === "closing") openRail();
        else if (config.trigger === "hover" && !expanded) {
          leaveTimer.current = window.setTimeout(() => openRail(), 100);
        }
      }}
      onMouseLeave={() => {
        if (stage === "collapsed") clearLeaveTimer();
        if (!pinned && expanded) {
          leaveTimer.current = window.setTimeout(closeRail, 220);
        }
      }}
    >
      {handleEl}

        <CommandRail
          mode="rail"
          onAttention={setAttention}
          onAutoExpand={() => {
            if (prefs.autoExpandOnQuestion && stage !== "expanded") openRail();
          }}
          hidden={stage === "collapsed"}
          className={stage + (isLeft ? " from-left" : " from-right")}
          prefs={prefs}
          onPrefsChange={handlePrefsChange}
          initialTab={activeTab}
          pinned={pinned}
          onTogglePin={() => setPinned((p) => !p)}
          onClose={closeRail}
        />
    </div>
  );
}
