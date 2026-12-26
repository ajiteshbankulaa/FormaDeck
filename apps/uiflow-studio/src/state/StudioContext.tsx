import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useReducer,
  type Dispatch,
  type ReactNode,
} from "react";
import {
  applyPackNative,
  detectEnvironment,
  fetchDaemonSnapshot,
  fetchLiveActivity,
  isTauriRuntime,
  resetToolNative,
  resolveEscalationViaDaemon,
  syncDesktopOverlays,
  undoApplyNative,
} from "../lib/daemon";
import { IconPackProvider } from "../components/icons";
import { createInitialState } from "../lib/packs";
import { applyStudioSkinToDocument } from "../lib/skinEngine";
import type { StudioAction, StudioState, SyncedTool } from "../lib/types";
import { studioReducer } from "./reducer";

interface StudioContextValue {
  state: StudioState;
  dispatch: Dispatch<StudioAction>;
  refreshDaemon: () => Promise<void>;
  refreshEnvironment: () => Promise<void>;
  applyPackReal: (packId?: string, useDraft?: boolean) => Promise<void>;
  undoApplyReal: () => Promise<void>;
  resetToolReal: (toolId: string) => Promise<void>;
  resolveEscalation: (id: string, approved: boolean, note?: string) => Promise<void>;
}

const StudioContext = createContext<StudioContextValue | null>(null);

export function StudioProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(studioReducer, undefined, createInitialState);

  useEffect(() => {
    document.documentElement.dataset.aesthetic = state.aesthetic;
    try {
      window.localStorage.setItem("formadeck.aesthetic", state.aesthetic);
    } catch {
      // ignore storage errors
    }
  }, [state.aesthetic]);

  const activeSkinPack = useMemo(() => {
    if (state.previewSkinPackId) {
      return state.packs.find((p) => p.id === state.previewSkinPackId) ?? null;
    }
    if (state.linkStudioSkin) {
      return state.packs.find((p) => p.id === state.activePackId) ?? null;
    }
    return null;
  }, [state.previewSkinPackId, state.linkStudioSkin, state.activePackId, state.packs]);

  useEffect(() => {
    applyStudioSkinToDocument(activeSkinPack);
  }, [activeSkinPack]);

  useEffect(() => {
    document.documentElement.dataset.nav = state.navLayout;
    try {
      window.localStorage.setItem("formadeck.navLayout", state.navLayout);
    } catch {
      // ignore storage errors
    }
  }, [state.navLayout]);

  const refreshEnvironment = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const env = await detectEnvironment();
    if (!env) return;
    const tools: SyncedTool[] = env.tools.map((t) => ({
      id: t.id,
      name: t.displayName,
      kind:
        t.kind === "terminal" ||
        t.kind === "editor" ||
        t.kind === "agent" ||
        t.kind === "cli" ||
        t.kind === "os"
          ? t.kind
          : "agent",
      configPath: t.configPath,
      capabilities: t.capabilities,
      statusDetail: t.statusDetail,
      detected: t.detected,
      enabled: t.detected,
      appliedPackId: t.detected ? env.activePackId : null,
    }));
    dispatch({
      type: "hydrateEnvironment",
      tools,
      extendedTools: env.extendedTools,
      electronApps: env.electronApps,
      activePackId: env.activePackId,
      recentTxIds: env.recentTxIds,
    });
  }, []);

  const refreshDaemon = useCallback(async () => {
    const snapshot = await fetchDaemonSnapshot();
    dispatch({ type: "setDaemonSnapshot", snapshot });
    await refreshEnvironment();
  }, [refreshEnvironment]);

  // Hydrate real installed tools, packs, and live running apps in Tauri desktop mode.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const boot = async () => {
      await refreshEnvironment();
      const [snapshot, live] = await Promise.all([
        fetchDaemonSnapshot(),
        fetchLiveActivity(),
      ]);
      if (cancelled) return;
      dispatch({ type: "setDaemonSnapshot", snapshot });
      if (live) dispatch({ type: "setLiveRunningApps", apps: live.runningApps });
    };
    void boot();
    const interval = window.setInterval(async () => {
      const [snapshot, live] = await Promise.all([
        fetchDaemonSnapshot(),
        fetchLiveActivity(),
      ]);
      if (cancelled) return;
      dispatch({ type: "setDaemonSnapshot", snapshot });
      if (live) dispatch({ type: "setLiveRunningApps", apps: live.runningApps });
    }, 6000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, [refreshEnvironment]);

  // Keep OS-level desktop overlay windows synced whenever companion settings or aesthetic change.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const avatar =
      state.avatars.find((a) => a.id === state.companion.avatarId) ?? state.avatars[0];
    void syncDesktopOverlays({
      characterEnabled: state.companion.characterEnabled,
      edgeDrawerEnabled: state.companion.edgeDrawerEnabled,
      avatarId: state.companion.avatarId,
      avatarStyle: avatar?.style ?? "bot",
      avatarAccent: avatar?.accent ?? "#7c8cff",
      avatarSecondary: avatar?.secondary ?? "#5eead4",
      avatarName: avatar?.name ?? "Kuro Bot",
      avatarPreviewDataUrl: avatar?.previewDataUrl ?? null,
      state: state.companion.state,
      statusText: state.companion.statusText,
      corner: state.companion.corner,
      size: state.companion.size,
      opacity: state.companion.opacity,
      clickThrough: state.companion.clickThrough,
      aesthetic: state.aesthetic,
      edgeStyle: state.companion.edgeStyle,
      edgeWidth: state.companion.edgeWidth,
      edgeExpandMode: state.companion.edgeExpandMode,
      edgeModules: state.companion.edgeModules,
    });
    try {
      window.localStorage.setItem(
        "formadeck.edgePrefs",
        JSON.stringify({
          edgeStyle: state.companion.edgeStyle,
          edgeWidth: state.companion.edgeWidth,
          edgeExpandMode: state.companion.edgeExpandMode,
          edgeModules: state.companion.edgeModules,
        }),
      );
    } catch {
      // ignore storage errors
    }
  }, [state.companion, state.avatars, state.aesthetic]);

  const applyPackReal = useCallback(
    async (packId?: string, useDraft?: boolean) => {
      const enabledIds = state.tools.filter((t) => t.enabled && t.detected).map((t) => t.id);
      const targetPack = useDraft
        ? state.draftPack
        : (state.packs.find((p) => p.id === (packId ?? state.selectedPackId)) ??
          state.packs[0]!);

      if (!isTauriRuntime()) {
        dispatch({ type: "applyPack", packId, useDraft });
        return;
      }

      const BUNDLED_IDS = new Set([
        "cyberdeck-kuro",
        "cozy-matcha-lofi",
        "minimal-ink",
        "anime-sakura",
        "retro-amber-crt",
      ]);
      const shouldMaterialize = useDraft || !BUNDLED_IDS.has(targetPack.id);
      const res = await applyPackNative(
        targetPack.id,
        shouldMaterialize ? targetPack : null,
        enabledIds,
      );
      if (!res.ok) {
        dispatch({ type: "pushToast", tone: "danger", text: res.error });
        return;
      }
      dispatch({
        type: "applyPack",
        packId: targetPack.id,
        useDraft,
        txId: res.report.tx_id,
      });
      const written = res.report.files_written.length;
      const pendingElectron = state.electronApps
        .filter((a) => a.installed && a.cdpSupported !== false && !a.cdpConnected)
        .map((a) => a.name.replace(" Desktop", ""));
      const electronHint =
        pendingElectron.length > 0
          ? ` · Open Settings to Relaunch ${pendingElectron.slice(0, 3).join("/")} themed`
          : "";
      dispatch({
        type: "pushToast",
        tone: "ok",
        text: written > 0
          ? `Applied ${targetPack.name} · updated ${written} config${written === 1 ? "" : "s"}${electronHint}`
          : `${targetPack.name} is already up to date${electronHint}`,
      });
      await refreshEnvironment();
    },
    [state.tools, state.draftPack, state.packs, state.selectedPackId, refreshEnvironment],
  );

  const undoApplyReal = useCallback(async () => {
    if (!isTauriRuntime()) {
      dispatch({ type: "undoApply" });
      return;
    }
    const txId = state.history[0]?.txId ?? null;
    const res = await undoApplyNative(txId);
    if (!res.ok) {
      dispatch({ type: "pushToast", tone: "danger", text: res.error });
      return;
    }
    dispatch({ type: "undoApply" });
    const count =
      res.report.restored.length +
      res.report.removed.length +
      res.report.agent_restored.length;
    dispatch({
      type: "pushToast",
      tone: "info",
      text: `Restored ${count} file${count === 1 ? "" : "s"} from backup`,
    });
    await refreshEnvironment();
  }, [state.history, refreshEnvironment]);

  const resetToolReal = useCallback(
    async (toolId: string) => {
      if (!isTauriRuntime()) {
        dispatch({ type: "resetTool", toolId });
        return;
      }
      const res = await resetToolNative(toolId);
      if (!res.ok) {
        dispatch({ type: "pushToast", tone: "danger", text: res.error ?? "Reset failed." });
        return;
      }
      dispatch({ type: "resetTool", toolId });
      await refreshEnvironment();
    },
    [refreshEnvironment],
  );

  const resolveEscalation = useCallback(
    async (id: string, approved: boolean, note?: string) => {
      const escalation = state.escalations.find((item) => item.id === id);
      if (!escalation) return;
      if (escalation.source === "daemon" && isTauriRuntime()) {
        const result = await resolveEscalationViaDaemon(id, approved, note);
        if (!result.ok) {
          dispatch({
            type: "pushToast",
            tone: "danger",
            text: result.error ?? "uiflowd rejected the resolution.",
          });
          return;
        }
        dispatch({ type: "resolveEscalation", id, approved, note });
        const snapshot = await fetchDaemonSnapshot();
        dispatch({ type: "setDaemonSnapshot", snapshot });
        return;
      }
      dispatch({ type: "resolveEscalation", id, approved, note });
    },
    [state.escalations],
  );

  const value = useMemo(
    () => ({
      state,
      dispatch,
      refreshDaemon,
      refreshEnvironment,
      applyPackReal,
      undoApplyReal,
      resetToolReal,
      resolveEscalation,
    }),
    [
      state,
      refreshDaemon,
      refreshEnvironment,
      applyPackReal,
      undoApplyReal,
      resetToolReal,
      resolveEscalation,
    ],
  );

  return (
    <StudioContext.Provider value={value}>
      <IconPackProvider value={activeSkinPack?.skin?.iconPack ?? "default"}>
        {children}
      </IconPackProvider>
    </StudioContext.Provider>
  );
}

export function useStudio(): StudioContextValue {
  const value = useContext(StudioContext);
  if (!value) {
    throw new Error("useStudio must be used inside <StudioProvider>.");
  }
  return value;
}
