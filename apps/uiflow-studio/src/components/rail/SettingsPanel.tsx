import { useEffect, useState, type FormEvent } from "react";
import { attentionSound } from "../../lib/control";
import {
  activateLicense,
  clearLicense,
  DEFAULT_ESCALATION_CONFIG,
  discoverAgents,
  focusAppWindow,
  FREE_ENTITLEMENTS,
  getEntitlements,
  getEscalationConfig,
  openExternalUrlNative,
  quitAppNative,
  removeCustomAgent,
  saveCustomAgent,
  saveEscalationConfig,
  sendRemoteEscalation,
  type AgentAdapterInfo,
  type CustomSessionSource,
  type EntitlementState,
  type EscalationConfig,
  type QuickCommandTarget,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import type {
  EdgeRailConfig,
  RailHandleStyle,
  RailPreferences,
  RailSide,
  RailTheme,
  RailTrigger,
} from "../../lib/types";
import type { useTools } from "../Connections";
import { Icon } from "../icons";
import { folderName, type RailThemeClasses } from "./types";

export type SettingsTab = "rail" | "agents" | "alerts";

interface SettingsPanelProps {
  mode: "rail" | "popout";
  theme: RailThemeClasses;
  prefs: RailPreferences;
  tools: ReturnType<typeof useTools>;
  onPatchConfig: (patch: Partial<EdgeRailConfig>) => void;
  onToggleChatbox: () => void;
  onToggleAutoExpand: () => void;
  onRestoreProject: (path: string) => void;
  onSelectAgent: (target: QuickCommandTarget) => void;
  onBack: () => void;
  shortcut: boolean;
  onChangeShortcut: (enabled: boolean) => void;
  sound: boolean;
  onChangeSound: (enabled: boolean) => void;
  notifications: boolean;
  onChangeNotifications: (enabled: boolean) => void;
  largeText: boolean;
  onChangeLargeText: (enabled: boolean) => void;
  enterSend: boolean;
  onChangeEnterSend: (enabled: boolean) => void;
  customSources: CustomSessionSource[];
  onSaveCustomSources: (next: CustomSessionSource[]) => void;
  initialTab?: SettingsTab;
}

const VALID_WATCH = (name: string) => /^[\p{L}\p{N} _.-]{1,80}$/u.test(name);

export function SettingsPanel({
  mode,
  theme,
  prefs,
  tools,
  onPatchConfig,
  onToggleChatbox,
  onToggleAutoExpand,
  onRestoreProject,
  onSelectAgent,
  onBack,
  shortcut,
  onChangeShortcut,
  sound,
  onChangeSound,
  notifications,
  onChangeNotifications,
  largeText,
  onChangeLargeText,
  enterSend,
  onChangeEnterSend,
  customSources,
  onSaveCustomSources,
  initialTab = "rail",
}: SettingsPanelProps) {
  const { config, showChatbox, hiddenProjects } = prefs;
  const { mutedCls } = theme;
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [srcName, setSrcName] = useState("");
  const [srcFolder, setSrcFolder] = useState("");
  const [srcProject, setSrcProject] = useState("");
  const [srcCli, setSrcCli] = useState("");
  const [watchName, setWatchName] = useState("");
  const [watchMsg, setWatchMsg] = useState("");
  const [entitlement, setEntitlement] = useState<EntitlementState>(FREE_ENTITLEMENTS);
  const [licenseInput, setLicenseInput] = useState("");
  const [licenseMsg, setLicenseMsg] = useState("");
  const [escalation, setEscalation] = useState<EscalationConfig>(DEFAULT_ESCALATION_CONFIG);
  const [escalationMsg, setEscalationMsg] = useState("");
  const [adapters, setAdapters] = useState<AgentAdapterInfo[]>([]);
  const [cliLabel, setCliLabel] = useState("");
  const [cliBinary, setCliBinary] = useState("");
  const [cliMsg, setCliMsg] = useState("");

  useEffect(() => {
    void getEntitlements().then(setEntitlement);
    void getEscalationConfig().then(setEscalation);
    void discoverAgents().then(setAdapters);
  }, []);

  const hasRemoteEscalation = entitlement.features.includes("remote_escalation");

  const handleAddSource = (e: FormEvent) => {
    e.preventDefault();
    const name = srcName.trim();
    const folderPath = srcFolder.trim();
    if (!name || !folderPath) return;
    const next: CustomSessionSource = {
      id: `cs-${Date.now()}`,
      name,
      folderPath,
      projectHint: srcProject.trim() || null,
      cliTarget: srcCli || null,
    };
    onSaveCustomSources([...customSources, next]);
    setSrcName("");
    setSrcFolder("");
    setSrcProject("");
    setSrcCli("");
  };

  const handleAddWatch = (e: FormEvent) => {
    e.preventDefault();
    const item = watchName.trim().replace(/\.exe$/i, "");
    if (!VALID_WATCH(item) || tools.custom.length >= 32) {
      setWatchMsg("Use a process name only (up to 32 watches).");
      return;
    }
    if (tools.custom.some((w) => w.toLowerCase() === item.toLowerCase())) {
      setWatchMsg("Already watching this app.");
      return;
    }
    tools.save([...tools.custom, item]);
    setWatchName("");
    setWatchMsg(`Watching ${item}`);
  };

  return (
    <div className="flex flex-1 flex-col overflow-hidden text-[12.5px]">
      {/* Settings Header */}
      <div className="flex shrink-0 items-center justify-between px-3.5 pt-3 pb-2">
        <span className="text-[15px] font-semibold tracking-tight">Settings</span>
        <button
          type="button"
          onClick={onBack}
          className="fd-pill py-0.5 text-[11.5px]"
        >
          ← Back
        </button>
      </div>

      {/* 3-pill Settings Sub-tabs */}
      <div className="shrink-0 px-3.5 pb-2.5">
        <div className="fd-seg-track" role="tablist" aria-label="Settings sections">
          <button
            type="button"
            role="tab"
            data-testid="settings-tab-rail"
            aria-selected={tab === "rail"}
            onClick={() => setTab("rail")}
            className="fd-seg-item"
          >
            Rail
          </button>
          <button
            type="button"
            role="tab"
            data-testid="settings-tab-agents"
            aria-selected={tab === "agents"}
            onClick={() => setTab("agents")}
            className="fd-seg-item"
          >
            Agents
          </button>
          <button
            type="button"
            role="tab"
            data-testid="settings-tab-alerts"
            aria-selected={tab === "alerts"}
            onClick={() => setTab("alerts")}
            className="fd-seg-item"
          >
            Alerts &amp; Plan
          </button>
        </div>
      </div>

      {/* Tab Body */}
      <div className="flex-1 space-y-4 overflow-y-auto px-3.5 pb-5 pt-1">
        {tab === "rail" ? (
          <>
            <section className="space-y-2">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Docking</div>
              <div className="grid grid-cols-2 gap-2">
                <div className="fd-seg-track">
                  {(["left", "right"] as RailSide[]).map((s) => (
                    <button
                      key={s}
                      type="button"
                      aria-pressed={config.side === s}
                      data-testid={`side-${s}`}
                      onClick={() => onPatchConfig({ side: s })}
                      className="fd-seg-item capitalize"
                    >
                      {s}
                    </button>
                  ))}
                </div>
                <div className="fd-seg-track">
                  {(["hover", "click"] as RailTrigger[]).map((t) => (
                    <button
                      key={t}
                      type="button"
                      aria-pressed={config.trigger === t}
                      data-testid={`trigger-${t}`}
                      onClick={() => onPatchConfig({ trigger: t })}
                      className="fd-seg-item capitalize"
                    >
                      {t}
                    </button>
                  ))}
                </div>
              </div>
            </section>

            <section className="space-y-2">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Appearance</div>
              <div className="fd-seg-track">
                {(["obsidian", "glass", "paper"] as RailTheme[]).map((th) => (
                  <button
                    key={th}
                    type="button"
                    aria-pressed={config.theme === th}
                    data-testid={`theme-${th}`}
                    onClick={() => onPatchConfig({ theme: th })}
                    className="fd-seg-item capitalize"
                  >
                    {th}
                  </button>
                ))}
              </div>
            </section>

            <section className="space-y-3">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Dimensions</div>
              <label className="block space-y-1.5">
                <div className="flex items-center justify-between text-[12px]">
                  <span>Width</span>
                  <span className={cn("font-mono text-[11px]", mutedCls)}>{config.width}px</span>
                </div>
                <input
                  type="range"
                  aria-label="Rail width"
                  data-testid="rail-width-slider"
                  min={320}
                  max={520}
                  step={10}
                  value={config.width}
                  onChange={(e) => onPatchConfig({ width: Number(e.target.value) })}
                  className="fd-slider w-full cursor-pointer"
                />
              </label>
              <label className="block space-y-1.5">
                <div className="flex items-center justify-between text-[12px]">
                  <span>Height</span>
                  <span className={cn("font-mono text-[11px]", mutedCls)}>{config.height}px</span>
                </div>
                <input
                  type="range"
                  aria-label="Rail height"
                  data-testid="rail-height-slider"
                  min={460}
                  max={860}
                  step={20}
                  value={config.height}
                  onChange={(e) => onPatchConfig({ height: Number(e.target.value) })}
                  className="fd-slider w-full cursor-pointer"
                />
              </label>
            </section>

            <section className="space-y-2">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Handle style</div>
              <div className="fd-seg-track">
                {(["minimal", "strip"] as RailHandleStyle[]).map((h) => (
                  <button
                    key={h}
                    type="button"
                    aria-pressed={config.handleStyle === h}
                    onClick={() => onPatchConfig({ handleStyle: h })}
                    className="fd-seg-item"
                  >
                    {h === "minimal" ? "Minimal" : "Icon strip"}
                  </button>
                ))}
              </div>
            </section>

            <section className="space-y-2.5 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Composer</div>
              <label className="between cursor-pointer">
                <span>Show bottom composer</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    data-testid="toggle-chatbox"
                    checked={showChatbox}
                    onChange={onToggleChatbox}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
              <label className="between cursor-pointer">
                <span>Large chat text</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    data-testid="toggle-large-text"
                    checked={largeText}
                    onChange={(e) => onChangeLargeText(e.target.checked)}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
              <label className="between cursor-pointer">
                <span>Enter to send</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    checked={enterSend}
                    onChange={(e) => onChangeEnterSend(e.target.checked)}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
            </section>

            {hiddenProjects.length > 0 ? (
              <section className="space-y-2 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
                <div className={cn("text-[11.5px] font-medium", mutedCls)}>
                  Hidden projects · <span className="font-mono">{hiddenProjects.length}</span>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {hiddenProjects.map((p) => (
                    <button
                      key={p}
                      type="button"
                      onClick={() => onRestoreProject(p)}
                      className="fd-pill py-0.5 text-[11px]"
                      title={`Restore ${p}`}
                    >
                      <span>{folderName(p)}</span>
                      <span className={mutedCls}>Restore</span>
                    </button>
                  ))}
                </div>
              </section>
            ) : null}

            <section className="space-y-2 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Edge signal guide</div>
              <div className="grid grid-cols-2 gap-1.5 text-[11.5px]">
                <div className="flex items-center gap-2">
                  <span className="inline-block h-2.5 w-2.5 shrink-0 bg-[#ff6b7a]" style={{ clipPath: "polygon(50% 0,100% 100%,0 100%)" }} />
                  <span>Failed</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="inline-block h-2 w-2 shrink-0 rotate-45 rounded-[1px] bg-[#fbbf24]" />
                  <span>Approval</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="inline-flex h-3 w-3 shrink-0 items-center justify-center rounded-[3px] bg-[#38bdf8] text-[9px] font-bold leading-none text-[#0b0d11]">?</span>
                  <span>Question</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="inline-block h-2.5 w-2.5 shrink-0 bg-[#34d399]" style={{ clipPath: "polygon(15% 0,100% 50%,15% 100%)" }} />
                  <span>Handoff</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="inline-block h-2.5 w-2.5 shrink-0 rounded-full border-2 border-[#a78bfa] border-t-transparent" />
                  <span>Running</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="inline-block h-2 w-2 shrink-0 rounded-full bg-[#8e8e98]" />
                  <span>Idle</span>
                </div>
              </div>
            </section>
          </>
        ) : tab === "agents" ? (
          <>
            {/* Detected Agents */}
            <section className="space-y-2">
              <div className="flex items-center justify-between">
                <span className={cn("text-[11.5px] font-medium", mutedCls)}>Detected agents</span>
                <button
                  type="button"
                  onClick={() => {
                    void tools.scan();
                    void discoverAgents().then(setAdapters);
                  }}
                  className="fd-pill py-0.5 text-[11px]"
                >
                  <Icon name="refresh" className="h-3 w-3" />
                  <span>Rescan</span>
                </button>
              </div>
              {adapters.length === 0 ? (
                <p className={cn("text-[12px]", mutedCls)}>
                  Built-in adapters detect Codex, Claude, Gemini, OpenCode, Copilot, Cursor, Antigravity, Freebuff, Aider, Goose, and more in the desktop app.
                </p>
              ) : (
                <ul className="space-y-1">
                  {adapters
                    .filter((a) => a.installed || a.id.startsWith("custom-"))
                    .map((a) => (
                      <li key={a.id} className="flex items-center justify-between gap-2 rounded-lg px-1.5 py-1 hover:bg-white/[0.03]">
                        <div className="min-w-0">
                          <div className="truncate text-[12px] font-medium">
                            {a.label}{" "}
                            <span className="fd-tag-pill ml-1">{a.mode}</span>
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-1">
                          <button
                            type="button"
                            onClick={() => onSelectAgent(a.id as QuickCommandTarget)}
                            className="fd-pill py-0.5 text-[10.5px]"
                          >
                            Use
                          </button>
                          {a.id.startsWith("custom-") ? (
                            <button
                              type="button"
                              aria-label={`Remove agent ${a.label}`}
                              onClick={() =>
                                void removeCustomAgent(a.id).then(() =>
                                  discoverAgents().then(setAdapters),
                                )
                              }
                              className="fd-icon-btn h-6 w-6 hover:text-[#ff6b7a]"
                            >
                              <Icon name="trash" className="h-3 w-3" />
                            </button>
                          ) : null}
                        </div>
                      </li>
                    ))}
                </ul>
              )}
            </section>

            {/* Custom CLI Agents */}
            <section
              data-testid="custom-agents-section"
              className="space-y-2 border-t pt-3.5"
              style={{ borderColor: "var(--fd-border)" }}
            >
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Add custom CLI agent</div>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!cliLabel.trim() || !cliBinary.trim()) return;
                  void saveCustomAgent(cliLabel.trim(), cliBinary.trim()).then((res) => {
                    if (res.ok) {
                      setCliLabel("");
                      setCliBinary("");
                      setCliMsg("Added — available in target selector.");
                      void discoverAgents().then(setAdapters);
                    } else {
                      setCliMsg(res.error);
                    }
                  });
                }}
                className="space-y-1.5"
              >
                <div className="grid grid-cols-2 gap-1.5">
                  <input
                    aria-label="Agent label"
                    placeholder="Name (e.g. Goose)"
                    value={cliLabel}
                    onChange={(e) => setCliLabel(e.target.value)}
                  />
                  <input
                    aria-label="Agent binary"
                    placeholder="binary on PATH"
                    value={cliBinary}
                    onChange={(e) => setCliBinary(e.target.value)}
                    className="font-mono"
                  />
                </div>
                <button
                  type="submit"
                  disabled={!cliLabel.trim() || !cliBinary.trim()}
                  className="fd-pill w-full justify-center py-1.5"
                >
                  Add CLI agent
                </button>
                {cliMsg ? <div className={cn("text-[11px]", mutedCls)}>{cliMsg}</div> : null}
              </form>
            </section>

            {/* Custom Session / Log Sources */}
            <section className="space-y-2 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Custom chat / log folders</div>
              {customSources.length > 0 ? (
                <ul className="space-y-1">
                  {customSources.map((src) => (
                    <li
                      key={src.id}
                      className="flex items-center justify-between gap-2 rounded-lg px-2 py-1.5"
                      style={{ background: "var(--fd-surface)" }}
                    >
                      <div className="min-w-0">
                        <div className="truncate text-[12px] font-medium">
                          {src.name}
                          {src.cliTarget ? (
                            <span className="fd-tag-pill ml-1.5">{src.cliTarget}</span>
                          ) : null}
                        </div>
                        <div className={cn("truncate font-mono text-[10.5px]", mutedCls)}>
                          {src.folderPath}
                        </div>
                      </div>
                      <button
                        type="button"
                        aria-label={`Remove source ${src.name}`}
                        onClick={() =>
                          onSaveCustomSources(customSources.filter((item) => item.id !== src.id))
                        }
                        className="fd-icon-btn h-6 w-6 hover:text-[#ff6b7a]"
                      >
                        <Icon name="trash" className="h-3 w-3" />
                      </button>
                    </li>
                  ))}
                </ul>
              ) : null}
              <form onSubmit={handleAddSource} className="space-y-1.5">
                <input
                  aria-label="Source name"
                  value={srcName}
                  onChange={(e) => setSrcName(e.target.value)}
                  placeholder="Tool name (e.g. Aider, Roo Code)"
                  className="w-full"
                />
                <input
                  aria-label="Source folder"
                  value={srcFolder}
                  onChange={(e) => setSrcFolder(e.target.value)}
                  placeholder="Session/log folder path"
                  className="w-full font-mono"
                />
                <div className="flex gap-1.5">
                  <input
                    aria-label="Default project path"
                    value={srcProject}
                    onChange={(e) => setSrcProject(e.target.value)}
                    placeholder="Optional project path"
                    className="min-w-0 flex-1 font-mono"
                  />
                  <select
                    aria-label="Resume CLI"
                    value={srcCli}
                    onChange={(e) => setSrcCli(e.target.value)}
                  >
                    <option value="">View only</option>
                    <option value="codex">codex</option>
                    <option value="claude">claude</option>
                    <option value="gemini">gemini</option>
                    <option value="opencode">opencode</option>
                    <option value="cursor-agent">cursor-agent</option>
                    <option value="copilot">copilot</option>
                  </select>
                </div>
                <button
                  type="submit"
                  disabled={!srcName.trim() || !srcFolder.trim()}
                  className="fd-pill w-full justify-center py-1.5"
                >
                  Add source
                </button>
              </form>
            </section>

            {/* Process Watches (merged from Connections) */}
            <section className="space-y-2 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Watched desktop apps</div>
              {tools.custom.length > 0 ? (
                <ul className="space-y-1">
                  {tools.custom.map((w) => (
                    <li
                      key={w}
                      className="flex items-center justify-between gap-2 rounded-lg px-2 py-1"
                      style={{ background: "var(--fd-surface)" }}
                    >
                      <span className="truncate text-[12px] font-medium">{w}</span>
                      <div className="flex items-center gap-1">
                        {tools.inventory.running.includes(w) ? (
                          <button
                            type="button"
                            onClick={() => void focusAppWindow(w)}
                            className="fd-pill py-0.5 text-[10.5px]"
                          >
                            Focus
                          </button>
                        ) : null}
                        <button
                          type="button"
                          onClick={() => tools.save(tools.custom.filter((x) => x !== w))}
                          className={cn("text-[11px] hover:text-[#ff6b7a]", mutedCls)}
                        >
                          Remove
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
              ) : null}
              <form onSubmit={handleAddWatch} className="flex gap-1.5">
                <input
                  aria-label="Watched process name"
                  placeholder="Process name, e.g. MyEditor.exe"
                  value={watchName}
                  onChange={(e) => setWatchName(e.target.value)}
                  className="min-w-0 flex-1"
                />
                <button type="submit" disabled={!watchName.trim()} className="fd-pill shrink-0">
                  Add app
                </button>
              </form>
              {watchMsg ? <div className={cn("text-[11px]", mutedCls)}>{watchMsg}</div> : null}
            </section>
          </>
        ) : (
          <>
            {/* Notifications & Hotkey */}
            <section className="space-y-2.5">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Alerts &amp; shortcut</div>
              {mode === "rail" ? (
                <label className="between cursor-pointer">
                  <span>Global summon (Ctrl / ⌘ + Shift + Space)</span>
                  <span className="fd-switch">
                    <input
                      type="checkbox"
                      checked={shortcut}
                      onChange={(e) => onChangeShortcut(e.target.checked)}
                    />
                    <span className="fd-switch-thumb" />
                  </span>
                </label>
              ) : null}
              <label className="between cursor-pointer">
                <span>Attention sound</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    checked={sound}
                    onChange={(e) => onChangeSound(e.target.checked)}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
              <button
                type="button"
                className="fd-pill py-0.5 text-[11px]"
                onClick={() => void attentionSound(false, true)}
              >
                Preview sound
              </button>
              <label className="between cursor-pointer">
                <span>Desktop notifications</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    checked={notifications}
                    onChange={(e) => onChangeNotifications(e.target.checked)}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
              <label className="between cursor-pointer">
                <span>Auto-open rail on agent questions</span>
                <span className="fd-switch">
                  <input
                    type="checkbox"
                    data-testid="toggle-auto-expand"
                    checked={prefs.autoExpandOnQuestion}
                    onChange={onToggleAutoExpand}
                  />
                  <span className="fd-switch-thumb" />
                </span>
              </label>
            </section>

            {/* Remote Escalation Bridge */}
            <section
              data-testid="escalation-section"
              className="space-y-2 border-t pt-3.5"
              style={{ borderColor: "var(--fd-border)" }}
            >
              <div className="flex items-center justify-between">
                <span className={cn("text-[11.5px] font-medium", mutedCls)}>Remote escalation</span>
                <span className="fd-tag-pill">{hasRemoteEscalation ? "Active" : "Pro"}</span>
              </div>
              <div
                className="space-y-2 rounded-xl border p-3"
                style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
              >
                <label className="between cursor-pointer">
                  <span>Forward alerts to webhook</span>
                  <span className="fd-switch">
                    <input
                      type="checkbox"
                      checked={escalation.enabled}
                      onChange={(e) => setEscalation({ ...escalation, enabled: e.target.checked })}
                    />
                    <span className="fd-switch-thumb" />
                  </span>
                </label>
                <select
                  aria-label="Escalation provider"
                  value={escalation.provider}
                  onChange={(e) =>
                    setEscalation({
                      ...escalation,
                      provider: e.target.value as EscalationConfig["provider"],
                    })
                  }
                  className="w-full"
                >
                  <option value="slack">Slack Webhook</option>
                  <option value="discord">Discord Webhook</option>
                  <option value="webhook">Custom HTTPS Webhook</option>
                </select>
                <input
                  aria-label="Webhook URL"
                  placeholder="https://hooks.slack.com/services/…"
                  value={escalation.webhookUrl}
                  onChange={(e) => setEscalation({ ...escalation, webhookUrl: e.target.value })}
                  className="w-full font-mono"
                />
                <div className="flex flex-wrap gap-3 text-[11.5px]">
                  <label className="flex items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={escalation.notifyApprovals}
                      onChange={(e) =>
                        setEscalation({ ...escalation, notifyApprovals: e.target.checked })
                      }
                    />
                    <span>Approvals</span>
                  </label>
                  <label className="flex items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={escalation.notifyQuestions}
                      onChange={(e) =>
                        setEscalation({ ...escalation, notifyQuestions: e.target.checked })
                      }
                    />
                    <span>Questions</span>
                  </label>
                  <label className="flex items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={escalation.notifyFailures}
                      onChange={(e) =>
                        setEscalation({ ...escalation, notifyFailures: e.target.checked })
                      }
                    />
                    <span>Failures</span>
                  </label>
                </div>
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      void (async () => {
                        const res = await saveEscalationConfig(escalation);
                        setEscalationMsg(res.ok ? "Saved" : res.error);
                        if (res.ok) setEscalation(res.config);
                      })();
                    }}
                    className="primary flex-1"
                  >
                    Save
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void (async () => {
                        const res = await sendRemoteEscalation(
                          "question",
                          "FormaDeck test alert",
                          "Remote escalation bridge is connected.",
                          "",
                        );
                        setEscalationMsg(res.ok ? "Test sent" : res.error);
                      })();
                    }}
                    className="fd-pill px-3"
                  >
                    Test
                  </button>
                </div>
                {escalationMsg ? <div className={cn("text-[11px]", mutedCls)}>{escalationMsg}</div> : null}
              </div>
            </section>

            {/* Plan & Billing */}
            <section
              data-testid="billing-section"
              className="space-y-2 border-t pt-3.5"
              style={{ borderColor: "var(--fd-border)" }}
            >
              <div className="flex items-center justify-between">
                <span className={cn("text-[11.5px] font-medium", mutedCls)}>Plan &amp; billing</span>
                <span className="fd-tag-pill">{entitlement.tier}</span>
              </div>
              <div
                className="space-y-2.5 rounded-xl border p-3"
                style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
              >
                <div className={cn("text-[11.5px] leading-snug", mutedCls)}>
                  {entitlement.tier === "free"
                    ? "Open-Source Core active (MPL-2.0). Upgrade for rule sync, remote webhooks, and Team CSV compliance exports."
                    : `${entitlement.email || "Licensed"} · ${entitlement.seats} seat(s)`}
                </div>
                <div className="flex flex-wrap gap-1">
                  {entitlement.features.map((feat) => (
                    <span key={feat} className="fd-tag-pill">
                      {feat.replace(/_/g, " ")}
                    </span>
                  ))}
                </div>
                <div className="grid grid-cols-2 gap-1.5">
                  <button
                    type="button"
                    onClick={() => void openExternalUrlNative(`${entitlement.billingUrl}/checkout?tier=pro`)}
                    className="fd-pill justify-center py-1.5"
                  >
                    Upgrade Pro
                  </button>
                  <button
                    type="button"
                    onClick={() => void openExternalUrlNative(`${entitlement.billingUrl}/checkout?tier=team`)}
                    className="fd-pill justify-center py-1.5"
                  >
                    Upgrade Team
                  </button>
                </div>
                <div className="flex gap-1.5">
                  <input
                    aria-label="License key"
                    placeholder="fdlic_v1.…"
                    value={licenseInput}
                    onChange={(e) => setLicenseInput(e.target.value)}
                    className="min-w-0 flex-1 font-mono"
                  />
                  <button
                    type="button"
                    disabled={!licenseInput.trim()}
                    onClick={() => {
                      void (async () => {
                        const res = await activateLicense(licenseInput.trim());
                        if (res.ok) {
                          setEntitlement(res.state);
                          setLicenseInput("");
                          setLicenseMsg(`Activated ${res.state.tier.toUpperCase()}`);
                        } else {
                          setLicenseMsg(res.error);
                        }
                      })();
                    }}
                    className="primary shrink-0"
                  >
                    Activate
                  </button>
                </div>
                {entitlement.tier !== "free" ? (
                  <button
                    type="button"
                    onClick={() =>
                      void clearLicense().then((s) => {
                        setEntitlement(s);
                        setLicenseMsg("Reverted to Free");
                      })
                    }
                    className={cn("text-[11px] hover:underline", mutedCls)}
                  >
                    Remove license
                  </button>
                ) : null}
                {licenseMsg ? <div className={cn("text-[11px]", mutedCls)}>{licenseMsg}</div> : null}
              </div>
            </section>

            <div className="border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
              <button
                type="button"
                onClick={() => void quitAppNative()}
                className="danger w-full gap-1.5 py-2"
              >
                <Icon name="power" className="h-3.5 w-3.5" />
                <span>Quit FormaDeck</span>
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
