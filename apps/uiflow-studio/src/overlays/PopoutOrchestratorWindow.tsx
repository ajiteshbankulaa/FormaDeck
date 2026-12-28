import { useEffect, useState } from "react";
import { CommandRail } from "../components/CommandRail";
import { getRailConfig } from "../lib/daemon";
import { loadRailPreferences, saveRailPreferences, type RailPreferences, type RailTabId } from "../lib/types";

function isValidTab(value: unknown): value is RailTabId {
  return (
    value === "projects" ||
    value === "chats" ||
    value === "tasks" ||
    value === "swarm" ||
    value === "runtime" ||
    value === "deploy"
  );
}

export function PopoutOrchestratorWindow() {
  const [prefs, setPrefs] = useState<RailPreferences>(() => loadRailPreferences());
  const [tab, setTab] = useState<RailTabId>("projects");

  useEffect(() => {
    document.documentElement.dataset.theme = prefs.config.theme;
  }, [prefs.config.theme]);

  useEffect(() => {
    let active = true;
    let unlistenCfg: (() => void) | undefined;
    let unlistenTab: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlistenCfg = await listen<RailPreferences["config"]>("formadeck:rail-config", (ev) => {
          if (!active) return;
          setPrefs((prev) => ({ ...prev, config: ev.payload }));
        });
        unlistenTab = await listen<string>("formadeck:popout-tab", (ev) => {
          if (!active) return;
          if (isValidTab(ev.payload)) setTab(ev.payload);
        });
        const remote = await getRailConfig();
        if (active && remote) {
          setPrefs((prev) => ({ ...prev, config: remote }));
        }
      } catch {
        // browser fallback
      }
    })();

    return () => {
      active = false;
      unlistenCfg?.();
      unlistenTab?.();
    };
  }, []);

  const handlePrefsChange = (next: RailPreferences) => {
    setPrefs(next);
    saveRailPreferences(next);
  };

  return (
    <div className="h-screen w-screen bg-transparent p-1">
      <CommandRail
        mode="popout"
        prefs={prefs}
        onPrefsChange={handlePrefsChange}
        initialTab={tab}
      />
    </div>
  );
}
