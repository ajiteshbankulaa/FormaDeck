import { useRef, useState, type ChangeEvent } from "react";
import { AvatarGlyph } from "../components/FloatingCompanion";
import { Icon } from "../components/icons";
import { Badge, Button, Eyebrow, Panel, Segmented, Slider, Toggle } from "../components/ui";
import { cn, humanizeState } from "../lib/format";
import { SOURCE_META } from "../lib/packs";
import {
  AVATAR_STATES,
  type AvatarState,
  type CompanionCorner,
  type CompanionPreset,
  type SourceKey,
} from "../lib/types";
import { useStudio } from "../state/StudioContext";

const CORNERS: Array<{ id: CompanionCorner; label: string; pos: string }> = [
  { id: "top-left", label: "Top left", pos: "left-2 top-2" },
  { id: "top-right", label: "Top right", pos: "right-2 top-2" },
  { id: "bottom-left", label: "Bottom left", pos: "bottom-2 left-2" },
  { id: "bottom-right", label: "Bottom right", pos: "bottom-2 right-2" },
];

export function CompanionView() {
  const { state, dispatch } = useStudio();
  const { companion } = state;
  const fileRef = useRef<HTMLInputElement | null>(null);
  const [addingRule, setAddingRule] = useState(false);
  const [newSource, setNewSource] = useState<SourceKey>("terminals");
  const [newTrigger, setNewTrigger] = useState("Long command finishes");
  const [newState, setNewState] = useState<AvatarState>("success");
  const [newBubble, setNewBubble] = useState("All done!");

  const activePreset: CompanionPreset =
    companion.characterEnabled && companion.edgeDrawerEnabled
      ? "both"
      : companion.characterEnabled
        ? "character"
        : companion.edgeDrawerEnabled
          ? "drawer"
          : "off";

  const selectedAvatar =
    state.avatars.find((a) => a.id === companion.avatarId) ?? state.avatars[0];

  const handleImportAvatar = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const baseName = file.name.replace(/\.[^.]+$/, "");
    const id = `custom-${Date.now().toString(36)}`;
    const isImage = file.type.startsWith("image/");
    if (isImage) {
      const reader = new FileReader();
      reader.onload = () => {
        dispatch({
          type: "importAvatar",
          avatar: {
            id,
            name: baseName,
            kind: "Imported image",
            accent: "#7c8cff",
            secondary: "#5eead4",
            style: "custom",
            imported: true,
            previewDataUrl: typeof reader.result === "string" ? reader.result : undefined,
          },
        });
      };
      reader.readAsDataURL(file);
    } else {
      dispatch({
        type: "importAvatar",
        avatar: {
          id,
          name: baseName,
          kind: "Imported pack",
          accent: "#7c8cff",
          secondary: "#5eead4",
          style: "crystal",
          imported: true,
        },
      });
    }
    e.target.value = "";
  };

  const handleAddRule = () => {
    if (!newTrigger.trim() || !newBubble.trim()) return;
    dispatch({
      type: "addBehavior",
      behavior: {
        id: `beh-${Date.now().toString(36)}`,
        enabled: true,
        source: newSource,
        trigger: newTrigger.trim(),
        targetState: newState,
        bubbleText: newBubble.trim(),
        chime: false,
        notifyDrawer: true,
      },
    });
    setAddingRule(false);
    setNewTrigger("Long command finishes");
    setNewBubble("All done!");
  };

  return (
    <div
      id="panel-companion"
      role="tabpanel"
      aria-labelledby="tab-companion"
      className="animate-[var(--animate-view-in)] space-y-6"
    >
      {/* Header + quick mode preset */}
      <div className="flex flex-col gap-3 lg:flex-row lg:items-end lg:justify-between">
        <div>
          <Eyebrow>Companion</Eyebrow>
          <h1 className="mt-1 text-2xl font-semibold tracking-tight text-fg">
            Live Companion & Edge Drawer
          </h1>
          <p className="mt-1 text-xs text-muted">
            Focus on one mode or run both together — reacts across terminals, IDEs, and coding agents.
          </p>
        </div>
        <Segmented<CompanionPreset>
          ariaLabel="Companion display preset"
          value={activePreset}
          onChange={(preset) => dispatch({ type: "setCompanionPreset", preset })}
          options={[
            { value: "character", label: "Character" },
            { value: "drawer", label: "Edge Drawer" },
            { value: "both", label: "Both" },
            { value: "off", label: "Off" },
          ]}
        />
      </div>

      {/* Display mode cards (independent toggles) */}
      <div className="grid gap-4 md:grid-cols-2">
        <Panel
          className={cn(
            "p-4 transition-all",
            companion.characterEnabled && "border-accent ring-1 ring-accent/40",
          )}
        >
          <div className="flex items-start justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-xl border border-line bg-ink-900">
                <AvatarGlyph avatar={selectedAvatar} state={companion.state} size={44} />
              </div>
              <div>
                <h2 className="text-sm font-semibold text-fg">Live Companion</h2>
                <p className="mt-0.5 text-[11px] leading-snug text-muted">
                  Floating animated companion with a minimal live status pill.
                </p>
              </div>
            </div>
            <Toggle
              checked={companion.characterEnabled}
              label=""
              onChange={(characterEnabled) =>
                dispatch({ type: "patchCompanion", patch: { characterEnabled } })
              }
            />
          </div>
          <button
            type="button"
            onClick={() => dispatch({ type: "setCompanionPreset", preset: "character" })}
            className="mt-3 text-[11px] font-medium text-accent hover:underline"
          >
            Focus on character only
          </button>
        </Panel>

        <Panel
          className={cn(
            "p-4 transition-all",
            companion.edgeDrawerEnabled && "border-accent ring-1 ring-accent/40",
          )}
        >
          <div className="flex items-start justify-between gap-3">
            <div className="flex items-center gap-3">
              <div className="relative flex h-14 w-14 shrink-0 items-center justify-end overflow-hidden rounded-xl border border-line bg-ink-900">
                <div className="flex h-10 w-3.5 items-center justify-center rounded-l-md border border-r-0 border-accent/60 bg-accent/20 text-accent">
                  <Icon name="chevronLeft" className="h-3 w-3" />
                </div>
              </div>
              <div>
                <h2 className="text-sm font-semibold text-fg">Edge Sidebar Arrow</h2>
                <p className="mt-0.5 text-[11px] leading-snug text-muted">
                  Minimal right-edge arrow that opens on hover for agent notifications & questions.
                </p>
              </div>
            </div>
            <Toggle
              checked={companion.edgeDrawerEnabled}
              label=""
              onChange={(edgeDrawerEnabled) =>
                dispatch({ type: "patchCompanion", patch: { edgeDrawerEnabled } })
              }
            />
          </div>
          <div className="mt-3 flex items-center gap-3">
            <button
              type="button"
              onClick={() => dispatch({ type: "setCompanionPreset", preset: "drawer" })}
              className="text-[11px] font-medium text-accent hover:underline"
            >
              Focus on edge drawer only
            </button>
            {companion.edgeDrawerEnabled ? (
              <button
                type="button"
                onClick={() => dispatch({ type: "setDrawerPinned", pinned: !state.drawerPinned })}
                className="text-[11px] font-medium text-muted hover:text-fg"
              >
                {state.drawerPinned ? "Unpin preview" : "Pin open"}
              </button>
            ) : null}
          </div>
        </Panel>
      </div>

      {/* Avatar picker + state preview */}
      <Panel className="space-y-4 p-4">
        <div className="flex items-center justify-between">
          <Eyebrow>Choose Avatar</Eyebrow>
          <input
            ref={fileRef}
            type="file"
            accept=".png,.webp,.apng,.json,.zip,.vrm"
            className="hidden"
            onChange={handleImportAvatar}
          />
          <Button
            size="xs"
            icon="upload"
            onClick={() => fileRef.current?.click()}
          >
            Import Avatar
          </Button>
        </div>

        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-5">
          {state.avatars.map((avatar) => {
            const active = companion.avatarId === avatar.id;
            return (
              <button
                key={avatar.id}
                type="button"
                aria-pressed={active}
                data-testid={`avatar-card-${avatar.id}`}
                onClick={() => dispatch({ type: "selectAvatar", avatarId: avatar.id })}
                className={cn(
                  "panel-inset flex flex-col items-center gap-2 p-3 text-center transition-all hover:bg-ink-800/70",
                  active && "border-accent ring-1 ring-accent",
                )}
              >
                <div className="flex h-16 items-center justify-center">
                  <AvatarGlyph avatar={avatar} state={active ? companion.state : "idle"} size={52} />
                </div>
                <div>
                  <div className="text-xs font-medium text-fg">{avatar.name}</div>
                  <div className="text-[10px] text-faint">{avatar.kind}</div>
                </div>
              </button>
            );
          })}
          <button
            type="button"
            onClick={() => fileRef.current?.click()}
            className="flex flex-col items-center justify-center gap-1.5 rounded-xl border border-dashed border-line bg-ink-900/50 p-3 text-muted transition-colors hover:border-accent/60 hover:text-fg"
          >
            <Icon name="plus" className="h-5 w-5" />
            <span className="text-[11px] font-medium">Import Avatar</span>
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 pt-1">
          <span className="mr-1 text-[10.5px] font-medium text-faint">Preview state:</span>
          {AVATAR_STATES.map((st) => {
            const active = companion.state === st;
            return (
              <button
                key={st}
                type="button"
                aria-pressed={active}
                onClick={() =>
                  dispatch({
                    type: "patchCompanion",
                    patch: {
                      state: st,
                      statusText:
                        st === "working"
                          ? "Working · Editing auth.rs"
                          : st === "waiting_approval"
                            ? "Needs your input"
                            : humanizeState(st),
                    },
                  })
                }
                className={cn(
                  "rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors",
                  active
                    ? "border-accent bg-accent/15 text-accent-soft"
                    : "border-line bg-ink-900 text-muted hover:text-fg",
                )}
              >
                {humanizeState(st)}
              </button>
            );
          })}
        </div>
      </Panel>

      {/* Placement & Feel + Connected Sources */}
      <div className="grid gap-4 lg:grid-cols-2">
        <Panel className="space-y-3 p-4">
          <Eyebrow>Placement & Feel</Eyebrow>
          <div className="relative h-28 w-full rounded-xl border border-line bg-ink-900">
            <div className="pointer-events-none absolute inset-0 flex items-center justify-center text-[10px] text-faint">
              Screen corner
            </div>
            {CORNERS.map((corner) => {
              const active = companion.corner === corner.id;
              return (
                <button
                  key={corner.id}
                  type="button"
                  aria-label={`Place companion at ${corner.label}`}
                  aria-pressed={active}
                  onClick={() =>
                    dispatch({
                      type: "patchCompanion",
                      patch: { corner: corner.id },
                    })
                  }
                  className={cn(
                    "absolute flex h-7 w-12 items-center justify-center rounded-md border text-[9px] font-medium transition-all",
                    corner.pos,
                    active
                      ? "border-accent bg-accent/25 text-accent-soft"
                      : "border-line bg-ink-800 text-faint hover:text-fg",
                  )}
                >
                  {active ? "Active" : "Set"}
                </button>
              );
            })}
          </div>

          <Slider
            label="Size"
            value={companion.size}
            min={44}
            max={96}
            display={`${companion.size}px`}
            onChange={(size) => dispatch({ type: "patchCompanion", patch: { size } })}
          />
          <Slider
            label="Opacity"
            value={companion.opacity}
            min={40}
            max={100}
            display={`${companion.opacity}%`}
            onChange={(opacity) =>
              dispatch({ type: "patchCompanion", patch: { opacity } })
            }
          />
          <Toggle
            label="Click-through"
            description="Pass mouse clicks straight through the overlay to windows behind it."
            checked={companion.clickThrough}
            onChange={(clickThrough) =>
              dispatch({ type: "patchCompanion", patch: { clickThrough } })
            }
          />
        </Panel>

        <Panel className="space-y-2 p-4">
          <Eyebrow>Connected Sources</Eyebrow>
          <div className="divide-y divide-line-soft">
            {SOURCE_META.map((src) => (
              <Toggle
                key={src.id}
                label={src.label}
                description={src.kind}
                checked={companion.sources[src.id]}
                onChange={() =>
                  dispatch({ type: "toggleCompanionSource", source: src.id })
                }
              />
            ))}
          </div>
        </Panel>
      </div>

      {/* Edge Drawer Customization */}
      <Panel className="space-y-4 p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <Eyebrow>Edge Monitor Style &amp; Modules</Eyebrow>
            <p className="mt-1 text-xs text-muted">
              Switch the collapsed handle aesthetic and pick exactly what shows up in your side monitor.
            </p>
          </div>
          <div className="flex items-center gap-2">
            <Segmented<"minimal" | "glass" | "strip">
              ariaLabel="Edge drawer handle style"
              value={companion.edgeStyle}
              onChange={(edgeStyle) =>
                dispatch({ type: "patchCompanion", patch: { edgeStyle } })
              }
              options={[
                { value: "minimal", label: "Hairline" },
                { value: "glass", label: "Frosted" },
                { value: "strip", label: "Strip" },
              ]}
            />
          </div>
        </div>

        <div className="grid gap-4 md:grid-cols-2">
          <div className="space-y-3">
            <Slider
              label="Drawer width"
              value={companion.edgeWidth}
              min={300}
              max={460}
              display={`${companion.edgeWidth}px`}
              onChange={(edgeWidth) =>
                dispatch({ type: "patchCompanion", patch: { edgeWidth } })
              }
            />
            <div className="flex items-center justify-between text-xs">
              <span className="text-muted">Expand trigger</span>
              <Segmented<"hover" | "click">
                ariaLabel="Edge drawer expand trigger"
                value={companion.edgeExpandMode}
                onChange={(edgeExpandMode) =>
                  dispatch({ type: "patchCompanion", patch: { edgeExpandMode } })
                }
                options={[
                  { value: "hover", label: "On Hover" },
                  { value: "click", label: "On Click" },
                ]}
              />
            </div>
          </div>

          <div className="grid grid-cols-2 gap-x-4 gap-y-2 text-xs">
            {(
              [
                ["approvals", "Approvals & replies"],
                ["antigravity", "Antigravity sessions"],
                ["terminals", "Terminals & builds"],
                ["agents", "Codex / Gemini / agents"],
                ["docker", "Docker controls"],
                ["git", "Git branch & fetch"],
                ["notifications", "Live event feed"],
                ["commandBar", "Command / agent bar"],
              ] as const
            ).map(([key, label]) => (
              <label key={key} className="flex cursor-pointer items-center gap-2 text-muted hover:text-fg">
                <input
                  type="checkbox"
                  checked={companion.edgeModules[key]}
                  onChange={() =>
                    dispatch({
                      type: "patchCompanion",
                      patch: {
                        edgeModules: {
                          ...companion.edgeModules,
                          [key]: !companion.edgeModules[key],
                        },
                      },
                    })
                  }
                  className="accent-[var(--fd-accent)]"
                />
                <span>{label}</span>
              </label>
            ))}
          </div>
        </div>
      </Panel>

      {/* Customizable Companion Behaviors */}
      <Panel className="space-y-3 p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <Eyebrow>Companion Behaviors</Eyebrow>
            <p className="mt-1 text-xs text-muted">
              Customize how your companion reacts, what it says, and whether it notifies the edge drawer.
            </p>
          </div>
          <Button
            size="xs"
            variant="primary"
            icon="plus"
            onClick={() => setAddingRule((v) => !v)}
          >
            Add Rule
          </Button>
        </div>

        {addingRule ? (
          <div className="panel-inset grid gap-2.5 p-3 sm:grid-cols-2 lg:grid-cols-4">
            <label className="space-y-1">
              <span className="text-[10px] font-medium text-faint">Source</span>
              <select
                value={newSource}
                onChange={(e) => setNewSource(e.target.value as SourceKey)}
                className="field"
              >
                {SOURCE_META.map((src) => (
                  <option key={src.id} value={src.id}>
                    {src.label}
                  </option>
                ))}
              </select>
            </label>
            <label className="space-y-1">
              <span className="text-[10px] font-medium text-faint">Trigger</span>
              <input
                type="text"
                value={newTrigger}
                onChange={(e) => setNewTrigger(e.target.value)}
                className="field"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[10px] font-medium text-faint">State</span>
              <select
                value={newState}
                onChange={(e) => setNewState(e.target.value as AvatarState)}
                className="field"
              >
                {AVATAR_STATES.map((st) => (
                  <option key={st} value={st}>
                    {humanizeState(st)}
                  </option>
                ))}
              </select>
            </label>
            <label className="space-y-1">
              <span className="text-[10px] font-medium text-faint">Bubble Text</span>
              <input
                type="text"
                value={newBubble}
                onChange={(e) => setNewBubble(e.target.value)}
                className="field"
              />
            </label>
            <div className="flex items-center gap-2 sm:col-span-2 lg:col-span-4">
              <Button size="xs" variant="primary" onClick={handleAddRule}>
                Save Rule
              </Button>
              <Button size="xs" variant="ghost" onClick={() => setAddingRule(false)}>
                Cancel
              </Button>
            </div>
          </div>
        ) : null}

        <div className="divide-y divide-line-soft">
          {companion.behaviors.map((rule) => (
            <div
              key={rule.id}
              className="flex flex-col gap-2 py-2.5 sm:flex-row sm:items-center sm:justify-between"
            >
              <div className="min-w-0 flex-1 space-y-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Badge tone="neutral" mono>
                    {rule.source.replace("_", " ")}
                  </Badge>
                  <span className="text-xs font-medium text-fg">{rule.trigger}</span>
                  <span className="text-faint">→</span>
                  <Badge tone="accent">{humanizeState(rule.targetState)}</Badge>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <input
                    type="text"
                    aria-label={`Bubble text for ${rule.trigger}`}
                    value={rule.bubbleText}
                    onChange={(e) =>
                      dispatch({
                        type: "updateBehavior",
                        id: rule.id,
                        patch: { bubbleText: e.target.value },
                      })
                    }
                    className="field max-w-xs py-1 text-[11px]"
                  />
                  <label className="inline-flex items-center gap-1 text-[10.5px] text-muted">
                    <input
                      type="checkbox"
                      checked={rule.notifyDrawer}
                      onChange={(e) =>
                        dispatch({
                          type: "updateBehavior",
                          id: rule.id,
                          patch: { notifyDrawer: e.target.checked },
                        })
                      }
                    />
                    Edge drawer
                  </label>
                  <label className="inline-flex items-center gap-1 text-[10.5px] text-muted">
                    <input
                      type="checkbox"
                      checked={rule.chime}
                      onChange={(e) =>
                        dispatch({
                          type: "updateBehavior",
                          id: rule.id,
                          patch: { chime: e.target.checked },
                        })
                      }
                    />
                    Chime
                  </label>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                <Button
                  size="xs"
                  variant="secondary"
                  icon="play"
                  onClick={() => dispatch({ type: "testBehavior", id: rule.id })}
                >
                  Test
                </Button>
                <Toggle
                  checked={rule.enabled}
                  label=""
                  onChange={(enabled) =>
                    dispatch({ type: "updateBehavior", id: rule.id, patch: { enabled } })
                  }
                />
                <button
                  type="button"
                  aria-label={`Delete rule ${rule.trigger}`}
                  onClick={() => dispatch({ type: "deleteBehavior", id: rule.id })}
                  className="rounded-md p-1.5 text-faint hover:bg-danger/10 hover:text-danger"
                >
                  <Icon name="trash" className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          ))}
        </div>
      </Panel>
    </div>
  );
}
