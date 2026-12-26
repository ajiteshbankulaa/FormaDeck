import { useMemo, useRef, useState, type DragEvent } from "react";
import { Companion } from "../components/Companion";
import { Icon } from "../components/icons";
import { Badge, Button, EmptyState, Eyebrow, Panel, Segmented, ViewHeader, type Tone } from "../components/ui";
import { cn, formatBytes, humanizeState, shortHash } from "../lib/format";
import { SAMPLE_FILES } from "../lib/importer";
import type { AvatarFormatFilter, AvatarFormatKey, AvatarModel, DroppedFile } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const FORMAT_ORDER: AvatarFormatKey[] = ["sprite_8x9", "webp", "apng", "lottie", "vrm_3d", "live2d", "clawd"];

const FORMAT_META: Record<AvatarFormatKey, { label: string; accent: string; kind: string }> = {
  sprite_8x9: { label: "sprite_8x9", accent: "#8b93ff", kind: "Petdex atlas" },
  webp: { label: "webp", accent: "#5eead4", kind: "Animated frames" },
  apng: { label: "apng", accent: "#67b7ff", kind: "Animated frames" },
  lottie: { label: "lottie", accent: "#c4a1ff", kind: "Vector Lottie" },
  vrm_3d: { label: "vrm_3d", accent: "#f5b955", kind: "VRM 3D" },
  live2d: { label: "live2d", accent: "#ff9bb3", kind: "Live2D Cubism" },
  clawd: { label: "clawd", accent: "#4ade80", kind: "Clawd theme" },
};

function ModelPreview({ format, hero = false }: { format: AvatarFormatKey; hero?: boolean }) {
  const meta = FORMAT_META[format];
  const box = hero ? "h-44" : "h-32";
  return (
    <div
      className={cn("relative flex w-full items-center justify-center overflow-hidden rounded-lg border border-line-soft", box)}
      style={{
        background: `radial-gradient(120% 120% at 50% 0%, ${meta.accent}24 0%, rgba(10,11,14,0.9) 55%, #08090b 100%)`,
      }}
      aria-hidden="true"
    >
      <div className="grid-stage pointer-events-none absolute inset-0 opacity-60" />
      {format === "sprite_8x9" ? (
        <div className="relative grid grid-cols-8 gap-[3px]">
          {Array.from({ length: 72 }).map((_, index) => {
            const row = Math.floor(index / 8);
            const col = index % 8;
            const lit = (row * 7 + col * 5 + (index % 3)) % 7 < 3;
            const bright = row === 2 && (col === 2 || col === 5);
            return (
              <span
                key={index}
                className={cn("block rounded-[2px]", hero ? "h-2.5 w-2.5" : "h-2 w-2")}
                style={{
                  background: bright ? meta.accent : lit ? `${meta.accent}80` : "rgba(154,163,178,0.14)",
                  boxShadow: bright ? `0 0 8px ${meta.accent}` : undefined,
                }}
              />
            );
          })}
          <span className="absolute inset-y-0 left-1/2 w-px animate-pulse bg-white/25" />
        </div>
      ) : null}

      {format === "clawd" ? (
        <div className="relative flex items-center gap-3">
          <Companion state="idle" size={hero ? 108 : 82} />
          <div className="flex flex-col gap-1.5">
            {["#4ade80", "#f5b955", "#8b93ff", "#5eead4"].map((color) => (
              <span key={color} className="h-2.5 w-2.5 rounded-full" style={{ background: color }} />
            ))}
          </div>
        </div>
      ) : null}

      {format === "webp" || format === "apng" ? (
        <div className="relative h-full w-full">
          {[-7, 0, 7].map((rotate, index) => (
            <div
              key={rotate}
              className="absolute left-1/2 top-1/2 h-16 w-24 -translate-x-1/2 -translate-y-1/2 rounded-lg border bg-ink-900/80"
              style={{
                borderColor: `${meta.accent}${index === 1 ? "cc" : "55"}`,
                transform: `translate(-50%, -50%) rotate(${rotate}deg) translateY(${index === 1 ? 0 : index === 0 ? 4 : -4}px)`,
                boxShadow: index === 1 ? `0 0 24px -8px ${meta.accent}` : undefined,
              }}
            >
              {index === 1 ? (
                <div className="flex h-full items-center justify-center gap-1">
                  {[0, 1, 2, 3].map((bar) => (
                    <span
                      key={bar}
                      className="w-1 rounded-full bg-current"
                      style={{
                        height: 12 + ((bar * 5 + (hero ? 6 : 3)) % 18),
                        color: meta.accent,
                        opacity: 0.85,
                      }}
                    />
                  ))}
                </div>
              ) : null}
            </div>
          ))}
          <span className="absolute bottom-2 right-2 rounded border border-line bg-ink-900/90 px-1.5 py-0.5 font-mono text-[9px] uppercase text-muted">
            {format}
          </span>
        </div>
      ) : null}

      {format === "lottie" ? (
        <div className="relative flex items-center justify-center">
          <svg viewBox="0 0 120 120" className={hero ? "h-32 w-32" : "h-24 w-24"}>
            <circle cx="60" cy="60" r="42" fill="none" stroke={`${meta.accent}33`} strokeWidth="8" />
            <circle
              cx="60"
              cy="60"
              r="42"
              fill="none"
              stroke={meta.accent}
              strokeWidth="4"
              strokeLinecap="round"
              strokeDasharray="90 174"
              className="anim-orbit"
            />
            <circle cx="60" cy="60" r="24" fill="none" stroke={`${meta.accent}55`} strokeWidth="2" strokeDasharray="4 6" />
            <circle cx="60" cy="60" r="9" fill={meta.accent} opacity="0.85" />
            <path d="M60 10l4 8-4 8-4-8z" fill={meta.accent} className="anim-orbit" />
          </svg>
          <span className="absolute -bottom-3 font-mono text-[9px] uppercase tracking-widest text-faint">vector</span>
        </div>
      ) : null}

      {format === "vrm_3d" ? (
        <div className="relative flex items-center justify-center">
          <svg viewBox="0 0 120 120" className={cn("anim-float", hero ? "h-36 w-36" : "h-24 w-24")}>
            <g fill="none" stroke={meta.accent} strokeWidth="1.6" strokeLinejoin="round">
              <path d="M60 16l34 20v44L60 100 26 80V36z" opacity="0.55" />
              <path d="M60 16v84M26 36l68 44M94 36L26 80" opacity="0.35" />
              <path d="M42 46l18-10 18 10v22L60 78 42 68z" fill={`${meta.accent}18`} />
              <circle cx="53" cy="56" r="2.4" fill={meta.accent} />
              <circle cx="67" cy="56" r="2.4" fill={meta.accent} />
              <path d="M53 67q7 5 14 0" strokeLinecap="round" />
            </g>
            <ellipse cx="60" cy="103" rx="26" ry="4" fill="#000" opacity="0.4" />
          </svg>
          <span className="absolute bottom-0 right-0 font-mono text-[9px] uppercase text-faint">vrm</span>
        </div>
      ) : null}

      {format === "live2d" ? (
        <div className="relative flex items-center justify-center">
          <svg viewBox="0 0 140 120" className={cn("anim-drift", hero ? "h-36 w-40" : "h-24 w-28")}>
            <defs>
              <radialGradient id={`live2d-glow-${hero ? "h" : "c"}`} cx="50%" cy="35%" r="70%">
                <stop offset="0%" stopColor={meta.accent} stopOpacity="0.5" />
                <stop offset="100%" stopColor={meta.accent} stopOpacity="0.05" />
              </radialGradient>
            </defs>
            <ellipse cx="70" cy="58" rx="34" ry="42" fill={`url(#live2d-glow-${hero ? "h" : "c"})`} stroke={meta.accent} strokeOpacity="0.6" />
            <ellipse cx="52" cy="52" rx="12" ry="20" fill={meta.accent} fillOpacity="0.2" stroke={meta.accent} strokeOpacity="0.5" />
            <ellipse cx="88" cy="52" rx="12" ry="20" fill={meta.accent} fillOpacity="0.2" stroke={meta.accent} strokeOpacity="0.5" />
            <path d="M50 42q20-18 40 0" fill="none" stroke={meta.accent} strokeOpacity="0.8" strokeWidth="2" />
            <circle cx="58" cy="58" r="3" fill={meta.accent} />
            <circle cx="82" cy="58" r="3" fill={meta.accent} />
            <path d="M63 74q7 5 14 0" fill="none" stroke={meta.accent} strokeWidth="2" strokeLinecap="round" />
            <g stroke={meta.accent} strokeOpacity="0.25" strokeWidth="0.7">
              <path d="M36 58h68M70 16v84M44 30l52 56M96 30L44 86" />
            </g>
          </svg>
          <span className="absolute bottom-0 right-0 font-mono text-[9px] uppercase text-faint">cubism</span>
        </div>
      ) : null}

      <span
        className="pointer-events-none absolute inset-x-0 top-0 h-px"
        style={{ background: `linear-gradient(90deg, transparent, ${meta.accent}99, transparent)` }}
      />
    </div>
  );
}

function sourceBadge(model: AvatarModel): { tone: Tone; label: string } {
  if (model.source === "local") return { tone: "neutral", label: model.imported ? "Imported" : "Local" };
  return model.verified ? { tone: "ok", label: "Signed" } : { tone: "warn", label: "Unsigned" };
}

async function readFileText(file: File): Promise<string | undefined> {
  try {
    if (typeof file.text === "function") return await file.text();
  } catch {
    // fall through to FileReader
  }
  return new Promise((resolve) => {
    try {
      const reader = new FileReader();
      reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : undefined);
      reader.onerror = () => resolve(undefined);
      reader.readAsText(file);
    } catch {
      resolve(undefined);
    }
  });
}

export function AvatarHub() {
  const { state, dispatch } = useStudio();
  const { hub } = state;
  const [dragOver, setDragOver] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);

  const counts = useMemo(() => {
    const map: Record<string, number> = { all: hub.models.length };
    for (const model of hub.models) {
      map[model.format] = (map[model.format] ?? 0) + 1;
    }
    return map;
  }, [hub.models]);

  const filtered = useMemo(() => {
    const query = hub.query.trim().toLowerCase();
    return hub.models.filter((model) => {
      if (hub.formatFilter !== "all" && model.format !== hub.formatFilter) return false;
      if (hub.sourceFilter !== "all" && model.source !== hub.sourceFilter) return false;
      if (!query) return true;
      return [model.id, model.name, model.author, model.description, model.format, ...model.tags]
        .join(" ")
        .toLowerCase()
        .includes(query);
    });
  }, [hub.models, hub.formatFilter, hub.sourceFilter, hub.query]);

  const selected = hub.models.find((model) => model.id === hub.selectedId) ?? filtered[0] ?? null;
  const signedCount = hub.models.filter((model) => model.source === "registry" && model.verified).length;
  const localCount = hub.models.filter((model) => model.source === "local").length;

  const handleFiles = async (files: ArrayLike<File> | null | undefined) => {
    if (!files || files.length === 0) return;
    const list = Array.from(files);
    const dropped: DroppedFile[] = await Promise.all(
      list.map(async (file) => {
        const ext = file.name.split(".").pop()?.toLowerCase() ?? "";
        const needsText = ["json", "yaml", "yml"].includes(ext);
        const text = needsText ? await readFileText(file) : undefined;
        return { name: file.name, text, size: file.size };
      }),
    );
    dispatch({ type: "importDroppedFiles", files: dropped });
  };

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setDragOver(false);
    void handleFiles(event.dataTransfer?.files ?? null);
  };

  return (
    <div className="space-y-4">
      <ViewHeader
        eyebrow="Avatar Model Hub · avatar.v1.json"
        title="Avatar Model Hub"
        description="Browse local packs and the GitHub-hosted registry across all six Avatar formats. Filter by source or format, inspect manifests, and drop Petdex, Clawd, or Base16 files to import."
        actions={
          <>
            <Badge tone="accent" mono>{hub.models.length} models</Badge>
            <Badge tone="ok" mono>{signedCount} signed</Badge>
            <Badge tone="neutral" mono>{localCount} local</Badge>
          </>
        }
      />

      <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_320px]">
        <div className="min-w-0 space-y-4">
          {/* Filters */}
          <Panel className="space-y-3 px-3.5 py-3">
            <div className="flex flex-col gap-3 md:flex-row md:items-center md:justify-between">
              <div className="relative w-full md:max-w-xs">
                <Icon name="search" className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-faint" />
                <input
                  value={hub.query}
                  onChange={(event) => dispatch({ type: "setAvatarQuery", query: event.target.value })}
                  aria-label="Search avatar models"
                  placeholder="Search models, authors, tags…"
                  className="field pl-8"
                />
              </div>
              <Segmented
                ariaLabel="Filter by source"
                value={hub.sourceFilter}
                onChange={(source) => dispatch({ type: "setAvatarSourceFilter", source })}
                options={[
                  { value: "all", label: "All sources" },
                  { value: "local", label: "Local", icon: "monitor" },
                  { value: "registry", label: "GitHub registry", icon: "branch" },
                ]}
              />
            </div>
            <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filter by format">
              {(["all", ...FORMAT_ORDER] as AvatarFormatFilter[]).map((format) => {
                const active = hub.formatFilter === format;
                const label = format === "all" ? "All formats" : FORMAT_META[format].label;
                return (
                  <button
                    key={format}
                    type="button"
                    aria-pressed={active}
                    onClick={() => dispatch({ type: "setAvatarFormatFilter", format })}
                    className={cn(
                      "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 font-mono text-[10px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent",
                      active
                        ? "border-accent/60 bg-accent/15 text-fg"
                        : "border-line bg-ink-900 text-muted hover:border-ink-700 hover:text-fg",
                    )}
                  >
                    {format !== "all" ? (
                      <span className="h-1.5 w-1.5 rounded-full" style={{ background: FORMAT_META[format].accent }} />
                    ) : null}
                    {label}
                    <span className="text-faint">{counts[format] ?? 0}</span>
                  </button>
                );
              })}
            </div>
          </Panel>

          {/* Model grid */}
          {filtered.length === 0 ? (
            <EmptyState
              icon="search"
              title="No models match these filters"
              description="Clear the search or pick another format. Imported models appear here as soon as their manifest validates."
              action={
                <Button
                  size="xs"
                  onClick={() => {
                    dispatch({ type: "setAvatarQuery", query: "" });
                    dispatch({ type: "setAvatarFormatFilter", format: "all" });
                    dispatch({ type: "setAvatarSourceFilter", source: "all" });
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <div className="grid gap-3 sm:grid-cols-2 2xl:grid-cols-3" data-testid="model-grid">
              {filtered.map((model) => {
                const meta = FORMAT_META[model.format];
                const badge = sourceBadge(model);
                const isSelected = selected?.id === model.id;
                const isCompanion = hub.companionId === model.id;
                return (
                  <button
                    key={model.id}
                    type="button"
                    aria-pressed={isSelected}
                    aria-label={`Inspect ${model.name}`}
                    onClick={() => dispatch({ type: "selectAvatarModel", id: model.id })}
                    className={cn(
                      "panel group flex flex-col gap-2.5 p-3 text-left transition-all duration-200 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
                      isSelected
                        ? "border-accent/60 shadow-[0_0_0_1px_rgba(139,147,255,0.22),0_18px_40px_-24px_rgba(139,147,255,0.35)]"
                        : "hover:-translate-y-0.5 hover:border-ink-700",
                    )}
                  >
                    <ModelPreview format={model.format} />
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-[13px] font-semibold text-fg">{model.name}</span>
                          {model.source === "registry" && model.verified ? (
                            <Icon name="shield" className="h-3 w-3 shrink-0 text-ok" />
                          ) : null}
                        </div>
                        <div className="mt-0.5 truncate text-[11px] text-faint">
                          {model.author} · v{model.version}
                        </div>
                      </div>
                      <Badge tone={badge.tone}>{badge.label}</Badge>
                    </div>
                    <p className="line-clamp-2 text-[11px] leading-relaxed text-muted">{model.description}</p>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Badge tone="accent" mono>{meta.label}</Badge>
                      <Badge tone="neutral" mono>{meta.kind}</Badge>
                      {isCompanion ? <Badge tone="mint">companion</Badge> : null}
                      {model.imported ? <Badge tone="info">imported</Badge> : null}
                    </div>
                    <div className="mt-auto flex items-center justify-between border-t border-line-soft pt-2 text-[10px] text-faint">
                      <span className="font-mono">{model.states.length} states</span>
                      <span className="font-mono">{formatBytes(model.sizeBytes)}</span>
                      <span className="font-mono">{model.license}</span>
                    </div>
                  </button>
                );
              })}
            </div>
          )}

          {/* Importer */}
          <Panel className="space-y-3 px-3.5 py-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <div className="flex items-center gap-2">
                  <span className="flex h-6 w-6 items-center justify-center rounded-md border border-mint/30 bg-mint/10 text-mint">
                    <Icon name="upload" className="h-3.5 w-3.5" />
                  </span>
                  <h2 className="text-xs font-semibold text-fg">Local importer</h2>
                </div>
                <p className="mt-1 text-[11px] leading-relaxed text-muted">
                  Drag-and-drop <span className="font-mono text-muted">pet.json</span> (+ sheet PNG),{" "}
                  <span className="font-mono text-muted">theme.json</span> (Clawd), or a Base16{" "}
                  <span className="font-mono text-muted">*.yaml</span> palette. Manifests are validated before they enter the hub.
                </p>
              </div>
              <div className="flex items-center gap-1.5">
                <Button icon="sparkles" size="xs" onClick={() => dispatch({ type: "importDroppedFiles", files: SAMPLE_FILES })}>
                  Try sample drop
                </Button>
                <Button icon="upload" size="xs" onClick={() => fileInput.current?.click()}>
                  Choose files
                </Button>
                <input
                  ref={fileInput}
                  type="file"
                  multiple
                  accept=".json,.yaml,.yml,.png,.webp,.apng"
                  aria-label="Choose avatar or palette files"
                  className="hidden"
                  onChange={(event) => {
                    void handleFiles(event.target.files);
                    event.target.value = "";
                  }}
                />
              </div>
            </div>

            <div
              onDragOver={(event) => {
                event.preventDefault();
                setDragOver(true);
              }}
              onDragLeave={() => setDragOver(false)}
              onDrop={onDrop}
              data-testid="import-dropzone"
              className={cn(
                "flex flex-col items-center justify-center gap-1.5 rounded-lg border border-dashed px-4 py-5 text-center transition-colors",
                dragOver ? "border-accent bg-accent/10" : "border-line bg-ink-900/50",
              )}
            >
              <Icon name="upload" className={cn("h-4 w-4", dragOver ? "text-accent-soft" : "text-faint")} />
              <div className="text-[11px] font-medium text-muted">Drop Petdex / Clawd / Base16 files here</div>
              <div className="font-mono text-[10px] text-faint">accepts .json · .yaml · .yml · .png · .webp · .apng</div>
            </div>

            {hub.importLog.length > 0 ? (
              <div className="space-y-1" data-testid="import-log">
                <Eyebrow>Import log</Eyebrow>
                {hub.importLog.map((entry) => (
                  <div
                    key={entry.id}
                    className="flex items-start gap-2 rounded-md border border-line-soft bg-ink-900/70 px-2.5 py-1.5 text-[11px]"
                  >
                    <span
                      className={cn(
                        "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full",
                        entry.ok ? "bg-ok/15 text-ok" : "bg-danger/15 text-danger",
                      )}
                    >
                      <Icon name={entry.ok ? "check" : "x"} className="h-2.5 w-2.5" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate font-mono text-[10px] text-muted">{entry.file}</span>
                        <Badge tone={entry.ok ? "ok" : "danger"} mono>{entry.kind}</Badge>
                      </div>
                      <div className="mt-0.5 text-[11px] leading-snug text-faint">{entry.message}</div>
                    </div>
                  </div>
                ))}
              </div>
            ) : null}

            {hub.importedThemes.length > 0 ? (
              <div className="space-y-2" data-testid="imported-themes">
                <Eyebrow>Imported Base16 themes</Eyebrow>
                <div className="grid gap-2 sm:grid-cols-2">
                  {hub.importedThemes.map((theme) => (
                    <div key={theme.id} className="rounded-lg border border-line bg-ink-900/70 p-2.5">
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate text-[11px] font-medium text-fg">{theme.name}</span>
                        <Badge tone="accent" mono>{theme.variant}</Badge>
                      </div>
                      <div className="mt-2 flex h-5 overflow-hidden rounded">
                        {theme.swatches.slice(0, 16).map((swatch, index) => (
                          <span key={`${swatch}-${index}`} className="flex-1" style={{ background: swatch }} />
                        ))}
                      </div>
                      <div className="mt-1.5 font-mono text-[9px] text-faint">{theme.swatches.length} swatches · text.ansi ready</div>
                    </div>
                  ))}
                </div>
              </div>
            ) : null}
          </Panel>
        </div>

        {/* Detail panel */}
        <div className="min-w-0 space-y-4">
          {selected ? (
            <Panel className="sticky top-20 overflow-hidden" as="aside">
              <div className="flex items-center justify-between border-b border-line-soft px-3.5 py-2.5">
                <div className="flex items-center gap-2">
                  <Icon name="cube" className="h-3.5 w-3.5 text-accent-soft" />
                  <span className="text-xs font-semibold text-fg">Model inspector</span>
                </div>
                <Badge tone="accent" mono>{selected.format}</Badge>
              </div>
              <div className="space-y-3 px-3.5 py-3.5">
                <ModelPreview format={selected.format} hero />
                <div>
                  <div className="flex items-center gap-1.5">
                    <h2 className="text-base font-semibold tracking-tight text-fg">{selected.name}</h2>
                    {selected.source === "registry" && selected.verified ? (
                      <Icon name="shield" className="h-3.5 w-3.5 text-ok" />
                    ) : null}
                  </div>
                  <div className="mt-0.5 text-[11px] text-faint">
                    {selected.author} · v{selected.version} · {selected.license}
                  </div>
                </div>
                <p className="text-[11px] leading-relaxed text-muted">{selected.description}</p>

                <div className="flex flex-wrap gap-1.5">
                  <Badge tone={selected.source === "local" ? "neutral" : selected.verified ? "ok" : "warn"}>
                    {selected.source === "local" ? (selected.imported ? "Local · imported" : "Local pack") : selected.verified ? "Registry · signed" : "Registry · unsigned"}
                  </Badge>
                  {selected.registry ? <Badge tone="neutral" mono>{selected.registry}</Badge> : null}
                  <Badge tone="neutral" mono>{selected.formatDetail}</Badge>
                </div>

                <div className="panel-inset divide-y divide-line-soft/70 px-2.5 py-1">
                  {Object.entries(selected.spec).map(([key, value]) => (
                    <div key={key} className="flex items-center justify-between gap-3 py-1.5 text-[11px]">
                      <span className="font-mono text-faint">{key}</span>
                      <span className="truncate font-mono text-muted">{String(value)}</span>
                    </div>
                  ))}
                  <div className="flex items-center justify-between gap-3 py-1.5 text-[11px]">
                    <span className="font-mono text-faint">hit_box</span>
                    <span className="font-mono text-muted">
                      {selected.hitBox.width}×{selected.hitBox.height} @ {selected.hitBox.anchorX}/{selected.hitBox.anchorY}
                    </span>
                  </div>
                </div>

                <div>
                  <Eyebrow>States ({selected.states.length})</Eyebrow>
                  <div className="mt-1.5 flex flex-wrap gap-1">
                    {selected.states.map((avatarState) => (
                      <span key={avatarState} className="rounded border border-line-soft bg-ink-900 px-1.5 py-0.5 font-mono text-[10px] text-muted">
                        {humanizeState(avatarState)}
                      </span>
                    ))}
                  </div>
                </div>

                <div>
                  <Eyebrow>Integrity</Eyebrow>
                  <div className="mt-1.5 break-all rounded-md border border-line-soft bg-ink-900/70 px-2 py-1.5 font-mono text-[10px] leading-relaxed text-faint">
                    sha256:{shortHash(selected.sha256, 16, 8)}
                    <div className="mt-0.5 text-[9px] text-faint/70">{selected.sha256}</div>
                  </div>
                </div>

                <div className="flex flex-col gap-1.5 pt-1">
                  <Button
                    variant={hub.companionId === selected.id ? "secondary" : "primary"}
                    icon={hub.companionId === selected.id ? "check" : "ghosts"}
                    onClick={() => dispatch({ type: "setCompanion", id: selected.id })}
                    disabled={hub.companionId === selected.id}
                    className="w-full"
                  >
                    {hub.companionId === selected.id ? "Active companion" : "Set as companion"}
                  </Button>
                  <Button
                    variant="ghost"
                    icon="play"
                    className="w-full"
                    onClick={() => {
                      dispatch({ type: "setCompanion", id: selected.id });
                      dispatch({ type: "setView", view: "demo" });
                    }}
                  >
                    Open in Live Demo
                  </Button>
                </div>
              </div>
            </Panel>
          ) : (
            <Panel className="p-4">
              <EmptyState
                icon="cube"
                title="Select a model"
                description="Pick any local or registry model to inspect its manifest, states, hit box, and integrity digest."
              />
            </Panel>
          )}
        </div>
      </div>
    </div>
  );
}
