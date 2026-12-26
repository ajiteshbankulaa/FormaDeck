import { Fragment, useMemo, useState } from "react";
import { Icon } from "../components/icons";
import {
  Badge,
  Button,
  Eyebrow,
  Panel,
  Segmented,
  Slider,
  Toggle,
  ViewHeader,
  type Tone,
} from "../components/ui";
import { cn, formatBytes, humanizeState, shortHash } from "../lib/format";
import { compileSkill, TARGET_AGENTS, validateSlug } from "../lib/skills";
import type { RiskLevel, ShaderKind, ShaderPass, ShimStatus } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const NOISE_BG =
  "url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='120'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='0.9' numOctaves='2' stitchTiles='stitch'/%3E%3C/filter%3E%3Crect width='120' height='120' filter='url(%23n)' opacity='0.85'/%3E%3C/svg%3E\")";

const SHADER_KIND_LABEL: Record<ShaderKind, string> = {
  crt: "CRT",
  bloom: "Bloom",
  scanlines: "Scanlines",
  grain: "Grain",
  blur: "Blur",
  custom_glsl: "Custom GLSL",
  custom_wgsl: "Custom WGSL",
};

const SHADER_KIND_TONE: Record<ShaderKind, Tone> = {
  crt: "accent",
  bloom: "warn",
  scanlines: "info",
  grain: "neutral",
  blur: "mint",
  custom_glsl: "accent",
  custom_wgsl: "accent",
};

const SHIM_STATUS_META: Record<ShimStatus, { label: string; tone: Tone }> = {
  approved: { label: "Approved", tone: "ok" },
  not_approved: { label: "Not approved", tone: "neutral" },
  revoked: { label: "Revoked", tone: "danger" },
  auto_revoked: { label: "Auto-revoked", tone: "warn" },
};

const RISK_TONE: Record<RiskLevel, Tone> = {
  low: "ok",
  medium: "warn",
  high: "danger",
  critical: "danger",
};

function uniformRange(name: string): { min: number; max: number; step: number; format: (value: number) => string } {
  if (name === "intensity") return { min: 0, max: 1, step: 0.01, format: (value) => value.toFixed(2) };
  if (name === "curvature") return { min: 0, max: 0.5, step: 0.01, format: (value) => value.toFixed(2) };
  if (name === "threshold") return { min: 0, max: 1, step: 0.01, format: (value) => value.toFixed(2) };
  if (name === "radius") return { min: 0, max: 12, step: 0.5, format: (value) => `${value}px` };
  return { min: 0, max: 4, step: 0.05, format: (value) => value.toFixed(2) };
}

function ShaderPreview({ shader }: { shader: ShaderPass | undefined }) {
  if (!shader) {
    return (
      <div className="flex h-40 items-center justify-center rounded-lg border border-dashed border-line text-xs text-faint">
        No shader pass selected
      </div>
    );
  }
  const enabled = shader.enabled;
  const intensity = Math.min(1, Math.max(0, shader.uniforms.intensity ?? 0.35));
  const radius = shader.uniforms.radius ?? 2.5;
  const kind = shader.kind;
  const isAmber = kind === "custom_glsl" || kind === "custom_wgsl";
  return (
    <div
      className="relative h-40 overflow-hidden rounded-lg border border-line bg-ink-950"
      data-testid="shader-preview"
      data-shader={shader.name}
      data-enabled={enabled}
    >
      <div className="absolute inset-0 bg-[radial-gradient(90%_120%_at_20%_0%,rgba(139,147,255,0.22),transparent_60%),radial-gradient(80%_100%_at_90%_20%,rgba(94,234,212,0.14),transparent_60%),linear-gradient(160deg,#0b0f14,#121821)]" />
      <div className="grid-stage absolute inset-0 opacity-50" />
      <div
        className="relative z-10 space-y-2 p-4"
        style={{
          filter: enabled && kind === "blur" ? `blur(${radius}px)` : undefined,
          textShadow:
            enabled && (kind === "crt" || kind === "bloom")
              ? `0 0 ${10 + intensity * 14}px rgba(139,147,255,${0.3 + intensity * 0.4})`
              : undefined,
        }}
      >
        <div className="flex items-center gap-1.5">
          <span className="h-2 w-2 rounded-full bg-accent" />
          <span className="font-mono text-[10px] text-muted">obsidian-slate · L1_THEME</span>
        </div>
        <div className="text-sm font-semibold tracking-tight text-fg">Semantic tokens, rendered live</div>
        <div className="space-y-1 font-mono text-[10px] text-muted">
          <div className="text-accent-soft">const accent = &quot;#58a6ff&quot;;</div>
          <div className="text-mint">const success = &quot;#3fb950&quot;;</div>
          <div className="text-warn">const warning = &quot;#d29922&quot;;</div>
          <div className="text-danger">const danger = &quot;#f85149&quot;;</div>
        </div>
        <div className="flex gap-1.5 pt-1">
          <span className="rounded border border-accent/50 bg-accent/20 px-2 py-0.5 text-[10px] text-accent-soft">Apply patch</span>
          <span className="rounded border border-line bg-ink-800/80 px-2 py-0.5 text-[10px] text-muted">Preview</span>
        </div>
      </div>

      {enabled && (kind === "crt" || kind === "scanlines" || isAmber) ? (
        <div
          className="pointer-events-none absolute inset-0 z-20"
          style={{
            background: `repeating-linear-gradient(to bottom, rgba(0,0,0,${0.55 * intensity + (isAmber ? 0.1 : 0)}) 0px, rgba(0,0,0,${0.55 * intensity}) 1px, transparent 1px, transparent 3px)`,
          }}
        />
      ) : null}
      {enabled && kind === "crt" ? (
        <>
          <div className="pointer-events-none absolute inset-0 z-20 shadow-[inset_0_0_60px_20px_rgba(0,0,0,0.65)]" />
          <div
            className="pointer-events-none absolute inset-0 z-20 rounded-lg"
            style={{ background: "radial-gradient(120% 90% at 50% 50%, transparent 55%, rgba(0,0,0,0.55) 100%)" }}
          />
        </>
      ) : null}
      {enabled && kind === "grain" ? (
        <div
          className="pointer-events-none absolute inset-0 z-20 mix-blend-overlay"
          style={{ backgroundImage: NOISE_BG, opacity: 0.15 + intensity * 0.55 }}
        />
      ) : null}
      {enabled && kind === "bloom" ? (
        <>
          <div
            className="anim-drift pointer-events-none absolute -right-8 top-2 z-20 h-28 w-28 rounded-full bg-accent/40 blur-2xl"
            style={{ opacity: 0.2 + intensity * 0.6 }}
          />
          <div
            className="pointer-events-none absolute bottom-0 left-6 z-20 h-20 w-32 rounded-full bg-mint/30 blur-2xl"
            style={{ opacity: intensity * 0.5 }}
          />
        </>
      ) : null}
      {isAmber ? <div className="pointer-events-none absolute inset-0 z-10 bg-amber-400/10 mix-blend-screen" /> : null}

      <div className="absolute bottom-2 left-2 z-30 flex items-center gap-1.5 rounded-md border border-line bg-ink-950/85 px-2 py-1 backdrop-blur">
        <span className={cn("h-1.5 w-1.5 rounded-full", enabled ? "bg-ok" : "bg-faint")} />
        <span className="font-mono text-[10px] text-muted">{shader.name}</span>
        <span className="font-mono text-[10px] text-faint">{SHADER_KIND_LABEL[kind]}</span>
      </div>
      {!enabled ? (
        <div className="absolute inset-x-0 top-2 z-30 mx-auto w-fit rounded-full border border-line bg-ink-950/90 px-2.5 py-0.5 text-[10px] text-faint">
          pass disabled — enable to project
        </div>
      ) : null}
    </div>
  );
}

function ShaderSection() {
  const { state, dispatch } = useStudio();
  const { shaders, activeShader } = state.config;
  const active = shaders.find((shader) => shader.name === activeShader) ?? shaders[0];
  const enabledCount = shaders.filter((shader) => shader.enabled).length;

  return (
    <Panel className="space-y-3 px-3.5 py-3.5">
      <div className="flex items-center justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold text-fg">Shader pipeline</h2>
          <p className="mt-0.5 text-[11px] text-faint">Pick a pass, tune uniforms, and preview the effect live.</p>
        </div>
        <Badge tone="neutral" mono>
          {enabledCount}/{shaders.length} enabled
        </Badge>
      </div>

      <ShaderPreview shader={active} />

      <div className="space-y-1" role="radiogroup" aria-label="Shader pass picker">
        {shaders.map((shader) => {
          const selected = shader.name === active?.name;
          return (
            <div
              key={shader.name}
              className={cn(
                "flex items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 transition-colors",
                selected ? "border-accent/50 bg-accent/10" : "border-line-soft bg-ink-900/50 hover:border-line",
              )}
            >
              <button
                type="button"
                role="radio"
                aria-checked={selected}
                aria-label={`Select shader ${shader.name}`}
                onClick={() => dispatch({ type: "setActiveShader", name: shader.name })}
                className="flex min-w-0 flex-1 items-center gap-2 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
              >
                <span
                  className={cn(
                    "flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border",
                    selected ? "border-accent bg-accent/30" : "border-line",
                  )}
                >
                  {selected ? <span className="h-1.5 w-1.5 rounded-full bg-accent" /> : null}
                </span>
                <span className="min-w-0">
                  <span className="block truncate font-mono text-[11px] text-fg">{shader.name}</span>
                  <span className="block truncate font-mono text-[9px] text-faint">{shader.entryPath}</span>
                </span>
              </button>
              <div className="flex shrink-0 items-center gap-1.5">
                <Badge tone={SHADER_KIND_TONE[shader.kind]}>{SHADER_KIND_LABEL[shader.kind]}</Badge>
                <button
                  type="button"
                  role="switch"
                  aria-checked={shader.enabled}
                  aria-label={`Enable shader ${shader.name}`}
                  onClick={() => dispatch({ type: "toggleShader", name: shader.name })}
                  className={cn(
                    "relative h-4 w-7 rounded-full border transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
                    shader.enabled ? "border-accent/70 bg-accent/80" : "border-line bg-ink-700",
                  )}
                >
                  <span
                    className={cn(
                      "absolute top-0.5 h-2.5 w-2.5 rounded-full bg-ink-950 shadow transition-all",
                      shader.enabled ? "left-3.5" : "left-0.5",
                    )}
                  />
                </button>
              </div>
            </div>
          );
        })}
      </div>

      {active ? (
        <div className="panel-inset px-3 py-2">
          <Eyebrow>Uniforms · {active.name}</Eyebrow>
          <div className="mt-1 divide-y divide-line-soft/60">
            {Object.entries(active.uniforms).map(([uniform, value]) => {
              const range = uniformRange(uniform);
              return (
                <Slider
                  key={uniform}
                  label={`${humanizeState(uniform)} (${active.name})`}
                  min={range.min}
                  max={range.max}
                  step={range.step}
                  value={value}
                  display={range.format(value)}
                  onChange={(next) => dispatch({ type: "setShaderUniform", name: active.name, uniform, value: next })}
                />
              );
            })}
          </div>
        </div>
      ) : null}
    </Panel>
  );
}

function ErgonomicsSection() {
  const { state, dispatch } = useStudio();
  const ergo = state.config.ergonomics;
  return (
    <Panel className="space-y-4 px-3.5 py-3.5">
      <div className="flex items-center justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold text-fg">Ergonomics</h2>
          <p className="mt-0.5 text-[11px] text-faint">Every control writes into the live Demo Studio canvas.</p>
        </div>
        <Button size="xs" variant="ghost" icon="play" onClick={() => dispatch({ type: "setView", view: "demo" })}>
          Open Live Demo
        </Button>
      </div>

      <div className="panel-inset px-3 py-2">
        <div className="flex items-center gap-1.5">
          <Icon name="code" className="h-3.5 w-3.5 text-accent-soft" />
          <Eyebrow>Editor</Eyebrow>
        </div>
        <Slider
          label="Tab width"
          min={1}
          max={8}
          value={ergo.editor.tabWidth}
          display={`${ergo.editor.tabWidth} spaces`}
          onChange={(tabWidth) => dispatch({ type: "updateEditorErgonomics", patch: { tabWidth } })}
        />
        <div className="flex items-center justify-between gap-2 py-1.5">
          <span className="text-xs font-medium text-fg">Cursor style</span>
          <Segmented
            ariaLabel="Editor cursor style"
            size="xs"
            value={ergo.editor.cursorStyle}
            onChange={(cursorStyle) => dispatch({ type: "updateEditorErgonomics", patch: { cursorStyle } })}
            options={[
              { value: "line", label: "Line" },
              { value: "block", label: "Block" },
              { value: "underline", label: "Underline" },
            ]}
          />
        </div>
        <Slider
          label="Padding"
          min={0}
          max={40}
          value={ergo.editor.paddingPx}
          display={`${ergo.editor.paddingPx} px`}
          onChange={(paddingPx) => dispatch({ type: "updateEditorErgonomics", patch: { paddingPx } })}
        />
        <div className="divide-y divide-line-soft/60">
          <Toggle
            label="Minimap"
            description="Show the code minimap beside the editor."
            checked={ergo.editor.minimap}
            onChange={(minimap) => dispatch({ type: "updateEditorErgonomics", patch: { minimap } })}
          />
          <Toggle
            label="Wrap lines"
            description="Soft-wrap long lines instead of horizontal scroll."
            checked={ergo.editor.wrapLines}
            onChange={(wrapLines) => dispatch({ type: "updateEditorErgonomics", patch: { wrapLines } })}
          />
        </div>
      </div>

      <div className="panel-inset px-3 py-2">
        <div className="flex items-center gap-1.5">
          <Icon name="terminal" className="h-3.5 w-3.5 text-mint" />
          <Eyebrow>Terminal</Eyebrow>
        </div>
        <Slider
          label="Opacity"
          min={0.5}
          max={1}
          step={0.01}
          value={ergo.terminal.opacity}
          display={`${Math.round(ergo.terminal.opacity * 100)}%`}
          onChange={(opacity) => dispatch({ type: "updateTerminalErgonomics", patch: { opacity } })}
        />
        <div className="flex items-center justify-between gap-2 py-1.5">
          <span className="text-xs font-medium text-fg">Cursor style</span>
          <Segmented
            ariaLabel="Terminal cursor style"
            size="xs"
            value={ergo.terminal.cursorStyle}
            onChange={(cursorStyle) => dispatch({ type: "updateTerminalErgonomics", patch: { cursorStyle } })}
            options={[
              { value: "bar", label: "Bar" },
              { value: "block", label: "Block" },
              { value: "underline", label: "Underline" },
            ]}
          />
        </div>
        <div className="divide-y divide-line-soft/60">
          <Toggle
            label="Cursor blink"
            description="Blink the terminal caret when idle."
            checked={ergo.terminal.cursorBlink}
            onChange={(cursorBlink) => dispatch({ type: "updateTerminalErgonomics", patch: { cursorBlink } })}
          />
        </div>
        <Slider
          label="Horizontal padding"
          min={0}
          max={32}
          value={ergo.terminal.paddingXPx}
          display={`${ergo.terminal.paddingXPx} px`}
          onChange={(paddingXPx) => dispatch({ type: "updateTerminalErgonomics", patch: { paddingXPx } })}
        />
        <Slider
          label="Vertical padding"
          min={0}
          max={32}
          value={ergo.terminal.paddingYPx}
          display={`${ergo.terminal.paddingYPx} px`}
          onChange={(paddingYPx) => dispatch({ type: "updateTerminalErgonomics", patch: { paddingYPx } })}
        />
        <Slider
          label="Scrollback"
          min={1000}
          max={50000}
          step={1000}
          value={ergo.terminal.scrollbackLines}
          display={`${ergo.terminal.scrollbackLines.toLocaleString("en-US")} lines`}
          onChange={(scrollbackLines) => dispatch({ type: "updateTerminalErgonomics", patch: { scrollbackLines } })}
        />
      </div>

      <div className="panel-inset px-3 py-2">
        <div className="flex items-center gap-1.5">
          <Icon name="chat" className="h-3.5 w-3.5 text-info" />
          <Eyebrow>Chat</Eyebrow>
        </div>
        <div className="flex items-center justify-between gap-2 py-1.5">
          <span className="text-xs font-medium text-fg">Density</span>
          <Segmented
            ariaLabel="Chat density"
            size="xs"
            value={ergo.chat.density}
            onChange={(density) => dispatch({ type: "updateChatErgonomics", patch: { density } })}
            options={[
              { value: "compact", label: "Compact" },
              { value: "comfortable", label: "Comfortable" },
              { value: "spacious", label: "Spacious" },
            ]}
          />
        </div>
        <div className="flex items-center justify-between gap-2 py-1.5">
          <span className="text-xs font-medium text-fg">Bubble style</span>
          <Segmented
            ariaLabel="Chat bubble style"
            size="xs"
            value={ergo.chat.bubbleStyle}
            onChange={(bubbleStyle) => dispatch({ type: "updateChatErgonomics", patch: { bubbleStyle } })}
            options={[
              { value: "flat", label: "Flat" },
              { value: "bordered", label: "Bordered" },
              { value: "elevated", label: "Elevated" },
            ]}
          />
        </div>
        <div className="divide-y divide-line-soft/60">
          <Toggle
            label="Show avatars"
            description="Show role avatars beside chat bubbles."
            checked={ergo.chat.showAvatars}
            onChange={(showAvatars) => dispatch({ type: "updateChatErgonomics", patch: { showAvatars } })}
          />
        </div>
        <label className="mt-1 block">
          <span className="text-xs font-medium text-fg">Code block theme</span>
          <input
            aria-label="Code block theme"
            value={ergo.chat.codeBlockTheme}
            onChange={(event) => dispatch({ type: "updateChatErgonomics", patch: { codeBlockTheme: event.target.value } })}
            className="field mt-1 font-mono"
          />
        </label>
      </div>
    </Panel>
  );
}

function SkillsSection() {
  const { state, dispatch } = useStudio();
  const { skill } = state;
  const [outputIndex, setOutputIndex] = useState(0);
  const compilation = useMemo(() => compileSkill(skill), [skill]);
  const slugError = validateSlug(skill.slug);
  const activeIndex = Math.min(outputIndex, Math.max(0, compilation.outputs.length - 1));
  const activeOutput = compilation.outputs[activeIndex];
  const isCommand = skill.kind === "command";

  return (
    <Panel className="space-y-3 px-3.5 py-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold text-fg">Unified SKILL.md / slash-command editor</h2>
          <p className="mt-0.5 text-[11px] text-faint">
            One canonical source compiles to every coding agent with a managed-hash header.
          </p>
        </div>
        <Segmented
          ariaLabel="Skill source kind"
          value={skill.kind}
          onChange={(kind) => dispatch({ type: "updateSkill", patch: { kind } })}
          options={[
            { value: "skill", label: "Skill · SKILL.md", icon: "file" },
            { value: "command", label: "Slash command", icon: "terminal" },
          ]}
        />
      </div>

      <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
        <div className="space-y-2.5">
          <div className="grid gap-2 sm:grid-cols-2">
            <label className="block">
              <span className="text-[11px] font-medium text-muted">{isCommand ? "Command slug" : "Skill slug"}</span>
              <div className="relative mt-1">
                <span className="pointer-events-none absolute left-2.5 top-1/2 z-10 -translate-y-1/2 font-mono text-[10px] text-faint">
                  {isCommand ? "/" : "~/.uiflow/skills/"}
                </span>
                <input
                  aria-label="Skill slug"
                  value={skill.slug}
                  onChange={(event) => dispatch({ type: "updateSkill", patch: { slug: event.target.value } })}
                  className={cn("field font-mono", isCommand ? "pl-5" : "pl-[7rem]", slugError && "border-danger/60")}
                  spellCheck={false}
                />
              </div>
            </label>
            <label className="block">
              <span className="text-[11px] font-medium text-muted">Description</span>
              <input
                aria-label="Skill description"
                value={skill.description}
                onChange={(event) => dispatch({ type: "updateSkill", patch: { description: event.target.value } })}
                className="field mt-1"
              />
            </label>
          </div>
          {slugError ? (
            <div role="alert" className="flex items-start gap-1.5 rounded-md border border-danger/35 bg-danger/10 px-2.5 py-1.5 text-[11px] text-danger">
              <Icon name="alert" className="mt-0.5 h-3 w-3 shrink-0" />
              <span>{slugError}</span>
            </div>
          ) : null}

          <label className="block">
            <span className="text-[11px] font-medium text-muted">Source body (Markdown)</span>
            <textarea
              aria-label="Skill body"
              value={skill.body}
              onChange={(event) => dispatch({ type: "updateSkill", patch: { body: event.target.value } })}
              rows={11}
              spellCheck={false}
              className="field mt-1 resize-y font-mono leading-relaxed"
            />
          </label>

          <div>
            <Eyebrow>Compile targets</Eyebrow>
            <div className="mt-1.5 flex flex-wrap gap-1.5">
              {TARGET_AGENTS.map((target) => {
                const active = skill.targets.includes(target.id);
                return (
                  <button
                    key={target.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => dispatch({ type: "toggleSkillTarget", target: target.id })}
                    className={cn(
                      "inline-flex items-center gap-1.5 rounded-md border px-2 py-1 text-[10px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent",
                      active ? "border-accent/50 bg-accent/15 text-fg" : "border-line bg-ink-900 text-muted hover:text-fg",
                    )}
                  >
                    <span
                      className={cn(
                        "flex h-3 w-3 items-center justify-center rounded-[3px] border",
                        active ? "border-accent bg-accent text-ink-950" : "border-line",
                      )}
                    >
                      {active ? <Icon name="check" className="h-2 w-2" strokeWidth={2.6} /> : null}
                    </span>
                    {target.label}
                    {target.optIn ? <span className="text-faint">opt-in</span> : null}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Eyebrow>Compile preview</Eyebrow>
            <div className="flex items-center gap-1.5">
              {compilation.valid ? (
                <Badge tone="ok" mono>
                  <Icon name="check" className="h-2.5 w-2.5" />
                  valid
                </Badge>
              ) : (
                <Badge tone="danger" mono>
                  invalid
                </Badge>
              )}
              <Badge tone="neutral" mono>
                {compilation.outputs.length} targets
              </Badge>
              <Badge tone="neutral" mono>
                {formatBytes(compilation.byteLength)}
              </Badge>
            </div>
          </div>

          {!compilation.valid ? (
            <div className="rounded-lg border border-dashed border-line px-3 py-6 text-center text-[11px] text-faint">
              {compilation.error ?? "Fix the slug to compile."}
            </div>
          ) : (
            <>
              <div className="flex flex-wrap gap-1" data-testid="compile-outputs">
                {compilation.outputs.map((output, index) => (
                  <button
                    key={`${output.target}-${output.path}`}
                    type="button"
                    aria-pressed={index === activeIndex}
                    onClick={() => setOutputIndex(index)}
                    className={cn(
                      "rounded-md border px-2 py-1 text-[10px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent",
                      index === activeIndex
                        ? "border-accent/50 bg-accent/15 text-fg"
                        : "border-line bg-ink-900 text-muted hover:text-fg",
                    )}
                  >
                    {output.label}
                  </button>
                ))}
              </div>
              {activeOutput ? (
                <div className="overflow-hidden rounded-lg border border-line bg-ink-950/90">
                  <div className="flex items-center justify-between gap-2 border-b border-line-soft bg-ink-900/70 px-2.5 py-1.5">
                    <span className="truncate font-mono text-[10px] text-muted">{activeOutput.path}</span>
                    <Badge tone="neutral" mono>
                      {activeOutput.format}
                    </Badge>
                  </div>
                  <pre
                    className="max-h-64 overflow-auto p-2.5 font-mono text-[10px] leading-relaxed"
                    style={{ color: "#cfd6e2" }}
                    data-testid="compiled-skill"
                  >
                    {activeOutput.content}
                  </pre>
                </div>
              ) : null}
              <div className="flex items-center justify-between gap-2 text-[10px] text-faint">
                <span className="font-mono">payload sha256 {shortHash(compilation.payloadSha, 12, 6)}</span>
                <span>frontmatter-first managed header</span>
              </div>
            </>
          )}

          <div className="rounded-lg border border-line-soft bg-ink-900/60 px-2.5 py-2 text-[10px] leading-relaxed text-faint">
            <span className="font-medium text-muted">Projection rule:</span> the managed header carries the SHA-256 of the payload.
            User-owned or locally edited files are skipped, and every projection is written through one WAL transaction so it
            can be undone from Safety &amp; Audit.
          </div>
          <Button variant="secondary" icon="shield" size="xs" onClick={() => dispatch({ type: "setView", view: "safety" })}>
            Stage in Safety &amp; Audit
          </Button>
        </div>
      </div>
    </Panel>
  );
}

function ShimSection() {
  const { state, dispatch } = useStudio();
  const { shims } = state;
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editCommand, setEditCommand] = useState("");
  const [editArgs, setEditArgs] = useState("");

  const startEdit = (id: string) => {
    const shim = shims.find((item) => item.id === id);
    if (!shim) return;
    setEditingId(id);
    setEditCommand(shim.command);
    setEditArgs(shim.args.join(" "));
  };

  const approvedCount = shims.filter((shim) => shim.status === "approved").length;

  return (
    <Panel className="space-y-3 px-3.5 py-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold text-fg">L3 shim approval table</h2>
          <p className="mt-0.5 text-[11px] text-faint">
            Explicit opt-in approvals bound to the command digest. Studio never executes shims.
          </p>
        </div>
        <div className="flex items-center gap-1.5">
          <Badge tone="ok" mono>
            {approvedCount} approved
          </Badge>
          <Badge tone="neutral" mono>
            {shims.length} declared
          </Badge>
        </div>
      </div>

      <div className="overflow-x-auto rounded-lg border border-line">
        <table className="w-full min-w-[760px] border-collapse text-left text-[11px]">
          <thead>
            <tr className="border-b border-line bg-ink-900/80 text-[10px] uppercase tracking-wider text-faint">
              <th className="px-3 py-2 font-medium">Shim</th>
              <th className="px-3 py-2 font-medium">Command</th>
              <th className="px-3 py-2 font-medium">Risk</th>
              <th className="px-3 py-2 font-medium">Sandbox profile</th>
              <th className="px-3 py-2 font-medium">Digest</th>
              <th className="px-3 py-2 font-medium">Status</th>
              <th className="px-3 py-2 text-right font-medium">Actions</th>
            </tr>
          </thead>
          <tbody>
            {shims.map((shim) => {
              const status = SHIM_STATUS_META[shim.status];
              const editing = editingId === shim.id;
              return (
                <Fragment key={shim.id}>
                  <tr className="border-b border-line-soft/70 align-top last:border-b-0">
                    <td className="px-3 py-2.5">
                      <div className="font-mono text-[11px] text-fg">{shim.id}</div>
                      <div className="mt-1 flex items-center gap-1">
                        <Badge tone="neutral">opt-in required</Badge>
                      </div>
                    </td>
                    <td className="max-w-[220px] px-3 py-2.5">
                      <code
                        className="block truncate font-mono text-[10px] text-muted"
                        title={`${shim.command} ${shim.args.join(" ")}`}
                      >
                        {shim.command} {shim.args.join(" ")}
                      </code>
                      <span className="mt-0.5 block font-mono text-[9px] text-faint">{shim.timeoutMs / 1000}s timeout</span>
                    </td>
                    <td className="px-3 py-2.5">
                      <Badge tone={RISK_TONE[shim.risk]} mono>
                        {shim.risk}
                      </Badge>
                    </td>
                    <td className="max-w-[160px] px-3 py-2.5">
                      <code className="block truncate font-mono text-[10px] text-muted">{shim.sandboxProfile}</code>
                    </td>
                    <td className="px-3 py-2.5">
                      <code className="font-mono text-[10px] text-faint" title={shim.digest}>
                        {shortHash(shim.digest, 10, 0)}
                      </code>
                    </td>
                    <td className="px-3 py-2.5">
                      <Badge tone={status.tone}>
                        <span
                          className={cn(
                            "h-1.5 w-1.5 rounded-full",
                            shim.status === "approved"
                              ? "bg-ok"
                              : shim.status === "auto_revoked"
                                ? "bg-warn"
                                : shim.status === "revoked"
                                  ? "bg-danger"
                                  : "bg-faint",
                          )}
                        />
                        {status.label}
                      </Badge>
                      {shim.note ? <div className="mt-1 max-w-[150px] text-[10px] leading-snug text-faint">{shim.note}</div> : null}
                    </td>
                    <td className="px-3 py-2.5">
                      <div className="flex items-center justify-end gap-1">
                        {shim.status !== "approved" ? (
                          <Button
                            size="xs"
                            variant="ok"
                            icon="check"
                            aria-label={`Approve shim ${shim.id}`}
                            onClick={() => dispatch({ type: "approveShim", id: shim.id })}
                          >
                            Approve
                          </Button>
                        ) : (
                          <Button
                            size="xs"
                            variant="danger"
                            icon="x"
                            aria-label={`Revoke shim ${shim.id}`}
                            onClick={() => dispatch({ type: "revokeShim", id: shim.id })}
                          >
                            Revoke
                          </Button>
                        )}
                        <Button
                          size="xs"
                          variant="ghost"
                          icon="code"
                          aria-label={`Edit shim ${shim.id}`}
                          onClick={() => (editing ? setEditingId(null) : startEdit(shim.id))}
                        >
                          Edit
                        </Button>
                      </div>
                    </td>
                  </tr>
                  {editing ? (
                    <tr className="border-b border-line-soft/70 bg-ink-900/60 last:border-b-0">
                      <td colSpan={7} className="px-3 py-2.5">
                        <div className="flex flex-col gap-2 md:flex-row md:items-end">
                          <label className="block flex-1">
                            <span className="text-[10px] font-medium text-muted">Command</span>
                            <input
                              aria-label={`Edit command for ${shim.id}`}
                              value={editCommand}
                              onChange={(event) => setEditCommand(event.target.value)}
                              className="field mt-1 font-mono"
                            />
                          </label>
                          <label className="block flex-[2]">
                            <span className="text-[10px] font-medium text-muted">Arguments (space-separated)</span>
                            <input
                              aria-label={`Edit args for ${shim.id}`}
                              value={editArgs}
                              onChange={(event) => setEditArgs(event.target.value)}
                              className="field mt-1 font-mono"
                            />
                          </label>
                          <div className="flex items-center gap-1.5">
                            <Button
                              size="xs"
                              variant="primary"
                              icon="check"
                              aria-label={`Save shim ${shim.id}`}
                              onClick={() => {
                                dispatch({
                                  type: "editShim",
                                  id: shim.id,
                                  command: editCommand,
                                  args: editArgs.split(/\s+/).filter(Boolean),
                                });
                                setEditingId(null);
                              }}
                            >
                              Save
                            </Button>
                            <Button size="xs" variant="ghost" onClick={() => setEditingId(null)}>
                              Cancel
                            </Button>
                          </div>
                        </div>
                        <p className="mt-1.5 text-[10px] text-faint">
                          Changing command or arguments changes the digest. An approved shim is auto-revoked and must be approved again.
                        </p>
                      </td>
                    </tr>
                  ) : null}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>

      <div className="flex items-start gap-2 rounded-lg border border-line-soft bg-ink-900/50 px-2.5 py-2 text-[10px] leading-relaxed text-faint">
        <Icon name="lock" className="mt-0.5 h-3 w-3 shrink-0 text-warn" />
        <span>
          Approval is stored in <span className="font-mono text-muted">~/.uiflow/trust.json</span> and bound to the SHA-256 digest of
          the command, args, env allowlist, timeout, risk, and sandbox profile. The runtime still requires HOOTL approval for every
          execution.
        </span>
      </div>
    </Panel>
  );
}

export function Workbench() {
  return (
    <div className="space-y-4">
      <ViewHeader
        eyebrow="UX & Skills Workbench · theme.v1.json + workflow.v1.json"
        title="UX & Skills Workbench"
        description="Tune ergonomics and shader passes that drive the Live Demo, edit one canonical skill or slash command for every agent, and approve opt-in L3 shims with digest binding."
        actions={
          <>
            <Badge tone="accent" mono>
              L1_THEME
            </Badge>
            <Badge tone="info" mono>
              L2_WORKFLOW
            </Badge>
            <Badge tone="warn" mono>
              L3_SHIM
            </Badge>
          </>
        }
      />
      <div className="grid gap-4 xl:grid-cols-2">
        <ErgonomicsSection />
        <ShaderSection />
      </div>
      <SkillsSection />
      <ShimSection />
    </div>
  );
}
