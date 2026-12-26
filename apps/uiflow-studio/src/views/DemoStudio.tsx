import { useEffect, useRef, useState, type DragEvent, type ReactNode } from "react";
import { Companion } from "../components/Companion";
import { Icon } from "../components/icons";
import { Badge, Button, Eyebrow, IconButton, Panel, ViewHeader } from "../components/ui";
import { cn, formatClock } from "../lib/format";
import { AVATAR_STATES } from "../lib/types";
import type { AvatarState, ChatErgonomics, DockRegion, DockZone, EditorErgonomics, TerminalErgonomics } from "../lib/types";
import { useStudio } from "../state/StudioContext";

type EditorFile = "tokens.ts" | "SKILL.md" | "workflow.v1.json";

const TONE_DOT: Record<string, string> = {
  neutral: "bg-muted",
  accent: "bg-accent",
  ok: "bg-ok",
  warn: "bg-warn",
  danger: "bg-danger",
  info: "bg-info",
  muted: "bg-faint",
};

function canDock(region: DockRegion, zone: DockZone): boolean {
  if (region === "panel") return zone === "bottom" || zone === "right";
  return zone === "left" || zone === "right";
}

function nextZone(layout: { activityBar: string; sidebar: string; panel: string }, region: DockRegion): DockZone {
  if (region === "panel") return layout.panel === "right" ? "bottom" : "right";
  const current = region === "activityBar" ? layout.activityBar : layout.sidebar;
  return current === "left" ? "right" : "left";
}

function moveLabel(layout: { activityBar: string; sidebar: string; panel: string }, region: DockRegion): string {
  const zone = nextZone(layout, region);
  const names: Record<DockRegion, string> = { activityBar: "activity bar", sidebar: "sidebar", panel: "panel" };
  return `Dock ${names[region]} ${zone}`;
}

/* ------------------------------ Code view ------------------------------ */

function highlightLine(line: string, kind: "code" | "md" | "json"): ReactNode {
  if (kind === "md") {
    if (line.startsWith("#")) return <span className="font-semibold text-accent-soft">{line}</span>;
    if (line.startsWith("<!--")) return <span className="italic text-faint">{line}</span>;
    if (line.startsWith("---")) return <span className="text-faint">{line}</span>;
    if (line.startsWith("name:") || line.startsWith("description:")) {
      const [head, ...tail] = line.split(":");
      return (
        <>
          <span className="text-accent">{head}</span>
          <span className="text-muted">:{tail.join(":")}</span>
        </>
      );
    }
    if (/^\s*(\d+\.|-)\s/.test(line)) return <span className="text-fg/90">{line}</span>;
    return <span className="text-muted">{line}</span>;
  }
  const parts = line
    .split(/(\/\/.*$|"(?:[^"\\]|\\.)*"|\b(?:import|from|export|const|interface|type|as|return|true|false|null|string|number|boolean|async|await)\b|\b\d+(?:\.\d+)?\b)/g)
    .filter((part) => part !== "");
  return parts.map((part, index) => {
    if (part.startsWith("//")) return <span key={index} className="italic text-faint">{part}</span>;
    if (part.startsWith('"')) {
      if (kind === "json" && part.endsWith('":')) return <span key={index} className="text-accent-soft">{part}</span>;
      return <span key={index} className="text-mint">{part}</span>;
    }
    if (/^(import|from|export|const|interface|type|as|return|true|false|null|string|number|boolean|async|await)$/.test(part)) {
      return <span key={index} className="text-accent">{part}</span>;
    }
    if (/^\d+(\.\d+)?$/.test(part)) return <span key={index} className="text-warn">{part}</span>;
    if (kind === "json") return <span key={index} className="text-muted">{part}</span>;
    return <span key={index} className="text-fg/90">{part}</span>;
  });
}

function editorFiles(slug: string, description: string, body: string): Record<EditorFile, { kind: "code" | "md" | "json"; lines: string[] }> {
  return {
    "tokens.ts": {
      kind: "code",
      lines: [
        "// FormaDeck L1_THEME · Obsidian Slate",
        "import type { ThemeManifest } from \"@uiflow/core\";",
        "",
        "export const tokens = {",
        "  background: \"#0b0f14\",",
        "  surface: \"#121821\",",
        "  surfaceElevated: \"#1a222e\",",
        "  foreground: \"#e6edf3\",",
        "  mutedForeground: \"#8b949e\",",
        "  border: \"#263041\",",
        "  accent: \"#58a6ff\",",
        "  success: \"#3fb950\",",
        "  warning: \"#d29922\",",
        "  danger: \"#f85149\",",
        "} as const;",
        "",
        "export const manifest: Pick<ThemeManifest, \"id\" | \"capability_tier\"> = {",
        "  id: \"obsidian-slate\",",
        "  capability_tier: \"L1_THEME\",",
        "};",
      ],
    },
    "SKILL.md": {
      kind: "md",
      lines: [
        "---",
        `name: ${slug}`,
        `description: ${description || "No description"}`,
        "---",
        "<!-- uiflow:managed sha256=preview -->",
        ...body.split("\n").slice(0, 16),
      ],
    },
    "workflow.v1.json": {
      kind: "json",
      lines: [
        "{",
        "  \"$schema\": \"https://formadeck.dev/schemas/workflow.v1.json\",",
        "  \"schema_version\": \"1.0.0\",",
        "  \"id\": \"focus-build-loop\",",
        "  \"capability_tier\": \"L3_SHIM\",",
        "  \"modes\": [",
        "    { \"id\": \"deep-work\", \"theme_id\": \"obsidian-slate\" }",
        "  ],",
        "  \"rules\": [",
        "    {",
        "      \"id\": \"on-build-error\",",
        "      \"on\": { \"event_kind\": \"build.failed\", \"severity_min\": \"error\" },",
        "      \"do\": [",
        "        { \"type\": \"set_avatar_state\", \"state\": \"error\" }",
        "      ],",
        "      \"cooldown_ms\": 2000,",
        "      \"requires_tier\": \"L2_WORKFLOW\"",
        "    }",
        "  ],",
        "  \"shims\": [",
        "    { \"id\": \"run-tests\", \"command\": \"cargo\", \"opt_in_required\": true }",
        "  ]",
        "}",
      ],
    },
  };
}

/* ------------------------------ Regions -------------------------------- */

interface RegionDragProps {
  dragging: DockRegion | null;
  onDragStart: (event: DragEvent, region: DockRegion) => void;
  onDragEnd: () => void;
}

function ActivityBar({
  side,
  activeIcon,
  onIcon,
  control,
  onHide,
  drag,
}: {
  side: "left" | "right";
  activeIcon: string;
  onIcon: (icon: string) => void;
  control: { label: string; onClick: () => void };
  onHide: () => void;
  drag: RegionDragProps;
}) {
  const icons: Array<{ id: string; icon: "file" | "search" | "branch" | "cube" | "shield"; label: string }> = [
    { id: "explorer", icon: "file", label: "Explorer" },
    { id: "search", icon: "search", label: "Search" },
    { id: "source", icon: "branch", label: "Source control" },
    { id: "avatars", icon: "cube", label: "Avatar Model Hub" },
    { id: "safety", icon: "shield", label: "Safety & audit" },
  ];
  return (
    <div
      className={cn(
        "flex w-12 shrink-0 flex-col items-center gap-1 bg-ink-900/80 py-2",
        side === "left" ? "border-r border-line-soft" : "border-l border-line-soft",
      )}
      data-testid="activity-bar"
      data-side={side}
    >
      <span
        draggable
        onDragStart={(event) => drag.onDragStart(event, "activityBar")}
        onDragEnd={drag.onDragEnd}
        title="Drag activity bar to move"
        className="mb-2 flex h-7 w-7 cursor-grab items-center justify-center rounded-md bg-accent/15 text-accent-soft active:cursor-grabbing"
      >
        <Icon name="grip" className="h-3.5 w-3.5" />
      </span>
      {icons.map((item) => (
        <button
          key={item.id}
          type="button"
          aria-label={item.label}
          aria-pressed={activeIcon === item.id}
          title={item.label}
          onClick={() => onIcon(item.id)}
          className={cn(
            "relative flex h-8 w-8 items-center justify-center rounded-md transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent",
            activeIcon === item.id ? "bg-ink-750 text-fg" : "text-faint hover:bg-ink-800 hover:text-muted",
          )}
        >
          {activeIcon === item.id ? <span className="absolute -left-2 h-4 w-0.5 rounded-full bg-accent" /> : null}
          <Icon name={item.icon} className="h-4 w-4" />
        </button>
      ))}
      <div className="mt-auto flex flex-col items-center gap-1">
        <IconButton icon="move" label={control.label} onClick={control.onClick} className="h-7 w-7 px-0" />
        <IconButton icon="x" label="Hide activity bar" onClick={onHide} className="h-7 w-7 px-0" />
      </div>
    </div>
  );
}

function Sidebar({
  side,
  state,
  control,
  onHide,
  drag,
  onMode,
}: {
  side: "left" | "right";
  state: AvatarState;
  control: { label: string; onClick: () => void };
  onHide: () => void;
  drag: RegionDragProps;
  onMode: (next: AvatarState) => void;
}) {
  const { state: studio } = useStudio();
  const companion = studio.hub.models.find((model) => model.id === studio.hub.companionId);
  const tree: Array<{ label: string; depth: number; folder?: boolean; open?: boolean; badge?: string }> = [
    { label: "apps/uiflow-studio", depth: 0, folder: true, open: true },
    { label: "src", depth: 1, folder: true, open: true },
    { label: "views", depth: 2, folder: true, open: true },
    { label: "DemoStudio.tsx", depth: 3, badge: "M" },
    { label: "AvatarHub.tsx", depth: 3 },
    { label: "Workbench.tsx", depth: 3 },
    { label: "MissionControl.tsx", depth: 3 },
    { label: "SafetyAudit.tsx", depth: 3 },
    { label: "components", depth: 2, folder: true, open: false },
    { label: "src-tauri", depth: 1, folder: true, open: true },
    { label: "daemon.rs", depth: 2, badge: "M" },
    { label: "lib.rs", depth: 2 },
    { label: "index.html", depth: 1 },
  ];
  const modes: Array<{ label: string; state: AvatarState; hint: string }> = [
    { label: "Deep Work", state: "working", hint: "Build + test loop" },
    { label: "Review", state: "thinking", hint: "Read and reason" },
    { label: "Ship", state: "success", hint: "Clean build, approve" },
  ];
  return (
    <aside
      className={cn(
        "flex w-52 shrink-0 flex-col bg-ink-900/55",
        side === "left" ? "border-r border-line-soft" : "border-l border-line-soft",
      )}
      data-testid="sidebar"
      data-side={side}
    >
      <div className="flex items-center justify-between border-b border-line-soft px-2.5 py-2">
        <div className="flex items-center gap-1.5">
          <span
            draggable
            onDragStart={(event) => drag.onDragStart(event, "sidebar")}
            onDragEnd={drag.onDragEnd}
            title="Drag sidebar to move"
            className="cursor-grab text-faint hover:text-muted active:cursor-grabbing"
          >
            <Icon name="grip" className="h-3.5 w-3.5" />
          </span>
          <Eyebrow>Explorer</Eyebrow>
        </div>
        <div className="flex items-center gap-0.5">
          <IconButton icon="move" label={control.label} onClick={control.onClick} className="h-6 w-6 px-0" />
          <IconButton icon="x" label="Hide sidebar" onClick={onHide} className="h-6 w-6 px-0" />
        </div>
      </div>
      <div className="flex-1 overflow-y-auto py-2 text-[11px]">
        <div className="px-3 pb-1 text-[10px] font-semibold uppercase tracking-wider text-faint">FormaDeck-Studio</div>
        <ul className="space-y-0.5">
          {tree.map((node, index) => (
            <li
              key={`${node.label}-${index}`}
              className={cn(
                "flex items-center justify-between gap-1 px-2.5 py-[3px]",
                index === 3 ? "bg-accent/10 text-fg" : "text-muted",
              )}
              style={{ paddingLeft: 10 + node.depth * 12 }}
            >
              <span className="flex min-w-0 items-center gap-1.5">
                {node.folder ? (
                  <Icon name={node.open ? "chevronDown" : "chevronRight"} className="h-3 w-3 shrink-0 text-faint" />
                ) : (
                  <Icon name="file" className="h-3 w-3 shrink-0 text-faint" />
                )}
                <span className="truncate font-mono">{node.label}</span>
              </span>
              {node.badge ? <span className="font-mono text-[10px] text-warn">{node.badge}</span> : null}
            </li>
          ))}
        </ul>

        <div className="mt-3 border-t border-line-soft px-3 pt-2.5">
          <Eyebrow>Modes</Eyebrow>
          <div className="mt-1.5 space-y-1">
            {modes.map((mode) => {
              const active = state === mode.state;
              return (
                <button
                  key={mode.label}
                  type="button"
                  onClick={() => onMode(mode.state)}
                  aria-pressed={active}
                  className={cn(
                    "flex w-full items-center justify-between rounded-md border px-2 py-1.5 text-left transition-colors focus-visible:outline-2 focus-visible:outline-accent",
                    active
                      ? "border-accent/40 bg-accent/10 text-fg"
                      : "border-transparent text-muted hover:border-line hover:bg-ink-800",
                  )}
                >
                  <span>
                    <span className="block text-[11px] font-medium">{mode.label}</span>
                    <span className="block text-[10px] text-faint">{mode.hint}</span>
                  </span>
                  {active ? <Icon name="check" className="h-3 w-3 text-accent-soft" /> : null}
                </button>
              );
            })}
          </div>
        </div>

        <div className="mt-3 border-t border-line-soft px-3 pt-2.5">
          <Eyebrow>Companion</Eyebrow>
          <div className="mt-1.5 rounded-md border border-line-soft bg-ink-900/80 px-2 py-2">
            <div className="truncate text-[11px] font-medium text-fg">{companion?.name ?? "No avatar selected"}</div>
            <div className="mt-1 flex items-center gap-1.5">
              <Badge tone="accent" mono>{companion?.format ?? "none"}</Badge>
              <span className="text-[10px] text-faint">{companion?.license}</span>
            </div>
          </div>
        </div>
      </div>
    </aside>
  );
}

function EditorPane({
  file,
  onFile,
  active,
  editor,
}: {
  file: EditorFile;
  onFile: (file: EditorFile) => void;
  active: "tokens.ts" | "SKILL.md" | "workflow.v1.json";
  editor: EditorErgonomics;
}) {
  const { state } = useStudio();
  const files = editorFiles(state.skill.slug, state.skill.description, state.skill.body);
  const current = files[file];
  const filesList: EditorFile[] = ["tokens.ts", "SKILL.md", "workflow.v1.json"];
  const cursorLine = Math.min(4, current.lines.length - 1);
  return (
    <div className="flex min-h-[320px] min-w-0 flex-1 flex-col bg-ink-950/70">
      <div className="flex items-center justify-between border-b border-line-soft bg-ink-900/70">
        <div className="flex min-w-0 items-end gap-0 overflow-x-auto">
          {filesList.map((name) => (
            <button
              key={name}
              type="button"
              onClick={() => onFile(name)}
              aria-pressed={active === name}
              className={cn(
                "relative flex shrink-0 items-center gap-1.5 border-r border-line-soft px-3 py-2 font-mono text-[11px] transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent",
                active === name ? "bg-ink-950/80 text-fg" : "text-faint hover:bg-ink-850 hover:text-muted",
              )}
            >
              <Icon name={name.endsWith(".json") ? "code" : name.endsWith(".md") ? "file" : "code"} className="h-3 w-3" />
              {name}
              {name === "SKILL.md" ? <span className="h-1.5 w-1.5 rounded-full bg-accent" /> : null}
              {active === name ? <span className="absolute inset-x-0 top-0 h-0.5 bg-accent" /> : null}
            </button>
          ))}
        </div>
        <div className="hidden items-center gap-2 pr-3 text-[10px] text-faint lg:flex">
          <span>TypeScript</span>
          <span>UTF-8</span>
          <span>LF</span>
        </div>
      </div>

      <div className="flex items-center justify-between border-b border-line-soft/70 px-3 py-1 text-[10px] text-faint">
        <span className="truncate font-mono">
          apps / uiflow-studio / src / {file.replace(".json", ".v1.json").replace("tokens.ts", "theme/tokens.ts")}
        </span>
        <span className="font-mono">tab {editor.tabWidth}</span>
      </div>

      <div className="relative min-h-0 flex-1 overflow-auto">
        <div
          className={cn("min-w-max py-4 font-mono", editor.wrapLines && "min-w-0 whitespace-pre-wrap break-words")}
          style={{
            fontSize: 12,
            lineHeight: 1.65,
            paddingLeft: editor.paddingPx,
            paddingRight: editor.minimap ? editor.paddingPx + 64 : editor.paddingPx,
            tabSize: editor.tabWidth,
            fontVariantLigatures: "none",
            color: "#dbe1ea",
          }}
        >
          {current.lines.map((line, index) => (
            <div
              key={index}
              className={cn(
                "flex items-start",
                index === cursorLine && "bg-accent/[0.06]",
                index === 0 && file === "tokens.ts" && "font-medium",
              )}
            >
              <span className="mr-3 w-7 shrink-0 select-none text-right text-faint/70" style={{ fontSize: 11 }}>
                {index + 1}
              </span>
              <span className={cn("whitespace-pre", editor.wrapLines && "whitespace-pre-wrap break-words")}>
                {line ? highlightLine(line, current.kind) : "\u00A0"}
                {index === cursorLine ? (
                  <span
                    aria-hidden="true"
                    className={cn(
                      "ml-0.5 inline-block align-middle bg-accent",
                      editor.cursorStyle === "line" && "h-4 w-[2px]",
                      editor.cursorStyle === "block" && "h-4 w-2 opacity-70",
                      editor.cursorStyle === "underline" && "h-[2px] w-2",
                      "anim-caret",
                    )}
                  />
                ) : null}
              </span>
            </div>
          ))}
        </div>

        {editor.minimap ? (
          <div
            className="pointer-events-none absolute bottom-0 right-0 top-0 hidden w-14 flex-col gap-[2px] border-l border-line-soft/70 bg-ink-950/70 p-2 sm:flex"
            aria-hidden="true"
            data-testid="editor-minimap"
          >
            {Array.from({ length: 44 }).map((_, index) => {
              const width = 18 + ((index * 37) % 62);
              const tone = index % 9 === 0 ? "bg-accent/60" : index % 5 === 0 ? "bg-mint/45" : "bg-muted/25";
              return <span key={index} className={cn("block h-[2px] rounded-full", tone)} style={{ width: `${width}%` }} />;
            })}
          </div>
        ) : null}
      </div>
    </div>
  );
}

const TERMINAL_LINES: Record<AvatarState, Array<{ text: string; tone?: "ok" | "danger" | "warn" | "accent" | "muted" }>> = {
  idle: [
    { text: "~/FormaDeck $ git status --short", tone: "muted" },
    { text: " M apps/uiflow-studio/src/App.tsx", tone: "warn" },
    { text: " M crates/uiflow-app/src/lib.rs", tone: "warn" },
    { text: "~/FormaDeck $ ", tone: "accent" },
  ],
  thinking: [
    { text: "~/FormaDeck $ uiflow studio analyze --state thinking", tone: "muted" },
    { text: "◐ reading 18 files · building context graph…", tone: "accent" },
    { text: "✓ plan ready · 3 patch targets staged", tone: "ok" },
  ],
  working: [
    { text: "~/FormaDeck $ cargo test --workspace", tone: "muted" },
    { text: "   Compiling uiflow-core v0.1.0" },
    { text: "   Compiling uiflow-control v0.1.0" },
    { text: "   Compiling uiflow-engine v0.1.0" },
    { text: "   Running unittests (target/debug/deps/uiflow_engine)" },
    { text: "   ▍ streaming 86 tests…", tone: "accent" },
  ],
  success: [
    { text: "~/FormaDeck $ cargo test --workspace", tone: "muted" },
    { text: "   Finished `test` profile [unoptimized] target(s) in 2.41s", tone: "ok" },
    { text: "✓ 86 passed · 0 failed · 8 ignored", tone: "ok" },
    { text: "✓ companion → success · audit entry appended", tone: "ok" },
  ],
  warning: [
    { text: "~/FormaDeck $ cargo clippy --workspace -- -D warnings", tone: "muted" },
    { text: "warning: unused variable `retries` in patcher.rs:214", tone: "warn" },
    { text: "  = help: prefix with `_retries` or use it", tone: "warn" },
    { text: "✓ 0 errors · 1 warning", tone: "warn" },
  ],
  error: [
    { text: "~/FormaDeck $ cargo test -p uiflow-engine", tone: "muted" },
    { text: "error[E0308]: mismatched types in rules.rs:88", tone: "danger" },
    { text: "  expected `bool`, found `Option<bool>`", tone: "danger" },
    { text: "✗ test result: FAILED. 85 passed; 1 failed", tone: "danger" },
  ],
  waiting_approval: [
    { text: "~/FormaDeck $ uiflow shim run run-tests", tone: "muted" },
    { text: "⏸ L3_SHIM requires HOOTL approval", tone: "warn" },
    { text: "  request esc-7f3a91c2 · expires in 04:00", tone: "warn" },
    { text: "  open Mission Control to approve or reject", tone: "accent" },
  ],
  sleeping: [
    { text: "~/FormaDeck $ uiflow status", tone: "muted" },
    { text: "· Zero-Idle suspended · 0 frames rendered · 0 background processes", tone: "muted" },
    { text: "zZ", tone: "muted" },
  ],
};

const LINE_TONES: Record<string, string> = {
  ok: "text-ok",
  danger: "text-danger",
  warn: "text-warn",
  accent: "text-accent-soft",
  muted: "text-muted",
};

function TerminalPanel({
  side,
  avatarState,
  terminal,
  control,
  onHide,
  drag,
}: {
  side: "bottom" | "right";
  avatarState: AvatarState;
  terminal: TerminalErgonomics;
  control: { label: string; onClick: () => void };
  onHide: () => void;
  drag: RegionDragProps;
}) {
  const lines = TERMINAL_LINES[avatarState].slice(-Math.max(1, terminal.scrollbackLines));
  const cursorClass =
    terminal.cursorStyle === "bar" ? "h-3.5 w-[2px]" : terminal.cursorStyle === "block" ? "h-3.5 w-2 opacity-70" : "h-[2px] w-2";
  return (
    <div
      className={cn(
        "flex flex-col bg-ink-900/75",
        side === "bottom" ? "h-48 border-t border-line-soft" : "w-72 shrink-0 border-l border-line-soft",
      )}
      data-testid="panel-region"
      data-side={side}
    >
      <div className="flex items-center justify-between border-b border-line-soft bg-ink-900/80 px-2.5 py-1.5">
        <div className="flex items-center gap-3 text-[10px] font-medium uppercase tracking-wider">
          <span className="relative pb-1 text-fg">
            Terminal
            <span className="absolute inset-x-0 -bottom-[7px] h-0.5 bg-accent" />
          </span>
          <span className="text-faint">Output</span>
          <span className="text-faint">Problems</span>
          <span className="hidden font-mono text-[10px] font-normal normal-case tracking-normal text-faint sm:inline">
            scrollback {terminal.scrollbackLines.toLocaleString("en-US")}
          </span>
        </div>
        <div className="flex items-center gap-0.5">
          <span
            draggable
            onDragStart={(event) => drag.onDragStart(event, "panel")}
            onDragEnd={drag.onDragEnd}
            title="Drag panel to move"
            className="cursor-grab px-1 text-faint hover:text-muted active:cursor-grabbing"
          >
            <Icon name="grip" className="h-3.5 w-3.5" />
          </span>
          <IconButton icon="move" label={control.label} onClick={control.onClick} className="h-6 w-6 px-0" />
          <IconButton icon="x" label="Hide panel" onClick={onHide} className="h-6 w-6 px-0" />
        </div>
      </div>
      <div
        className="min-h-0 flex-1 overflow-auto font-mono text-[11px] leading-5"
        style={{
          paddingLeft: terminal.paddingXPx,
          paddingRight: terminal.paddingXPx,
          paddingTop: terminal.paddingYPx,
          paddingBottom: terminal.paddingYPx,
          backgroundColor: `rgba(5, 6, 8, ${terminal.opacity})`,
        }}
        data-testid="terminal-lines"
      >
        {lines.map((line, index) => (
          <div key={`${avatarState}-${index}`} className={cn("whitespace-pre-wrap break-words", line.tone ? LINE_TONES[line.tone] : "text-fg/85")}>
            {line.text}
            {index === lines.length - 1 ? (
              <span
                aria-hidden="true"
                className={cn("ml-1 inline-block align-middle bg-accent", cursorClass, terminal.cursorBlink && "anim-caret")}
              />
            ) : null}
          </div>
        ))}
      </div>
    </div>
  );
}

/* ------------------------------ Chat rail ------------------------------ */

function bubbleStyleClass(chat: ChatErgonomics): string {
  if (chat.bubbleStyle === "flat") return "border border-transparent bg-ink-800/70";
  if (chat.bubbleStyle === "elevated") return "border border-line bg-ink-750 shadow-[0_10px_24px_-14px_rgba(0,0,0,0.9)]";
  return "border border-line bg-ink-850";
}

const CODE_BLOCK_THEMES: Record<string, { bg: string; fg: string; border: string }> = {
  "obsidian-slate": { bg: "#0b0f14", fg: "#b3b8ff", border: "#263041" },
  "tokyo-night": { bg: "#1a1b26", fg: "#7aa2f7", border: "#3b4261" },
  "catppuccin-mocha": { bg: "#1e1e2e", fg: "#cba6f7", border: "#45475a" },
  "solarized-light": { bg: "#fdf6e3", fg: "#268bd2", border: "#eee8d5" },
  "rose-pine": { bg: "#191724", fg: "#ebbcba", border: "#403d52" },
};

function visualSignalText(value: unknown): string {
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
}

function renderMessageText(text: string, theme: string): ReactNode {
  const parts = text.split("`");
  if (parts.length === 1) return text;
  const palette = CODE_BLOCK_THEMES[theme.trim().toLowerCase()] ?? { bg: "#0d1117", fg: "#b3b8ff", border: "#21262f" };
  return parts.map((part, index) =>
    index % 2 === 1 ? (
      <code
        key={index}
        className="rounded border px-1 py-px font-mono text-[10px]"
        style={{ background: palette.bg, color: palette.fg, borderColor: palette.border }}
      >
        {part}
      </code>
    ) : (
      <span key={index}>{part}</span>
    ),
  );
}

function ChatPanel() {
  const { state, dispatch } = useStudio();
  const [draft, setDraft] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const chat = state.config.ergonomics.chat;
  const dense = chat.density === "compact" ? "space-y-1.5" : chat.density === "spacious" ? "space-y-4" : "space-y-2.5";

  useEffect(() => {
    const node = endRef.current;
    if (node && typeof node.scrollIntoView === "function") {
      node.scrollIntoView({ block: "nearest" });
    }
  }, [state.demo.messages.length]);

  const send = (text: string) => {
    const value = text.trim();
    if (!value) return;
    dispatch({ type: "addChat", text: value });
    setDraft("");
  };

  const prompts = ["Explain this diff", "Approve L3 shim", "Tune shaders"];

  return (
    <Panel className="flex flex-col overflow-hidden">
      <div className="flex items-center justify-between border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-accent/30 bg-accent/10 text-accent-soft">
            <Icon name="sparkles" className="h-3.5 w-3.5" />
          </span>
          <div>
            <div className="text-xs font-semibold text-fg">Studio AI</div>
            <div className="text-[10px] text-faint">Schema-aware workspace copilot</div>
          </div>
        </div>
        <Badge tone="neutral" mono>local</Badge>
      </div>

      <div className={cn("max-h-72 flex-1 overflow-y-auto px-3.5 py-3", dense)} aria-live="polite" data-testid="chat-messages">
        {state.demo.messages.map((message) => {
          const isUser = message.role === "user";
          return (
            <div key={message.id} className={cn("flex gap-2", isUser ? "justify-end" : "justify-start")}>
              {!isUser && chat.showAvatars ? (
                <span className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-accent/30 bg-accent/10 text-accent-soft">
                  <Icon name="sparkles" className="h-2.5 w-2.5" />
                </span>
              ) : null}
              <div
                className={cn(
                  "max-w-[86%] rounded-lg px-2.5 py-1.5 text-[11px] leading-relaxed",
                  isUser ? "border border-accent/40 bg-accent/15 text-accent-soft" : cn(bubbleStyleClass(chat), "text-muted"),
                )}
              >
                <div className="whitespace-pre-wrap break-words">{renderMessageText(message.text, chat.codeBlockTheme)}</div>
                <div className={cn("mt-1 font-mono text-[9px] text-faint", isUser && "text-right")}>{formatClock(message.at)}</div>
              </div>
              {isUser && chat.showAvatars ? (
                <span className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-line bg-ink-750 text-muted">
                  <Icon name="user" className="h-2.5 w-2.5" />
                </span>
              ) : null}
            </div>
          );
        })}
        <div ref={endRef} />
      </div>

      <div className="flex flex-wrap gap-1.5 border-t border-line-soft px-3.5 py-2">
        {prompts.map((prompt) => (
          <button
            key={prompt}
            type="button"
            onClick={() => send(prompt)}
            className="rounded-full border border-line bg-ink-900 px-2 py-0.5 text-[10px] text-muted transition-colors hover:border-accent/40 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
          >
            {prompt}
          </button>
        ))}
      </div>

      <form
        className="flex items-center gap-1.5 border-t border-line-soft p-2.5"
        onSubmit={(event) => {
          event.preventDefault();
          send(draft);
        }}
      >
        <input
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          aria-label="Message Studio AI"
          placeholder="Ask about diffs, shims, or themes…"
          className="field"
        />
        <Button type="submit" variant="primary" icon="arrowRight" aria-label="Send message" disabled={!draft.trim()}>
          Send
        </Button>
      </form>
    </Panel>
  );
}

/* ------------------------------- View ---------------------------------- */

export function DemoStudio() {
  const { state, dispatch } = useStudio();
  const { demo, config } = state;
  const layout = demo.layout;
  const [file, setFile] = useState<EditorFile>("tokens.ts");
  const [activeIcon, setActiveIcon] = useState("explorer");
  const [dragging, setDragging] = useState<DockRegion | null>(null);

  const companionModel = state.hub.models.find((model) => model.id === state.hub.companionId);
  const stateMeta = AVATAR_STATES.find((item) => item.id === demo.avatarState) ?? AVATAR_STATES[0];

  const drag: RegionDragProps = {
    dragging,
    onDragStart: (event, region) => {
      event.dataTransfer?.setData("application/x-uiflow-region", region);
      event.dataTransfer?.setData("text/plain", region);
      if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
      setDragging(region);
    },
    onDragEnd: () => setDragging(null),
  };

  const onDropZone = (event: DragEvent, zone: DockZone) => {
    event.preventDefault();
    const raw =
      event.dataTransfer?.getData("application/x-uiflow-region") ||
      event.dataTransfer?.getData("text/plain") ||
      dragging;
    if (raw === "activityBar" || raw === "sidebar" || raw === "panel") {
      if (canDock(raw, zone)) {
        dispatch({ type: "dockRegion", region: raw, zone });
      }
    }
    setDragging(null);
  };

  const regionControls = (region: DockRegion) => ({
    label: moveLabel(layout, region),
    onClick: () => dispatch({ type: "dockRegion", region, zone: nextZone(layout, region) }),
  });

  const hiddenRegions: Array<{ region: DockRegion; label: string; zone: DockZone }> = [];
  if (layout.activityBar === "hidden") hiddenRegions.push({ region: "activityBar", label: "Show activity bar", zone: "left" });
  if (layout.sidebar === "hidden") hiddenRegions.push({ region: "sidebar", label: "Show sidebar", zone: "left" });
  if (layout.panel === "hidden") hiddenRegions.push({ region: "panel", label: "Show panel", zone: "bottom" });

  return (
    <div className="space-y-4">
      <ViewHeader
        eyebrow="Canvas · L1_THEME preview"
        title="Live Demo Studio"
        description="A live workspace mock where theme ergonomics, companion states, and dockable regions respond instantly. Simulate agent states and watch the terminal, editor, and companion react."
        actions={
          <>
            <Button icon="undo" onClick={() => dispatch({ type: "resetLayout" })}>Reset layout</Button>
            <Button icon="sliders" variant="secondary" onClick={() => dispatch({ type: "setView", view: "workbench" })}>
              Tune ergonomics
            </Button>
          </>
        }
      />

      {/* Simulated state buttons */}
      <Panel className="px-3.5 py-3">
        <div className="flex flex-col gap-3 xl:flex-row xl:items-center xl:justify-between">
          <div className="flex items-center gap-2.5">
            <span className="flex h-7 w-7 items-center justify-center rounded-lg border border-line bg-ink-800 text-accent-soft">
              <Icon name="zap" className="h-3.5 w-3.5" />
            </span>
            <div>
              <div className="text-xs font-semibold text-fg">Simulated state buttons</div>
              <div className="text-[10px] text-faint">Sets the companion visual signal and drives the terminal + editor event cues.</div>
            </div>
          </div>
          <div className="flex flex-wrap gap-1.5" role="group" aria-label="Simulate companion state">
            {AVATAR_STATES.map((item) => {
              const active = demo.avatarState === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-pressed={active}
                  title={item.signal}
                  onClick={() => dispatch({ type: "setAvatarState", state: item.id })}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent",
                    active
                      ? "border-accent/60 bg-accent/15 text-fg shadow-[0_0_0_1px_rgba(139,147,255,0.2)]"
                      : "border-line bg-ink-900 text-muted hover:border-ink-700 hover:text-fg",
                  )}
                >
                  <span className={cn("h-1.5 w-1.5 rounded-full", TONE_DOT[item.tone])} />
                  {item.label}
                </button>
              );
            })}
          </div>
        </div>
        <div className="mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-line-soft pt-2 font-mono text-[10px] text-faint">
          <span>
            last event <span className="text-muted">{demo.lastEvent.kind}</span>
          </span>
          <span>
            source <span className="text-muted">{demo.lastEvent.source}</span>
          </span>
          <span>
            at <span className="text-muted">{formatClock(demo.lastEvent.at)}</span>
          </span>
          <span className="ml-auto">
            layout <span className="text-muted">{layout.activityBar}/{layout.sidebar}/{layout.panel}</span>
          </span>
        </div>
      </Panel>

      <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_336px]">
        {/* Split canvas */}
        <div className="min-w-0 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <span className="text-[11px] font-medium text-muted">Workspace canvas</span>
              <Badge tone="neutral" mono>drag regions to dock</Badge>
            </div>
            {hiddenRegions.length > 0 ? (
              <div className="flex flex-wrap items-center gap-1.5">
                {hiddenRegions.map((item) => (
                  <Button
                    key={item.region}
                    size="xs"
                    icon="eye"
                    onClick={() => dispatch({ type: "dockRegion", region: item.region, zone: item.zone })}
                  >
                    {item.label}
                  </Button>
                ))}
              </div>
            ) : null}
          </div>

          <Panel className="overflow-hidden">
            {/* Window chrome */}
            <div className="flex items-center justify-between border-b border-line-soft bg-ink-900/85 px-3 py-2">
              <div className="flex items-center gap-2">
                <span className="flex gap-1.5" aria-hidden="true">
                  <span className="h-2.5 w-2.5 rounded-full bg-danger/70" />
                  <span className="h-2.5 w-2.5 rounded-full bg-warn/70" />
                  <span className="h-2.5 w-2.5 rounded-full bg-ok/70" />
                </span>
                <span className="ml-1 font-mono text-[11px] text-muted">FormaDeck — app/uiflow-studio</span>
              </div>
              <div className="flex items-center gap-2">
                <Badge tone={stateMeta.tone === "neutral" ? "neutral" : stateMeta.tone === "accent" ? "accent" : stateMeta.tone}>
                  <span className={cn("h-1.5 w-1.5 rounded-full", TONE_DOT[stateMeta.tone])} />
                  {stateMeta.label}
                </Badge>
              </div>
            </div>

            <div
              className="relative flex min-h-[520px]"
              data-testid="demo-canvas"
              data-activity-bar={layout.activityBar}
              data-sidebar={layout.sidebar}
              data-panel={layout.panel}
            >
              {layout.activityBar === "left" ? (
                <ActivityBar
                  side="left"
                  activeIcon={activeIcon}
                  onIcon={setActiveIcon}
                  control={regionControls("activityBar")}
                  onHide={() => dispatch({ type: "hideRegion", region: "activityBar" })}
                  drag={drag}
                />
              ) : null}
              {layout.sidebar === "left" ? (
                <Sidebar
                  side="left"
                  state={demo.avatarState}
                  control={regionControls("sidebar")}
                  onHide={() => dispatch({ type: "hideRegion", region: "sidebar" })}
                  drag={drag}
                  onMode={(next) => dispatch({ type: "setAvatarState", state: next })}
                />
              ) : null}

              <div className={cn("flex min-w-0 flex-1", layout.panel === "right" ? "flex-row" : "flex-col")}>
                <EditorPane file={file} onFile={setFile} active={file} editor={config.ergonomics.editor} />
                {layout.panel === "bottom" ? (
                  <TerminalPanel
                    side="bottom"
                    avatarState={demo.avatarState}
                    terminal={config.ergonomics.terminal}
                    control={regionControls("panel")}
                    onHide={() => dispatch({ type: "hideRegion", region: "panel" })}
                    drag={drag}
                  />
                ) : null}
                {layout.panel === "right" ? (
                  <TerminalPanel
                    side="right"
                    avatarState={demo.avatarState}
                    terminal={config.ergonomics.terminal}
                    control={regionControls("panel")}
                    onHide={() => dispatch({ type: "hideRegion", region: "panel" })}
                    drag={drag}
                  />
                ) : null}
              </div>

              {layout.sidebar === "right" ? (
                <Sidebar
                  side="right"
                  state={demo.avatarState}
                  control={regionControls("sidebar")}
                  onHide={() => dispatch({ type: "hideRegion", region: "sidebar" })}
                  drag={drag}
                  onMode={(next) => dispatch({ type: "setAvatarState", state: next })}
                />
              ) : null}
              {layout.activityBar === "right" ? (
                <ActivityBar
                  side="right"
                  activeIcon={activeIcon}
                  onIcon={setActiveIcon}
                  control={regionControls("activityBar")}
                  onHide={() => dispatch({ type: "hideRegion", region: "activityBar" })}
                  drag={drag}
                />
              ) : null}

              {/* Drag/drop dock zones */}
              {dragging ? (
                <div className="absolute inset-0 z-20" data-testid="dock-overlay">
                  {canDock(dragging, "left") ? (
                    <div
                      onDragOver={(event) => event.preventDefault()}
                      onDrop={(event) => onDropZone(event, "left")}
                      className="absolute inset-y-0 left-0 flex w-24 items-center justify-center border-r-2 border-dashed border-accent/70 bg-accent/10 text-[10px] font-semibold uppercase tracking-wider text-accent-soft"
                    >
                      Dock left
                    </div>
                  ) : null}
                  {canDock(dragging, "right") ? (
                    <div
                      onDragOver={(event) => event.preventDefault()}
                      onDrop={(event) => onDropZone(event, "right")}
                      className="absolute inset-y-0 right-0 flex w-24 items-center justify-center border-l-2 border-dashed border-accent/70 bg-accent/10 text-[10px] font-semibold uppercase tracking-wider text-accent-soft"
                    >
                      Dock right
                    </div>
                  ) : null}
                  {canDock(dragging, "bottom") ? (
                    <div
                      onDragOver={(event) => event.preventDefault()}
                      onDrop={(event) => onDropZone(event, "bottom")}
                      className="absolute inset-x-0 bottom-0 flex h-20 items-center justify-center border-t-2 border-dashed border-accent/70 bg-accent/10 text-[10px] font-semibold uppercase tracking-wider text-accent-soft"
                    >
                      Dock bottom
                    </div>
                  ) : null}
                </div>
              ) : null}
            </div>

            {/* Status bar */}
            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line-soft bg-ink-900/85 px-3 py-1.5 font-mono text-[10px] text-faint">
              <div className="flex items-center gap-3">
                <span className="flex items-center gap-1 text-muted">
                  <Icon name="branch" className="h-3 w-3" />
                  feat/w2-studio
                </span>
                <span>0 errors</span>
                <span>0 warnings</span>
              </div>
              <div className="flex items-center gap-3">
                <span>tab {config.ergonomics.editor.tabWidth}</span>
                <span>UTF-8</span>
                <span>schema v1.0.0</span>
              </div>
            </div>
          </Panel>
        </div>

        {/* Right rail */}
        <div className="min-w-0 space-y-4" data-testid="demo-rail">
          <Panel className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-line-soft px-3.5 py-2.5">
              <div className="flex items-center gap-2">
                <span className="flex h-6 w-6 items-center justify-center rounded-md border border-mint/30 bg-mint/10 text-mint">
                  <Icon name="ghosts" className="h-3.5 w-3.5" />
                </span>
                <div>
                  <div className="text-xs font-semibold text-fg">Companion</div>
                  <div className="text-[10px] text-faint">Overlay visual signal</div>
                </div>
              </div>
              <Badge tone="mint" mono>live</Badge>
            </div>
            <div className="dot-stage relative flex h-52 items-center justify-center border-b border-line-soft/70 bg-ink-950/60">
              <div className="grid-stage pointer-events-none absolute inset-0 opacity-70" />
              <Companion state={demo.avatarState} size={150} />
              <div className="absolute left-3 top-3 font-mono text-[10px] text-faint">
                anchor <span className="text-muted">bottom_right</span>
              </div>
              <div className="absolute bottom-3 right-3 font-mono text-[10px] text-faint">
                scale <span className="text-muted">1.0</span> · opacity <span className="text-muted">0.95</span>
              </div>
            </div>
            <div className="space-y-2 px-3.5 py-3">
              <div className="flex items-center justify-between gap-2">
                <span className="truncate text-xs font-medium text-fg">{companionModel?.name ?? "No companion"}</span>
                <Badge tone="accent" mono>{companionModel?.format ?? "—"}</Badge>
              </div>
              <div className="flex items-center gap-2 text-[11px] text-muted">
                <span className={cn("h-1.5 w-1.5 rounded-full", TONE_DOT[stateMeta.tone])} />
                {stateMeta.label}
                <span className="text-faint">·</span>
                <code className="truncate font-mono text-[10px] text-faint">{stateMeta.signal}</code>
              </div>
              {state.daemon.connected && state.daemon.visualSignal !== undefined ? (
                <div className="flex items-center justify-between gap-2 rounded-md border border-line-soft bg-ink-900/70 px-2 py-1.5 text-[10px]">
                  <span className="shrink-0 text-faint">uiflowd visual-signal</span>
                  <code className="truncate font-mono text-muted" title={visualSignalText(state.daemon.visualSignal)}>
                    {visualSignalText(state.daemon.visualSignal)}
                  </code>
                </div>
              ) : null}
              <div className="grid grid-cols-2 gap-1.5 pt-1">
                <Button size="xs" variant="ghost" icon="cube" onClick={() => dispatch({ type: "setView", view: "avatars" })}>
                  Avatar Hub
                </Button>
                <Button size="xs" variant="ghost" icon="terminal" onClick={() => dispatch({ type: "setAvatarState", state: "waiting_approval" })}>
                  HOOTL prompt
                </Button>
              </div>
            </div>
          </Panel>

          <ChatPanel />
        </div>
      </div>
    </div>
  );
}
