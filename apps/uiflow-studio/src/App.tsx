import { useCallback, useEffect, useRef, useState } from "react";
import { CommandRail } from "./components/CommandRail";

import { fetchLiveActivity, getRailConfig, setRailExpanded, updateRailConfig } from "./lib/daemon";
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
  const [mounted, setMounted] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [activeTab, setActiveTab] = useState<RailTabId>("tasks");
  const [hasAlerts, setHasAlerts] = useState(false);
  const [hasWork, setHasWork] = useState(false);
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

  // Poll tiny status dot state while collapsed.
  useEffect(() => {
    const poll = async () => {
      const live = await fetchLiveActivity();

      if (!live) return;
      setHasAlerts(live.pendingEscalations.length > 0);
      setHasWork(
        live.terminalTasks.length > 0 ||
          live.agentSessions.some((s) => s.status === "active"),
      );
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 5000);
    return () => window.clearInterval(timer);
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
    setMounted(true);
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

  const statusDot = hasAlerts
    ? "bg-[#f5b955] animate-pulse"
    : hasWork
      ? "bg-[#4ade80]"
      : isLight
        ? "bg-[#8d9489]"
        : "bg-[#4b5568]";

  const handleEl = (
    <button
      type="button"
      data-testid="edge-handle"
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
      <span className={cn("h-1.5 w-1.5 rounded-full", statusDot)} />
      <span className="h-6 w-[2px] rounded-full bg-current opacity-50" />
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
      {mounted ? (
        <CommandRail
          mode="rail"
          hidden={stage === "collapsed"}
          className={stage + (isLeft ? " from-left" : " from-right")}
          prefs={prefs}
          onPrefsChange={handlePrefsChange}
          initialTab={activeTab}
          pinned={pinned}
          onTogglePin={() => setPinned((p) => !p)}
          onClose={closeRail}
        />
      ) : null}
    </div>
  );
}
