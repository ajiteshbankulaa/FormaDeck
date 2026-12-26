import { useState } from "react";
import { cn } from "../lib/format";
import { useStudio } from "../state/StudioContext";
import { Icon } from "./icons";
import { Badge, Button, IconButton } from "./ui";

const TONE_DOT = {
  ok: "bg-ok",
  info: "bg-info",
  warn: "bg-warn",
  danger: "bg-danger",
} as const;

export function EdgeDrawerOverlay() {
  const { state, dispatch, resolveEscalation } = useStudio();
  const [hovered, setHovered] = useState(false);

  if (!state.companion.edgeDrawerEnabled) return null;

  const open = hovered || state.drawerPinned;
  const totalCount = state.escalations.length + state.notifications.length;

  return (
    <div
      className="fixed right-0 top-1/2 z-40 flex -translate-y-1/2 items-center"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      data-testid="edge-drawer-overlay"
      data-open={open}
    >
      {/* Minimal edge arrow handle */}
      <button
        type="button"
        aria-label={open ? "Collapse agent drawer" : "Expand agent drawer"}
        aria-expanded={open}
        onClick={() => dispatch({ type: "setDrawerPinned", pinned: !state.drawerPinned })}
        className="edge-drawer-glass flex h-24 w-6 flex-col items-center justify-center gap-1 rounded-l-xl border-r-0 text-muted transition-colors hover:text-fg"
        data-testid="edge-drawer-handle"
      >
        <Icon
          name={open ? "chevronRight" : "chevronLeft"}
          className="h-3.5 w-3.5"
        />
        {totalCount > 0 ? (
          <span className="h-1.5 w-1.5 rounded-full bg-accent" />
        ) : null}
      </button>

      {/* Slide-out notification & question drawer */}
      <div
        className={cn(
          "edge-drawer-glass overflow-hidden rounded-l-xl border-r-0 transition-all duration-200 ease-out",
          open ? "w-[300px] opacity-100" : "w-0 border-0 opacity-0",
        )}
        aria-hidden={!open}
      >
        <div className="w-[300px]">
          <div className="flex items-center justify-between border-b border-line px-3.5 py-2.5">
            <div className="flex items-center gap-2">
              <Icon name="bell" className="h-3.5 w-3.5 text-accent" />
              <span className="text-xs font-semibold text-fg">Agents</span>
              <Badge tone={state.escalations.length > 0 ? "warn" : "neutral"} mono>
                {totalCount} update{totalCount === 1 ? "" : "s"}
              </Badge>
            </div>
            <div className="flex items-center gap-0.5">
              <IconButton
                icon="pin"
                label={state.drawerPinned ? "Unpin drawer" : "Pin drawer open"}
                className={cn(state.drawerPinned && "text-accent")}
                onClick={() => dispatch({ type: "setDrawerPinned", pinned: !state.drawerPinned })}
              />
            </div>
          </div>

          <div className="max-h-[60vh] space-y-2.5 overflow-y-auto p-3">
            {/* Interactive questions from agents */}
            {state.escalations.map((esc) => (
              <div
                key={esc.id}
                className="rounded-xl border border-warn/40 bg-ink-900/90 p-3"
                data-testid={`drawer-escalation-${esc.id}`}
              >
                <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-warn">
                  <span className="h-1.5 w-1.5 rounded-full bg-warn" />
                  <span>{esc.agent} asks</span>
                </div>
                <div className="mt-1 text-xs font-medium text-fg">{esc.question}</div>
                <p className="mt-0.5 text-[11px] leading-snug text-muted">{esc.detail}</p>
                <div className="mt-2.5 flex items-center gap-2">
                  <Button
                    size="xs"
                    variant="primary"
                    icon="check"
                    onClick={() => void resolveEscalation(esc.id, true)}
                  >
                    Approve
                  </Button>
                  <Button
                    size="xs"
                    variant="secondary"
                    icon="x"
                    onClick={() => void resolveEscalation(esc.id, false)}
                  >
                    Deny
                  </Button>
                </div>
              </div>
            ))}

            {/* Recent notifications */}
            {state.notifications.length === 0 && state.escalations.length === 0 ? (
              <div className="py-6 text-center text-[11px] text-faint">All caught up.</div>
            ) : (
              state.notifications.map((note) => (
                <div
                  key={note.id}
                  className="group flex items-start gap-2 rounded-lg border border-line-soft bg-ink-900/70 px-2.5 py-2"
                >
                  <span
                    className={cn("mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full", TONE_DOT[note.tone])}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-1">
                      <span className="text-[10.5px] font-semibold text-fg">{note.source}</span>
                      <span className="text-[9.5px] text-faint">{note.time}</span>
                    </div>
                    <p className="mt-0.5 text-[11px] leading-snug text-muted">{note.message}</p>
                  </div>
                  <button
                    type="button"
                    aria-label="Dismiss notification"
                    onClick={() => dispatch({ type: "dismissNotification", id: note.id })}
                    className="opacity-0 transition-opacity hover:text-fg group-hover:opacity-100"
                  >
                    <Icon name="x" className="h-3 w-3 text-faint" />
                  </button>
                </div>
              ))
            )}
          </div>

          {state.notifications.length > 0 ? (
            <div className="flex justify-end border-t border-line px-3 py-2">
              <Button
                size="xs"
                variant="ghost"
                onClick={() => dispatch({ type: "clearNotifications" })}
              >
                Clear updates
              </Button>
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
