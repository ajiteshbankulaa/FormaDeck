import { describe, expect, it } from "vitest";
import { classifyDroppedFiles, SAMPLE_FILES } from "../lib/importer";
import { verifyLedger } from "../lib/ledger";
import { createInitialState } from "../lib/seed";
import type { DaemonSnapshot, StudioState } from "../lib/types";
import { studioReducer } from "./reducer";

const AT = "2026-12-25T10:30:00.000Z";

function fresh(): StudioState {
  return createInitialState();
}

describe("studioReducer · demo studio", () => {
  it("simulates avatar states, terminal events, and chat replies", () => {
    let state = studioReducer(fresh(), { type: "setAvatarState", state: "error", at: AT });
    expect(state.demo.avatarState).toBe("error");
    expect(state.demo.lastEvent).toEqual({ kind: "build.failed", source: "studio.simulator", at: AT });
    expect(state.demo.messages.at(-1)?.text).toContain("Error");

    const before = state.demo.messages.length;
    state = studioReducer(state, { type: "addChat", text: "   ", at: AT });
    expect(state.demo.messages).toHaveLength(before);

    state = studioReducer(state, { type: "addChat", text: "Show me the diff", at: AT });
    expect(state.demo.messages).toHaveLength(before + 2);
    expect(state.demo.messages.at(-2)).toMatchObject({ role: "user", text: "Show me the diff" });
    expect(state.demo.messages.at(-1)?.text).toContain("Safety & Audit");
  });

  it("docks, hides, and resets canvas regions", () => {
    let state = studioReducer(fresh(), { type: "dockRegion", region: "sidebar", zone: "right" });
    state = studioReducer(state, { type: "dockRegion", region: "panel", zone: "right" });
    state = studioReducer(state, { type: "dockRegion", region: "activityBar", zone: "bottom" });
    expect(state.demo.layout).toEqual({ activityBar: "left", sidebar: "right", panel: "right" });

    state = studioReducer(state, { type: "hideRegion", region: "activityBar" });
    state = studioReducer(state, { type: "hideRegion", region: "panel" });
    expect(state.demo.layout).toEqual({ activityBar: "hidden", sidebar: "right", panel: "hidden" });

    state = studioReducer(state, { type: "resetLayout" });
    expect(state.demo.layout).toEqual({ activityBar: "left", sidebar: "left", panel: "bottom" });
  });

  it("updates ergonomics and shader config with clamping", () => {
    let state = studioReducer(fresh(), { type: "updateEditorErgonomics", patch: { tabWidth: 99, minimap: false, cursorStyle: "block" } });
    expect(state.config.ergonomics.editor).toMatchObject({ tabWidth: 16, minimap: false, cursorStyle: "block" });
    state = studioReducer(state, { type: "updateTerminalErgonomics", patch: { opacity: 4, scrollbackLines: -5 } });
    expect(state.config.ergonomics.terminal.opacity).toBe(1);
    expect(state.config.ergonomics.terminal.scrollbackLines).toBe(100);
    state = studioReducer(state, { type: "updateChatErgonomics", patch: { density: "compact", showAvatars: false } });
    expect(state.config.ergonomics.chat).toMatchObject({ density: "compact", showAvatars: false });

    state = studioReducer(state, { type: "toggleShader", name: "subtle-grain" });
    expect(state.config.shaders.find((shader) => shader.name === "subtle-grain")?.enabled).toBe(false);
    state = studioReducer(state, { type: "setShaderUniform", name: "crt-scanlines", uniform: "intensity", value: 0.8 });
    expect(state.config.shaders.find((shader) => shader.name === "crt-scanlines")?.uniforms.intensity).toBe(0.8);
    state = studioReducer(state, { type: "setActiveShader", name: "bloom-edge" });
    expect(state.config.activeShader).toBe("bloom-edge");
    const unchanged = studioReducer(state, { type: "setActiveShader", name: "missing" });
    expect(unchanged.config.activeShader).toBe("bloom-edge");
  });
});

describe("studioReducer · avatar hub", () => {
  it("filters, selects, and assigns the companion", () => {
    let state = studioReducer(fresh(), { type: "setAvatarFormatFilter", format: "vrm_3d" });
    state = studioReducer(state, { type: "setAvatarSourceFilter", source: "registry" });
    expect(state.hub.formatFilter).toBe("vrm_3d");
    expect(state.hub.sourceFilter).toBe("registry");
    state = studioReducer(state, { type: "selectAvatarModel", id: "atlas-vrm" });
    expect(state.hub.selectedId).toBe("atlas-vrm");
    state = studioReducer(state, { type: "setCompanion", id: "echo-live2d" });
    expect(state.hub.companionId).toBe("echo-live2d");
    expect(state.toasts.at(-1)?.text).toContain("Echo (Live2D)");
    const ignored = studioReducer(state, { type: "setCompanion", id: "missing" });
    expect(ignored.hub.companionId).toBe("echo-live2d");
  });

  it("imports samples, audits each accepted artifact, and dedupes repeated imports", () => {
    const expected = classifyDroppedFiles(SAMPLE_FILES);
    let state = studioReducer(fresh(), { type: "importDroppedFiles", files: SAMPLE_FILES, at: AT });
    expect(state.hub.models).toHaveLength(10 + expected.models.length);
    expect(state.hub.importedThemes).toHaveLength(1);
    expect(state.hub.importLog).toHaveLength(expected.log.length);
    expect(state.ledger.entries).toHaveLength(4 + expected.models.length + expected.themes.length);
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);
    expect(state.hub.selectedId).toBe(state.hub.models[10].id);
    expect(state.toasts.at(-1)?.text).toContain("Imported 2 avatars + 1 palette");
    expect(state.hub.models[10]).toMatchObject({ format: "sprite_8x9", imported: true, source: "local" });

    state = studioReducer(state, { type: "importDroppedFiles", files: SAMPLE_FILES, at: AT });
    const ids = state.hub.models.map((model) => model.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids.filter((id) => id === "biscuit-pet-petdex").length).toBe(1);
    expect(ids.some((id) => id.startsWith("biscuit-pet-petdex-"))).toBe(true);
    expect(state.hub.importedThemes).toHaveLength(1);
    expect(state.hub.importLog.length).toBeLessThanOrEqual(8);
  });

  it("rejects unsupported drops without touching the ledger", () => {
    const state = studioReducer(fresh(), { type: "importDroppedFiles", files: [{ name: "readme.txt", text: "hi" }], at: AT });
    expect(state.hub.models).toHaveLength(10);
    expect(state.hub.importLog[0]).toMatchObject({ ok: false, kind: "error" });
    expect(state.ledger.entries).toHaveLength(4);
    expect(state.toasts.at(-1)).toMatchObject({ tone: "danger" });
  });
});

describe("studioReducer · skills and shims", () => {
  it("edits the canonical skill and toggles targets", () => {
    let state = studioReducer(fresh(), { type: "updateSkill", patch: { slug: "release-check", kind: "command" } });
    expect(state.skill).toMatchObject({ slug: "release-check", kind: "command" });
    state = studioReducer(state, { type: "toggleSkillTarget", target: "freebuff" });
    expect(state.skill.targets).not.toContain("freebuff");
    state = studioReducer(state, { type: "toggleSkillTarget", target: "cursor" });
    expect(state.skill.targets).toContain("cursor");
    state = studioReducer(state, { type: "toggleSkillTarget", target: "cursor" });
    expect(state.skill.targets).not.toContain("cursor");
  });

  it("approves, revokes, and auto-revokes shims with digest-bound audit entries", () => {
    let state = studioReducer(fresh(), { type: "approveShim", id: "run-tests", at: AT });
    expect(state.shims.find((shim) => shim.id === "run-tests")?.status).toBe("approved");
    expect(state.ledger.entries.at(-1)).toMatchObject({
      action: "shim.approve",
      target: "shim:run-tests",
      capability_tier: "L3_SHIM",
      decision: "allow",
    });

    // Editing with identical fields is a no-op (same digest).
    const same = studioReducer(state, { type: "editShim", id: "run-tests", command: "cargo", args: ["test", "--workspace"] });
    expect(same).toBe(state);

    const previousDigest = state.shims.find((shim) => shim.id === "run-tests")?.digest;
    state = studioReducer(state, {
      type: "editShim",
      id: "run-tests",
      command: "cargo",
      args: ["test", "--workspace", "--all-features"],
      at: AT,
    });
    const edited = state.shims.find((shim) => shim.id === "run-tests");
    expect(edited?.status).toBe("auto_revoked");
    expect(edited?.digest).not.toBe(previousDigest);
    expect(edited?.note).toContain("re-approval required");
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "shim.auto_revoke", decision: "deny" });

    state = studioReducer(state, { type: "approveShim", id: "run-tests", at: AT });
    state = studioReducer(state, { type: "revokeShim", id: "run-tests", at: AT, reason: "Operator revoked." });
    expect(state.shims.find((shim) => shim.id === "run-tests")?.status).toBe("revoked");
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "shim.revoke", decision: "deny", reason: "Operator revoked." });
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);
  });
});

describe("studioReducer · mission control", () => {
  it("approves an escalation, approves its matching shim, and records the decision", () => {
    let state = studioReducer(fresh(), {
      type: "resolveEscalation",
      id: "esc-7f3a91c2",
      approved: true,
      note: "Tests are in scope.",
      at: AT,
    });
    expect(state.escalations.map((item) => item.id)).not.toContain("esc-7f3a91c2");
    expect(state.resolvedEscalations.at(-1)).toMatchObject({
      id: "esc-7f3a91c2",
      approved: true,
      note: "Tests are in scope.",
      timeout: false,
    });
    expect(state.shims.find((shim) => shim.id === "run-tests")?.status).toBe("approved");
    const entry = state.ledger.entries.at(-1);
    expect(entry).toMatchObject({
      action: "escalation.resolved",
      decision: "allow",
      capability_tier: "L3_SHIM",
      target: "workspace:FormaDeck",
    });
    expect(entry?.reason).toContain("Tests are in scope.");
    expect(entry?.metadata).toMatchObject({ request_id: "esc-7f3a91c2", approved: true, source: "demo" });
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);
  });

  it("rejects an escalation without approving the shim and ignores unknown ids", () => {
    let state = studioReducer(fresh(), { type: "resolveEscalation", id: "esc-2b8e44d0", approved: false, at: AT });
    expect(state.escalations.map((item) => item.id)).toEqual(["esc-7f3a91c2", "esc-9c01d4af"]);
    expect(state.resolvedEscalations.at(-1)).toMatchObject({ id: "esc-2b8e44d0", approved: false });
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "escalation.resolved", decision: "deny" });
    expect(state.shims.find((shim) => shim.id === "db-migrate")?.status).toBe("not_approved");
    const unknown = studioReducer(state, { type: "resolveEscalation", id: "missing", approved: true });
    expect(unknown).toBe(state);
  });

  it("pauses and resumes agents with audit entries", () => {
    let state = studioReducer(fresh(), { type: "selectAgent", id: "claude-code" });
    expect(state.swarm.selectedAgentId).toBe("claude-code");
    state = studioReducer(state, { type: "togglePauseAgent", id: "claude-code", at: AT });
    expect(state.swarm.agents.find((agent) => agent.id === "claude-code")?.paused).toBe(true);
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "agent.pause", target: "agent:claude-code" });
    state = studioReducer(state, { type: "togglePauseAgent", id: "claude-code", at: AT });
    expect(state.swarm.agents.find((agent) => agent.id === "claude-code")?.paused).toBe(false);
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "agent.resume" });
  });

  it("kill-switch terminates an agent, frees its leases, and rejects its pending escalations", () => {
    let state = studioReducer(fresh(), { type: "killAgent", id: "claude-code", at: AT });
    expect(state.swarm.agents.find((agent) => agent.id === "claude-code")).toMatchObject({
      killed: true,
      alive: false,
      paused: false,
      visualState: "sleeping",
    });
    expect(state.swarm.leases.map((lease) => lease.id)).not.toContain("lease-4a91c2e0");
    expect(state.swarm.leases).toHaveLength(4);
    expect(state.escalations.map((item) => item.id)).not.toContain("esc-7f3a91c2");
    expect(state.resolvedEscalations).toHaveLength(1);
    expect(state.resolvedEscalations[0]).toMatchObject({ id: "esc-7f3a91c2", approved: false });
    expect(state.ledger.entries.slice(-2).map((entry) => entry.action)).toEqual(["agent.kill", "escalation.resolved"]);
    expect(state.ledger.entries.at(-2)?.metadata).toMatchObject({ released_leases: 1, rejected_escalations: 1 });

    const again = studioReducer(state, { type: "killAgent", id: "claude-code", at: AT });
    expect(again).toBe(state);
    const resume = studioReducer(state, { type: "togglePauseAgent", id: "claude-code" });
    expect(resume.swarm.agents.find((agent) => agent.id === "claude-code")?.paused).toBe(false);
  });

  it("releases a single lease with an audit entry", () => {
    let state = studioReducer(fresh(), { type: "releaseLease", id: "lease-7c3f0b12", at: AT });
    expect(state.swarm.leases.map((lease) => lease.id)).not.toContain("lease-7c3f0b12");
    expect(state.swarm.leases).toHaveLength(4);
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "mcp.tool.release_paths", target: "lease:lease-7c3f0b12" });
    const unknown = studioReducer(state, { type: "releaseLease", id: "lease-missing" });
    expect(unknown).toBe(state);
  });

  it("ticks lease TTLs, freezes paused heartbeats, and auto-denies expired escalations", () => {
    let state = fresh();
    state = {
      ...state,
      swarm: {
        ...state.swarm,
        leases: state.swarm.leases.map((lease) =>
          lease.id === "lease-c0ffee11" ? { ...lease, ttlSecs: 1 } : lease,
        ),
      },
      escalations: state.escalations.map((escalation) =>
        escalation.id === "esc-9c01d4af" ? { ...escalation, timeoutSecs: 1 } : escalation,
      ),
    };
    state = studioReducer(state, { type: "togglePauseAgent", id: "claude-code" });
    const pausedAge = state.swarm.agents.find((agent) => agent.id === "claude-code")?.heartbeatAgeSec;
    const resumedAge = state.swarm.agents.find((agent) => agent.id === "codex-cli")?.heartbeatAgeSec ?? 0;

    state = studioReducer(state, { type: "tick", at: AT });
    expect(state.swarm.leases.map((lease) => lease.id)).not.toContain("lease-c0ffee11");
    expect(state.swarm.leases).toHaveLength(4);
    // claude-code is paused: its heartbeat and its lease TTL stay frozen while other leases tick down.
    expect(state.swarm.leases.find((lease) => lease.id === "lease-4a91c2e0")?.ttlSecs).toBe(142);
    expect(state.swarm.leases.find((lease) => lease.id === "lease-7c3f0b12")?.ttlSecs).toBe(95);
    expect(state.swarm.agents.find((agent) => agent.id === "claude-code")?.heartbeatAgeSec).toBe(pausedAge);
    const tickedAge = state.swarm.agents.find((agent) => agent.id === "codex-cli")?.heartbeatAgeSec ?? 0;
    expect(tickedAge).toBe((resumedAge + 1) % 10);
    expect(state.escalations.map((item) => item.id)).not.toContain("esc-9c01d4af");
    expect(state.resolvedEscalations.at(-1)).toMatchObject({ id: "esc-9c01d4af", approved: false, timeout: true });
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "escalation.resolved", decision: "deny" });
    expect(state.ledger.entries.at(-1)?.reason).toContain("timed out");
    expect(state.toasts.at(-1)?.tone).toBe("warn");
  });

  it("returns the same state when a tick changes nothing", () => {
    let state = fresh();
    state = {
      ...state,
      swarm: {
        ...state.swarm,
        agents: state.swarm.agents.map((agent) => ({ ...agent, paused: true, killed: false, alive: true })),
        leases: [],
      },
      escalations: [],
    };
    const ticked = studioReducer(state, { type: "tick", at: AT });
    expect(ticked).toBe(state);
  });
});

describe("studioReducer · safety and audit", () => {
  it("gates Apply on diff review, applies as one transaction, and undoes in one click", () => {
    let state = fresh();
    const unchanged = studioReducer(state, { type: "applyPatches", at: AT });
    expect(unchanged).toBe(state);

    state = studioReducer(state, { type: "selectPatchTarget", id: "claude-settings" });
    expect(state.patches.targets.find((target) => target.id === "claude-settings")).toMatchObject({ reviewed: true });
    const blocked = studioReducer(state, { type: "applyPatches", at: AT });
    expect(blocked).toBe(state);

    state = studioReducer(state, { type: "togglePatchIncluded", id: "trust-store" });
    expect(state.patches.targets.find((target) => target.id === "trust-store")?.included).toBe(false);
    state = studioReducer(state, { type: "previewAllIncluded" });
    expect(state.patches.targets.filter((target) => target.included).every((target) => target.reviewed)).toBe(true);
    expect(state.patches.targets.find((target) => target.id === "trust-store")?.reviewed).toBe(false);

    state = studioReducer(state, { type: "applyPatches", at: AT });
    expect(state.patches.transactions).toHaveLength(1);
    expect(state.patches.transactions[0]).toMatchObject({ id: "tx-0001", status: "applied", targetIds: ["claude-settings", "codex-config", "opencode-theme", "skill-projection"] });
    expect(state.patches.targets.filter((target) => target.status === "applied")).toHaveLength(4);
    expect(state.patches.targets.find((target) => target.id === "trust-store")?.status).toBe("pending");
    expect(state.patches.nextTx).toBe(2);
    expect(state.ledger.entries).toHaveLength(8);
    expect(state.ledger.entries.slice(-4).map((entry) => entry.action)).toEqual(["theme.apply", "theme.apply", "theme.apply", "skill.project"]);
    expect(state.ledger.entries.at(-1)?.metadata).toMatchObject({ tx_id: "tx-0001" });
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);

    const reapply = studioReducer(state, { type: "applyPatches", at: AT });
    expect(reapply).toBe(state);

    state = studioReducer(state, { type: "undoTransaction", txId: "tx-0001", at: AT });
    expect(state.patches.transactions[0]).toMatchObject({ id: "tx-0001", status: "undone", undoneAt: AT });
    expect(state.patches.targets.filter((target) => target.status === "undone")).toHaveLength(4);
    expect(state.patches.targets.find((target) => target.id === "trust-store")?.status).toBe("pending");
    expect(state.ledger.entries.at(-1)).toMatchObject({ action: "transaction.undo", target: "tx:tx-0001" });
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);

    const doubleUndo = studioReducer(state, { type: "undoTransaction", txId: "tx-0001", at: AT });
    expect(doubleUndo).toBe(state);

    // Previewed targets can be applied again as tx-0002.
    state = studioReducer(state, { type: "previewAllIncluded" });
    state = studioReducer(state, { type: "applyPatches", at: AT });
    expect(state.patches.transactions.map((tx) => tx.id)).toEqual(["tx-0002", "tx-0001"]);
  });

  it("verifies the ledger chain and reports status as a toast", () => {
    let state = studioReducer(fresh(), { type: "verifyLedger", at: AT });
    expect(state.ledger.lastVerifiedAt).toBe(AT);
    expect(state.toasts.at(-1)).toMatchObject({ tone: "ok" });
    expect(state.toasts.at(-1)?.text).toContain("Ledger verified · 4 entries");
  });
});

describe("studioReducer · daemon snapshots and toasts", () => {
  it("merges live pending escalations and drops ids already resolved in Studio", () => {
    const snapshot: DaemonSnapshot = {
      connected: true,
      baseUrl: "http://127.0.0.1:17777",
      checkedAt: AT,
      health: { service: "formadeck-control", status: "ok", schema_version: "1.0.0" },
      pending: [
        {
          request: {
            request_id: "esc-live-1",
            action: "shim.run:deploy",
            target: "workspace:prod",
            capability_tier: "L3_SHIM",
            severity: "critical",
            reason: "Deploy requested by agent",
            timeout_secs: 300,
            metadata: {
              agent_id: "codex-cli",
              diff_path: "deploy.toml",
              preview_before: ["replicas = 1"],
              preview_after: ["replicas = 2"],
            },
          },
          created_at_rfc3339: AT,
          seconds_remaining: 120,
        },
        {
          request: {
            request_id: "esc-2b8e44d0",
            action: "shim.run:dup",
            target: "workspace:dup",
            capability_tier: "L3_SHIM",
            severity: "warn",
            reason: "Duplicated demo id",
          },
        },
      ],
    };
    let state = studioReducer(fresh(), { type: "resolveEscalation", id: "esc-2b8e44d0", approved: false, at: AT });
    state = studioReducer(state, { type: "setDaemonSnapshot", snapshot });
    expect(state.daemon.connected).toBe(true);
    expect(state.escalations.map((item) => item.id)).not.toContain("esc-2b8e44d0");
    const live = state.escalations.find((item) => item.id === "esc-live-1");
    expect(live).toMatchObject({
      source: "daemon",
      agentId: "codex-cli",
      action: "shim.run:deploy",
      severity: "critical",
      timeoutSecs: 120,
      diff: { path: "deploy.toml", before: ["replicas = 1"], after: ["replicas = 2"] },
    });
    // A connected uiflowd owns the queue: demo seeds are replaced by live pending requests.
    expect(state.escalations.map((item) => item.id)).toEqual(["esc-live-1"]);

    const offline: DaemonSnapshot = { connected: false, baseUrl: "http://127.0.0.1:17777", checkedAt: AT, error: "offline" };
    state = studioReducer(state, { type: "setDaemonSnapshot", snapshot: offline });
    expect(state.daemon.connected).toBe(false);
    expect(state.escalations.map((item) => item.id)).toEqual(["esc-live-1"]);
  });

  it("pushes, trims, and dismisses toasts", () => {
    let state = fresh();
    for (let i = 0; i < 6; i += 1) {
      state = studioReducer(state, { type: "pushToast", tone: "info", text: `toast ${i}` });
    }
    expect(state.toasts).toHaveLength(4);
    expect(state.toasts.map((toast) => toast.text)).toEqual(["toast 2", "toast 3", "toast 4", "toast 5"]);
    const id = state.toasts[0].id;
    state = studioReducer(state, { type: "dismissToast", id });
    expect(state.toasts.map((toast) => toast.id)).not.toContain(id);
  });
});
