import { useMemo } from "react";
import { Icon } from "../components/icons";
import { PackArtwork } from "../components/PackArtwork";
import { Badge, Button, EmptyState, Eyebrow, Panel } from "../components/ui";
import { cn } from "../lib/format";
import type { PackCategory } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const CATEGORIES: Array<{ id: PackCategory; label: string }> = [
  { id: "all", label: "All" },
  { id: "featured", label: "Featured" },
  { id: "games", label: "Games" },
  { id: "anime", label: "Anime" },
  { id: "film-tv", label: "Film & TV" },
  { id: "art-style", label: "Art Styles" },
  { id: "dark", label: "Dark" },
  { id: "light", label: "Light" },
  { id: "minimal", label: "Minimal" },
  { id: "cozy", label: "Cozy" },
  { id: "retro", label: "Retro" },
  { id: "companion", label: "With Companion" },
];

export function Marketplace() {
  const { state, dispatch, applyPackReal, undoApplyReal } = useStudio();
  const detectedTools = state.tools.filter((t) => t.detected);
  const enabledDetected = detectedTools.filter((t) => t.enabled);

  const filteredPacks = useMemo(() => {
    const q = state.search.trim().toLowerCase();
    return state.packs.filter((pack) => {
      const catOk =
        state.category === "all" || pack.categories.includes(state.category);
      const qOk =
        !q ||
        pack.name.toLowerCase().includes(q) ||
        pack.tagline.toLowerCase().includes(q) ||
        pack.author.toLowerCase().includes(q);
      return catOk && qOk;
    });
  }, [state.packs, state.category, state.search]);

  const selectedPack =
    state.packs.find((p) => p.id === state.selectedPackId) ?? state.packs[0]!;
  const featuredPack = state.packs[0]!;
  const isSelectedActive = selectedPack.id === state.activePackId;
  const isPreviewingSelected = state.previewSkinPackId === selectedPack.id;

  return (
    <div
      id="panel-marketplace"
      role="tabpanel"
      aria-labelledby="tab-marketplace"
      className="animate-[var(--animate-view-in)] space-y-6"
    >
      {/* Top header + search */}
      <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <Eyebrow>Marketplace</Eyebrow>
          <h1 className="mt-1 text-2xl font-semibold tracking-tight text-fg">
            Curated Packs
          </h1>
        </div>
        <label className="relative block w-full sm:w-64">
          <Icon
            name="search"
            className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-faint"
          />
          <input
            type="search"
            aria-label="Search packs"
            placeholder="Search themes & packs…"
            value={state.search}
            onChange={(e) => dispatch({ type: "setSearch", search: e.target.value })}
            className="field pl-8"
          />
        </label>
      </div>

      {/* Category filter pills */}
      <div className="flex flex-wrap items-center gap-1.5">
        {CATEGORIES.map((cat) => {
          const active = state.category === cat.id;
          return (
            <button
              key={cat.id}
              type="button"
              aria-pressed={active}
              onClick={() => dispatch({ type: "setCategory", category: cat.id })}
              className={cn(
                "rounded-full border px-3 py-1 text-[11px] font-medium transition-colors",
                active
                  ? "border-accent bg-accent/15 text-accent-soft"
                  : "border-line bg-ink-900 text-muted hover:bg-ink-800 hover:text-fg",
              )}
            >
              {cat.label}
            </button>
          );
        })}
      </div>

      {/* Featured hero banner */}
      {state.category === "all" && !state.search.trim() ? (
        <Panel className="overflow-hidden p-5">
          <div className="grid items-center gap-6 lg:grid-cols-[1.1fr_1fr]">
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <Badge tone="accent">Featured</Badge>
                {featuredPack.id === state.activePackId ? (
                  <Badge tone="ok">Active</Badge>
                ) : null}
              </div>
              <h2 className="text-xl font-semibold tracking-tight text-fg">
                {featuredPack.name}
              </h2>
              <p className="max-w-lg text-xs leading-relaxed text-muted">
                {featuredPack.tagline}
              </p>
              <div className="flex h-2 w-48 overflow-hidden rounded-full border border-black/15">
                {Object.values(featuredPack.tokens)
                  .slice(0, 5)
                  .map((hex, idx) => (
                    <span key={`${idx}-${hex}`} className="flex-1" style={{ background: hex }} />
                  ))}
              </div>
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <Button
                  variant="primary"
                  icon="check"
                  onClick={() => void applyPackReal(featuredPack.id)}
                >
                  Apply to {enabledDetected.length} tools
                </Button>
                <Button
                  variant="secondary"
                  icon="code"
                  onClick={() =>
                    dispatch({ type: "openInEditor", packId: featuredPack.id })
                  }
                >
                  Customize
                </Button>
                <Button
                  variant="ghost"
                  icon="undo"
                  disabled={state.history.length === 0}
                  onClick={() => void undoApplyReal()}
                >
                  Undo
                </Button>
              </div>
            </div>
            <PackArtwork pack={featuredPack} />
          </div>
        </Panel>
      ) : null}

      {/* Main gallery + Quick Preview split */}
      <div className="grid items-start gap-5 xl:grid-cols-[minmax(0,1fr)_316px]">
        <section className="space-y-3">
          <div className="flex items-center justify-between">
            <Eyebrow>Curated Packs</Eyebrow>
            <span className="font-mono text-[10.5px] text-faint">
              {filteredPacks.length} pack{filteredPacks.length === 1 ? "" : "s"}
            </span>
          </div>

          {filteredPacks.length === 0 ? (
            <EmptyState
              icon="search"
              title="No matching packs"
              description="Try clearing your search or choosing another category filter."
              action={
                <Button
                  size="xs"
                  onClick={() => {
                    dispatch({ type: "setSearch", search: "" });
                    dispatch({ type: "setCategory", category: "all" });
                  }}
                >
                  Reset filters
                </Button>
              }
            />
          ) : (
            <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
              {filteredPacks.map((pack) => {
                const selected = pack.id === selectedPack.id;
                const active = pack.id === state.activePackId;
                return (
                  <button
                    key={pack.id}
                    type="button"
                    aria-pressed={selected}
                    data-testid={`pack-card-${pack.id}`}
                    onClick={() => dispatch({ type: "selectPack", packId: pack.id })}
                    className={cn(
                      "panel group flex flex-col gap-2.5 overflow-hidden p-2.5 text-left transition-all duration-150 hover:-translate-y-0.5",
                      selected && "border-accent ring-1 ring-accent",
                    )}
                  >
                    <PackArtwork pack={pack} />

                    {/* Edge-to-edge 5-color palette bar */}
                    <div className="flex h-[5px] w-full overflow-hidden rounded-full">
                      {Object.values(pack.tokens)
                        .slice(0, 5)
                        .map((hex, idx) => (
                          <span
                            key={`${idx}-${hex}`}
                            className="flex-1"
                            style={{ background: hex }}
                          />
                        ))}
                    </div>

                    {/* Clean single-line footer: Name left, tool icons right */}
                    <div className="flex w-full items-center justify-between gap-2 px-0.5 pb-0.5">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="truncate text-[13px] font-medium text-fg">
                          {pack.name}
                        </span>
                        {active ? (
                          <span
                            className="h-1.5 w-1.5 shrink-0 rounded-full bg-ok"
                            title="Active pack"
                          />
                        ) : null}
                        {pack.skin?.label ? (
                          <span className="hidden shrink-0 rounded-full border border-line bg-ink-900 px-1.5 py-0.5 text-[9.5px] font-medium text-muted sm:inline">
                            {pack.skin.label}
                          </span>
                        ) : null}
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5 text-faint">
                        <Icon name="terminal" className="h-3.5 w-3.5" />
                        <Icon name="code" className="h-3.5 w-3.5" />
                        <Icon name="bot" className="h-3.5 w-3.5" />
                        {pack.avatarId ? (
                          <Icon name="sparkles" className="h-3.5 w-3.5 text-accent" />
                        ) : null}
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </section>

        {/* Right Quick Preview panel */}
        <Panel as="aside" className="sticky top-4 space-y-4 p-4">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <Eyebrow>Quick Preview</Eyebrow>
              <h3 className="mt-1 truncate text-base font-semibold text-fg">
                {selectedPack.name}
              </h3>
              <p className="mt-0.5 text-[11px] leading-snug text-muted">
                {selectedPack.tagline}
              </p>
            </div>
            <div className="flex shrink-0 flex-col items-end gap-1">
              {isSelectedActive ? <Badge tone="ok">Active</Badge> : null}
              {selectedPack.skin?.label ? (
                <Badge tone="accent">{selectedPack.skin.label}</Badge>
              ) : null}
            </div>
          </div>

          <PackArtwork pack={selectedPack} />

          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <Eyebrow>Detected on PC ({detectedTools.length})</Eyebrow>
              <button
                type="button"
                onClick={() => dispatch({ type: "setSettingsOpen", open: true })}
                className="text-[10.5px] font-medium text-accent hover:underline"
              >
                Manage
              </button>
            </div>
            <div className="panel-inset divide-y divide-line-soft px-3 py-1">
              {detectedTools.length === 0 ? (
                <div className="py-2 text-[11px] text-faint">
                  No compatible dev tools detected yet.
                </div>
              ) : (
                detectedTools.map((tool) => {
                  const live = state.liveRunningApps.some(
                    (app) => app.toLowerCase() === tool.name.toLowerCase(),
                  );
                  return (
                    <div
                      key={tool.id}
                      className="flex items-center justify-between gap-2 py-1.5 text-[11px]"
                    >
                      <span className="flex min-w-0 items-center gap-1.5 text-fg">
                        <span
                          className={cn(
                            "h-1.5 w-1.5 shrink-0 rounded-full",
                            live ? "bg-ok" : tool.enabled ? "bg-accent" : "bg-faint/40",
                          )}
                        />
                        <span className="truncate">{tool.name}</span>
                      </span>
                      <span className="shrink-0 font-mono text-[9.5px] text-faint">
                        {live ? "running" : tool.kind}
                      </span>
                    </div>
                  );
                })
              )}
            </div>
          </div>

          <div className="space-y-2">
            <Button
              variant="primary"
              className="w-full"
              icon="check"
              disabled={enabledDetected.length === 0}
              onClick={() => void applyPackReal(selectedPack.id)}
            >
              {isSelectedActive
                ? `Re-apply to ${enabledDetected.length} tools`
                : `Apply Pack (${enabledDetected.length} tools)`}
            </Button>
            {selectedPack.skin ? (
              <Button
                variant={isPreviewingSelected ? "danger" : "secondary"}
                size="xs"
                className="w-full"
                icon={isPreviewingSelected ? "eyeOff" : "eye"}
                onClick={() =>
                  dispatch({
                    type: "setPreviewSkin",
                    packId: isPreviewingSelected ? null : selectedPack.id,
                  })
                }
              >
                {isPreviewingSelected ? "Exit Skin Preview" : "Preview Skin Live"}
              </Button>
            ) : null}
            <div className="grid grid-cols-2 gap-2">
              <Button
                variant="secondary"
                size="xs"
                icon="layers"
                onClick={() =>
                  dispatch({
                    type: "setDiffOpen",
                    open: true,
                    packId: selectedPack.id,
                  })
                }
              >
                Preview Diff
              </Button>
              <Button
                variant="secondary"
                size="xs"
                icon="code"
                onClick={() =>
                  dispatch({ type: "openInEditor", packId: selectedPack.id })
                }
              >
                Open in Editor
              </Button>
            </div>
            {state.history.length > 0 ? (
              <Button
                variant="ghost"
                size="xs"
                className="w-full"
                icon="undo"
                onClick={() => void undoApplyReal()}
              >
                Undo last apply ({state.history[0]?.packName})
              </Button>
            ) : null}
          </div>
        </Panel>
      </div>
    </div>
  );
}
