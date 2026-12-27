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
  const [attention, setAttention] = useState({ waiting: 0, running: 0, failed: 0 });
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

  const isLight = config.theme === "paper";
  const isGlass = config.theme === "glass";
  const isLeft = config.side === "left";

  const handleSurface = isLight
    ? "bg-[#f6f4ef]/95 text-[#1e211d] border-[#dad4c8]"
    : isGlass
      ? "bg-[#0d1220]/80 text-[#e9effa] border-white/15 backdrop-blur-2xl"
      : "bg-[#0c0f15]/95 text-[#e6edf3] border-white/[0.09]";

  const signal = attention.failed ? "failure" : hasAlerts ? "decision" : attention.running ? "working" : "idle";
  const summary = [attention.waiting + " waiting", attention.failed + " failed", attention.running + " running"].join(", ");
  const handleEl = (
    <button
      type="button"
      data-testid="edge-handle"
      data-signal={signal}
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
        handleSurface,
        isLeft ? "rounded-r-md border-l-0" : "rounded-l-md border-r-0",
        "edge h-[68px] gap-2", config.handleStyle === "strip" ? "w-[36px]" : "w-[18px]",
      )}
    >
      {hasAlerts && <b>{count > 9 ? "9+" : count}</b>}
      <span className="signal-shape" aria-hidden="true"/>
      <span className="grip"/>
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
