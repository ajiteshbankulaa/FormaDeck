import { useState } from "react";
import { cn } from "../lib/format";
import { useStudio } from "../state/StudioContext";
import { Icon } from "./icons";

export function EdgeDrawerOverlay() {
  const { state, dispatch, resolveEscalation } = useStudio();
  const [hovered, setHovered] = useState(false);
  const [replyText, setReplyText] = useState<Record<string, string>>({});

  if (!state.companion.edgeDrawerEnabled) return null;

  const { edgeStyle, edgeExpandMode, edgeModules } = state.companion;
  const open = (edgeExpandMode === "hover" && hovered) || state.drawerPinned;
  const hasAlerts = state.escalations.length > 0;
  const isLight = state.aesthetic === "paper";

  const surfaceCls = isLight
    ? "bg-[#f6f4ef]/96 text-[#1e211d] border-[#d6d0c4]"
    : edgeStyle === "glass" || state.aesthetic === "glass"
      ? "bg-[#0e1424]/78 text-[#e8eef7] border-white/18 backdrop-blur-2xl"
      : "bg-[#0c0f15]/96 text-[#e6edf3] border-white/[0.09]";
  const dividerCls = isLight ? "border-[#e3ddd0]" : "border-white/[0.07]";
  const mutedCls = isLight ? "text-[#676d63]" : "text-[#7d889c]";

  return (
    <div
      className="fixed right-0 top-1/2 z-40 flex -translate-y-1/2 items-center"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      data-testid="edge-drawer-overlay"
      data-open={open}
      data-style={edgeStyle}
    >
      {/* Collapsed clean handle (Hairline / Frosted / Strip) */}
      <button
        type="button"
        aria-label={open ? "Collapse agent drawer" : "Expand agent drawer"}
        aria-expanded={open}
        onClick={() => dispatch({ type: "setDrawerPinned", pinned: !state.drawerPinned })}
        className={cn(
          "flex flex-col items-center justify-center border border-r-0 transition-colors",
          surfaceCls,
          edgeStyle === "strip"
            ? "h-[140px] w-[34px] gap-3 rounded-l-xl py-2.5"
            : edgeStyle === "glass"
              ? "h-[120px] w-[20px] gap-2 rounded-l-lg"
              : "h-[92px] w-[18px] gap-2 rounded-l-md",
        )}
        data-testid="edge-drawer-handle"
      >
        {edgeStyle === "strip" ? (
          <>
            <Icon name={open ? "chevronRight" : "chevronLeft"} className={cn("h-3 w-3", mutedCls)} />
            <Icon name="code" className="h-3.5 w-3.5 opacity-80" />
            <Icon name="terminal" className="h-3.5 w-3.5 opacity-80" />
            <span className="relative">
              <Icon name="sparkles" className={cn("h-3.5 w-3.5", hasAlerts ? "text-warn" : "opacity-80")} />
              {hasAlerts ? <span className="absolute -right-1 -top-1 h-1.5 w-1.5 rounded-full bg-warn" /> : null}
            </span>
          </>
        ) : (
          <>
            <span className={cn("h-5 w-[2px] rounded-full opacity-55", isLight ? "bg-[#4e7c59]" : "bg-[#9aa3b2]")} />
            <span className={cn("h-1.5 w-1.5 rounded-full", hasAlerts ? "animate-pulse bg-warn" : "bg-ok")} />
          </>
        )}
      </button>

      {/* Clean unified slide-out sheet (no pill clutter, no nested cards) */}
      <div
        className={cn(
          "overflow-hidden rounded-l-xl border border-r-0 transition-all duration-200 ease-out",
          surfaceCls,
          open ? "w-[320px] opacity-100" : "w-0 border-0 opacity-0",
        )}
        aria-hidden={!open}
      >
        <div className="w-[320px]">
          <div className={cn("flex items-center justify-between border-b px-4 py-2.5", dividerCls)}>
            <div className="flex items-center gap-2">
              <span className={cn("h-1.5 w-1.5 rounded-full", hasAlerts ? "bg-warn" : "bg-ok")} />
              <span className="text-[12px] font-semibold">Live Monitor</span>
            </div>
            <button
              type="button"
              onClick={() => dispatch({ type: "setDrawerPinned", pinned: !state.drawerPinned })}
              className={cn("rounded p-1 transition-colors", mutedCls, state.drawerPinned && "text-accent")}
              aria-label={state.drawerPinned ? "Unpin drawer" : "Pin drawer open"}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className={cn("max-h-[60vh] divide-y overflow-y-auto", dividerCls)}>
            {edgeModules.approvals && state.escalations.length > 0 ? (
              <section className="space-y-2.5 px-4 py-3">
                <div className="text-[10px] font-medium uppercase tracking-[0.12em] text-warn">
                  Needs input · {state.escalations.length}
                </div>
                {state.escalations.map((esc) => (
                  <div
                    key={esc.id}
                    className="space-y-1.5 border-l-2 border-warn pl-2.5"
                    data-testid={`drawer-escalation-${esc.id}`}
                  >
                    <div className="flex items-baseline justify-between gap-2">
                      <span className="text-[11.5px] font-semibold">{esc.question}</span>
                      <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>{esc.agent}</span>
                    </div>
                    <p className={cn("font-mono text-[10px]", mutedCls)}>{esc.detail}</p>
                    <input
                      type="text"
                      placeholder="Optional response…"
                      value={replyText[esc.id] ?? ""}
                      onChange={(e) => setReplyText((p) => ({ ...p, [esc.id]: e.target.value }))}
                      className={cn("w-full border-b bg-transparent py-1 text-[10.5px] outline-none placeholder:opacity-45", dividerCls)}
                    />
                    <div className="flex items-center gap-3 pt-0.5 text-[10.5px] font-medium">
                      <button
                        type="button"
                        onClick={() => void resolveEscalation(esc.id, true, replyText[esc.id])}
                        className="text-ok hover:underline"
                      >
                        Approve
                      </button>
                      <button
                        type="button"
                        onClick={() => void resolveEscalation(esc.id, false, replyText[esc.id])}
                        className={cn("hover:underline", mutedCls)}
                      >
                        Deny
                      </button>
                    </div>
                  </div>
                ))}
              </section>
            ) : null}

            {edgeModules.notifications && state.notifications.length > 0 ? (
              <section className="px-4 py-3">
                <div className="mb-1.5 flex items-center justify-between">
                  <span className={cn("text-[10px] font-medium uppercase tracking-[0.12em]", mutedCls)}>
                    Activity
                  </span>
                  <button
                    type="button"
                    onClick={() => dispatch({ type: "clearNotifications" })}
                    className={cn("text-[10px] hover:underline", mutedCls)}
                  >
                    Clear
                  </button>
                </div>
                <div className="space-y-1.5">
                  {state.notifications.map((note) => (
                    <div key={note.id} className="flex items-baseline justify-between gap-2 text-[10.5px]">
                      <span className="min-w-0 truncate">
                        <span className="mr-1.5 font-medium text-accent">{note.source}</span>
                        <span className={mutedCls}>{note.message}</span>
                      </span>
                      <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>{note.time}</span>
                    </div>
                  ))}
                </div>
              </section>
            ) : null}

            {state.notifications.length === 0 && state.escalations.length === 0 ? (
              <div className={cn("px-4 py-6 text-center text-[11px]", mutedCls)}>All caught up.</div>
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}
