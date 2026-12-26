import { useEffect, useState } from "react";
import { isTauriRuntime, previewPackDiffNative, type NativeTargetApplyReport } from "../lib/daemon";
import { generateToolDiffs } from "../lib/packs";
import { useStudio } from "../state/StudioContext";
import { UnifiedDiff } from "./DiffView";
import { Icon } from "./icons";
import { Badge, Button, IconButton } from "./ui";

export function DiffDrawer() {
  const { state, dispatch, applyPackReal } = useStudio();
  const [selectedToolId, setSelectedToolId] = useState<string | null>(null);
  const [nativeTargets, setNativeTargets] = useState<NativeTargetApplyReport[] | null>(null);
  const [loading, setLoading] = useState(false);

  const isDraft = state.diffPackId === "__draft__";
  const pack = isDraft
    ? state.draftPack
    : (state.packs.find((p) => p.id === (state.diffPackId ?? state.selectedPackId)) ??
      state.draftPack);
  const currentPack = state.packs.find((p) => p.id === state.activePackId);
  const enabledIds = state.tools.filter((t) => t.enabled && t.detected).map((t) => t.id);

  useEffect(() => {
    if (!state.diffOpen || !isTauriRuntime()) {
      setNativeTargets(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    const BUNDLED_IDS = new Set([
      "cyberdeck-kuro",
      "cozy-matcha-lofi",
      "minimal-ink",
      "anime-sakura",
      "retro-amber-crt",
    ]);
    const shouldMaterialize = isDraft || !BUNDLED_IDS.has(pack.id);
    void (async () => {
      const res = await previewPackDiffNative(
        pack.id,
        shouldMaterialize ? pack : null,
        enabledIds,
      );
      if (cancelled) return;
      setLoading(false);
      if (res.ok) {
        setNativeTargets(res.report.targets.filter((t) => t.detected && t.status !== "skipped"));
      } else {
        setNativeTargets(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [state.diffOpen, pack.id, isDraft]);

  if (!state.diffOpen) return null;

  const fallbackDiffs = generateToolDiffs(pack, state.tools.filter((t) => t.detected), currentPack);
  const activeNative =
    nativeTargets?.find((t) => t.adapter_id === selectedToolId) ?? nativeTargets?.[0];
  const activeFallback =
    fallbackDiffs.find((d) => d.toolId === selectedToolId) ?? fallbackDiffs[0];
  const count = nativeTargets ? nativeTargets.length : fallbackDiffs.length;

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
                {nativeTargets
                  ? "Real dry-run config diffs computed against files on this PC."
                  : `Exact config updates across ${count} enabled dev tool${count === 1 ? "" : "s"}. Reversible with 1-click Undo.`}
              </p>
            </div>
          </div>
          <IconButton
            icon="x"
            label="Close diff preview"
            onClick={() => dispatch({ type: "setDiffOpen", open: false })}
          />
        </div>

        <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-[230px_1fr]">
          <aside className="overflow-y-auto border-b border-line p-2 md:border-b-0 md:border-r">
            {loading ? (
              <div className="p-3 text-xs text-muted">Computing real file diffs…</div>
            ) : nativeTargets ? (
              <div className="space-y-1">
                {nativeTargets.map((t) => {
                  const active = activeNative?.adapter_id === t.adapter_id;
                  return (
                    <button
                      key={t.adapter_id}
                      type="button"
                      onClick={() => setSelectedToolId(t.adapter_id)}
                      className={`w-full rounded-lg border px-2.5 py-2 text-left text-xs transition-colors ${
                        active
                          ? "border-accent/45 bg-ink-800 text-fg"
                          : "border-transparent text-muted hover:bg-ink-800/60 hover:text-fg"
                      }`}
                    >
                      <div className="font-medium">{t.display_name}</div>
                      <div className="mt-0.5 truncate font-mono text-[10px] text-faint">
                        {t.status} · {t.files.length} file{t.files.length === 1 ? "" : "s"}
                      </div>
                    </button>
                  );
                })}
              </div>
            ) : fallbackDiffs.length === 0 ? (
              <div className="p-3 text-xs text-muted">No tools enabled in Settings.</div>
            ) : (
              <div className="space-y-1">
                {fallbackDiffs.map((diff) => {
                  const active = activeFallback?.toolId === diff.toolId;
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
            {nativeTargets && activeNative ? (
              activeNative.preview ? (
                <pre className="max-h-[48vh] overflow-auto rounded-lg border border-line bg-ink-950 p-3 font-mono text-[11px] leading-relaxed text-fg">
                  {activeNative.preview}
                </pre>
              ) : (
                <div className="panel-inset space-y-1.5 p-4 text-xs text-muted">
                  <div className="font-medium text-fg">{activeNative.display_name}</div>
                  <p>{activeNative.note ?? "Ready to apply theme and managed hooks."}</p>
                  {activeNative.files.map((f) => (
                    <div key={f} className="font-mono text-[10.5px] text-faint">
                      {f}
                    </div>
                  ))}
                </div>
              )
            ) : activeFallback ? (
              <UnifiedDiff
                path={activeFallback.path}
                before={activeFallback.before}
                after={activeFallback.after}
                maxHeightClass="max-h-[48vh]"
              />
            ) : (
              <div className="flex h-full items-center justify-center text-xs text-muted">
                Enable a detected tool in Settings to preview diffs.
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-line px-4 py-3">
          <Badge tone="neutral" mono>
            {count} target{count === 1 ? "" : "s"} staged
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
              disabled={count === 0}
              onClick={() => void applyPackReal(isDraft ? undefined : pack.id, isDraft)}
            >
              Apply to {count} tool{count === 1 ? "" : "s"}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
