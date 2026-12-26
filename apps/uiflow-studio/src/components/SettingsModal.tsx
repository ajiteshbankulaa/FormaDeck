import { useEffect, useState } from "react";
import {
  getCodexThemeString,
  getWindowSkinState,
  launchThemedApp,
  resetElectronTheme,
  updateWindowSkinConfig,
  type WindowSkinState,
} from "../lib/daemon";
import { cn } from "../lib/format";
import { AESTHETIC_OPTIONS, NAV_LAYOUT_OPTIONS } from "../lib/packs";
import { useStudio } from "../state/StudioContext";
import { Icon } from "./icons";
import { Badge, Button, Eyebrow, IconButton, Toggle } from "./ui";

export function SettingsModal() {
  const { state, dispatch, refreshDaemon, refreshEnvironment, resetToolReal } = useStudio();
  const [skinCfg, setSkinCfg] = useState<WindowSkinState>({
    enabled: true,
    borderEnabled: true,
    tintOpacity: 0.16,
    scanlines: false,
    accent: "#7c8cff",
    bg: "#0b0d11",
    surface: "#141824",
    packName: "Cyberdeck Kuro",
    targetApps: ["Freebuff", "DeepAI Code", "Docker Desktop", "Codex", "Antigravity", "OpenCode"],
    activeApp: null,
  });

  useEffect(() => {
    if (!state.settingsOpen) return;
    void getWindowSkinState().then((res) => {
      if (res) setSkinCfg(res);
    });
  }, [state.settingsOpen]);

  if (!state.settingsOpen) return null;

  const SKIN_APP_OPTIONS = ["Freebuff", "DeepAI Code", "Docker Desktop", "Codex", "Antigravity", "OpenCode"];

  const patchSkin = (next: Partial<Pick<WindowSkinState, "enabled" | "borderEnabled" | "tintOpacity" | "targetApps">>) => {
    const merged = {
      enabled: next.enabled ?? skinCfg.enabled,
      borderEnabled: next.borderEnabled ?? skinCfg.borderEnabled,
      tintOpacity: next.tintOpacity ?? skinCfg.tintOpacity,
      targetApps: next.targetApps ?? skinCfg.targetApps,
    };
    setSkinCfg((prev) => ({ ...prev, ...merged }));
    void updateWindowSkinConfig(merged);
  };

  const handleCopyCodexTheme = async () => {
    const res = await getCodexThemeString();
    if (!res.ok) {
      dispatch({ type: "pushToast", tone: "danger", text: res.error });
      return;
    }
    try {
      await navigator.clipboard.writeText(res.value);
      dispatch({
        type: "pushToast",
        tone: "ok",
        text: "Copied codex-theme-v1 — paste in Codex → Settings → Appearance → Import theme",
      });
    } catch {
      dispatch({
        type: "pushToast",
        tone: "warn",
        text: `Clipboard blocked — copy from ~/.codex/themes/formadeck-desktop.codex-theme`,
      });
    }
  };

  const detectedTools = state.tools.filter((t) => t.detected);
  const undetectedTools = state.tools.filter((t) => !t.detected);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="Settings"
      onClick={() => dispatch({ type: "setSettingsOpen", open: false })}
    >
      <div
        className="panel flex max-h-[86vh] w-full max-w-2xl flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-line px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <Icon name="settings" className="h-4 w-4 text-accent" />
            <div>
              <h2 className="text-sm font-semibold text-fg">Settings</h2>
              <p className="text-[11px] text-muted">
                Appearance, navigation layout, detected dev tools, and live bridge.
              </p>
            </div>
          </div>
          <IconButton
            icon="x"
            label="Close settings"
            onClick={() => dispatch({ type: "setSettingsOpen", open: false })}
          />
        </div>

        <div className="space-y-6 overflow-y-auto p-5">
          {/* Aesthetic switcher */}
          <section className="space-y-2.5">
            <Eyebrow>App Aesthetic</Eyebrow>
            <div className="grid gap-2.5 sm:grid-cols-3">
              {AESTHETIC_OPTIONS.map((opt) => {
                const active = state.aesthetic === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    aria-pressed={active}
                    data-testid={`aesthetic-${opt.id}`}
                    onClick={() => dispatch({ type: "setAesthetic", aesthetic: opt.id })}
                    className={cn(
                      "rounded-xl border p-3 text-left transition-all",
                      active
                        ? "border-accent bg-ink-800 shadow-[0_0_0_1px_var(--fd-accent)]"
                        : "border-line bg-ink-900 hover:bg-ink-800/70",
                    )}
                  >
                    <div className="flex h-4 overflow-hidden rounded-md border border-black/15">
                      {opt.swatches.map((hex) => (
                        <span key={hex} className="flex-1" style={{ background: hex }} />
                      ))}
                    </div>
                    <div className="mt-2.5 flex items-center justify-between gap-1">
                      <span className="text-xs font-semibold text-fg">{opt.name}</span>
                      {active ? <Icon name="check" className="h-3.5 w-3.5 text-accent" /> : null}
                    </div>
                    <p className="mt-1 text-[10.5px] leading-snug text-muted">{opt.subtitle}</p>
                  </button>
                );
              })}
            </div>
            <div className="panel-inset px-3 py-2">
              <Toggle
                checked={state.linkStudioSkin}
                onChange={(enabled) => dispatch({ type: "setLinkStudioSkin", enabled })}
                label="Link Studio UI skin to active pack"
                description="Apply each pack's custom geometry, textures, motion, and icon overrides inside FormaDeck Studio."
              />
            </div>
          </section>

          {/* Navigation layout switcher */}
          <section className="space-y-2.5">
            <Eyebrow>Navigation Layout</Eyebrow>
            <div className="grid gap-2.5 sm:grid-cols-3">
              {NAV_LAYOUT_OPTIONS.map((opt) => {
                const active = state.navLayout === opt.id;
                const icon =
                  opt.id === "sidebar"
                    ? "layoutSidebar"
                    : opt.id === "topbar"
                      ? "layoutTop"
                      : "layoutRail";
                return (
                  <button
                    key={opt.id}
                    type="button"
                    aria-pressed={active}
                    data-testid={`navlayout-${opt.id}`}
                    onClick={() => dispatch({ type: "setNavLayout", navLayout: opt.id })}
                    className={cn(
                      "rounded-xl border p-3 text-left transition-all",
                      active
                        ? "border-accent bg-ink-800 shadow-[0_0_0_1px_var(--fd-accent)]"
                        : "border-line bg-ink-900 hover:bg-ink-800/70",
                    )}
                  >
                    <div className="flex items-center justify-between">
                      <Icon
                        name={icon}
                        className={cn("h-4 w-4", active ? "text-accent" : "text-muted")}
                      />
                      {active ? <Icon name="check" className="h-3.5 w-3.5 text-accent" /> : null}
                    </div>
                    <div className="mt-2 text-xs font-semibold text-fg">{opt.name}</div>
                    <p className="mt-0.5 text-[10.5px] text-muted">{opt.subtitle}</p>
                  </button>
                );
              })}
            </div>
          </section>

          {/* Detected tools */}
          <section className="space-y-2.5">
            <div className="flex items-center justify-between">
              <Eyebrow>Detected Dev Tools ({detectedTools.length})</Eyebrow>
              <Button size="xs" variant="ghost" icon="refresh" onClick={() => void refreshEnvironment()}>
                Rescan
              </Button>
            </div>
            <div className="panel-inset divide-y divide-line-soft px-3 py-1">
              {detectedTools.map((tool) => (
                <div key={tool.id} className="flex items-center gap-3 py-1.5">
                  <div className="min-w-0 flex-1">
                    <Toggle
                      checked={tool.enabled}
                      onChange={() => dispatch({ type: "toggleTool", toolId: tool.id })}
                      label={tool.name}
                      description={tool.capabilities}
                    />
                    <div className="mt-0.5 truncate pl-0.5 font-mono text-[9.5px] text-faint">
                      {tool.configPath}
                      {tool.statusDetail ? ` · ${tool.statusDetail}` : ""}
                    </div>
                    {tool.id === "editor.antigravity" ? (
                      <div className="mt-0.5 pl-0.5 text-[10px] text-accent">
                        Theme plugin auto-enabled — select <strong>FormaDeck Live</strong> once in Antigravity → Settings → Appearance → Preset.
                      </div>
                    ) : null}
                  </div>
                  {tool.id === "codex-cli" ? (
                    <Button
                      size="xs"
                      variant="secondary"
                      onClick={() => void handleCopyCodexTheme()}
                    >
                      Copy codex-theme-v1
                    </Button>
                  ) : null}
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void resetToolReal(tool.id)}
                  >
                    Reset
                  </Button>
                </div>
              ))}
            </div>
            {undetectedTools.length > 0 ? (
              <div className="space-y-1 text-[10.5px] text-faint">
                <div>
                  Also supported (not detected):{" "}
                  {undetectedTools.map((t) => t.name).join(", ")}
                </div>
                {undetectedTools
                  .filter((t) => t.statusDetail && t.statusDetail !== "Not detected" && t.statusDetail !== "Not installed")
                  .map((t) => (
                    <div key={t.id} className="text-[10px] text-warn/85">
                      · {t.name}: {t.statusDetail}
                    </div>
                  ))}
              </div>
            ) : null}
          </section>

          {/* Electron Desktop Apps (Live CSS Injection via local CDP) */}
          {state.electronApps.some((a) => a.installed) ? (
            <section className="space-y-2.5">
              <div className="space-y-0.5">
                <Eyebrow>Desktop Apps · Live CSS Injection</Eyebrow>
                <p className="text-[10.5px] text-faint">
                  Electron apps block external themes unless launched with loopback CDP. Click <strong>Relaunch Themed</strong> once to enable live hot-swap.
                </p>
              </div>
              <div className="panel-inset divide-y divide-line-soft px-3 py-1">
                {state.electronApps
                  .filter((a) => a.installed)
                  .map((app) => (
                    <div key={app.id} className="flex items-center justify-between gap-3 py-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="text-xs font-medium text-fg">{app.name}</span>
                          <Badge tone={app.cdpConnected ? "ok" : app.cdpSupported === false ? "muted" : "neutral"} mono>
                            {app.cdpConnected
                              ? "live CDP"
                              : app.cdpSupported === false
                                ? "OS Light/Dark"
                                : `port ${app.port}`}
                          </Badge>
                        </div>
                        <div className="truncate font-mono text-[9.5px] text-faint">
                          {app.note || "Injects semantic CSS variables without modifying app binaries"}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        {app.id === "electron.codex" ? (
                          <Button
                            size="xs"
                            variant="secondary"
                            onClick={() => void handleCopyCodexTheme()}
                          >
                            Copy codex-theme-v1
                          </Button>
                        ) : null}
                        {app.cdpSupported === false ? (
                          <span className="text-[10px] text-faint">CDP locked</span>
                        ) : (
                          <>
                            <Button
                              size="xs"
                              variant={app.cdpConnected ? "secondary" : "primary"}
                              onClick={() => {
                                void (async () => {
                                  const res = await launchThemedApp(app.id);
                                  dispatch({
                                    type: "pushToast",
                                    tone: res.ok ? "ok" : "danger",
                                    text: res.ok ? res.message : res.error,
                                  });
                                  await refreshEnvironment();
                                })();
                              }}
                            >
                              {app.cdpConnected ? "Re-inject" : "Relaunch Themed"}
                            </Button>
                            {app.cdpConnected ? (
                              <Button
                                size="xs"
                                variant="ghost"
                                onClick={() => {
                                  void (async () => {
                                    await resetElectronTheme(app.port);
                                    await refreshEnvironment();
                                  })();
                                }}
                              >
                                Reset
                              </Button>
                            ) : null}
                          </>
                        )}
                      </div>
                    </div>
                  ))}
              </div>
            </section>
          ) : null}

          {/* Per-App Window Skin Overlay (upgrade-proof theming for locked Electron apps) */}
          <section className="space-y-2.5">
            <div className="space-y-0.5">
              <Eyebrow>Per-App Window Skin Overlay</Eyebrow>
              <p className="text-[10.5px] text-faint">
                Click-through themed border &amp; subtle color wash locked to focused apps — works on fuse-locked Electron apps and survives every update.
              </p>
            </div>
            <div className="panel-inset space-y-3 px-3.5 py-3">
              <div className="grid gap-2.5 sm:grid-cols-2">
                <Toggle
                  checked={skinCfg.enabled}
                  onChange={() => patchSkin({ enabled: !skinCfg.enabled })}
                  label="Enable Window Skin Overlay"
                  description="Tracks focused target windows automatically"
                />
                <Toggle
                  checked={skinCfg.borderEnabled}
                  onChange={() => patchSkin({ borderEnabled: !skinCfg.borderEnabled })}
                  label="Accent Border & Glow"
                  description="2px themed frame matching active pack"
                />
              </div>
              <label className="block space-y-1">
                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-muted">Canvas Tint</span>
                  <span className="font-mono text-[10px] text-fg">
                    {Math.round(skinCfg.tintOpacity * 100)}%
                  </span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={30}
                  step={1}
                  value={Math.round(skinCfg.tintOpacity * 100)}
                  onChange={(e) => patchSkin({ tintOpacity: Number(e.target.value) / 100 })}
                  className="h-1.5 w-full cursor-pointer accent-accent"
                />
              </label>
              <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px]">
                {SKIN_APP_OPTIONS.map((name) => {
                  const checked = skinCfg.targetApps.includes(name);
                  return (
                    <label key={name} className="inline-flex cursor-pointer items-center gap-1.5 text-fg">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => {
                          const next = checked
                            ? skinCfg.targetApps.filter((x) => x !== name)
                            : [...skinCfg.targetApps, name];
                          patchSkin({ targetApps: next });
                        }}
                        className="accent-accent"
                      />
                      <span>{name}</span>
                    </label>
                  );
                })}
              </div>
            </div>
          </section>

          {/* Extended Dev Tools (Docker, Git, gh, lazygit) */}
          <section className="space-y-2.5">
            <Eyebrow>Containers & Version Control</Eyebrow>
            <div className="grid gap-2 sm:grid-cols-2">
              {state.extendedTools.map((ext) => (
                <div
                  key={ext.id}
                  className="panel-inset flex items-center justify-between gap-2 px-3 py-2"
                >
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-fg">{ext.name}</div>
                    <div className="truncate text-[10px] text-faint">{ext.detail}</div>
                  </div>
                  <Badge tone={ext.running ? "ok" : ext.installed ? "neutral" : "muted"}>
                    {ext.running ? "active" : ext.installed ? "installed" : "missing"}
                  </Badge>
                </div>
              ))}
            </div>
          </section>

          {/* Daemon connection */}
          <section className="space-y-2.5">
            <Eyebrow>Local Control API</Eyebrow>
            <div className="panel-inset flex flex-wrap items-center justify-between gap-3 px-3.5 py-3">
              <div className="space-y-1">
                <div className="flex items-center gap-2">
                  <Badge tone={state.daemon.connected || state.nativeHydrated ? "ok" : "neutral"} mono>
                    {state.daemon.connected ? "uiflowd connected" : state.nativeHydrated ? "embedded bridge" : "browser preview"}
                  </Badge>
                  <span className="font-mono text-[11px] text-muted">{state.daemon.baseUrl}</span>
                </div>
                <p className="text-[11px] text-faint">
                  {state.nativeHydrated
                    ? "Real adapters, packs, live hook ingestion, and OS overlays are active."
                    : (state.daemon.error ?? "Open the desktop app to enable real file syncing & overlays.")}
                </p>
              </div>
              <Button size="xs" icon="refresh" onClick={() => void refreshDaemon()}>
                Refresh
              </Button>
            </div>
          </section>
        </div>

        <div className="flex justify-end border-t border-line px-5 py-3">
          <Button
            variant="primary"
            onClick={() => dispatch({ type: "setSettingsOpen", open: false })}
          >
            Done
          </Button>
        </div>
      </div>
    </div>
  );
}
