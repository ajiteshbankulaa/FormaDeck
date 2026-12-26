import { useEffect, useState } from "react";
import { getOverlayState, type OverlaySyncPayload } from "../lib/daemon";
import { OrchestratorPanel, type OrchestratorTab } from "./OrchestratorPanel";

function isValidTab(value: unknown): value is OrchestratorTab {
  return value === "agents" || value === "chat" || value === "diff" || value === "runtime";
}

export function PopoutOrchestratorWindow() {
  const [aesthetic, setAesthetic] = useState("obsidian");
  const [tab, setTab] = useState<OrchestratorTab>("agents");

  useEffect(() => {
    document.documentElement.classList.add("overlay-transparent");
    document.documentElement.dataset.aesthetic = aesthetic;
    return () => {
      document.documentElement.classList.remove("overlay-transparent");
    };
  }, [aesthetic]);

  useEffect(() => {
    let active = true;
    let unlistenState: (() => void) | undefined;
    let unlistenTab: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenState = await listen<OverlaySyncPayload>("formadeck:overlay-state", (ev) => {
          if (!active) return;
          setAesthetic(ev.payload.aesthetic);
        });
        unlistenTab = await listen<string>("formadeck:popout-tab", (ev) => {
          if (!active) return;
          if (isValidTab(ev.payload)) setTab(ev.payload);
        });
        const initial = await getOverlayState();
        if (active && initial) {
          setAesthetic(initial.aesthetic);
        }
      } catch {
        // browser preview fallback
      }
    })();

    return () => {
      active = false;
      unlistenState?.();
      unlistenTab?.();
    };
  }, []);

  return <OrchestratorPanel mode="popout" aesthetic={aesthetic} initialTab={tab} />;
}
