import { useState, type FormEvent } from "react";
import { attentionSound } from "../../lib/control";
import { quitAppNative, type CustomSessionSource } from "../../lib/daemon";
import { cn } from "../../lib/format";
import type {
  EdgeRailConfig,
  RailHandleStyle,
  RailPreferences,
  RailSide,
  RailTabId,
  RailTheme,
  RailTrigger,
} from "../../lib/types";
import { Icon, type IconName } from "../icons";
import type { RailThemeClasses } from "./types";

const TAB_META: Array<{ id: RailTabId; label: string; icon: IconName }> = [
  { id: "tasks", label: "Inbox", icon: "terminal" },
  { id: "chats", label: "Agents", icon: "chat" },
  { id: "deploy", label: "Activity", icon: "cloud" },
  { id: "projects", label: "Workspace", icon: "folder" },
];

interface SettingsPanelProps {
  mode: "rail" | "popout";
  theme: RailThemeClasses;
  prefs: RailPreferences;
  onPatchConfig: (patch: Partial<EdgeRailConfig>) => void;
  onToggleTab: (id: RailTabId) => void;
  onToggleChatbox: () => void;
  onOpenTools: () => void;
  onBack: () => void;
  shortcut: boolean;
  onChangeShortcut: (enabled: boolean) => void;
  sound: boolean;
  onChangeSound: (enabled: boolean) => void;
  notifications: boolean;
  onChangeNotifications: (enabled: boolean) => void;
  customSources: CustomSessionSource[];
  onSaveCustomSources: (next: CustomSessionSource[]) => void;
}

export function SettingsPanel({
  mode,
  theme,
  prefs,
  onPatchConfig,
  onToggleTab,
  onToggleChatbox,
  onOpenTools,
  onBack,
  shortcut,
  onChangeShortcut,
  sound,
  onChangeSound,
  notifications,
  onChangeNotifications,
  customSources,
  onSaveCustomSources,
}: SettingsPanelProps) {
  const { config, visibleTabs, showChatbox } = prefs;
  const { borderCls, divideCls, mutedCls, subtleBg, hoverBg, accentText } = theme;
  const [srcName, setSrcName] = useState("");
  const [srcFolder, setSrcFolder] = useState("");
  const [srcProject, setSrcProject] = useState("");
  const [srcCli, setSrcCli] = useState("");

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

  return (
    <div className="flex-1 space-y-4 overflow-y-auto px-3.5 py-3 text-[13px]">
      <div className="flex items-center justify-between">
        <span className="font-semibold tracking-tight">Settings</span>
        <button
          type="button"
          onClick={onBack}
          className={cn("text-[12px] underline-offset-2 hover:underline", mutedCls)}
        >
          Back
        </button>
      </div>

      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Trigger Style
        </div>
        <div className="grid grid-cols-2 gap-1.5">
          {(["hover", "click"] as RailTrigger[]).map((t) => (
            <button
              key={t}
              type="button"
              aria-pressed={config.trigger === t}
              data-testid={`trigger-${t}`}
              onClick={() => onPatchConfig({ trigger: t })}
              className={cn(
                "rounded-md border px-2.5 py-1.5 text-left transition-colors",
                config.trigger === t
                  ? cn("border-current", accentText, subtleBg)
                  : cn(borderCls, hoverBg),
              )}
            >
              {t === "hover" ? "Hover on edge" : "Click to open"}
            </button>
          ))}
        </div>
      </section>

      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Screen Edge
        </div>
        <div className="grid grid-cols-2 gap-1.5">
          {(["left", "right"] as RailSide[]).map((s) => (
            <button
              key={s}
              type="button"
              aria-pressed={config.side === s}
              data-testid={`side-${s}`}
              onClick={() => onPatchConfig({ side: s })}
              className={cn(
                "rounded-md border px-2.5 py-1.5 text-left capitalize transition-colors",
                config.side === s
                  ? cn("border-current", accentText, subtleBg)
                  : cn(borderCls, hoverBg),
              )}
            >
              {s} edge
            </button>
          ))}
        </div>
      </section>

      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Handle Style
        </div>
        <div className="grid grid-cols-2 gap-1.5">
          {(["minimal", "strip"] as RailHandleStyle[]).map((h) => (
            <button
              key={h}
              type="button"
              aria-pressed={config.handleStyle === h}
              onClick={() => onPatchConfig({ handleStyle: h })}
              className={cn(
                "rounded-md border px-2.5 py-1.5 text-left transition-colors",
                config.handleStyle === h
                  ? cn("border-current", accentText, subtleBg)
                  : cn(borderCls, hoverBg),
              )}
            >
              {h === "minimal" ? "Minimal line" : "Icon strip"}
            </button>
          ))}
        </div>
      </section>

      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Appearance
        </div>
        <div className="grid grid-cols-3 gap-1.5">
          {(["obsidian", "glass", "paper"] as RailTheme[]).map((th) => (
            <button
              key={th}
              type="button"
              aria-pressed={config.theme === th}
              onClick={() => onPatchConfig({ theme: th })}
              className={cn(
                "rounded-md border px-2 py-1.5 capitalize transition-colors",
                config.theme === th
                  ? cn("border-current", accentText, subtleBg)
                  : cn(borderCls, hoverBg),
              )}
            >
              {th}
            </button>
          ))}
        </div>
      </section>

      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Visible Tabs &amp; Modules
        </div>
        <div className={cn("divide-y rounded-md border", borderCls, divideCls)}>
          {TAB_META.map((tab) => (
            <label
              key={tab.id}
              className="flex cursor-pointer items-center justify-between px-2.5 py-1.5"
            >
              <span className="flex items-center gap-2">
                <Icon name={tab.icon} className={cn("h-3 w-3", mutedCls)} />
                <span>{tab.label}</span>
              </span>
              <input
                type="checkbox"
                checked={visibleTabs[tab.id]}
                data-testid={`toggle-tab-${tab.id}`}
                onChange={() => onToggleTab(tab.id)}
              />
            </label>
          ))}
          <label className="flex cursor-pointer items-center justify-between px-2.5 py-1.5">
            <span className="flex items-center gap-2">
              <Icon name="send" className={cn("h-3 w-3", mutedCls)} />
              <span>Bottom Chatbox</span>
            </span>
            <input type="checkbox" checked={showChatbox} onChange={onToggleChatbox} />
          </label>
        </div>
      </section>

      <section className="space-y-1">
        <div className="flex items-center justify-between text-[12px]">
          <span className={mutedCls}>Width</span>
          <span className="font-mono">{config.width}px</span>
        </div>
        <input
          type="range"
          min={320}
          max={480}
          step={10}
          value={config.width}
          onChange={(e) => onPatchConfig({ width: Number(e.target.value) })}
          className="h-1.5 w-full cursor-pointer"
        />
      </section>

      {/* Adaptive custom tool / agent chat sources */}
      <section className="space-y-2">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Custom Tool / Chat Sources
        </div>
        <p className={cn("text-[11.5px] leading-snug", mutedCls)}>
          Built-in sync covers Antigravity, Codex, Claude Code, OpenCode, Gemini CLI, Cursor, VS
          Code, Windsurf, Freebuff &amp; DeepAI Code. Add any other tool&apos;s log or session
          folder below.
        </p>
        {customSources.length > 0 ? (
          <ul className={cn("divide-y rounded-md border", borderCls, divideCls)}>
            {customSources.map((src) => (
              <li key={src.id} className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                <div className="min-w-0">
                  <div className="truncate text-[12px] font-medium">
                    {src.name}
                    {src.cliTarget ? (
                      <span className={cn("ml-1.5 font-mono text-[10.5px]", accentText)}>
                        {src.cliTarget}
                      </span>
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
                  className={cn("shrink-0 rounded p-0.5 hover:text-[#ff6b6b]", mutedCls)}
                >
                  <Icon name="trash" className="h-3 w-3" />
                </button>
              </li>
            ))}
          </ul>
        ) : null}
        <form onSubmit={handleAddSource} className={cn("space-y-1.5 rounded-md border p-2", borderCls, subtleBg)}>
          <input
            aria-label="Source name"
            value={srcName}
            onChange={(e) => setSrcName(e.target.value)}
            placeholder="Tool name (e.g. Aider, Roo Code)"
            className={cn("w-full rounded border bg-transparent px-2 py-1 text-[12px]", borderCls)}
          />
          <input
            aria-label="Source folder"
            value={srcFolder}
            onChange={(e) => setSrcFolder(e.target.value)}
            placeholder="Session/log folder path"
            className={cn("w-full rounded border bg-transparent px-2 py-1 font-mono text-[11.5px]", borderCls)}
          />
          <div className="flex gap-1.5">
            <input
              aria-label="Default project path"
              value={srcProject}
              onChange={(e) => setSrcProject(e.target.value)}
              placeholder="Optional project path"
              className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 font-mono text-[11px]", borderCls)}
            />
            <select
              aria-label="Resume CLI"
              value={srcCli}
              onChange={(e) => setSrcCli(e.target.value)}
              className={cn("rounded border bg-transparent px-1.5 py-1 text-[11px]", borderCls)}
            >
              <option value="" className="bg-[#12151c] text-white">View only</option>
              <option value="codex" className="bg-[#12151c] text-white">codex</option>
              <option value="claude" className="bg-[#12151c] text-white">claude</option>
              <option value="gemini" className="bg-[#12151c] text-white">gemini</option>
              <option value="opencode" className="bg-[#12151c] text-white">opencode</option>
              <option value="cursor-agent" className="bg-[#12151c] text-white">cursor-agent</option>
              <option value="copilot" className="bg-[#12151c] text-white">copilot</option>
            </select>
          </div>
          <button
            type="submit"
            disabled={!srcName.trim() || !srcFolder.trim()}
            className={cn("w-full rounded border py-1 text-[12px] font-medium disabled:opacity-40", borderCls, hoverBg)}
          >
            Add source
          </button>
        </form>
      </section>

      {/* Edge Signal Guide */}
      <section className="space-y-1.5">
        <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Edge Signal Guide
        </div>
        <div className={cn("grid grid-cols-2 gap-1.5 rounded-md border p-2 text-[11.5px]", borderCls, subtleBg)}>
          <div className="flex items-center gap-1.5">
            <span className="inline-block h-2.5 w-2.5 shrink-0 bg-[#ff6b7a]" style={{ clipPath: "polygon(50% 0,100% 100%,0 100%)" }} />
            <span>Failed · Fix</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="inline-block h-2 w-2 shrink-0 rotate-45 rounded-[1px] bg-[#fbbf24]" />
            <span>Approval · Decide</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="inline-flex h-3 w-3 shrink-0 items-center justify-center rounded-[3px] bg-[#38bdf8] text-[9px] font-bold leading-none text-[#0b0d11]">?</span>
            <span>Question · Reply</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="inline-block h-2.5 w-2.5 shrink-0 bg-[#34d399]" style={{ clipPath: "polygon(15% 0,100% 50%,15% 100%)" }} />
            <span>Handoff · Launch</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="inline-block h-2.5 w-2.5 shrink-0 rounded-full border-2 border-[#a78bfa] border-t-transparent" />
            <span>Running · Active</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="inline-block h-2 w-2 shrink-0 rounded-full bg-[#8d93a8]" />
            <span>Idle · All clear</span>
          </div>
        </div>
      </section>

      <button className="link-action" onClick={onOpenTools}>
        Manage connections →
      </button>
      {mode === "rail" ? (
        <label className="between">
          Summon with Ctrl / ⌘ + Shift + Space
          <input
            type="checkbox"
            checked={shortcut}
            onChange={(e) => onChangeShortcut(e.target.checked)}
          />
        </label>
      ) : null}
      <label className="between">
        Play attention sound
        <input
          type="checkbox"
          checked={sound}
          onChange={(e) => onChangeSound(e.target.checked)}
        />
      </label>
      <button className="link-action" onClick={() => void attentionSound(false, true)}>
        Preview sound
      </button>
      <label className="between">
        Desktop notifications
        <input
          type="checkbox"
          checked={notifications}
          onChange={(e) => onChangeNotifications(e.target.checked)}
        />
      </label>

      <div className={cn("border-t pt-3", borderCls)}>
        <button
          type="button"
          onClick={() => void quitAppNative()}
          className={cn(
            "flex w-full items-center justify-center gap-1.5 rounded-md border px-2.5 py-1.5 text-[13px] text-[#ff6b6b] transition-colors",
            borderCls,
            hoverBg,
          )}
        >
          <Icon name="power" className="h-3 w-3" />
          <span>Quit FormaDeck</span>
        </button>
      </div>
    </div>
  );
}
