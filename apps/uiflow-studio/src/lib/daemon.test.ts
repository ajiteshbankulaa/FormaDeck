import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyPackNative, fetchDaemonSnapshot, resolveEscalationViaDaemon } from "./daemon";
import { INITIAL_PACKS } from "./packs";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

describe("tauri daemon bridge adapter", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("normalizes a connected snapshot returned by uiflow_ipc_snapshot", async () => {
    invokeMock.mockResolvedValueOnce({
      connected: true,
      baseUrl: "http://127.0.0.1:17777",
      checkedAt: "2026-12-25T10:00:00Z",
      health: { service: "formadeck-control", status: "ok", schema_version: "1.0.0" },
      pending: [{ request: { request_id: "esc-live-1" } }],
      policy: { policy_id: "oss-default" },
      audit: { latest_hash: "abc", verified: true },
      visualSignal: { state: "working" },
    });
    const snapshot = await fetchDaemonSnapshot();
    expect(invokeMock).toHaveBeenCalledWith("uiflow_ipc_snapshot");
    expect(snapshot).toMatchObject({
      connected: true,
      baseUrl: "http://127.0.0.1:17777",
      error: undefined,
      health: { service: "formadeck-control", status: "ok", schema_version: "1.0.0" },
      policy: { policy_id: "oss-default" },
      audit: { latest_hash: "abc", verified: true },
      visualSignal: { state: "working" },
    });
    expect(snapshot.pending).toHaveLength(1);
    expect(snapshot.baseUrl).toBe("http://127.0.0.1:17777");
  });

  it("keeps plain-string Tauri command errors instead of a generic fallback", async () => {
    invokeMock.mockRejectedValueOnce("GET /v1/escalations/pending failed with HTTP 401: bad token");
    const snapshot = await fetchDaemonSnapshot();
    expect(snapshot.connected).toBe(false);
    expect(snapshot.error).toBe("GET /v1/escalations/pending failed with HTTP 401: bad token");

    invokeMock.mockRejectedValueOnce("POST /v1/escalations/esc-1/resolve failed with HTTP 404: esc-1 is not pending");
    const resolved = await resolveEscalationViaDaemon("esc-1", true, "in scope");
    expect(invokeMock).toHaveBeenLastCalledWith("uiflow_resolve_escalation", {
      requestId: "esc-1",
      approved: true,
      note: "in scope",
    });
    expect(resolved).toEqual({
      ok: false,
      error: "POST /v1/escalations/esc-1/resolve failed with HTTP 404: esc-1 is not pending",
    });
  });

  it("falls back cleanly for empty-string errors and Error objects, and maps resolve args", async () => {
    invokeMock.mockRejectedValueOnce("");
    let snapshot = await fetchDaemonSnapshot();
    expect(snapshot.connected).toBe(false);
    expect(snapshot.error).toBe("Could not reach the Studio bridge.");

    invokeMock.mockRejectedValueOnce(new Error("ipc exploded"));
    snapshot = await fetchDaemonSnapshot();
    expect(snapshot.error).toBe("ipc exploded");

    invokeMock.mockResolvedValueOnce({ resolved: true });
    const okResult = await resolveEscalationViaDaemon("esc-2", false, "   ");
    expect(okResult).toEqual({ ok: true });
    expect(invokeMock).toHaveBeenLastCalledWith("uiflow_resolve_escalation", {
      requestId: "esc-2",
      approved: false,
      note: null,
    });
  });

  it("serializes customPack with camelCase fields expected by Tauri", async () => {
    const sample = INITIAL_PACKS[0]!;
    invokeMock.mockResolvedValueOnce({
      pack_id: sample.id,
      pack_name: sample.name,
      dry_run: false,
      tx_id: "tx-1",
      changed: true,
      files_written: [],
      files_removed: [],
      targets: [],
    });

    const result = await applyPackNative(sample.id, sample, ["editor.antigravity"]);
    expect(result.ok).toBe(true);
    expect(invokeMock).toHaveBeenCalledWith("uiflow_apply_pack", {
      packId: sample.id,
      customPack: expect.objectContaining({
        id: sample.id,
        name: sample.name,
        fontFamily: sample.typography.fontFamily,
        fontSize: sample.typography.fontSize,
        lineHeight: sample.typography.lineHeight,
        density: sample.ergonomics.density,
        tabWidth: sample.ergonomics.tabWidth,
        terminalPadding: sample.ergonomics.terminalPadding,
      }),
      enabledToolIds: ["editor.antigravity"],
    });
    const sent = invokeMock.mock.calls[0]?.[1] as { customPack: Record<string, unknown> };
    expect(sent.customPack).not.toHaveProperty("font_family");
    expect(sent.customPack).not.toHaveProperty("tab_width");
  });
});
