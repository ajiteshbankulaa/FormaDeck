export type RailTabId = "projects" | "chats" | "tasks" | "swarm" | "runtime" | "deploy";
export type RailSide = "left" | "right";
export type RailTrigger = "hover" | "click";
export type RailHandleStyle = "minimal" | "strip";
export type RailTheme = "obsidian" | "glass" | "paper";

export interface EdgeRailConfig {
  side: RailSide;
  trigger: RailTrigger;
  handleStyle: RailHandleStyle;
  width: number;
  height: number;
  theme: RailTheme;
}

export interface RailPreferences {
  config: EdgeRailConfig;
  visibleTabs: Record<RailTabId, boolean>;
  showChatbox: boolean;
  autoExpandOnQuestion: boolean;
  pinnedProjects: string[];
  hiddenProjects: string[];
}

export const RAIL_PREFS_STORAGE_KEY = "formadeck.railPrefs.v1";

export const DEFAULT_RAIL_CONFIG: EdgeRailConfig = {
  side: "right",
  trigger: "hover",
  handleStyle: "minimal",
  width: 420,
  height: 640,
  theme: "obsidian",
};

export const DEFAULT_RAIL_PREFS: RailPreferences = {
  config: DEFAULT_RAIL_CONFIG,
  visibleTabs: {
    projects: true,
    chats: true,
    tasks: true,
    swarm: true,
    runtime: true,
    deploy: true,
  },
  showChatbox: true,
  autoExpandOnQuestion: true,
  pinnedProjects: [],
  hiddenProjects: [],
};

export function loadRailPreferences(): RailPreferences {
  if (typeof window === "undefined") return DEFAULT_RAIL_PREFS;
  try {
    const raw = window.localStorage.getItem(RAIL_PREFS_STORAGE_KEY);
    if (!raw) return DEFAULT_RAIL_PREFS;
    const parsed = JSON.parse(raw) as Partial<RailPreferences>;
    const cfg = parsed.config ?? ({} as Partial<EdgeRailConfig>);
    const tabs = parsed.visibleTabs ?? ({} as Partial<Record<RailTabId, boolean>>);
    return {
      config: {
        side: cfg.side === "left" ? "left" : "right",
        trigger: cfg.trigger === "click" ? "click" : "hover",
        handleStyle: cfg.handleStyle === "strip" ? "strip" : "minimal",
        width:
          typeof cfg.width === "number" && Number.isFinite(cfg.width)
            ? Math.max(320, Math.min(520, Math.round(cfg.width)))
            : DEFAULT_RAIL_CONFIG.width,
        height:
          typeof cfg.height === "number" && Number.isFinite(cfg.height)
            ? Math.max(460, Math.min(860, Math.round(cfg.height)))
            : DEFAULT_RAIL_CONFIG.height,
        theme: cfg.theme === "glass" || cfg.theme === "paper" ? cfg.theme : "obsidian",
      },
      visibleTabs: {
        projects: tabs.projects !== false,
        chats: tabs.chats !== false,
        tasks: tabs.tasks !== false,
        swarm: tabs.swarm !== false,
        runtime: tabs.runtime !== false,
        deploy: tabs.deploy !== false,
      },
      showChatbox: parsed.showChatbox !== false,
      autoExpandOnQuestion: parsed.autoExpandOnQuestion !== false,
      pinnedProjects: Array.isArray(parsed.pinnedProjects)
        ? parsed.pinnedProjects.filter((p): p is string => typeof p === "string")
        : [],
      hiddenProjects: Array.isArray(parsed.hiddenProjects)
        ? parsed.hiddenProjects.filter((p): p is string => typeof p === "string")
        : [],
    };
  } catch {
    return DEFAULT_RAIL_PREFS;
  }
}

export function saveRailPreferences(prefs: RailPreferences): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(RAIL_PREFS_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

export interface DaemonSnapshot {
  connected: boolean;
  baseUrl: string;
  checkedAt: string;
  error?: string;
  health?: {
    service?: string;
    status?: string;
    schema_version?: string;
  };
  pending?: unknown[];
  policy?: unknown;
  audit?: {
    latest_hash?: string;
    verified?: boolean;
  };
  visualSignal?: unknown;
}
