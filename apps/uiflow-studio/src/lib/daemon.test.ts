import { mapPendingList } from "../components/CommandRail";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  fetchDaemonSnapshot,
  fetchDeploymentsStatus,
  fetchProjects,
  resolveEscalationViaDaemon,
  updateRailConfig,
} from "./daemon";
import { DEFAULT_RAIL_CONFIG } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

describe("tauri bridge adapter", () => {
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
    expect(snapshot.connected).toBe(true);
    expect(snapshot.pending).toHaveLength(1);
  });

  it("keeps plain-string Tauri command errors and maps resolve args", async () => {
    invokeMock.mockRejectedValueOnce("GET /v1/escalations/pending failed with HTTP 401");
    const snapshot = await fetchDaemonSnapshot();
    expect(snapshot.connected).toBe(false);
    expect(snapshot.error).toBe("GET /v1/escalations/pending failed with HTTP 401");

    invokeMock.mockResolvedValueOnce({ resolved: true });
    const okResult = await resolveEscalationViaDaemon("daemon", "esc-2", false, "   ");
    expect(okResult).toEqual({ ok: true });
    expect(invokeMock).toHaveBeenLastCalledWith("uiflow_resolve_escalation", {
      source: "daemon",
      requestId: "esc-2",
      approved: false,
      note: null,
    });
  });

  it("keeps equal IDs distinct and never retries an expired decision on the other broker", async () => {
    const raw = [{request: {request_id: "same", action: "edit"}}];
    const [local] = mapPendingList(raw, "embedded");
    const [remote] = mapPendingList(raw, "daemon");
    expect(local!.key).not.toEqual(remote!.key);
    invokeMock.mockRejectedValueOnce("Request expired");
    const result = await resolveEscalationViaDaemon(local!.source, local!.id, true, "proceed");
    expect(result).toEqual({ok:false,error:"Request expired"});
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("uiflow_resolve_escalation", {
      requestId: "same", source: "embedded", approved: true, note: "proceed"
    });
  });

  it("fetches projects, deployments, and updates edge rail config", async () => {
    invokeMock.mockResolvedValueOnce([
      {
        name: "FormaDeck",
        path: "C:/repo",
        branch: "main",
        changedFiles: 2,
        lastCommit: "pivot to edge rail",
        isGit: true,
      },
    ]);
    const projects = await fetchProjects();
    expect(invokeMock).toHaveBeenCalledWith("uiflow_list_projects");
    expect(projects[0]?.name).toBe("FormaDeck");

    invokeMock.mockResolvedValueOnce({
      repoRoot: "C:/repo",
      targets: [{ provider: "GitHub Actions", configFile: "1 workflow(s)" }],
      ciRuns: [],
      localPorts: [],
      dockerContainers: [],
    });
    const deploy = await fetchDeploymentsStatus("C:/repo");
    expect(invokeMock).toHaveBeenLastCalledWith("uiflow_deployments_status", { repoRoot: "C:/repo" });
    expect(deploy?.targets[0]?.provider).toBe("GitHub Actions");

    const nextCfg = { ...DEFAULT_RAIL_CONFIG, side: "left" as const, trigger: "click" as const };
    invokeMock.mockResolvedValueOnce(nextCfg);
    const updated = await updateRailConfig(nextCfg);
    expect(invokeMock).toHaveBeenLastCalledWith("uiflow_update_rail_config", { config: nextCfg });
    expect(updated?.side).toBe("left");
    expect(updated?.trigger).toBe("click");
  });
});
