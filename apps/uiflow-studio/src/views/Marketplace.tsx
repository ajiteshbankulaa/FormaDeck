import { useMemo } from "react";
import { Icon } from "../components/icons";
import { Badge, Button, EmptyState, Eyebrow, Panel } from "../components/ui";
import { UnifiedPreview } from "../components/UnifiedPreview";
import { cn } from "../lib/format";
import type { PackCategory } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const CATEGORIES: Array<{ id: PackCategory; label: string }> = [
  { id: "all", label: "All" },
  { id: "featured", label: "Featured" },
  { id: "dark", label: "Dark" },
  { id: "light", label: "Light" },
  { id: "minimal", label: "Minimal" },
  { id: "cozy", label: "Cozy" },
  { id: "retro", label: "Retro" },
  { id: "companion", label: "With Companion" },
];

export function Marketplace() {
  const { state, dispatch } = useStudio();
  const enabledTools = state.tools.filter((t) => t.enabled);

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
            Unified Workspace Packs
          </h1>
          <p className="mt-1 text-xs text-muted">
            One click applies matching colors, fonts, ergonomics, and companions across your dev tools.
          </p>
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
              <Badge tone="accent">Featured Pack</Badge>
              <h2 className="text-xl font-semibold tracking-tight text-fg">
                {featuredPack.name}
              </h2>
              <p className="max-w-lg text-xs leading-relaxed text-muted">
                {featuredPack.tagline}
              </p>
              <div className="flex h-2.5 w-44 overflow-hidden rounded-full border border-black/15">
                {Object.values(featuredPack.tokens)
                  .slice(0, 5)
                  .map((hex) => (
                    <span key={hex} className="flex-1" style={{ background: hex }} />
                  ))}
              </div>
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <Button
                  variant="primary"
                  icon="check"
                  onClick={() =>
                    dispatch({ type: "applyPack", packId: featuredPack.id })
                  }
                >
                  Apply to {enabledTools.length} tools
                </Button>
                <Button
                  variant="secondary"
                  icon="code"
                  onClick={() =>
                    dispatch({ type: "openInEditor", packId: featuredPack.id })
                  }
                >
                  Customize in Editor
                </Button>
                <Button
                  variant="ghost"
                  icon="undo"
                  disabled={state.history.length === 0}
                  onClick={() => dispatch({ type: "undoApply" })}
                >
                  Undo
                </Button>
              </div>
            </div>
            <UnifiedPreview
              pack={featuredPack}
              compact
              agentLabel="Claude Code · Synced"
            />
          </div>
        </Panel>
      ) : null}

      {/* Main gallery + Quick Preview split */}
      <div className="grid items-start gap-5 xl:grid-cols-[minmax(0,1fr)_320px]">
        <section className="space-y-3">
          <div className="flex items-center justify-between">
            <Eyebrow>Curated Packs ({filteredPacks.length})</Eyebrow>
            <span className="text-[11px] text-faint">Marketplace sync ready</span>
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
                      "panel group flex flex-col gap-3 p-3 text-left transition-all hover:-translate-y-0.5",
                      selected && "ring-1 ring-accent border-accent",
                    )}
                  >
                    <UnifiedPreview
                      pack={pack}
                      compact
                      className="pointer-events-none"
                    />
                    <div className="flex h-2 w-full overflow-hidden rounded-full border border-black/10">
                      {Object.values(pack.tokens)
                        .slice(0, 5)
                        .map((hex) => (
                          <span
                            key={hex}
                            className="flex-1"
                            style={{ background: hex }}
                          />
                        ))}
                    </div>
                    <div className="w-full space-y-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate text-sm font-semibold text-fg">
                          {pack.name}
                        </span>
                        {active ? (
                          <Badge tone="ok">Active</Badge>
                        ) : pack.avatarId ? (
                          <Badge tone="accent">+Pet</Badge>
                        ) : null}
                      </div>
                      <p className="line-clamp-2 text-[11px] leading-snug text-muted">
                        {pack.tagline}
                      </p>
                      <div className="flex items-center gap-1.5 pt-1 text-[10px] text-faint">
                        <Icon name="terminal" className="h-3 w-3" />
                        <Icon name="code" className="h-3 w-3" />
                        <Icon name="bot" className="h-3 w-3" />
                        <span className="ml-auto font-mono">{pack.author}</span>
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
            <div>
              <Eyebrow>Quick Preview</Eyebrow>
              <h3 className="mt-1 text-base font-semibold text-fg">
                {selectedPack.name}
              </h3>
              <p className="mt-0.5 text-[11px] text-muted">
                {selectedPack.tagline}
              </p>
            </div>
            {isSelectedActive ? <Badge tone="ok">Active</Badge> : null}
          </div>

          <UnifiedPreview pack={selectedPack} compact />

          <div className="space-y-2">
            <Eyebrow>Synced Targets ({enabledTools.length})</Eyebrow>
            <div className="panel-inset divide-y divide-line-soft px-3 py-1">
              {enabledTools.slice(0, 5).map((tool) => (
                <div
                  key={tool.id}
                  className="flex items-center justify-between py-1.5 text-[11px]"
                >
                  <span className="text-fg">{tool.name}</span>
                  <span className="font-mono text-[10px] text-muted">
                    {tool.kind}
                  </span>
                </div>
              ))}
              {enabledTools.length > 5 ? (
                <div className="py-1.5 text-[10px] text-faint">
                  +{enabledTools.length - 5} more enabled in Settings
                </div>
              ) : null}
            </div>
          </div>

          <div className="space-y-2">
            <Button
              variant="primary"
              className="w-full"
              icon="check"
              onClick={() =>
                dispatch({ type: "applyPack", packId: selectedPack.id })
              }
            >
              {isSelectedActive
                ? `Re-apply to ${enabledTools.length} tools`
                : `Apply Pack (${enabledTools.length} tools)`}
            </Button>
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
                onClick={() => dispatch({ type: "undoApply" })}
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
