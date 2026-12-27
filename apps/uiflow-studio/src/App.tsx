import { useCallback, useEffect, useRef, useState } from "react";
import { CommandRail } from "./components/CommandRail";
import { Icon } from "./components/icons";
import { fetchLiveActivity, isTauriRuntime, type LiveActivitySnapshot, getRailConfig, setRailExpanded, updateRailConfig } from "./lib/daemon";
import { cn } from "./lib/format";
import {
  loadRailPreferences,
  saveRailPreferences,
  type RailPreferences,
  type RailTabId,
} from "./lib/types";

export function App() {
  const [prefs, setPrefs] = useState<RailPreferences>(() => loadRailPreferences());
  const [stage, setStage] = useState<"collapsed" | "peek" | "expanded">("collapsed");
  const expanded = stage === "expanded";
  const [mounted, setMounted] = useState(false);
  const [liveData, setLiveData] = useState<LiveActivitySnapshot | null>(null);
  const [pinned, setPinned] = useState(false);
  const [activeTab, setActiveTab] = useState<RailTabId>("projects");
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
      setLiveData(live);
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

  const openRail = useCallback((tab?: RailTabId) => {
    clearLeaveTimer();
    if (tab) setActiveTab(tab);
    setMounted(true);
    setStage("expanded");
    void setRailExpanded(true);
  }, []);

  const closeRail = useCallback(() => {
    clearLeaveTimer();
    setStage("collapsed");
    setPinned(false);
    void setRailExpanded(false);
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
      aria-label={expanded ? "Collapse FormaDeck" : "Open FormaDeck"}
      onClick={() => {
        if (expanded) {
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
        config.handleStyle === "strip" ? "h-[168px] w-[34px] gap-3 py-3" : "h-[96px] w-[16px] gap-2",
      )}
    >
      {config.handleStyle === "strip" ? (
        <>
          <Icon
            name={
              expanded
                ? isLeft
                  ? "chevronLeft"
                  : "chevronRight"
                : isLeft
                  ? "chevronRight"
                  : "chevronLeft"
            }
            className="h-3 w-3 opacity-60"
          />
          <Icon name="folder" className="h-3.5 w-3.5 opacity-80" />
          <Icon name="chat" className="h-3.5 w-3.5 opacity-80" />
          <span className="relative">
            <Icon name="terminal" className="h-3.5 w-3.5 opacity-80" />
            {hasAlerts ? <span className="absolute -right-1 -top-1 h-1.5 w-1.5 rounded-full bg-[#f5b955]" /> : null}
          </span>
          <Icon name="cloud" className="h-3.5 w-3.5 opacity-75" />
        </>
      ) : (
        <>
          <span className={cn("h-7 w-[2px] rounded-full opacity-55", isLight ? "bg-[#4e7c59]" : "bg-[#9aa3b2]")} />
          <span className={cn("h-1.5 w-1.5 rounded-full", statusDot)} />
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
        if (config.trigger === "hover" && stage === "collapsed") {
          setStage("peek");
          void setRailExpanded(true, true);
        }
      }}
      onMouseLeave={() => {
        if (config.trigger === "hover" && !pinned && stage !== "collapsed") {
          leaveTimer.current = window.setTimeout(closeRail, 650);
        }
      }}
    >
      {handleEl}
      {stage === "peek" && (
        <section className="peek deck" aria-label="Workspace preview">
          <strong><span className="mark" /> FormaDeck</strong>
          <p>{liveData?.git?.branch || (isTauriRuntime() ? "Workspace activity" : "Browser preview")}</p>
          <div className="stats">
            <span><b>{liveData?.agentSessions.filter(a => a.status === "active").length ?? "—"}</b>Active agents</span>
            <span><b>{liveData?.pendingEscalations.length ?? "—"}</b>Approvals</span>
            <span><b>{liveData?.git?.changedFiles ?? "—"}</b>Changes</span>
          </div>
          <button onClick={() => { setPinned(true); openRail(); }}>Open workspace <span>→</span></button>
        </section>
      )}
      {mounted ? (
        <CommandRail
          mode="rail"
          hidden={!expanded}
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
