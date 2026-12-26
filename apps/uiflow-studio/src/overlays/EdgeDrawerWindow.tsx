import { useCallback, useEffect, useState } from "react";
import { Icon } from "../components/icons";
import {
  fetchLiveActivity,
  getOverlayState,
  setEdgeDrawerExpanded,
  type LiveActivitySnapshot,
  type OverlaySyncPayload,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type { EdgeDrawerStyle, EdgeExpandMode } from "../lib/types";
import { OrchestratorPanel } from "./OrchestratorPanel";

export function EdgeDrawerWindow() {
  const [expanded, setExpanded] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [aesthetic, setAesthetic] = useState("obsidian");
  const [edgeStyle, setEdgeStyle] = useState<EdgeDrawerStyle>("minimal");
  const [expandMode, setExpandMode] = useState<EdgeExpandMode>("hover");
  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);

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
  }, []);

  const setOpen = useCallback(async (next: boolean) => {
    setExpanded(next);
    await setEdgeDrawerExpanded(next);
  }, []);

  useEffect(() => {
    const poll = async () => {
      const live = await fetchLiveActivity();
      if (live) setActivity(live);
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 4000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    let active = true;
    let unlistenState: (() => void) | undefined;
    let unlistenToggle: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenState = await listen<OverlaySyncPayload>("formadeck:overlay-state", (ev) => {
          if (!active) return;
          applyPayload(ev.payload);
        });
        unlistenToggle = await listen<{ expanded: boolean }>("formadeck:drawer-toggle", (ev) => {
          if (!active) return;
          const next = ev.payload?.expanded === true;
          setExpanded(next);
          setPinned(next);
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
      unlistenToggle?.();
    };
  }, [applyPayload]);

  const isLight = aesthetic === "paper";
  const hasAlerts = (activity?.pendingEscalations.length ?? 0) > 0;
  const agActive = activity?.agentSessions.some((s) => s.source === "Antigravity" && s.status === "active") ?? false;
  const hasActiveWork = agActive || (activity?.terminalTasks.length ?? 0) > 0;

  const surfaceCls = isLight
    ? "bg-[#f6f4ef]/96 text-[#1e211d] border-[#d6d0c4]"
    : edgeStyle === "glass" || aesthetic === "glass"
      ? "bg-[#0e1424]/82 text-[#e8eef7] border-white/16 backdrop-blur-2xl"
      : "bg-[#0c0f15]/96 text-[#e6edf3] border-white/[0.09]";
  const mutedCls = isLight ? "text-[#676d63]" : "text-[#7d889c]";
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
      {/* Collapsed handle — 3 switchable minimalist aesthetics */}
      <button
        type="button"
        aria-label={expanded ? "Collapse orchestrator" : "Expand orchestrator"}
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
            <span className="relative" title="Agents & Approvals">
              <Icon name="sparkles" className={cn("h-3.5 w-3.5", hasAlerts ? "text-[#f5b955]" : "opacity-80")} />
              {hasAlerts ? <span className="absolute -right-1.5 -top-1.5 h-2 w-2 rounded-full bg-[#f5b955]" /> : null}
            </span>
            <span className="relative" title="Chat">
              <Icon name="chat" className="h-3.5 w-3.5 opacity-80" />
            </span>
            <span className="relative" title="Diff & Worktrees">
              <Icon name="branch" className="h-3.5 w-3.5 opacity-75" />
            </span>
            <span className="relative" title="Runtime & Ports">
              <Icon name="terminal" className="h-3.5 w-3.5 opacity-80" />
              {(activity?.terminalTasks.length ?? 0) > 0 ? (
                <span className="absolute -right-1 -top-1 h-1.5 w-1.5 rounded-full bg-[#4ade80]" />
              ) : null}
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

      {/* Expanded 4-tab orchestrator sheet */}
      {expanded ? (
        <OrchestratorPanel
          mode="drawer"
          aesthetic={aesthetic}
          edgeStyle={edgeStyle}
          expandMode={expandMode}
          pinned={pinned}
          onTogglePin={() => setPinned((p) => !p)}
          onEdgeStyleChange={setEdgeStyle}
          onExpandModeChange={setExpandMode}
        />
      ) : null}
    </div>
  );
}
