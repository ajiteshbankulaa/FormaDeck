import { useEffect, useState } from "react";
import { AvatarGlyph } from "../components/FloatingCompanion";
import { fetchLiveActivity, focusStudioWindow, getOverlayState, type OverlaySyncPayload } from "../lib/daemon";
import type { AvatarOption, AvatarState } from "../lib/types";

const STATE_DOT: Record<AvatarState, string> = {
  idle: "#7c8cff",
  thinking: "#67b7ff",
  working: "#5eead4",
  success: "#4ade80",
  warning: "#f5b955",
  error: "#ff6b6b",
  waiting_approval: "#f5b955",
  sleeping: "#7b8494",
};

const DEFAULT_PAYLOAD: OverlaySyncPayload = {
  characterEnabled: true,
  edgeDrawerEnabled: false,
  avatarId: "kuro-bot",
  avatarStyle: "bot",
  avatarAccent: "#7c8cff",
  avatarSecondary: "#5eead4",
  avatarName: "Kuro Bot",
  state: "working",
  statusText: "FormaDeck Companion · Ready",
  corner: "bottom-right",
  size: 68,
  opacity: 98,
  clickThrough: false,
  aesthetic: "obsidian",
};

export function PetOverlayWindow() {
  const [data, setData] = useState<OverlaySyncPayload>(DEFAULT_PAYLOAD);
  const [hovered, setHovered] = useState(false);

  useEffect(() => {
    document.documentElement.classList.add("overlay-transparent");
    document.documentElement.dataset.aesthetic = data.aesthetic;
    return () => {
      document.documentElement.classList.remove("overlay-transparent");
    };
  }, [data.aesthetic]);

  useEffect(() => {
    let active = true;
    let unlistenState: (() => void) | undefined;
    let unlistenEvent: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenState = await listen<OverlaySyncPayload>("formadeck:overlay-state", (ev) => {
          if (!active) return;
          setData(ev.payload);
          document.documentElement.dataset.aesthetic = ev.payload.aesthetic;
        });
        unlistenEvent = await listen<Record<string, unknown>>("formadeck:live-event", (ev) => {
          if (!active) return;
          const payload = ev.payload;
          const kind = typeof payload.kind === "string" ? payload.kind : "event";
          const source = typeof payload.source === "string" ? payload.source : "Agent";
          setData((prev) => ({
            ...prev,
            state: kind.includes("error")
              ? "error"
              : kind.includes("approval") || kind.includes("permission")
                ? "waiting_approval"
                : kind.includes("complete") || kind.includes("stop")
                  ? "success"
                  : "working",
            statusText: `${source} · ${kind.replace(/[._]/g, " ")}`,
          }));
        });
        // Pull the latest state immediately so newly created WebView2 windows
        // never stay stuck on DEFAULT_PAYLOAD after missing an earlier emit.
        const initial = await getOverlayState();
        if (active && initial) {
          setData(initial);
          document.documentElement.dataset.aesthetic = initial.aesthetic;
        }
      } catch {
        // running in browser preview
      }
    })();

    return () => {
      active = false;
      unlistenState?.();
      unlistenEvent?.();
    };
  }, []);

  // Poll live Antigravity/Codex sessions, running terminal builds, and approvals so
  // the desktop companion reflects real work even without explicit hook events.
  useEffect(() => {
    let active = true;
    const poll = async () => {
      const live = await fetchLiveActivity();
      if (!active || !live) return;
      if (live.pendingEscalations.length > 0) {
        setData((prev) => ({
          ...prev,
          state: "waiting_approval",
          statusText: `${live.pendingEscalations.length} approval waiting`,
        }));
        return;
      }
      const activeSession = live.agentSessions.find((s) => s.status === "active");
      if (activeSession) {
        setData((prev) => ({
          ...prev,
          state: "working",
          statusText: `${activeSession.source} · ${activeSession.summary}`,
        }));
        return;
      }
      const task = live.terminalTasks[0];
      if (task) {
        setData((prev) => ({
          ...prev,
          state: "working",
          statusText: `${task.name} · ${task.commandLine}`,
        }));
        return;
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 4000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  const handleDragStart = async () => {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().startDragging();
    } catch {
      // ignore outside Tauri
    }
  };

  const avatar: AvatarOption = {
    id: data.avatarId,
    name: data.avatarName,
    kind: "",
    accent: data.avatarAccent,
    secondary: data.avatarSecondary,
    style: (data.avatarStyle as AvatarOption["style"]) || "bot",
    previewDataUrl: data.avatarPreviewDataUrl ?? undefined,
  };

  const stateKey = (data.state in STATE_DOT ? data.state : "idle") as AvatarState;

  return (
    <div
      className="flex h-screen w-screen select-none items-center justify-center bg-transparent p-2"
      style={{ opacity: Math.max(0.35, data.opacity / 100) }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
    >
      <div
        className="flex cursor-grab items-center gap-2.5 active:cursor-grabbing"
        onMouseDown={() => void handleDragStart()}
        title="Drag anywhere on your desktop · Double-click to open FormaDeck"
        onDoubleClick={() => void focusStudioWindow()}
      >
        <div className="shrink-0 drop-shadow-[0_10px_22px_rgba(0,0,0,0.6)]">
          <AvatarGlyph avatar={avatar} state={stateKey} size={Math.max(46, Math.min(92, data.size))} />
        </div>

        <div className="flex max-w-[185px] flex-col gap-1">
          <div className="flex items-center gap-2 rounded-full border border-white/15 bg-[#0f121a]/88 px-3 py-1.5 text-[11px] font-medium text-[#e6edf3] shadow-[0_12px_30px_-10px_rgba(0,0,0,0.8)] backdrop-blur-xl">
            <span
              className="h-2 w-2 shrink-0 rounded-full"
              style={{ background: STATE_DOT[stateKey] }}
            />
            <span className="truncate">{data.statusText}</span>
          </div>
          {hovered ? (
            <button
              type="button"
              onMouseDown={(e) => e.stopPropagation()}
              onClick={() => void focusStudioWindow()}
              className="self-start rounded-full border border-white/12 bg-[#141824]/85 px-2 py-0.5 text-[9.5px] font-medium text-[#9aa3b2] hover:text-white"
            >
              Open FormaDeck
            </button>
          ) : null}
        </div>
      </div>
    </div>
  );
}
