import type { DaemonSnapshot } from "./types";

export const DEFAULT_DAEMON_URL = "http://127.0.0.1:17777";

export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") return false;
  const candidate = window as unknown as Record<string, unknown>;
  return "__TAURI_INTERNALS__" in candidate || "__TAURI__" in candidate;
}

export function offlineSnapshot(message: string): DaemonSnapshot {
  return {
    connected: false,
    baseUrl: DEFAULT_DAEMON_URL,
    checkedAt: new Date().toISOString(),
    error: message,
  };
}

function toErrorMessage(error: unknown, fallback: string): string {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
}

function normalizeSnapshot(raw: unknown, fallbackError: string): DaemonSnapshot {
  if (!raw || typeof raw !== "object") {
    return offlineSnapshot(fallbackError);
  }
  const record = raw as Record<string, unknown>;
  const connected = record.connected === true;
  return {
    connected,
    baseUrl: typeof record.baseUrl === "string" ? record.baseUrl : DEFAULT_DAEMON_URL,
    checkedAt: typeof record.checkedAt === "string" ? record.checkedAt : new Date().toISOString(),
    error: typeof record.error === "string" ? record.error : connected ? undefined : fallbackError,
    health:
      record.health && typeof record.health === "object"
        ? (record.health as DaemonSnapshot["health"])
        : undefined,
    pending: Array.isArray(record.pending) ? record.pending : undefined,
    policy: record.policy,
    audit:
      record.audit && typeof record.audit === "object"
        ? (record.audit as DaemonSnapshot["audit"])
        : undefined,
    visualSignal: record.visualSignal,
  };
}

/**
 * Ask the Tauri bridge for a loopback `uiflowd` snapshot (pending HOOTL queue,
 * verified policy, audit head, visual signal). The bridge reads the admin token
 * from `~/.uiflow/state/admin-token`; it never exposes it to the webview.
 */
export async function fetchDaemonSnapshot(): Promise<DaemonSnapshot> {
  if (!isTauriRuntime()) {
    return offlineSnapshot("Browser preview — desktop bridge inactive, using local demo data.");
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const raw = await invoke<unknown>("uiflow_ipc_snapshot");
    return normalizeSnapshot(raw, "uiflowd returned an empty snapshot.");
  } catch (error) {
    return offlineSnapshot(toErrorMessage(error, "Could not reach the Studio bridge."));
  }
}

export interface ResolveResult {
  ok: boolean;
  error?: string;
}

/** Resolve a pending escalation through `POST /v1/escalations/{id}/resolve`. */
export async function resolveEscalationViaDaemon(
  requestId: string,
  approved: boolean,
  note?: string,
): Promise<ResolveResult> {
  if (!isTauriRuntime()) {
    return { ok: false, error: "Desktop bridge is not attached." };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uiflow_resolve_escalation", {
      requestId,
      approved,
      note: note && note.trim() ? note.trim() : null,
    });
    return { ok: true };
  } catch (error) {
    return { ok: false, error: toErrorMessage(error, "Escalation resolve failed.") };
  }
}
