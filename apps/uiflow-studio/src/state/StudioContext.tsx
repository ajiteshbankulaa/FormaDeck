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
import { fetchDaemonSnapshot, isTauriRuntime, resolveEscalationViaDaemon } from "../lib/daemon";
import { createInitialState } from "../lib/seed";
import type { StudioAction, StudioState } from "../lib/types";
import { studioReducer } from "./reducer";

interface StudioContextValue {
  state: StudioState;
  dispatch: Dispatch<StudioAction>;
  refreshDaemon: () => Promise<void>;
  resolveEscalation: (id: string, approved: boolean, note?: string) => Promise<void>;
}

const StudioContext = createContext<StudioContextValue | null>(null);

export function StudioProvider({ children, initialState }: { children: ReactNode; initialState?: StudioState }) {
  const [state, dispatch] = useReducer(studioReducer, initialState, (seed) => seed ?? createInitialState());

  const refreshDaemon = useCallback(async () => {
    const snapshot = await fetchDaemonSnapshot();
    dispatch({ type: "setDaemonSnapshot", snapshot });
  }, []);

  // The desktop bridge is only polled inside Tauri; browser preview stays in demo mode.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const poll = async () => {
      const snapshot = await fetchDaemonSnapshot();
      if (!cancelled) dispatch({ type: "setDaemonSnapshot", snapshot });
    };
    void poll();
    const interval = window.setInterval(() => {
      void poll();
    }, 4000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, []);

  // One-second simulation clock: lease TTLs, heartbeats, and HOOTL timeouts.
  useEffect(() => {
    const interval = window.setInterval(() => {
      dispatch({ type: "tick" });
    }, 1000);
    return () => window.clearInterval(interval);
  }, []);

  const resolveEscalation = useCallback(
    async (id: string, approved: boolean, note?: string) => {
      const escalation = state.escalations.find((item) => item.id === id);
      if (!escalation) return;
      if (escalation.source === "daemon" && isTauriRuntime()) {
        const result = await resolveEscalationViaDaemon(id, approved, note);
        if (!result.ok) {
          dispatch({ type: "pushToast", tone: "danger", text: result.error ?? "uiflowd rejected the resolution." });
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
    () => ({ state, dispatch, refreshDaemon, resolveEscalation }),
    [state, refreshDaemon, resolveEscalation],
  );

  return <StudioContext.Provider value={value}>{children}</StudioContext.Provider>;
}

export function useStudio(): StudioContextValue {
  const value = useContext(StudioContext);
  if (!value) {
    throw new Error("useStudio must be used inside <StudioProvider>.");
  }
  return value;
}
