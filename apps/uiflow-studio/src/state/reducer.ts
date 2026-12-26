import { clonePack } from "../lib/packs";
import type { CompanionPreset, Escalation, StudioAction, StudioState, ToastMessage } from "../lib/types";

let seq = 1;
function nextId(prefix: string): string {
  seq += 1;
  return `${prefix}-${Date.now().toString(36)}-${seq}`;
}

function pushToast(state: StudioState, tone: ToastMessage["tone"], text: string): ToastMessage[] {
  const next: ToastMessage = { id: nextId("toast"), tone, text };
  return [...state.toasts.slice(-3), next];
}

function presetToFlags(preset: CompanionPreset): { characterEnabled: boolean; edgeDrawerEnabled: boolean } {
  switch (preset) {
    case "character":
      return { characterEnabled: true, edgeDrawerEnabled: false };
    case "drawer":
      return { characterEnabled: false, edgeDrawerEnabled: true };
    case "both":
      return { characterEnabled: true, edgeDrawerEnabled: true };
    case "off":
      return { characterEnabled: false, edgeDrawerEnabled: false };
  }
}

function mapDaemonPending(pending: unknown[] | undefined): Escalation[] {
  if (!pending) return [];
  const items: Escalation[] = [];
  for (let idx = 0; idx < pending.length; idx += 1) {
    const entry = pending[idx];
    if (!entry || typeof entry !== "object") continue;
    const obj = entry as Record<string, unknown>;
    const req = (obj.request && typeof obj.request === "object"
      ? (obj.request as Record<string, unknown>)
      : obj) as Record<string, unknown>;
    const id =
      typeof req.id === "string"
        ? req.id
        : typeof obj.id === "string"
          ? obj.id
          : `daemon-esc-${idx}`;
    const meta = (req.metadata && typeof req.metadata === "object"
      ? (req.metadata as Record<string, unknown>)
      : {}) as Record<string, unknown>;
    const agent =
      typeof meta.agent_id === "string"
        ? meta.agent_id
        : typeof req.source === "string"
          ? req.source
          : "Agent";
    const question =
      typeof req.summary === "string"
        ? req.summary
        : typeof req.reason === "string"
          ? req.reason
          : "Approval requested";
    const detail =
      typeof req.action === "string"
        ? req.action
        : typeof req.detail === "string"
          ? req.detail
          : "Review and approve or deny this action.";
    items.push({
      id,
      agent,
      question,
      detail,
      createdAt:
        typeof obj.created_at_rfc3339 === "string" ? obj.created_at_rfc3339 : "Live",
      source: "daemon",
    });
  }
  return items;
}

export function studioReducer(state: StudioState, action: StudioAction): StudioState {
  switch (action.type) {
    case "setView":
      return { ...state, view: action.view };

    case "setAesthetic":
      return {
        ...state,
        aesthetic: action.aesthetic,
        linkStudioSkin: false,
        previewSkinPackId: null,
      };

    case "setLinkStudioSkin":
      return {
        ...state,
        linkStudioSkin: action.enabled,
        previewSkinPackId: action.enabled ? null : state.previewSkinPackId,
      };

    case "setPreviewSkin":
      return {
        ...state,
        previewSkinPackId: action.packId,
      };

    case "setNavLayout":
      return { ...state, navLayout: action.navLayout };

    case "setSettingsOpen":
      return { ...state, settingsOpen: action.open };

    case "setDiffOpen":
      return {
        ...state,
        diffOpen: action.open,
        diffPackId: action.open ? (action.packId ?? state.selectedPackId) : null,
      };

    case "setSearch":
      return { ...state, search: action.search };

    case "setCategory":
      return { ...state, category: action.category };

    case "selectPack":
      return { ...state, selectedPackId: action.packId };

    case "openInEditor": {
      const target = state.packs.find((p) => p.id === action.packId);
      if (!target) return state;
      return {
        ...state,
        selectedPackId: target.id,
        draftPack: clonePack(target),
        view: "editor",
      };
    }

    case "setEditorMode":
      return { ...state, editorMode: action.mode };

    case "setCodeFormat":
      return { ...state, codeFormat: action.format };

    case "updateDraft":
      return { ...state, draftPack: clonePack(action.draft) };

    case "updateDraftToken":
      return {
        ...state,
        draftPack: {
          ...state.draftPack,
          tokens: { ...state.draftPack.tokens, [action.key]: action.value },
        },
      };

    case "updateDraftTypography":
      return {
        ...state,
        draftPack: {
          ...state.draftPack,
          typography: { ...state.draftPack.typography, ...action.patch },
        },
      };

    case "updateDraftErgonomics":
      return {
        ...state,
        draftPack: {
          ...state.draftPack,
          ergonomics: { ...state.draftPack.ergonomics, ...action.patch },
        },
      };

    case "updateDraftEffects":
      return {
        ...state,
        draftPack: {
          ...state.draftPack,
          effects: { ...state.draftPack.effects, ...action.patch },
        },
      };

    case "attachDraftAsset": {
      const patch =
        action.kind === "wallpaper"
          ? { wallpaperName: action.name, effects: { ...state.draftPack.effects, wallpaperTint: true } }
          : action.kind === "shader"
            ? { shaderName: action.name, effects: { ...state.draftPack.effects, glow: true } }
            : { avatarId: action.name };
      return {
        ...state,
        draftPack: { ...state.draftPack, ...patch },
        toasts: pushToast(state, "ok", `Attached ${action.kind}: ${action.name}`),
      };
    }

    case "resetDraft": {
      const base =
        state.packs.find((p) => p.id === state.draftPack.id) ??
        state.packs.find((p) => p.id === state.selectedPackId) ??
        state.packs[0];
      if (!base) return state;
      return {
        ...state,
        draftPack: clonePack(base),
        toasts: pushToast(state, "info", `Reset draft to ${base.name}`),
      };
    }

    case "saveDraftAsPack": {
      const trimmed = action.name.trim();
      if (!trimmed) return state;
      const slug =
        trimmed
          .toLowerCase()
          .replace(/[^a-z0-9]+/g, "-")
          .replace(/^-|-$/g, "") || `custom-${Date.now().toString(36)}`;
      const existingIdx = state.packs.findIndex((p) => p.id === slug);
      const saved = {
        ...clonePack(state.draftPack),
        id: slug,
        name: trimmed,
        author: "You",
      };
      const packs =
        existingIdx >= 0
          ? state.packs.map((p, idx) => (idx === existingIdx ? saved : p))
          : [saved, ...state.packs];
      return {
        ...state,
        packs,
        selectedPackId: saved.id,
        draftPack: clonePack(saved),
        toasts: pushToast(state, "ok", `Saved pack "${saved.name}"`),
      };
    }

    case "toggleTool":
      return {
        ...state,
        tools: state.tools.map((tool) =>
          tool.id === action.toolId ? { ...tool, enabled: !tool.enabled } : tool,
        ),
      };

    case "resetTool":
      return {
        ...state,
        tools: state.tools.map((tool) =>
          tool.id === action.toolId ? { ...tool, appliedPackId: null } : tool,
        ),
        toasts: pushToast(state, "info", "Tool reset to original config"),
      };

    case "hydrateEnvironment": {
      const activeId = action.activePackId ?? state.activePackId;
      let packs = state.packs;
      if (action.bundledPacks && action.bundledPacks.length > 0) {
        const merged = [...state.packs];
        for (const bp of action.bundledPacks) {
          if (!merged.some((p) => p.id === bp.id)) {
            merged.push(bp);
          }
        }
        packs = merged;
      }
      const nextHistory =
        state.history.length === 0 && action.recentTxIds.length > 0
          ? action.recentTxIds.map((txId) => ({
              packId: activeId,
              packName: packs.find((p) => p.id === activeId)?.name ?? activeId,
              previousPackId: null,
              appliedAt: "Saved",
              toolIds: action.tools.filter((t) => t.detected).map((t) => t.id),
              txId,
            }))
          : state.history;
      return {
        ...state,
        packs,
        tools: action.tools,
        extendedTools: action.extendedTools,
        electronApps: action.electronApps ?? state.electronApps,
        activePackId: activeId,
        nativeHydrated: true,
        history: nextHistory,
      };
    }

    case "setLiveRunningApps":
      return { ...state, liveRunningApps: action.apps };

    case "applyPack": {
      const targetPack = action.useDraft
        ? clonePack(state.draftPack)
        : clonePack(
            state.packs.find((p) => p.id === (action.packId ?? state.selectedPackId)) ??
              state.packs[0]!,
          );
      const enabledTools = state.tools.filter((t) => t.enabled);
      if (enabledTools.length === 0) {
        return {
          ...state,
          toasts: pushToast(state, "warn", "Enable at least one tool in Settings to apply."),
        };
      }
      const existingIdx = state.packs.findIndex((p) => p.id === targetPack.id);
      const packs =
        existingIdx >= 0
          ? state.packs.map((p, i) => (i === existingIdx ? targetPack : p))
          : [targetPack, ...state.packs];
      return {
        ...state,
        packs,
        activePackId: targetPack.id,
        selectedPackId: targetPack.id,
        draftPack: clonePack(targetPack),
        linkStudioSkin: true,
        previewSkinPackId: null,
        diffOpen: false,
        diffPackId: null,
        tools: state.tools.map((tool) =>
          tool.enabled ? { ...tool, appliedPackId: targetPack.id } : tool,
        ),
        history: [
          {
            packId: targetPack.id,
            packName: targetPack.name,
            previousPackId: state.activePackId,
            appliedAt: new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }),
            toolIds: enabledTools.map((t) => t.id),
            txId: action.txId ?? null,
          },
          ...state.history.slice(0, 9),
        ],
        notifications: [
          {
            id: nextId("n"),
            source: "FormaDeck",
            message: `Applied ${targetPack.name} to ${enabledTools.length} tools`,
            tone: "ok",
            time: "Just now",
          },
          ...state.notifications.slice(0, 9),
        ],
        toasts: pushToast(
          state,
          "ok",
          `Applied ${targetPack.name} to ${enabledTools.length} tools`,
        ),
      };
    }

    case "undoApply": {
      const latest = state.history[0];
      if (!latest) return state;
      const restoreId = latest.previousPackId ?? state.packs[0]?.id ?? state.activePackId;
      const restorePack = state.packs.find((p) => p.id === restoreId);
      return {
        ...state,
        activePackId: restoreId,
        selectedPackId: restoreId,
        draftPack: restorePack ? clonePack(restorePack) : state.draftPack,
        tools: state.tools.map((tool) =>
          latest.toolIds.includes(tool.id) ? { ...tool, appliedPackId: restoreId } : tool,
        ),
        history: state.history.slice(1),
        toasts: pushToast(
          state,
          "info",
          `Undid ${latest.packName} · restored ${restorePack?.name ?? restoreId}`,
        ),
      };
    }

    case "setCompanionPreset": {
      const flags = presetToFlags(action.preset);
      return {
        ...state,
        companion: { ...state.companion, ...flags },
        drawerPinned: flags.edgeDrawerEnabled ? state.drawerPinned : false,
      };
    }

    case "patchCompanion":
      return { ...state, companion: { ...state.companion, ...action.patch } };

    case "toggleCompanionSource":
      return {
        ...state,
        companion: {
          ...state.companion,
          sources: {
            ...state.companion.sources,
            [action.source]: !state.companion.sources[action.source],
          },
        },
      };

    case "selectAvatar":
      return {
        ...state,
        companion: { ...state.companion, avatarId: action.avatarId },
      };

    case "importAvatar":
      return {
        ...state,
        avatars: [...state.avatars, action.avatar],
        companion: { ...state.companion, avatarId: action.avatar.id },
        toasts: pushToast(state, "ok", `Imported avatar "${action.avatar.name}"`),
      };

    case "addBehavior":
      return {
        ...state,
        companion: {
          ...state.companion,
          behaviors: [...state.companion.behaviors, action.behavior],
        },
        toasts: pushToast(state, "ok", "Added companion behavior rule"),
      };

    case "updateBehavior":
      return {
        ...state,
        companion: {
          ...state.companion,
          behaviors: state.companion.behaviors.map((b) =>
            b.id === action.id ? { ...b, ...action.patch } : b,
          ),
        },
      };

    case "deleteBehavior":
      return {
        ...state,
        companion: {
          ...state.companion,
          behaviors: state.companion.behaviors.filter((b) => b.id !== action.id),
        },
      };

    case "testBehavior": {
      const rule = state.companion.behaviors.find((b) => b.id === action.id);
      if (!rule) return state;
      const notifications = rule.notifyDrawer
        ? [
            {
              id: nextId("n"),
              source: rule.source.replace("_", " "),
              message: rule.bubbleText,
              tone:
                rule.targetState === "error"
                  ? ("danger" as const)
                  : rule.targetState === "waiting_approval" || rule.targetState === "warning"
                    ? ("warn" as const)
                    : rule.targetState === "success"
                      ? ("ok" as const)
                      : ("info" as const),
              time: "Just now",
            },
            ...state.notifications.slice(0, 9),
          ]
        : state.notifications;
      return {
        ...state,
        companion: {
          ...state.companion,
          state: rule.targetState,
          statusText: rule.bubbleText,
        },
        notifications,
        toasts: pushToast(state, "info", `Triggered: ${rule.bubbleText}`),
      };
    }

    case "setDrawerPinned":
      return { ...state, drawerPinned: action.pinned };

    case "resolveEscalation": {
      const target = state.escalations.find((e) => e.id === action.id);
      if (!target) return state;
      return {
        ...state,
        escalations: state.escalations.filter((e) => e.id !== action.id),
        notifications: [
          {
            id: nextId("n"),
            source: target.agent,
            message: `${action.approved ? "Approved" : "Denied"}: ${target.question}`,
            tone: action.approved ? "ok" : "warn",
            time: "Just now",
          },
          ...state.notifications.slice(0, 9),
        ],
        companion: {
          ...state.companion,
          state: action.approved ? "working" : "idle",
          statusText: action.approved ? `${target.agent} continuing…` : "Action denied",
        },
        toasts: pushToast(
          state,
          action.approved ? "ok" : "warn",
          `${action.approved ? "Approved" : "Denied"} ${target.agent} request`,
        ),
      };
    }

    case "dismissNotification":
      return {
        ...state,
        notifications: state.notifications.filter((n) => n.id !== action.id),
      };

    case "clearNotifications":
      return { ...state, notifications: [] };

    case "setDaemonSnapshot": {
      const nextEscalations = action.snapshot.connected
        ? mapDaemonPending(action.snapshot.pending)
        : state.escalations.filter((e) => e.source === "local");
      return {
        ...state,
        daemon: action.snapshot,
        escalations:
          action.snapshot.connected && nextEscalations.length > 0
            ? nextEscalations
            : state.escalations,
      };
    }

    case "pushToast":
      return { ...state, toasts: pushToast(state, action.tone, action.text) };

    case "dismissToast":
      return { ...state, toasts: state.toasts.filter((t) => t.id !== action.id) };
  }
}
