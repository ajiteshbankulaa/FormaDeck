import { useEffect, useRef, useState, type MouseEvent } from "react";
import { AvatarGlyph } from "../components/FloatingCompanion";
import {
  fetchLiveActivity,
  focusStudioWindow,
  getOverlayState,
  resolveEscalationViaDaemon,
  toggleEdgeDrawer,
  type OverlaySyncPayload,
} from "../lib/daemon";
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

interface PendingAlert {
  id: string;
  agent: string;
  question: string;
}

const DEFAULT_PAYLOAD: OverlaySyncPayload = {
  characterEnabled: true,
  edgeDrawerEnabled: true,
  avatarId: "kuro-bot",
  avatarStyle: "bot",
  avatarAccent: "#7c8cff",
  avatarSecondary: "#5eead4",
  avatarName: "Kuro Bot",
  state: "idle",
  statusText: "Ready",
  corner: "bottom-right",
  size: 64,
  opacity: 96,
  clickThrough: false,
  aesthetic: "obsidian",
};

function parseTopEscalation(list: unknown[]): PendingAlert | null {
  const first = list[0];
  if (!first || typeof first !== "object") return null;
  const obj = first as Record<string, unknown>;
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
        : "";
  if (!id) return null;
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
          : "Approval needed",
  };
}

export function PetOverlayWindow() {
  const [data, setData] = useState<OverlaySyncPayload>(DEFAULT_PAYLOAD);
  const [hovered, setHovered] = useState(false);
  const [pendingAlert, setPendingAlert] = useState<PendingAlert | null>(null);
  const downPosRef = useRef<{ x: number; y: number } | null>(null);
  const dragStartedRef = useRef(false);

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
        const initial = await getOverlayState();
        if (active && initial) {
          setData(initial);
          document.documentElement.dataset.aesthetic = initial.aesthetic;
        }
      } catch {
        // browser preview fallback
      }
    })();

    return () => {
      active = false;
      unlistenState?.();
      unlistenEvent?.();
    };
  }, []);

  useEffect(() => {
    let active = true;
    const poll = async () => {
      const live = await fetchLiveActivity();
      if (!active || !live) return;
      const alert = parseTopEscalation(live.pendingEscalations);
      setPendingAlert(alert);
      if (alert) {
        setData((prev) => ({
          ...prev,
          state: "waiting_approval",
          statusText: `${alert.agent}: ${alert.question}`,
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
      setData((prev) => ({
        ...prev,
        state: "idle",
        statusText: "Idle · Click for Orchestrator",
      }));
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 3500);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  const handleMouseDown = (e: MouseEvent) => {
    downPosRef.current = { x: e.screenX, y: e.screenY };
    dragStartedRef.current = false;
  };

  const handleMouseMove = async (e: MouseEvent) => {
    if (!downPosRef.current || dragStartedRef.current) return;
    const dx = Math.abs(e.screenX - downPosRef.current.x);
    const dy = Math.abs(e.screenY - downPosRef.current.y);
    if (dx >= 5 || dy >= 5) {
      dragStartedRef.current = true;
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        await getCurrentWindow().startDragging();
      } catch {
        // ignore outside Tauri
      }
    }
  };

  const handleMouseUp = () => {
    const wasDrag = dragStartedRef.current;
    downPosRef.current = null;
    dragStartedRef.current = false;
    if (!wasDrag) {
      void toggleEdgeDrawer();
    }
  };

  const handleQuickResolve = async (approved: boolean) => {
    if (!pendingAlert) return;
    const id = pendingAlert.id;
    setPendingAlert(null);
    await resolveEscalationViaDaemon(id, approved);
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
  const isLight = data.aesthetic === "paper";
  const bubbleCls = isLight
    ? "border-[#d6d0c4] bg-[#f6f4ef]/95 text-[#1e211d]"
    : "border-white/[0.12] bg-[#0c0f15]/95 text-[#e6edf3]";
  const mutedCls = isLight ? "text-[#676d63]" : "text-[#8a94a6]";

  return (
    <div
      className="flex h-screen w-screen select-none items-center justify-center bg-transparent p-2"
      style={{ opacity: Math.max(0.35, data.opacity / 100) }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => {
        setHovered(false);
        downPosRef.current = null;
        dragStartedRef.current = false;
      }}
    >
      <div className="flex items-center gap-2.5">
        <button
          type="button"
          aria-label="FormaDeck Companion — click to open Orchestrator, drag to move"
          title="Click: open Orchestrator · Drag: move · Double-click: open Studio"
          onMouseDown={handleMouseDown}
          onMouseMove={(e) => void handleMouseMove(e)}
          onMouseUp={handleMouseUp}
          onDoubleClick={() => void focusStudioWindow()}
          className="relative shrink-0 cursor-pointer drop-shadow-[0_10px_22px_rgba(0,0,0,0.6)] active:cursor-grabbing"
        >
          <AvatarGlyph avatar={avatar} state={stateKey} size={Math.max(46, Math.min(84, data.size))} />
          <span
            className="absolute bottom-2.5 right-3.5 h-2 w-2 rounded-full ring-2 ring-[#0c0f15]"
            style={{ background: STATE_DOT[stateKey] }}
          />
        </button>

        {/* Action bubble ONLY pops when an agent needs input */}
        {pendingAlert ? (
          <div className={`max-w-[196px] rounded-lg border px-2.5 py-2 shadow-[0_14px_34px_-12px_rgba(0,0,0,0.75)] backdrop-blur-xl ${bubbleCls}`}>
            <div className="flex items-baseline justify-between gap-2 text-[10px]">
              <span className="font-semibold text-[#f5b955]">{pendingAlert.agent}</span>
            </div>
            <div className="mt-0.5 truncate text-[10.5px] font-medium">{pendingAlert.question}</div>
            <div className="mt-1.5 flex items-center gap-2.5 text-[10px] font-medium">
              <button
                type="button"
                onClick={() => void handleQuickResolve(true)}
                className="text-[#4ade80] hover:underline"
              >
                Approve
              </button>
              <button
                type="button"
                onClick={() => void handleQuickResolve(false)}
                className={`hover:underline ${mutedCls}`}
              >
                Deny
              </button>
              <button
                type="button"
                onClick={() => void toggleEdgeDrawer()}
                className="ml-auto text-[#7c8cff] hover:underline"
              >
                Open
              </button>
            </div>
          </div>
        ) : hovered ? (
          <div className={`max-w-[180px] rounded-md border px-2.5 py-1 text-[10px] shadow-lg backdrop-blur-xl ${bubbleCls}`}>
            <div className="truncate font-medium">{data.statusText}</div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
