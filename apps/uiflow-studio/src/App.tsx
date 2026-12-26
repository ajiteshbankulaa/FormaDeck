import { useEffect, type KeyboardEvent } from "react";
import { DiffDrawer } from "./components/DiffDrawer";
import { EdgeDrawerOverlay } from "./components/EdgeDrawerOverlay";
import { FloatingCompanion } from "./components/FloatingCompanion";
import { Icon, type IconName } from "./components/icons";
import { SettingsModal } from "./components/SettingsModal";
import { IconButton } from "./components/ui";
import { cn } from "./lib/format";
import type { ViewId } from "./lib/types";
import { StudioProvider, useStudio } from "./state/StudioContext";
import { CompanionView } from "./views/Companion";
import { Editor } from "./views/Editor";
import { Marketplace } from "./views/Marketplace";

interface NavItem {
  id: ViewId;
  label: string;
  icon: IconName;
}

const NAV: NavItem[] = [
  { id: "marketplace", label: "Marketplace", icon: "store" },
  { id: "editor", label: "Editor", icon: "code" },
  { id: "companion", label: "Companion", icon: "ghosts" },
];

const TOAST_STYLE: Record<string, { box: string; icon: IconName; iconColor: string }> = {
  ok: { box: "border-ok/40 bg-ink-850/95 text-fg", icon: "check", iconColor: "text-ok" },
  warn: { box: "border-warn/40 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-warn" },
  danger: { box: "border-danger/45 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-danger" },
  info: { box: "border-info/40 bg-ink-850/95 text-fg", icon: "info", iconColor: "text-info" },
};

function BrandMark({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-2.5">
      <span className="relative flex h-8 w-8 shrink-0 items-center justify-center rounded-xl border border-accent/40 bg-accent/15 text-accent">
        <Icon name="cube" className="h-4 w-4" />
        <span className="absolute -right-0.5 -top-0.5 h-2 w-2 rounded-full bg-mint" />
      </span>
      {!compact ? (
        <div className="min-w-0 leading-tight">
          <div className="truncate text-[13.5px] font-semibold tracking-tight text-fg">
            FormaDeck
          </div>
          <div className="font-mono text-[9px] uppercase tracking-[0.16em] text-faint">
            Desktop v0.1
          </div>
        </div>
      ) : null}
    </div>
  );
}

function SyncStatusPill() {
  const { state, dispatch } = useStudio();
  const enabledCount = state.tools.filter((t) => t.enabled).length;
  return (
    <button
      type="button"
      onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
      className="inline-flex items-center gap-1.5 rounded-full border border-line bg-ink-900 px-2.5 py-1 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/50 hover:text-fg"
      title={state.daemon.connected ? "Connected to uiflowd" : "Click to configure tools & daemon"}
      data-testid="sync-status-pill"
    >
      <span
        className={cn(
          "h-1.5 w-1.5 rounded-full",
          state.daemon.connected ? "bg-ok" : "bg-mint",
        )}
      />
      <span className="font-mono">
        {enabledCount} tool{enabledCount === 1 ? "" : "s"} synced
      </span>
    </button>
  );
}

function CurrentView() {
  const { state } = useStudio();
  switch (state.view) {
    case "marketplace":
      return <Marketplace />;
    case "editor":
      return <Editor />;
    case "companion":
      return <CompanionView />;
  }
}

function ToastStack() {
  const { state, dispatch } = useStudio();

  useEffect(() => {
    if (state.toasts.length === 0) return;
    const latest = state.toasts[state.toasts.length - 1];
    if (!latest) return;
    const timer = window.setTimeout(() => {
      dispatch({ type: "dismissToast", id: latest.id });
    }, 3600);
    return () => window.clearTimeout(timer);
  }, [state.toasts, dispatch]);

  if (state.toasts.length === 0) return null;
  return (
    <div
      className="pointer-events-none fixed bottom-4 left-1/2 z-50 flex w-full max-w-sm -translate-x-1/2 flex-col gap-2 px-3"
      role="status"
      aria-live="polite"
    >
      {state.toasts.map((toast) => {
        const style = TOAST_STYLE[toast.tone] ?? TOAST_STYLE.info!;
        return (
          <div
            key={toast.id}
            className={cn(
              "pointer-events-auto flex items-center gap-2 rounded-xl border px-3 py-2 text-xs shadow-xl backdrop-blur",
              style.box,
            )}
          >
            <Icon name={style.icon} className={cn("h-3.5 w-3.5 shrink-0", style.iconColor)} />
            <span className="min-w-0 flex-1">{toast.text}</span>
            <button
              type="button"
              aria-label="Dismiss message"
              onClick={() => dispatch({ type: "dismissToast", id: toast.id })}
              className="text-faint hover:text-fg"
            >
              <Icon name="x" className="h-3 w-3" />
            </button>
          </div>
        );
      })}
    </div>
  );
}

function Shell() {
  const { state, dispatch } = useStudio();
  const activeIndex = NAV.findIndex((item) => item.id === state.view);

  const onTabKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (
      event.key !== "ArrowRight" &&
      event.key !== "ArrowLeft" &&
      event.key !== "ArrowDown" &&
      event.key !== "ArrowUp"
    ) {
      return;
    }
    event.preventDefault();
    const delta = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
    const next = NAV[(activeIndex + delta + NAV.length) % NAV.length];
    if (!next) return;
    dispatch({ type: "setView", view: next.id });
    document.getElementById(`tab-${next.id}`)?.focus();
  };

  const leftOffset =
    state.navLayout === "sidebar" ? "224px" : state.navLayout === "rail" ? "72px" : "0px";

  return (
    <div
      className="relative flex min-h-screen flex-col text-fg"
      style={{ ["--fd-left-offset" as string]: leftOffset }}
      data-nav-layout={state.navLayout}
      data-aesthetic={state.aesthetic}
    >
      {state.navLayout === "topbar" ? (
        /* ---------------- Top 3-tab bar layout ---------------- */
        <>
          <header className="sidebar-shell sticky top-0 z-30 border-b">
            <div className="mx-auto flex max-w-[1480px] flex-wrap items-center justify-between gap-3 px-4 py-2.5 md:px-6">
              <BrandMark />

              <nav
                role="tablist"
                aria-label="FormaDeck pages"
                onKeyDown={onTabKeyDown}
                className="flex items-center gap-1 rounded-xl border border-line bg-ink-900/70 p-1"
              >
                {NAV.map((item) => {
                  const active = state.view === item.id;
                  return (
                    <button
                      key={item.id}
                      id={`tab-${item.id}`}
                      type="button"
                      role="tab"
                      aria-selected={active}
                      aria-controls={`panel-${item.id}`}
                      tabIndex={active ? 0 : -1}
                      onClick={() => dispatch({ type: "setView", view: item.id })}
                      className={cn(
                        "flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition-all",
                        active
                          ? "bg-ink-800 text-fg shadow-sm"
                          : "text-muted hover:bg-ink-800/50 hover:text-fg",
                      )}
                    >
                      <Icon
                        name={item.icon}
                        className={cn("h-3.5 w-3.5", active ? "text-accent" : "text-faint")}
                      />
                      <span>{item.label}</span>
                    </button>
                  );
                })}
              </nav>

              <div className="flex items-center gap-2">
                <SyncStatusPill />
                <IconButton
                  icon="settings"
                  label="Open settings"
                  variant="secondary"
                  onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                />
              </div>
            </div>
          </header>

          <main className="mx-auto w-full max-w-[1480px] flex-1 px-4 py-6 pb-24 md:px-6">
            <CurrentView />
          </main>
        </>
      ) : (
        /* ---------------- Left Sidebar OR Narrow Icon Rail layout ---------------- */
        <div className="flex min-h-screen flex-1">
          <aside
            className={cn(
              "sidebar-shell sticky top-0 z-30 flex h-screen shrink-0 flex-col border-r",
              state.navLayout === "rail" ? "w-[72px] items-center px-2 py-4" : "w-[224px] p-4",
            )}
          >
            <div className={cn("mb-6", state.navLayout === "rail" ? "" : "px-1")}>
              <BrandMark compact={state.navLayout === "rail"} />
            </div>

            <nav
              role="tablist"
              aria-label="FormaDeck pages"
              aria-orientation="vertical"
              onKeyDown={onTabKeyDown}
              className={cn("flex flex-col gap-1", state.navLayout === "rail" ? "w-full items-center" : "")}
            >
              {NAV.map((item) => {
                const active = state.view === item.id;
                return (
                  <button
                    key={item.id}
                    id={`tab-${item.id}`}
                    type="button"
                    role="tab"
                    aria-label={item.label}
                    aria-selected={active}
                    aria-controls={`panel-${item.id}`}
                    tabIndex={active ? 0 : -1}
                    onClick={() => dispatch({ type: "setView", view: item.id })}
                    className={cn(
                      "relative flex items-center rounded-xl transition-all",
                      state.navLayout === "rail"
                        ? "h-11 w-11 flex-col justify-center gap-0.5 text-[9px] font-medium"
                        : "gap-2.5 px-3 py-2 text-xs font-medium",
                      active
                        ? "bg-ink-800 text-fg shadow-sm ring-1 ring-line"
                        : "text-muted hover:bg-ink-800/50 hover:text-fg",
                    )}
                  >
                    {active && state.navLayout === "rail" ? (
                      <span className="absolute -left-2 top-2 bottom-2 w-0.5 rounded-full bg-accent" />
                    ) : null}
                    <Icon
                      name={item.icon}
                      className={cn("h-4 w-4 shrink-0", active ? "text-accent" : "text-faint")}
                    />
                    <span>{state.navLayout === "rail" ? item.label.slice(0, 6) : item.label}</span>
                  </button>
                );
              })}
            </nav>

            {/* Quick saved theme swatches */}
            <div
              className={cn(
                "mt-6 border-t border-line pt-4",
                state.navLayout === "rail" ? "flex flex-col items-center gap-2" : "space-y-2 px-1",
              )}
            >
              {state.navLayout !== "rail" ? (
                <div className="eyebrow">Quick Packs</div>
              ) : null}
              <div
                className={cn(
                  state.navLayout === "rail"
                    ? "flex flex-col gap-2"
                    : "flex flex-wrap gap-2",
                )}
              >
                {state.packs.slice(0, 5).map((pack) => {
                  const active = state.activePackId === pack.id;
                  return (
                    <button
                      key={pack.id}
                      type="button"
                      title={pack.name}
                      aria-label={`Select ${pack.name}`}
                      onClick={() => dispatch({ type: "openInEditor", packId: pack.id })}
                      className={cn(
                        "h-5 w-5 rounded-full border transition-transform hover:scale-110",
                        active ? "border-fg ring-2 ring-accent/60" : "border-black/25",
                      )}
                      style={{
                        background: `linear-gradient(135deg, ${pack.tokens.bg} 45%, ${pack.tokens.accent} 100%)`,
                      }}
                    />
                  );
                })}
              </div>
            </div>

            <div
              className={cn(
                "mt-auto flex flex-col gap-2 border-t border-line pt-4",
                state.navLayout === "rail" ? "items-center" : "",
              )}
            >
              {state.navLayout !== "rail" ? (
                <div className="px-0.5">
                  <SyncStatusPill />
                </div>
              ) : null}
              <button
                type="button"
                aria-label="Open settings"
                onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                className={cn(
                  "flex items-center rounded-xl text-xs font-medium text-muted transition-colors hover:bg-ink-800/60 hover:text-fg",
                  state.navLayout === "rail"
                    ? "h-10 w-10 justify-center"
                    : "gap-2.5 px-3 py-2",
                )}
              >
                <Icon name="settings" className="h-4 w-4 shrink-0" />
                {state.navLayout !== "rail" ? <span>Settings</span> : null}
              </button>
            </div>
          </aside>

          <main className="min-w-0 flex-1 px-5 py-6 pb-24 lg:px-8">
            <div className="mx-auto max-w-[1320px]">
              <CurrentView />
            </div>
          </main>
        </div>
      )}

      {/* Overlays & Modals */}
      <FloatingCompanion />
      <EdgeDrawerOverlay />
      <DiffDrawer />
      <SettingsModal />
      <ToastStack />
    </div>
  );
}

export function App() {
  return (
    <StudioProvider>
      <Shell />
    </StudioProvider>
  );
}
