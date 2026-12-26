import { useEffect, type KeyboardEvent } from "react";
import { Icon, type IconName } from "./components/icons";
import { IconButton } from "./components/ui";
import { cn, formatClock } from "./lib/format";
import type { ViewId } from "./lib/types";
import { StudioProvider, useStudio } from "./state/StudioContext";
import { AvatarHub } from "./views/AvatarHub";
import { DemoStudio } from "./views/DemoStudio";
import { MissionControl } from "./views/MissionControl";
import { SafetyAudit } from "./views/SafetyAudit";
import { Workbench } from "./views/Workbench";

export const CAPABILITY_TIERS = [
  {
    id: "L1_THEME",
    label: "Visual Layer",
    summary: "Semantic tokens, shaders, wallpapers, ergonomics, and companion placement.",
  },
  {
    id: "L2_WORKFLOW",
    label: "Declarative Automation",
    summary: "Workspace modes and event-to-action rules compiled into native agent skills.",
  },
  {
    id: "L3_SHIM",
    label: "Opt-In Shims",
    summary: "Sandboxed local commands gated by explicit opt-in and HOOTL policy.",
  },
] as const;

interface NavItem {
  id: ViewId;
  label: string;
  short: string;
  icon: IconName;
}

const NAV: NavItem[] = [
  { id: "demo", label: "Live Demo Studio", short: "Demo Studio", icon: "monitor" },
  { id: "avatars", label: "Avatar Model Hub", short: "Avatar Hub", icon: "ghosts" },
  { id: "workbench", label: "UX & Skills Workbench", short: "Workbench", icon: "sliders" },
  { id: "mission", label: "Multi-Agent Mission Control", short: "Mission Control", icon: "network" },
  { id: "safety", label: "Safety, Policy & Audit", short: "Safety & Audit", icon: "shield" },
];

const TOAST_STYLE: Record<string, { box: string; icon: IconName; iconColor: string }> = {
  ok: { box: "border-ok/40 bg-ink-850/95 text-fg", icon: "check", iconColor: "text-ok" },
  warn: { box: "border-warn/40 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-warn" },
  danger: { box: "border-danger/45 bg-ink-850/95 text-fg", icon: "alert", iconColor: "text-danger" },
  info: { box: "border-info/40 bg-ink-850/95 text-fg", icon: "info", iconColor: "text-info" },
};

function BrandMark() {
  return (
    <div className="flex items-center gap-2.5">
      <span className="relative flex h-8 w-8 items-center justify-center rounded-lg border border-accent/40 bg-[linear-gradient(140deg,rgba(139,147,255,0.35),rgba(94,234,212,0.16))] text-accent-soft shadow-[0_10px_24px_-14px_rgba(139,147,255,0.9)]">
        <Icon name="cube" className="h-4 w-4" />
        <span className="absolute -right-0.5 -top-0.5 h-1.5 w-1.5 rounded-full bg-mint" />
      </span>
      <div className="leading-tight">
        <div className="flex items-center gap-1.5">
          <span className="text-[13px] font-semibold tracking-tight text-fg">FormaDeck Studio</span>
          <span className="hidden rounded border border-line bg-ink-900 px-1 py-px font-mono text-[9px] text-faint sm:inline">
            v0.1
          </span>
        </div>
        <div className="font-mono text-[9px] uppercase tracking-[0.18em] text-faint">Agent H · W2 workspace</div>
      </div>
    </div>
  );
}

function DaemonPill() {
  const { state } = useStudio();
  const { daemon } = state;
  const connected = daemon.connected;
  return (
    <div
      className={cn(
        "flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[10px] font-medium",
        connected ? "border-ok/35 bg-ok/10 text-ok" : "border-line bg-ink-900 text-muted",
      )}
      title={connected ? `${daemon.baseUrl} · schema ${daemon.health?.schema_version ?? "1.0.0"}` : daemon.error ?? "uiflowd not attached"}
      data-testid="daemon-pill"
      data-connected={connected}
    >
      <span className={cn("h-1.5 w-1.5 rounded-full", connected ? "bg-ok" : "bg-faint")} />
      <span className="font-mono">{connected ? "uiflowd connected" : "demo mode"}</span>
    </div>
  );
}

function NavTabs() {
  const { state, dispatch } = useStudio();
  const activeIndex = NAV.findIndex((item) => item.id === state.view);
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    const delta = event.key === "ArrowRight" ? 1 : -1;
    const next = NAV[(activeIndex + delta + NAV.length) % NAV.length];
    if (!next) return;
    dispatch({ type: "setView", view: next.id });
    const node = document.getElementById(`tab-${next.id}`);
    if (node) node.focus();
  };

  return (
    <div
      role="tablist"
      aria-label="Studio views"
      onKeyDown={onKeyDown}
      className="order-3 -mx-1 w-full overflow-x-auto px-1 pb-0.5 md:order-none md:mx-0 md:w-auto md:flex-1 md:overflow-visible md:px-0"
    >
      <div className="flex items-center gap-0.5 rounded-xl border border-line-soft bg-ink-900/70 p-1">
        {NAV.map((item) => {
          const active = state.view === item.id;
          const badge = item.id === "mission" ? state.escalations.length : item.id === "safety" ? state.ledger.entries.length : 0;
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
                "relative flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg px-2.5 py-1.5 text-[11px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent",
                active ? "bg-ink-800 text-fg shadow-[inset_0_1px_0_0_rgba(255,255,255,0.04)]" : "text-muted hover:bg-ink-850 hover:text-fg",
              )}
            >
              <Icon name={item.icon} className={cn("h-3.5 w-3.5", active ? "text-accent-soft" : "text-faint")} />
              <span className="lg:hidden xl:inline">{item.label}</span>
              <span className="hidden lg:inline xl:hidden">{item.short}</span>
              {badge > 0 && item.id === "mission" ? (
                <span className="ml-0.5 rounded-full border border-warn/40 bg-warn/15 px-1.5 font-mono text-[9px] leading-4 text-warn">
                  {badge}
                </span>
              ) : null}
              {active ? <span className="absolute inset-x-2.5 -bottom-[5px] h-0.5 rounded-full bg-accent" /> : null}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function CurrentView() {
  const { state } = useStudio();
  switch (state.view) {
    case "demo":
      return <DemoStudio />;
    case "avatars":
      return <AvatarHub />;
    case "workbench":
      return <Workbench />;
    case "mission":
      return <MissionControl />;
    case "safety":
      return <SafetyAudit />;
    default:
      return null;
  }
}

function StatusBar() {
  const { state } = useStudio();
  const current = NAV.find((item) => item.id === state.view);
  const pendingShims = state.shims.filter((shim) => shim.status === "approved").length;
  return (
    <footer className="fixed inset-x-0 bottom-0 z-30 border-t border-line-soft bg-ink-950/90 backdrop-blur">
      <div className="mx-auto flex max-w-[1500px] items-center gap-x-3 overflow-x-auto whitespace-nowrap px-4 py-1.5 font-mono text-[10px] text-faint md:px-6">
        <span className="flex items-center gap-1.5">
          <span className={cn("h-1.5 w-1.5 rounded-full", state.daemon.connected ? "bg-ok" : "bg-faint")} />
          {state.daemon.connected ? "uiflowd live" : "browser preview"}
        </span>
        <span className="text-line">|</span>
        <span className="text-muted">Schema v1.0.0</span>
        <span className="text-line">|</span>
        <span>FormaDeck Studio</span>
        <span className="text-line">|</span>
        <span className="flex items-center gap-2">
          {CAPABILITY_TIERS.map((tier) => (
            <span key={tier.id} title={tier.label} className={tier.id === "L3_SHIM" ? "text-warn" : tier.id === "L2_WORKFLOW" ? "text-info" : "text-accent-soft"}>
              {tier.id}
            </span>
          ))}
        </span>
        <span className="ml-auto flex items-center gap-3">
          <span>
            {current?.short ?? "Studio"} · {pendingShims} approved shims
          </span>
          <span>ledger {state.ledger.entries.length}</span>
          <span>HOOTL {state.escalations.length}</span>
          <span>{state.daemon.checkedAt ? `sync ${formatClock(state.daemon.checkedAt)}` : "sync local"}</span>
        </span>
      </div>
    </footer>
  );
}

function ToastHost() {
  const { state, dispatch } = useStudio();
  useEffect(() => {
    if (state.toasts.length === 0) return;
    const timers = state.toasts.map((toast) => window.setTimeout(() => dispatch({ type: "dismissToast", id: toast.id }), 3800));
    return () => timers.forEach((timer) => window.clearTimeout(timer));
  }, [state.toasts, dispatch]);

  return (
    <div className="pointer-events-none fixed bottom-11 right-4 z-50 flex w-[min(92vw,380px)] flex-col gap-2" aria-live="polite">
      {state.toasts.map((toast) => {
        const style = TOAST_STYLE[toast.tone] ?? TOAST_STYLE.info;
        return (
          <div
            key={toast.id}
            role="status"
            data-testid="toast"
            className={cn(
              "anim-toast pointer-events-auto flex items-start gap-2 rounded-lg border px-3 py-2 text-[11px] shadow-[0_18px_40px_-16px_rgba(0,0,0,0.9)] backdrop-blur",
              style.box,
            )}
          >
            <Icon name={style.icon} className={cn("mt-0.5 h-3.5 w-3.5 shrink-0", style.iconColor)} />
            <span className="flex-1 leading-relaxed">{toast.text}</span>
            <button
              type="button"
              aria-label="Dismiss notification"
              onClick={() => dispatch({ type: "dismissToast", id: toast.id })}
              className="mt-0.5 rounded p-0.5 text-faint transition-colors hover:bg-ink-800 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
            >
              <Icon name="x" className="h-3 w-3" />
            </button>
          </div>
        );
      })}
    </div>
  );
}

function StudioShell() {
  const { state, refreshDaemon } = useStudio();
  const current = NAV.find((item) => item.id === state.view);

  return (
    <div className="flex min-h-screen flex-col text-fg">
      <a
        href="#studio-main"
        className="sr-only focus:not-sr-only focus:absolute focus:left-3 focus:top-3 focus:z-50 focus:rounded-md focus:border focus:border-accent/50 focus:bg-ink-900 focus:px-3 focus:py-1.5 focus:text-xs"
      >
        Skip to view
      </a>

      <header className="sticky top-0 z-30 border-b border-line-soft/80 bg-ink-950/80 backdrop-blur-md">
        <div className="mx-auto flex max-w-[1500px] flex-wrap items-center gap-x-4 gap-y-2.5 px-4 py-2.5 md:px-6">
          <BrandMark />
          <NavTabs />
          <div className="ml-auto flex items-center gap-1.5 md:ml-0">
            <DaemonPill />
            <IconButton
              icon="refresh"
              label="Refresh uiflowd snapshot"
              onClick={() => void refreshDaemon()}
              className="h-7 w-7 px-0"
            />
          </div>
        </div>
      </header>

      <main id="studio-main" className="mx-auto w-full max-w-[1500px] flex-1 px-4 pb-20 pt-5 md:px-6 md:pt-6">
        <div
          key={state.view}
          id={`panel-${state.view}`}
          role="tabpanel"
          aria-labelledby={`tab-${state.view}`}
          aria-label={current?.label}
          tabIndex={-1}
          className="anim-view focus:outline-none"
        >
          <CurrentView />
        </div>
      </main>

      <StatusBar />
      <ToastHost />
    </div>
  );
}

export function App() {
  return (
    <StudioProvider>
      <StudioShell />
    </StudioProvider>
  );
}
