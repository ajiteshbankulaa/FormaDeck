import type { CustomSessionSource, QuickCommandTarget, StructuredQuestion } from "../../lib/daemon";
import type { Policy, statusLabel } from "../../lib/control";

export interface LiveQuestion {
  key: string;
  id: string;
  agent: string;
  question: string;
  detail: string;
  source: "embedded" | "daemon";
}

export interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  target: QuickCommandTarget;
  text: string;
  ok?: boolean;
  exitCode?: number;
  tokens?: number;
  cost?: number;
  durationMs?: number;
  images?: Array<{ name: string; previewUrl: string }>;
  timestamp: string;
}

export interface ChatThread {
  state?: keyof typeof statusLabel;
  policy?: Policy;
  updated?: number;
  seen?: boolean;
  detail?: string;
  session?: string;
  pastSessions?: string[];
  pendingQuestions?: StructuredQuestion[];
  cwd?: string;
  id: string;
  title: string;
  target: QuickCommandTarget;
  messages: ChatMessage[];
}

export interface RailThemeClasses {
  borderCls: string;
  divideCls: string;
  mutedCls: string;
  subtleBg: string;
  hoverBg: string;
  accentText: string;
  accentLine: string;
}

export const CHAT_STORAGE_KEY = "formadeck.railChat.v1";
export const CUSTOM_SOURCES_KEY = "fd.customSources";
export const DISMISSED_EXT_KEY = "fd.dismissedExternal";

export const DEFAULT_THREAD = (): ChatThread => ({
  id: crypto.randomUUID(),
  title: "General",
  target: "codex",
  messages: [],
});

export function loadChatThreads(): ChatThread[] {
  if (typeof window === "undefined") return [DEFAULT_THREAD()];
  try {
    const raw = window.localStorage.getItem(CHAT_STORAGE_KEY);
    if (!raw) return [DEFAULT_THREAD()];
    const parsed = JSON.parse(raw) as unknown;
    if (Array.isArray(parsed) && parsed.length > 0) {
      return parsed.filter(
        (t): t is ChatThread =>
          Boolean(
            t &&
              typeof t === "object" &&
              "id" in t &&
              "messages" in t &&
              Array.isArray((t as ChatThread).messages),
          ),
      );
    }
  } catch {
    // ignore storage errors
  }
  return [DEFAULT_THREAD()];
}

export function saveChatThreads(threads: ChatThread[]): boolean {
  if (typeof window === "undefined") return false;
  try {
    window.localStorage.setItem(CHAT_STORAGE_KEY, JSON.stringify(threads));
    return true;
  } catch {
    return false;
  }
}

export function loadCustomSources(): CustomSessionSource[] {
  if (typeof window === "undefined") return [];
  try {
    const raw = window.localStorage.getItem(CUSTOM_SOURCES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (s): s is CustomSessionSource =>
        Boolean(
          s &&
            typeof s === "object" &&
            typeof (s as CustomSessionSource).id === "string" &&
            typeof (s as CustomSessionSource).name === "string" &&
            typeof (s as CustomSessionSource).folderPath === "string",
        ),
    );
  } catch {
    return [];
  }
}

export function saveCustomSources(sources: CustomSessionSource[]): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(CUSTOM_SOURCES_KEY, JSON.stringify(sources));
  } catch {
    // ignore storage errors
  }
}

export function loadDismissedExternal(): Record<string, number> {
  if (typeof window === "undefined") return {};
  try {
    const raw = window.localStorage.getItem(DISMISSED_EXT_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    return parsed && typeof parsed === "object" ? (parsed as Record<string, number>) : {};
  } catch {
    return {};
  }
}

export function saveDismissedExternal(map: Record<string, number>): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(DISMISSED_EXT_KEY, JSON.stringify(map));
  } catch {
    // ignore storage errors
  }
}

export function formatAge(secs: number): string {
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m`;
  if (secs < 86400) return `${Math.floor(secs / 3600)}h`;
  return `${Math.floor(secs / 86400)}d`;
}

export function shortClock(): string {
  const now = new Date();
  return `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`;
}

export function folderName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

export function normalizePath(path: string | null | undefined): string {
  if (!path) return "";
  return path.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

export function matchesProject(sessionPath: string | null | undefined, repoRoot: string | null): boolean {
  const a = normalizePath(sessionPath);
  const b = normalizePath(repoRoot);
  if (!a || !b) return false;
  return a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`);
}

export function mapPendingList(
  raw: unknown[] | undefined,
  source: "embedded" | "daemon",
): LiveQuestion[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item) => {
      if (!item || typeof item !== "object") return null;
      const obj = item as Record<string, unknown>;
      const req = (
        obj.request && typeof obj.request === "object" ? obj.request : obj
      ) as Record<string, unknown>;
      const meta = (
        req.metadata && typeof req.metadata === "object" ? req.metadata : {}
      ) as Record<string, unknown>;
      const id =
        typeof req.request_id === "string"
          ? req.request_id
          : typeof req.id === "string"
            ? req.id
            : "";
      if (!id) return null;
      return {
        id,
        key: `${source}:${id}`,
        agent:
          typeof meta.agent_id === "string"
            ? meta.agent_id
            : typeof req.source === "string"
              ? req.source
              : "Agent",
        question:
          typeof req.summary === "string"
            ? req.summary
            : typeof req.reason === "string"
              ? req.reason
              : "Approval requested",
        detail:
          [req.action, req.target, req.severity]
            .filter((x) => typeof x === "string")
            .join(" · ") || "Pending action",
        source,
      };
    })
    .filter((x): x is LiveQuestion => x !== null);
}
