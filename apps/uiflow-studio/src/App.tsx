import { useEffect, type KeyboardEvent } from "react";
import { DiffDrawer } from "./components/DiffDrawer";
import { EdgeDrawerOverlay } from "./components/EdgeDrawerOverlay";
import { Icon, type IconName } from "./components/icons";
import { SettingsModal } from "./components/SettingsModal";
import { IconButton } from "./components/ui";
import { isTauriRuntime } from "./lib/daemon";
import { cn } from "./lib/format";
import type { AestheticId, ViewId } from "./lib/types";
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
  { id: "editor", label: "Editor", icon: "sliders" },
  { id: "companion", label: "Companion", icon: "sparkles" },
];

const AESTHETIC_ORDER: AestheticId[] = ["obsidian", "paper", "glass"];

const TOAST_STYLE: Record<string, { box: string; icon: IconName; iconColor: string }> = {
  ok: { box: "border-ok/40 bg-ink-850/95 text-fg", icon: "check", iconColor: "text-ok" },
  warn: { box: "border-warn/40 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-warn" },
  danger: { box: "border-danger/45 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-danger" },
  info: { box: "border-info/40 bg-ink-850/95 text-fg", icon: "info", iconColor: "text-info" },
};

/** Clean 3-layer isometric diamond logo mark matching the Studio brand identity. */
function FormaDeckDiamond({ size = 30 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 36 36"
      fill="none"
      aria-hidden="true"
      className="shrink-0 drop-shadow-[0_4px_12px_rgba(124,140,255,0.45)]"
    >
      <path d="M18 27L6 20.5L10.5 18L18 22L25.5 18L30 20.5L18 27Z" fill="var(--fd-accent)" fillOpacity="0.45" />
      <path d="M18 21L6 14.5L10.5 12L18 16L25.5 12L30 14.5L18 21Z" fill="var(--fd-accent)" fillOpacity="0.78" />
      <path d="M18 15L6 8.5L18 2L30 8.5L18 15Z" stroke="var(--fd-accent-soft)" strokeWidth="1.5" fill="var(--fd-accent)" fillOpacity="0.22" />
    </svg>
  );
}

function BrandMark({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-2.5">
      <FormaDeckDiamond size={compact ? 32 : 28} />
      {!compact ? (
        <span className="text-[14px] font-semibold tracking-tight text-fg">
          FormaDeck
        </span>
      ) : null}
    </div>
  );
}

function SyncStatusPill() {
  const { state, dispatch } = useStudio();
  const detectedCount = state.tools.filter((t) => t.detected).length;
  return (
    <button
      type="button"
      onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
      className="inline-flex items-center gap-1.5 rounded-full border border-line bg-ink-900 px-2.5 py-1 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/50 hover:text-fg"
      title="View detected tools & daemon connection"
      data-testid="sync-status-pill"
    >
      <span
        className={cn(
          "h-1.5 w-1.5 rounded-full",
          state.daemon.connected || state.nativeHydrated ? "bg-ok" : "bg-mint",
        )}
      />
      <span className="font-mono">
        {detectedCount} tool{detectedCount === 1 ? "" : "s"} detected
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

/** Crisp 8-bit red pixel heart for explicit pixel-RPG skins (e.g., Underground 8-Bit). */
function PixelHeart({ size = 12 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 13 12"
      aria-hidden="true"
      shapeRendering="crispEdges"
      className="shrink-0"
    >
      <rect x="2" y="0" width="3" height="2" fill="#ff0000" />
      <rect x="8" y="0" width="3" height="2" fill="#ff0000" />
      <rect x="0" y="2" width="13" height="4" fill="#ff0000" />
      <rect x="2" y="6" width="9" height="2" fill="#ff0000" />
      <rect x="4" y="8" width="5" height="2" fill="#ff0000" />
      <rect x="5" y="10" width="3" height="2" fill="#ff0000" />
    </svg>
  );
}

function Shell() {
  const { state, dispatch } = useStudio();
  const activeIndex = NAV.findIndex((item) => item.id === state.view);
  const inTauri = isTauriRuntime();
  const detectedCount = state.tools.filter((t) => t.detected).length;
  const anyOverlayOn = state.companion.characterEnabled || state.companion.edgeDrawerEnabled;
  const activeSkinPack = state.previewSkinPackId
    ? state.packs.find((p) => p.id === state.previewSkinPackId)
    : state.linkStudioSkin
      ? state.packs.find((p) => p.id === state.activePackId)
      : undefined;
  const useHeartIndicator = activeSkinPack?.skin?.activeIndicator === "heart";

  const cycleAesthetic = () => {
    const idx = AESTHETIC_ORDER.indexOf(state.aesthetic);
    const next = AESTHETIC_ORDER[(idx + 1) % AESTHETIC_ORDER.length]!;
    dispatch({ type: "setAesthetic", aesthetic: next });
  };

  const toggleOverlaysQuick = () => {
    if (anyOverlayOn) {
      dispatch({ type: "setCompanionPreset", preset: "off" });
    } else {
      dispatch({ type: "setCompanionPreset", preset: "both" });
    }
  };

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
    state.navLayout === "sidebar" ? "216px" : state.navLayout === "rail" ? "84px" : "0px";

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
                      aria-label={item.label}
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
                      {useHeartIndicator && active ? (
                        <PixelHeart size={12} />
                      ) : (
                        <Icon
                          name={item.icon}
                          className={cn("h-3.5 w-3.5", active ? "text-accent" : "text-faint")}
                        />
                      )}
                      <span>{item.label}</span>
                    </button>
                  );
                })}
              </nav>

              <div className="flex items-center gap-2">
                <SyncStatusPill />
                <IconButton
                  icon="palette"
                  label={`Cycle aesthetic (${state.aesthetic})`}
                  variant="ghost"
                  onClick={cycleAesthetic}
                />
                <IconButton
                  icon="settings"
                  label="Open settings"
                  variant="secondary"
                  onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                />
              </div>
            </div>
          </header>

          <main className="mx-auto w-full max-w-[1480px] flex-1 px-4 py-6 pb-20 md:px-6">
            <CurrentView />
          </main>
        </>
      ) : state.navLayout === "rail" ? (
        /* ---------------- Default Hybrid Icon Rail Sidebar ---------------- */
        <div className="flex min-h-screen flex-1">
          <aside className="sidebar-shell sticky top-0 z-30 flex h-screen w-[84px] shrink-0 flex-col items-center border-r py-5">
            {/* Top isometric diamond logo mark */}
            <div className="mb-7">
              <FormaDeckDiamond size={34} />
            </div>

            {/* Centered stacked icon-over-label tabs */}
            <nav
              role="tablist"
              aria-label="FormaDeck pages"
              aria-orientation="vertical"
              onKeyDown={onTabKeyDown}
              className="flex w-full flex-col"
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
                      "relative flex w-full flex-col items-center justify-center gap-1.5 py-4 text-[10.5px] font-medium transition-colors",
                      active
                        ? "bg-ink-800/80 text-fg"
                        : "text-muted hover:bg-ink-800/40 hover:text-fg",
                    )}
                  >
                    {active ? (
                      useHeartIndicator ? (
                        <span className="absolute left-1.5 top-1/2 -translate-y-1/2">
                          <PixelHeart size={11} />
                        </span>
                      ) : (
                        <span className="absolute left-0 top-2 bottom-2 w-[2.5px] rounded-r-full bg-accent" />
                      )
                    ) : null}
                    <Icon
                      name={item.icon}
                      className={cn("h-[19px] w-[19px]", active ? "text-fg" : "text-muted")}
                      strokeWidth={active ? 1.8 : 1.5}
                    />
                    <span className="tracking-tight">{item.label}</span>
                  </button>
                );
              })}
            </nav>

            {/* Bottom quick-controls & settings dock */}
            <div className="mt-auto flex w-full flex-col items-center gap-2 border-t border-line pt-4">
              <button
                type="button"
                onClick={cycleAesthetic}
                title={`Switch aesthetic (current: ${state.aesthetic})`}
                aria-label="Switch aesthetic"
                className="flex h-9 w-9 items-center justify-center rounded-lg text-muted transition-colors hover:bg-ink-800/70 hover:text-fg"
              >
                <Icon name="palette" className="h-4 w-4" />
              </button>

              <button
                type="button"
                onClick={toggleOverlaysQuick}
                title={anyOverlayOn ? "Hide desktop overlays" : "Show companion & edge drawer"}
                aria-label="Toggle desktop overlays"
                className="relative flex h-9 w-9 items-center justify-center rounded-lg text-muted transition-colors hover:bg-ink-800/70 hover:text-fg"
              >
                <Icon name="ghosts" className={cn("h-4 w-4", anyOverlayOn && "text-accent")} />
                <span
                  className={cn(
                    "absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full",
                    anyOverlayOn ? "bg-ok" : "bg-faint/50",
                  )}
                />
              </button>

              <button
                type="button"
                onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                title={`${detectedCount} dev tools detected on this PC`}
                aria-label="Open settings"
                className="flex flex-col items-center gap-1 rounded-lg px-2 py-1.5 text-muted transition-colors hover:bg-ink-800/70 hover:text-fg"
              >
                <span className="inline-flex items-center gap-1 font-mono text-[10px] font-semibold text-ok">
                  <span className="h-1.5 w-1.5 rounded-full bg-ok" />
                  {detectedCount}
                </span>
                <Icon name="settings" className="h-4 w-4" />
              </button>
            </div>
          </aside>

          <main className="min-w-0 flex-1 px-6 py-6 pb-20 lg:px-8">
            <div className="mx-auto max-w-[1320px]">
              <CurrentView />
            </div>
          </main>
        </div>
      ) : (
        /* ---------------- Wide Left Sidebar layout ---------------- */
        <div className="flex min-h-screen flex-1">
          <aside className="sidebar-shell sticky top-0 z-30 flex h-screen w-[216px] shrink-0 flex-col border-r p-4">
            <div className="mb-6 px-1">
              <BrandMark />
            </div>

            <nav
              role="tablist"
              aria-label="FormaDeck pages"
              aria-orientation="vertical"
              onKeyDown={onTabKeyDown}
              className="flex flex-col gap-1"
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
                      "relative flex items-center gap-2.5 rounded-xl px-3 py-2 text-xs font-medium transition-all",
                      active
                        ? "bg-ink-800 text-fg ring-1 ring-line"
                        : "text-muted hover:bg-ink-800/50 hover:text-fg",
                    )}
                  >
                    {useHeartIndicator && active ? (
                      <PixelHeart size={12} />
                    ) : (
                      <Icon
                        name={item.icon}
                        className={cn("h-4 w-4 shrink-0", active ? "text-accent" : "text-faint")}
                      />
                    )}
                    <span>{item.label}</span>
                  </button>
                );
              })}
            </nav>

            <div className="mt-auto space-y-2 border-t border-line pt-4">
              <SyncStatusPill />
              <div className="flex items-center gap-1">
                <ButtonQuickControl
                  icon="palette"
                  label={state.aesthetic}
                  onClick={cycleAesthetic}
                />
                <ButtonQuickControl
                  icon="settings"
                  label="Settings"
                  onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                />
              </div>
            </div>
          </aside>

          <main className="min-w-0 flex-1 px-6 py-6 pb-20 lg:px-8">
            <div className="mx-auto max-w-[1320px]">
              <CurrentView />
            </div>
          </main>
        </div>
      )}

      {/* Only show the in-window edge drawer preview in plain browser mode.
          The floating desktop companion only runs as a native OS window (#overlay-pet)
          so duplicate companions can never appear across browser + desktop windows. */}
      {!inTauri ? <EdgeDrawerOverlay /> : null}

      <DiffDrawer />
      <SettingsModal />
      <ToastStack />
    </div>
  );
}

function ButtonQuickControl({
  icon,
  label,
  onClick,
}: {
  icon: IconName;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex flex-1 items-center justify-center gap-1.5 rounded-lg border border-line bg-ink-900 px-2 py-1.5 text-[11px] font-medium capitalize text-muted transition-colors hover:bg-ink-800 hover:text-fg"
    >
      <Icon name={icon} className="h-3.5 w-3.5" />
      <span>{label}</span>
    </button>
  );
}

export function App() {
  return (
    <StudioProvider>
      <Shell />
    </StudioProvider>
  );
}
