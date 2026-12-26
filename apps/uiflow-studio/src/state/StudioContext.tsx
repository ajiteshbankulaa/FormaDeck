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
import { createInitialState } from "../lib/packs";
import type { StudioAction, StudioState } from "../lib/types";
import { studioReducer } from "./reducer";

interface StudioContextValue {
  state: StudioState;
  dispatch: Dispatch<StudioAction>;
  refreshDaemon: () => Promise<void>;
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

  useEffect(() => {
    document.documentElement.dataset.nav = state.navLayout;
    try {
      window.localStorage.setItem("formadeck.navLayout", state.navLayout);
    } catch {
      // ignore storage errors
    }
  }, [state.navLayout]);

  const refreshDaemon = useCallback(async () => {
    const snapshot = await fetchDaemonSnapshot();
    dispatch({ type: "setDaemonSnapshot", snapshot });
  }, []);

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
    }, 5000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, []);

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
