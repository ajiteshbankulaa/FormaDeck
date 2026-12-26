import { useState } from "react";
import { generateToolDiffs } from "../lib/packs";
import { useStudio } from "../state/StudioContext";
import { UnifiedDiff } from "./DiffView";
import { Icon } from "./icons";
import { Badge, Button, IconButton } from "./ui";

export function DiffDrawer() {
  const { state, dispatch } = useStudio();
  const [selectedToolId, setSelectedToolId] = useState<string | null>(null);

  if (!state.diffOpen) return null;

  const isDraft = state.diffPackId === "__draft__";
  const pack = isDraft
    ? state.draftPack
    : (state.packs.find((p) => p.id === (state.diffPackId ?? state.selectedPackId)) ??
      state.draftPack);
  const currentPack = state.packs.find((p) => p.id === state.activePackId);
  const diffs = generateToolDiffs(pack, state.tools, currentPack);
  const activeDiff = diffs.find((d) => d.toolId === selectedToolId) ?? diffs[0];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="Preview changes"
      onClick={() => dispatch({ type: "setDiffOpen", open: false })}
    >
      <div
        className="panel flex max-h-[82vh] w-full max-w-4xl flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-line px-4 py-3">
          <div className="flex items-center gap-2.5">
            <Icon name="layers" className="h-4 w-4 text-accent" />
            <div>
              <h2 className="text-sm font-semibold text-fg">Preview Changes — {pack.name}</h2>
              <p className="text-[11px] text-muted">
                Exact config updates across {diffs.length} enabled dev tool
                {diffs.length === 1 ? "" : "s"}. Reversible with 1-click Undo.
              </p>
            </div>
          </div>
          <IconButton
            icon="x"
            label="Close diff preview"
            onClick={() => dispatch({ type: "setDiffOpen", open: false })}
          />
        </div>

        <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-[220px_1fr]">
          <aside className="overflow-y-auto border-b border-line p-2 md:border-b-0 md:border-r">
            {diffs.length === 0 ? (
              <div className="p-3 text-xs text-muted">No tools enabled in Settings.</div>
            ) : (
              <div className="space-y-1">
                {diffs.map((diff) => {
                  const active = activeDiff?.toolId === diff.toolId;
                  return (
                    <button
                      key={diff.toolId}
                      type="button"
                      onClick={() => setSelectedToolId(diff.toolId)}
                      className={`w-full rounded-lg border px-2.5 py-2 text-left text-xs transition-colors ${
                        active
                          ? "border-accent/45 bg-ink-800 text-fg"
                          : "border-transparent text-muted hover:bg-ink-800/60 hover:text-fg"
                      }`}
                    >
                      <div className="font-medium">{diff.toolName}</div>
                      <div className="mt-0.5 truncate font-mono text-[10px] text-faint">
                        {diff.path}
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </aside>
          <div className="min-h-0 overflow-y-auto p-4">
            {activeDiff ? (
              <UnifiedDiff
                path={activeDiff.path}
                before={activeDiff.before}
                after={activeDiff.after}
                maxHeightClass="max-h-[48vh]"
              />
            ) : (
              <div className="flex h-full items-center justify-center text-xs text-muted">
                Enable a tool in Settings to preview diffs.
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-line px-4 py-3">
          <Badge tone="neutral" mono>
            {diffs.length} target{diffs.length === 1 ? "" : "s"} staged
          </Badge>
          <div className="flex items-center gap-2">
            <Button
              variant="ghost"
              onClick={() => dispatch({ type: "setDiffOpen", open: false })}
            >
              Cancel
            </Button>
            <Button
              variant="primary"
              icon="check"
              disabled={diffs.length === 0}
              onClick={() =>
                dispatch({
                  type: "applyPack",
                  packId: isDraft ? undefined : pack.id,
                  useDraft: isDraft,
                })
              }
            >
              Apply to {diffs.length} tool{diffs.length === 1 ? "" : "s"}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
