import { useEffect, useRef, useState, type DragEvent } from "react";
import { Icon } from "../components/icons";
import { Badge, Button, Eyebrow, Panel, Segmented, Slider, Toggle } from "../components/ui";
import { UnifiedPreview } from "../components/UnifiedPreview";
import { cn } from "../lib/format";
import { FONT_OPTIONS, parsePackCode, serializePack } from "../lib/packs";
import type { Density, ThemeTokens } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const TOKEN_FIELDS: Array<{ key: keyof ThemeTokens; label: string }> = [
  { key: "bg", label: "Background" },
  { key: "surface", label: "Surface" },
  { key: "accent", label: "Accent" },
  { key: "secondary", label: "Secondary" },
  { key: "text", label: "Text" },
  { key: "muted", label: "Muted" },
];

export function Editor() {
  const { state, dispatch, applyPackReal, undoApplyReal } = useStudio();
  const { draftPack, editorMode, codeFormat } = state;
  const enabledTools = state.tools.filter((t) => t.enabled && t.detected);

  const [codeText, setCodeText] = useState(() => serializePack(draftPack, codeFormat));
  const [parseError, setParseError] = useState<string | null>(null);
  const [saveName, setSaveName] = useState("");
  const [saveOpen, setSaveOpen] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const editingCodeRef = useRef(false);

  // Sync manifest code when switching formats, resetting, or editing via Visual mode.
  useEffect(() => {
    if (editingCodeRef.current) {
      editingCodeRef.current = false;
      return;
    }
    setCodeText(serializePack(draftPack, codeFormat));
    setParseError(null);
  }, [draftPack, codeFormat]);

  const handleCodeChange = (nextText: string) => {
    setCodeText(nextText);
    const result = parsePackCode(nextText, codeFormat, draftPack);
    if (result.ok) {
      setParseError(null);
      editingCodeRef.current = true;
      dispatch({ type: "updateDraft", draft: result.pack });
    } else {
      setParseError(result.error);
    }
  };

  const handleFormat = () => {
    setCodeText(serializePack(draftPack, codeFormat));
    setParseError(null);
  };

  const handleAssetFiles = (files: FileList | null) => {
    if (!files || files.length === 0) return;
    Array.from(files).forEach((file) => {
      const lower = file.name.toLowerCase();
      if (lower.endsWith(".frag") || lower.endsWith(".glsl") || lower.endsWith(".wgsl")) {
        dispatch({ type: "attachDraftAsset", kind: "shader", name: file.name });
      } else if (lower.endsWith(".zip") || lower.endsWith(".vrm") || lower.endsWith(".json")) {
        dispatch({ type: "attachDraftAsset", kind: "avatar", name: file.name });
      } else {
        dispatch({ type: "attachDraftAsset", kind: "wallpaper", name: file.name });
      }
    });
  };

  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragActive(false);
    handleAssetFiles(e.dataTransfer.files);
  };

  const lineCount = Math.max(1, codeText.split("\n").length);

  return (
    <div
      id="panel-editor"
      role="tabpanel"
      aria-labelledby="tab-editor"
      className="animate-[var(--animate-view-in)] space-y-5"
    >
      {/* Header & mode switcher */}
      <div className="flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
        <div>
          <Eyebrow>Theme Editor</Eyebrow>
          <div className="mt-1 flex flex-wrap items-center gap-2.5">
            <h1 className="text-2xl font-semibold tracking-tight text-fg">
              {draftPack.name}
            </h1>
            <Badge tone="neutral" mono>
              {draftPack.id}
            </Badge>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Segmented
            ariaLabel="Editor mode"
            value={editorMode}
            onChange={(mode) => dispatch({ type: "setEditorMode", mode })}
            options={[
              { value: "code", label: "Code", icon: "code" },
              { value: "visual", label: "Visual", icon: "sliders" },
            ]}
          />
          <Button
            variant="secondary"
            size="sm"
            icon="layers"
            onClick={() =>
              dispatch({ type: "setDiffOpen", open: true, packId: "__draft__" })
            }
          >
            Preview Diff
          </Button>
          <Button
            variant="ghost"
            size="sm"
            icon="undo"
            disabled={state.history.length === 0}
            onClick={() => void undoApplyReal()}
          >
            Undo
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              setSaveName(draftPack.name);
              setSaveOpen((v) => !v);
            }}
          >
            Save as Pack
          </Button>
          <Button
            variant="primary"
            size="sm"
            icon="check"
            onClick={() => void applyPackReal(undefined, true)}
          >
            Apply to {enabledTools.length} tools
          </Button>
        </div>
      </div>

      {/* Inline Save as Pack bar */}
      {saveOpen ? (
        <Panel className="flex flex-wrap items-center gap-2 px-4 py-3">
          <span className="text-xs font-medium text-fg">Save custom pack:</span>
          <input
            type="text"
            value={saveName}
            onChange={(e) => setSaveName(e.target.value)}
            placeholder="Pack name"
            className="field w-56"
          />
          <Button
            variant="primary"
            size="xs"
            onClick={() => {
              dispatch({ type: "saveDraftAsPack", name: saveName });
              setSaveOpen(false);
            }}
          >
            Save
          </Button>
          <Button variant="ghost" size="xs" onClick={() => setSaveOpen(false)}>
            Cancel
          </Button>
        </Panel>
      ) : null}

      {/* Main split workspace */}
      <div className="grid items-start gap-5 xl:grid-cols-[minmax(0,1.15fr)_minmax(0,0.85fr)]">
        {/* Left: Code Editor (default/primary) OR Visual Editor */}
        {editorMode === "code" ? (
          <Panel className="flex flex-col overflow-hidden" data-testid="editor-code-pane">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-2.5">
              <div className="flex items-center gap-2.5">
                <Segmented
                  ariaLabel="Manifest format"
                  size="xs"
                  value={codeFormat}
                  onChange={(format) => dispatch({ type: "setCodeFormat", format })}
                  options={[
                    { value: "json", label: "JSON" },
                    { value: "toml", label: "TOML" },
                  ]}
                />
                <span className="font-mono text-[11px] text-faint">
                  theme.v1.{codeFormat}
                </span>
                {parseError ? (
                  <Badge tone="danger">Syntax error</Badge>
                ) : (
                  <Badge tone="ok">Valid</Badge>
                )}
              </div>
              <div className="flex items-center gap-1.5">
                <Button size="xs" variant="ghost" onClick={handleFormat}>
                  Format
                </Button>
                <Button
                  size="xs"
                  variant="ghost"
                  icon="refresh"
                  onClick={() => dispatch({ type: "resetDraft" })}
                >
                  Reset
                </Button>
              </div>
            </div>

            <div className="grid min-h-[430px] grid-cols-[44px_minmax(0,1fr)] bg-ink-950 font-mono text-[12px] leading-[1.6]">
              <div
                className="select-none border-r border-line-soft bg-ink-900/60 py-3 pr-2.5 text-right text-[11px] text-faint"
                aria-hidden="true"
              >
                {Array.from({ length: lineCount }).map((_, idx) => (
                  <div key={idx}>{idx + 1}</div>
                ))}
              </div>
              <textarea
                aria-label="Theme manifest code editor"
                spellCheck={false}
                value={codeText}
                onChange={(e) => handleCodeChange(e.target.value)}
                className="h-full min-h-[430px] w-full resize-none bg-transparent p-3 text-fg focus:outline-none"
              />
            </div>

            {parseError ? (
              <div className="border-t border-danger/30 bg-danger/10 px-4 py-2 font-mono text-[11px] text-danger">
                {parseError}
              </div>
            ) : (
              <div className="flex items-center justify-between border-t border-line px-4 py-2 text-[10.5px] text-faint">
                <span>Live-synced with Visual mode & preview</span>
                <span className="font-mono">{lineCount} lines · schema v1.0.0</span>
              </div>
            )}
          </Panel>
        ) : (
          <div className="space-y-4" data-testid="editor-visual-pane">
            {/* Drag & drop asset upload zone */}
            <Panel className="p-4">
              <Eyebrow className="mb-2.5">Drag & Drop Assets</Eyebrow>
              <div
                onDragOver={(e) => {
                  e.preventDefault();
                  setDragActive(true);
                }}
                onDragLeave={() => setDragActive(false)}
                onDrop={onDrop}
                onClick={() => fileInputRef.current?.click()}
                role="button"
                tabIndex={0}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    fileInputRef.current?.click();
                  }
                }}
                className={cn(
                  "flex cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border border-dashed px-4 py-6 text-center transition-colors",
                  dragActive
                    ? "border-accent bg-accent/10"
                    : "border-line bg-ink-900/60 hover:border-accent/60 hover:bg-ink-900",
                )}
              >
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  className="hidden"
                  accept=".png,.jpg,.jpeg,.webp,.frag,.glsl,.wgsl,.zip,.vrm,.json,.yaml"
                  onChange={(e) => handleAssetFiles(e.target.files)}
                />
                <div className="flex h-9 w-9 items-center justify-center rounded-full border border-line bg-ink-800 text-accent">
                  <Icon name="upload" className="h-4 w-4" />
                </div>
                <div className="text-xs font-medium text-fg">
                  Drop wallpapers, shaders (`.frag`/`.wgsl`), or avatar packs
                </div>
                <p className="text-[11px] text-faint">
                  Click to browse files — automatically attaches to this pack
                </p>
                <div className="flex flex-wrap justify-center gap-1.5 pt-1">
                  {draftPack.wallpaperName ? (
                    <Badge tone="accent">Wallpaper: {draftPack.wallpaperName}</Badge>
                  ) : null}
                  {draftPack.shaderName ? (
                    <Badge tone="mint">Shader: {draftPack.shaderName}</Badge>
                  ) : null}
                </div>
              </div>
            </Panel>

            {/* Color tokens */}
            <Panel className="space-y-3 p-4">
              <Eyebrow>Color Tokens</Eyebrow>
              <div className="grid gap-2.5 sm:grid-cols-2">
                {TOKEN_FIELDS.map(({ key, label }) => (
                  <label
                    key={key}
                    className="panel-inset flex items-center justify-between gap-2 px-3 py-2"
                  >
                    <span className="text-xs font-medium text-fg">{label}</span>
                    <div className="flex items-center gap-2">
                      <input
                        type="color"
                        aria-label={`${label} color`}
                        value={draftPack.tokens[key]}
                        onChange={(e) =>
                          dispatch({
                            type: "updateDraftToken",
                            key,
                            value: e.target.value,
                          })
                        }
                        className="h-6 w-7 cursor-pointer rounded border border-line bg-transparent p-0"
                      />
                      <input
                        type="text"
                        aria-label={`${label} hex`}
                        value={draftPack.tokens[key]}
                        onChange={(e) =>
                          dispatch({
                            type: "updateDraftToken",
                            key,
                            value: e.target.value,
                          })
                        }
                        className="w-20 rounded border border-line bg-ink-950 px-1.5 py-0.5 font-mono text-[11px] text-fg"
                      />
                    </div>
                  </label>
                ))}
              </div>
            </Panel>

            {/* Typography & Density */}
            <div className="grid gap-4 sm:grid-cols-2">
              <Panel className="space-y-3 p-4">
                <Eyebrow>Typography</Eyebrow>
                <label className="block space-y-1">
                  <span className="text-xs font-medium text-fg">Font Family</span>
                  <select
                    aria-label="Font family"
                    value={draftPack.typography.fontFamily}
                    onChange={(e) =>
                      dispatch({
                        type: "updateDraftTypography",
                        patch: { fontFamily: e.target.value },
                      })
                    }
                    className="field"
                  >
                    {FONT_OPTIONS.map((font) => (
                      <option key={font} value={font}>
                        {font}
                      </option>
                    ))}
                  </select>
                </label>
                <Slider
                  label="Font Size"
                  value={draftPack.typography.fontSize}
                  min={11}
                  max={18}
                  step={0.5}
                  display={`${draftPack.typography.fontSize}px`}
                  onChange={(fontSize) =>
                    dispatch({
                      type: "updateDraftTypography",
                      patch: { fontSize },
                    })
                  }
                />
                <Slider
                  label="Line Height"
                  value={draftPack.typography.lineHeight}
                  min={1.2}
                  max={2.0}
                  step={0.05}
                  display={draftPack.typography.lineHeight.toFixed(2)}
                  onChange={(lineHeight) =>
                    dispatch({
                      type: "updateDraftTypography",
                      patch: { lineHeight },
                    })
                  }
                />
              </Panel>

              <Panel className="space-y-3 p-4">
                <Eyebrow>Ergonomics & Effects</Eyebrow>
                <div className="space-y-1.5">
                  <span className="text-xs font-medium text-fg">Density</span>
                  <Segmented<Density>
                    ariaLabel="Editor density"
                    size="xs"
                    className="w-full justify-between"
                    value={draftPack.ergonomics.density}
                    onChange={(density) =>
                      dispatch({
                        type: "updateDraftErgonomics",
                        patch: { density },
                      })
                    }
                    options={[
                      { value: "compact", label: "Compact" },
                      { value: "balanced", label: "Balanced" },
                      { value: "relaxed", label: "Relaxed" },
                    ]}
                  />
                </div>
                <Toggle
                  label="Subtle Scanlines"
                  checked={draftPack.effects.scanlines}
                  onChange={(scanlines) =>
                    dispatch({ type: "updateDraftEffects", patch: { scanlines } })
                  }
                />
                <Toggle
                  label="Soft Glow"
                  checked={draftPack.effects.glow}
                  onChange={(glow) =>
                    dispatch({ type: "updateDraftEffects", patch: { glow } })
                  }
                />
                <Toggle
                  label="Wallpaper Tint"
                  checked={draftPack.effects.wallpaperTint}
                  onChange={(wallpaperTint) =>
                    dispatch({
                      type: "updateDraftEffects",
                      patch: { wallpaperTint },
                    })
                  }
                />
                <Slider
                  label="Effect Intensity"
                  value={draftPack.effects.intensity}
                  min={0}
                  max={1}
                  step={0.05}
                  display={`${Math.round(draftPack.effects.intensity * 100)}%`}
                  onChange={(intensity) =>
                    dispatch({ type: "updateDraftEffects", patch: { intensity } })
                  }
                />
              </Panel>
            </div>
          </div>
        )}

        {/* Right: Live Unified Preview + Synced Tools */}
        <div className="space-y-4">
          <Panel className="space-y-3 p-4">
            <div className="flex items-center justify-between">
              <Eyebrow>Live Unified Preview</Eyebrow>
              <Badge tone="accent" mono>
                {draftPack.name}
              </Badge>
            </div>
            <UnifiedPreview
              pack={draftPack}
              agentLabel="Claude Code · Live preview"
            />
          </Panel>

          <Panel className="space-y-2 p-4">
            <div className="flex items-center justify-between">
              <Eyebrow>Synced Tools ({enabledTools.length})</Eyebrow>
              <Button
                size="xs"
                variant="ghost"
                onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
              >
                Manage
              </Button>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {state.tools.map((tool) => (
                <button
                  key={tool.id}
                  type="button"
                  aria-pressed={tool.enabled}
                  onClick={() => dispatch({ type: "toggleTool", toolId: tool.id })}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors",
                    tool.enabled
                      ? "border-accent/50 bg-accent/12 text-fg"
                      : "border-line bg-ink-900 text-faint hover:text-muted",
                  )}
                >
                  <span
                    className={cn(
                      "h-1.5 w-1.5 rounded-full",
                      tool.enabled ? "bg-ok" : "bg-faint/50",
                    )}
                  />
                  {tool.name}
                </button>
              ))}
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
