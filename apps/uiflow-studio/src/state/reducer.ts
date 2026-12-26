import { clamp, nowIso, shortHash } from "../lib/format";
import { classifyDroppedFiles } from "../lib/importer";
import { appendAudit, verifyLedger } from "../lib/ledger";
import { DEFAULT_LAYOUT } from "../lib/seed";
import { shimDigestFor } from "../lib/skills";
import { AVATAR_STATES } from "../lib/types";
import type {
  AuditDraft,
  AuditEntry,
  AvatarModel,
  AvatarState,
  DaemonSnapshot,
  Escalation,
  ResolvedEscalation,
  ShimApproval,
  StudioAction,
  StudioState,
  Toast,
} from "../lib/types";

const OPERATOR = { kind: "user" as const, id: "studio@local", session_id: "sess-studio-01" };

function activePolicyId(state: StudioState): string {
  const policy = state.daemon.policy as
    | { active?: boolean; policy?: { policy_id?: string }; summary?: { policy_id?: string } }
    | undefined;
  if (state.daemon.connected) {
    return policy?.policy?.policy_id ?? policy?.summary?.policy_id ?? "oss-default";
  }
  return "oss-default";
}

function userDraft(state: StudioState, at: string | undefined, draft: Omit<AuditDraft, "timestamp_rfc3339" | "actor" | "policy_id">): AuditDraft {
  return {
    ...draft,
    timestamp_rfc3339: at ?? nowIso(),
    actor: OPERATOR,
    policy_id: activePolicyId(state),
  };
}

function withLedger(state: StudioState, drafts: AuditDraft[]): AuditEntry[] {
  return drafts.reduce((entries, draft) => appendAudit(entries, draft), state.ledger.entries);
}

function pushToast(state: StudioState, tone: Toast["tone"], text: string): Pick<StudioState, "toasts" | "toastCounter"> {
  const id = state.toastCounter + 1;
  const toasts = [...state.toasts, { id, tone, text }].slice(-4);
  return { toasts, toastCounter: id };
}

function assistantReplyFor(state: StudioState, text: string): string {
  const lower = text.toLowerCase();
  if (lower.includes("diff")) {
    return "Open Safety & Audit to inspect target-by-target unified diffs. Every included target must be previewed before Apply unlocks.";
  }
  if (lower.includes("approve") || lower.includes("escalat") || lower.includes("shim")) {
    return "The HOOTL queue is live in Mission Control. Approve or reject with a diff preview, or use the L3 shim table in Workbench.";
  }
  if (lower.includes("avatar") || lower.includes("companion")) {
    return "Avatar Model Hub can set any local or signed registry model as the companion, and the drop zone imports Petdex, Clawd, and Base16 files.";
  }
  if (lower.includes("theme") || lower.includes("shader")) {
    return "Ergonomics and shader passes update the Live Demo canvas immediately. The staged projection targets Claude Code, Codex CLI, and OpenCode.";
  }
  const meta = AVATAR_STATES.find((item) => item.id === state.demo.avatarState);
  return `Companion is ${meta?.label ?? state.demo.avatarState}. I can preview diffs, explain the HOOTL queue, or tune ergonomics for this canvas.`;
}

function mergeDaemonPending(state: StudioState, snapshot: DaemonSnapshot): Escalation[] {
  if (!snapshot.connected || !Array.isArray(snapshot.pending)) {
    return state.escalations;
  }
  const resolvedIds = new Set(state.resolvedEscalations.map((item) => item.id));
  const mapped: Escalation[] = [];
  for (const raw of snapshot.pending) {
    if (!raw || typeof raw !== "object") continue;
    const record = raw as Record<string, unknown>;
    const request = (record.request as Record<string, unknown> | undefined) ?? record;
    const requestId = typeof request.request_id === "string" ? request.request_id : null;
    if (!requestId || resolvedIds.has(requestId)) continue;
    const metadata =
      request.metadata && typeof request.metadata === "object"
        ? (request.metadata as Record<string, unknown>)
        : {};
    const severityRaw = typeof request.severity === "string" ? request.severity : "warn";
    const severity = ["debug", "info", "warn", "error", "critical"].includes(severityRaw) ? severityRaw : "warn";
    const secondsRemaining = typeof record.seconds_remaining === "number" ? record.seconds_remaining : null;
    const timeoutSecs =
      secondsRemaining ??
      (typeof request.timeout_secs === "number" ? request.timeout_secs : 300);
    const metaLines = Object.entries(metadata)
      .filter(([key]) => !["agent_id", "preview_before", "preview_after"].includes(key))
      .map(([key, value]) => `${key}: ${typeof value === "string" ? value : JSON.stringify(value)}`);
    const before = Array.isArray(metadata.preview_before)
      ? metadata.preview_before.map((line) => String(line))
      : [];
    const after = Array.isArray(metadata.preview_after)
      ? metadata.preview_after.map((line) => String(line))
      : metaLines;
    const tierRaw = typeof request.capability_tier === "string" ? request.capability_tier : "L3_SHIM";
    const tier = ["L1_THEME", "L3_SHIM"].includes(tierRaw) || tierRaw === "L2_WORKFLOW" ? tierRaw : "L3_SHIM";
    mapped.push({
      id: requestId,
      agentId: typeof metadata.agent_id === "string" ? metadata.agent_id : "mcp-agent",
      action: typeof request.action === "string" ? request.action : "unknown",
      target: typeof request.target === "string" ? request.target : "unknown",
      tier: tier as Escalation["tier"],
      severity: severity as Escalation["severity"],
      reason: typeof request.reason === "string" ? request.reason : "No reason provided.",
      timeoutSecs,
      createdAt: typeof record.created_at_rfc3339 === "string" ? record.created_at_rfc3339 : new Date().toISOString(),
      diff: {
        path: typeof metadata.diff_path === "string" ? metadata.diff_path : "uiflowd request context",
        before,
        after: after.length > 0 ? after : ["(no metadata attached)"],
      },
      source: "daemon",
      metadata,
    });
  }
  return mapped;
}

function reduceEscalationResolution(
  state: StudioState,
  escalation: Escalation,
  approved: boolean,
  note: string | undefined,
  at: string | undefined,
  timeout: boolean,
): StudioState {
  const timestamp = at ?? nowIso();
  const resolved: ResolvedEscalation = {
    id: escalation.id,
    approved,
    note: note?.trim() ? note.trim() : undefined,
    at: timestamp,
    timeout,
  };
  let shims = state.shims;
  if (approved && escalation.action.startsWith("shim.run:")) {
    const shimId = escalation.action.slice("shim.run:".length);
    shims = shims.map((shim) =>
      shim.id === shimId
        ? { ...shim, status: "approved" as const, note: undefined, digest: shimDigestFor(shim) }
        : shim,
    );
  }
  const reason = timeout
    ? `Escalation ${escalation.id} timed out after ${escalation.timeoutSecs}s; policy fallback deny applied.`
    : note?.trim()
      ? `HOOTL ${approved ? "approved" : "rejected"} by operator: ${note.trim()}`
      : `HOOTL ${approved ? "approved" : "rejected"} by operator.`;
  const entries = withLedger(state, [
    userDraft(state, timestamp, {
      action: "escalation.resolved",
      target: escalation.target,
      capability_tier: escalation.tier,
      decision: approved ? "allow" : "deny",
      reason,
      metadata: {
        request_id: escalation.id,
        agent_id: escalation.agentId,
        action: escalation.action,
        approved,
        timeout,
        source: escalation.source,
      },
    }),
  ]);
  const toast = timeout
    ? pushToast(state, "warn", `Escalation ${escalation.id} timed out — denied by fallback.`)
    : pushToast(
        state,
        approved ? "ok" : "warn",
        `${approved ? "Approved" : "Rejected"} ${escalation.id} · recorded in audit ledger.`,
      );
  return {
    ...state,
    shims,
    escalations: state.escalations.filter((item) => item.id !== escalation.id),
    resolvedEscalations: [...state.resolvedEscalations, resolved],
    ledger: { ...state.ledger, entries },
    ...toast,
  };
}

function dedupeModelId(models: AvatarModel[], candidate: AvatarModel): AvatarModel {
  let id = candidate.id;
  let counter = 2;
  while (models.some((model) => model.id === id)) {
    id = `${candidate.id}-${counter}`;
    counter += 1;
  }
  return { ...candidate, id };
}

export function studioReducer(state: StudioState, action: StudioAction): StudioState {
  switch (action.type) {
    case "setView":
      return { ...state, view: action.view };

    case "setAvatarState": {
      const meta = AVATAR_STATES.find((item) => item.id === action.state);
      const at = action.at ?? nowIso();
      const counter = state.demo.messageCounter + 1;
      const message = {
        id: `msg-${counter}`,
        role: "assistant" as const,
        text: `Companion → ${meta?.label ?? action.state}. Dispatched \`${meta?.signal ?? "state.changed"}\`; canvas and overlay cues updated.`,
        at,
      };
      return {
        ...state,
        demo: {
          ...state.demo,
          avatarState: action.state,
          lastEvent: { kind: meta?.signal ?? "state.changed", source: "studio.simulator", at },
          messages: [...state.demo.messages, message],
          messageCounter: counter,
        },
      };
    }

    case "dockRegion": {
      const layout = { ...state.demo.layout };
      if (action.region === "activityBar") {
        if (action.zone === "left" || action.zone === "right") layout.activityBar = action.zone;
      } else if (action.region === "sidebar") {
        if (action.zone === "left" || action.zone === "right") layout.sidebar = action.zone;
      } else if (action.region === "panel") {
        if (action.zone === "bottom" || action.zone === "right") layout.panel = action.zone;
      }
      return { ...state, demo: { ...state.demo, layout } };
    }

    case "hideRegion": {
      const layout = { ...state.demo.layout };
      if (action.region === "activityBar") layout.activityBar = "hidden";
      if (action.region === "sidebar") layout.sidebar = "hidden";
      if (action.region === "panel") layout.panel = "hidden";
      return { ...state, demo: { ...state.demo, layout } };
    }

    case "resetLayout":
      return { ...state, demo: { ...state.demo, layout: { ...DEFAULT_LAYOUT } } };

    case "addChat": {
      const text = action.text.trim();
      if (!text) return state;
      const at = action.at ?? nowIso();
      const userCounter = state.demo.messageCounter + 1;
      const replyCounter = userCounter + 1;
      const messages = [
        ...state.demo.messages,
        { id: `msg-${userCounter}`, role: "user" as const, text, at },
        { id: `msg-${replyCounter}`, role: "assistant" as const, text: assistantReplyFor(state, text), at },
      ];
      return {
        ...state,
        demo: { ...state.demo, messages, messageCounter: replyCounter },
      };
    }

    case "updateEditorErgonomics": {
      const next = { ...state.config.ergonomics.editor, ...action.patch };
      next.tabWidth = clamp(Math.round(next.tabWidth), 1, 16);
      next.paddingPx = clamp(Math.round(next.paddingPx), 0, 64);
      return { ...state, config: { ...state.config, ergonomics: { ...state.config.ergonomics, editor: next } } };
    }

    case "updateTerminalErgonomics": {
      const next = { ...state.config.ergonomics.terminal, ...action.patch };
      next.opacity = clamp(next.opacity, 0.1, 1);
      next.paddingXPx = clamp(Math.round(next.paddingXPx), 0, 64);
      next.paddingYPx = clamp(Math.round(next.paddingYPx), 0, 64);
      next.scrollbackLines = clamp(Math.round(next.scrollbackLines), 100, 1000000);
      return { ...state, config: { ...state.config, ergonomics: { ...state.config.ergonomics, terminal: next } } };
    }

    case "updateChatErgonomics":
      return {
        ...state,
        config: {
          ...state.config,
          ergonomics: {
            ...state.config.ergonomics,
            chat: { ...state.config.ergonomics.chat, ...action.patch },
          },
        },
      };

    case "toggleShader":
      return {
        ...state,
        config: {
          ...state.config,
          shaders: state.config.shaders.map((shader) =>
            shader.name === action.name ? { ...shader, enabled: !shader.enabled } : shader,
          ),
        },
      };

    case "setActiveShader":
      if (!state.config.shaders.some((shader) => shader.name === action.name)) return state;
      return { ...state, config: { ...state.config, activeShader: action.name } };

    case "setShaderUniform":
      return {
        ...state,
        config: {
          ...state.config,
          shaders: state.config.shaders.map((shader) =>
            shader.name === action.name
              ? {
                  ...shader,
                  uniforms: { ...shader.uniforms, [action.uniform]: clamp(action.value, 0, 16) },
                }
              : shader,
          ),
        },
      };

    case "setAvatarFormatFilter":
      return { ...state, hub: { ...state.hub, formatFilter: action.format } };

    case "setAvatarSourceFilter":
      return { ...state, hub: { ...state.hub, sourceFilter: action.source } };

    case "setAvatarQuery":
      return { ...state, hub: { ...state.hub, query: action.query } };

    case "selectAvatarModel":
      if (!state.hub.models.some((model) => model.id === action.id)) return state;
      return { ...state, hub: { ...state.hub, selectedId: action.id } };

    case "setCompanion": {
      const model = state.hub.models.find((item) => item.id === action.id);
      if (!model) return state;
      return {
        ...state,
        hub: { ...state.hub, companionId: model.id, selectedId: model.id },
        ...pushToast(state, "ok", `Companion set to ${model.name}.`),
      };
    }

    case "importDroppedFiles": {
      const result = classifyDroppedFiles(action.files);
      const at = action.at ?? nowIso();
      const newModels: AvatarModel[] = [];
      let models = state.hub.models;
      for (const candidate of result.models) {
        const deduped = dedupeModelId(models, candidate);
        models = [...models, deduped];
        newModels.push(deduped);
      }
      const themes = [...state.hub.importedThemes];
      for (const theme of result.themes) {
        const index = themes.findIndex((item) => item.id === theme.id);
        if (index >= 0) themes[index] = theme;
        else themes.push(theme);
      }
      const drafts: AuditDraft[] = [
        ...newModels.map((model) =>
          userDraft(state, at, {
            action: "avatar.import",
            target: `avatar:${model.id}`,
            capability_tier: "L2_WORKFLOW",
            decision: "allow",
            reason: `Local manifest validated (${model.formatDetail}).`,
            metadata: { format: model.format, sha256: model.sha256 },
          }),
        ),
        ...result.themes.map((theme) =>
          userDraft(state, at, {
            action: "theme.import",
            target: `theme:${theme.id}`,
            capability_tier: "L1_THEME",
            decision: "allow",
            reason: `Base16 palette imported (${theme.swatches.length} swatches).`,
            metadata: { variant: theme.variant },
          }),
        ),
      ];
      const entries = drafts.length > 0 ? withLedger(state, drafts) : state.ledger.entries;
      const seq = state.hub.importSeq;
      const log = result.log.map((entry, index) => ({
        ...entry,
        id: `import-${seq + index + 1}-${entry.file}`,
      }));
      const okModels = log.filter((entry) => entry.ok && entry.kind !== "base16").length;
      const okThemes = result.themes.length;
      const failed = result.log.filter((entry) => !entry.ok).length;
      let toast: Pick<StudioState, "toasts" | "toastCounter">;
      if (okModels > 0 || okThemes > 0) {
        const parts = [];
        if (okModels > 0) parts.push(`${okModels} avatar${okModels === 1 ? "" : "s"}`);
        if (okThemes > 0) parts.push(`${okThemes} palette${okThemes === 1 ? "" : "s"}`);
        toast = pushToast(
          state,
          failed > 0 ? "warn" : "ok",
          `Imported ${parts.join(" + ")}${failed > 0 ? ` · ${failed} rejected` : ""}.`,
        );
      } else if (failed > 0) {
        toast = pushToast(state, "danger", "Import rejected — drop Petdex, Clawd, or Base16 files.");
      } else {
        toast = { toasts: state.toasts, toastCounter: state.toastCounter };
      }
      return {
        ...state,
        hub: {
          ...state.hub,
          models,
          importedThemes: themes,
          importLog: [...log, ...state.hub.importLog].slice(0, 8),
          importSeq: seq + log.length,
          selectedId: newModels[0]?.id ?? state.hub.selectedId,
          sourceFilter: newModels.length > 0 ? "all" : state.hub.sourceFilter,
        },
        ledger: { ...state.ledger, entries },
        ...toast,
      };
    }

    case "updateSkill":
      return { ...state, skill: { ...state.skill, ...action.patch } };

    case "toggleSkillTarget": {
      const has = state.skill.targets.includes(action.target);
      const targets = has
        ? state.skill.targets.filter((target) => target !== action.target)
        : [...state.skill.targets, action.target];
      return { ...state, skill: { ...state.skill, targets } };
    }

    case "approveShim": {
      const shim = state.shims.find((item) => item.id === action.id);
      if (!shim || !shim.optInRequired) return state;
      const at = action.at ?? nowIso();
      const digest = shimDigestFor(shim);
      const shims = state.shims.map((item) =>
        item.id === shim.id ? { ...item, status: "approved" as const, note: undefined, digest } : item,
      );
      const entries = withLedger(state, [
        userDraft(state, at, {
          action: "shim.approve",
          target: `shim:${shim.id}`,
          capability_tier: "L3_SHIM",
          decision: "allow",
          reason: "L3 shim approved with explicit opt-in and digest binding.",
          metadata: { digest, risk_level: shim.risk, sandbox_profile: shim.sandboxProfile },
        }),
      ]);
      return {
        ...state,
        shims,
        ledger: { ...state.ledger, entries },
        ...pushToast(state, "ok", `Shim “${shim.id}” approved · digest ${shortHash(digest, 8, 0)}.`),
      };
    }

    case "revokeShim": {
      const shim = state.shims.find((item) => item.id === action.id);
      if (!shim) return state;
      const at = action.at ?? nowIso();
      const note = action.reason?.trim() || "Revoked by operator.";
      const shims = state.shims.map((item) =>
        item.id === shim.id ? { ...item, status: "revoked" as const, note } : item,
      );
      const entries = withLedger(state, [
        userDraft(state, at, {
          action: "shim.revoke",
          target: `shim:${shim.id}`,
          capability_tier: "L3_SHIM",
          decision: "deny",
          reason: note,
          metadata: { digest: shim.digest },
        }),
      ]);
      return {
        ...state,
        shims,
        ledger: { ...state.ledger, entries },
        ...pushToast(state, "warn", `Shim “${shim.id}” revoked.`),
      };
    }

    case "editShim": {
      const existing = state.shims.find((item) => item.id === action.id);
      if (!existing) return state;
      const command = action.command.trim();
      if (!command) return state;
      const args = action.args.map((arg) => arg.trim()).filter(Boolean);
      const candidate: ShimApproval = { ...existing, command, args };
      const digest = shimDigestFor(candidate);
      if (digest === existing.digest) return state;
      const wasApproved = existing.status === "approved";
      const status: ShimApproval["status"] = wasApproved
        ? "auto_revoked"
        : existing.status === "auto_revoked"
          ? "auto_revoked"
          : "not_approved";
      const note = wasApproved
        ? "Command changed after approval — re-approval required."
        : existing.status === "auto_revoked"
          ? "Command changed after approval — re-approval required."
          : undefined;
      const updated: ShimApproval = { ...candidate, digest, status, note };
      const shims = state.shims.map((item) => (item.id === existing.id ? updated : item));
      const at = action.at ?? nowIso();
      const drafts: AuditDraft[] = [];
      if (wasApproved) {
        drafts.push(
          userDraft(state, at, {
            action: "shim.auto_revoke",
            target: `shim:${existing.id}`,
            capability_tier: "L3_SHIM",
            decision: "deny",
            reason: "Shim command digest changed after approval; approval auto-revoked.",
            metadata: { previous_digest: existing.digest, new_digest: digest },
          }),
        );
      }
      const entries = drafts.length > 0 ? withLedger(state, drafts) : state.ledger.entries;
      return {
        ...state,
        shims,
        ledger: { ...state.ledger, entries },
        ...(wasApproved
          ? pushToast(state, "warn", `Shim “${existing.id}” auto-revoked — command digest changed.`)
          : { toasts: state.toasts, toastCounter: state.toastCounter }),
      };
    }

    case "selectAgent":
      if (!state.swarm.agents.some((agent) => agent.id === action.id)) return state;
      return { ...state, swarm: { ...state.swarm, selectedAgentId: action.id } };

    case "togglePauseAgent": {
      const agent = state.swarm.agents.find((item) => item.id === action.id);
      if (!agent || agent.killed) return state;
      const at = action.at ?? nowIso();
      const nextPaused = !agent.paused;
      const agents = state.swarm.agents.map((item) =>
        item.id === agent.id
          ? { ...item, paused: nextPaused, alive: nextPaused ? item.alive : true, heartbeatAgeSec: nextPaused ? item.heartbeatAgeSec : 0 }
          : item,
      );
      const entries = withLedger(state, [
        userDraft(state, at, {
          action: nextPaused ? "agent.pause" : "agent.resume",
          target: `agent:${agent.id}`,
          capability_tier: "L2_WORKFLOW",
          decision: "allow",
          reason: nextPaused
            ? "Operator paused agent heartbeats and lease consumption."
            : "Operator resumed agent heartbeats.",
          metadata: { agent_id: agent.id, pid: agent.pid },
        }),
      ]);
      return {
        ...state,
        swarm: { ...state.swarm, agents },
        ledger: { ...state.ledger, entries },
        ...pushToast(state, nextPaused ? "warn" : "ok", `${agent.id} ${nextPaused ? "paused" : "resumed"}.`),
      };
    }

    case "killAgent": {
      const agent = state.swarm.agents.find((item) => item.id === action.id);
      if (!agent || agent.killed) return state;
      const at = action.at ?? nowIso();
      const released = state.swarm.leases.filter((lease) => lease.agentId === agent.id).length;
      const leases = state.swarm.leases.filter((lease) => lease.agentId !== agent.id);
      const agents = state.swarm.agents.map((item) =>
        item.id === agent.id
          ? { ...item, killed: true, paused: false, alive: false, visualState: "sleeping" as AvatarState }
          : item,
      );
      const doomed = state.escalations.filter((escalation) => escalation.agentId === agent.id);
      const resolved: ResolvedEscalation[] = doomed.map((escalation) => ({
        id: escalation.id,
        approved: false,
        note: "Agent terminated by Studio kill-switch.",
        at,
        timeout: false,
      }));
      const drafts: AuditDraft[] = [
        userDraft(state, at, {
          action: "agent.kill",
          target: `agent:${agent.id}`,
          capability_tier: "L3_SHIM",
          decision: "deny",
          reason: "Operator kill-switch terminated the agent session and released its leases.",
          metadata: { agent_id: agent.id, pid: agent.pid, released_leases: released, rejected_escalations: doomed.length },
        }),
        ...doomed.map((escalation) =>
          userDraft(state, at, {
            action: "escalation.resolved",
            target: escalation.target,
            capability_tier: escalation.tier,
            decision: "deny",
            reason: `Kill-switch terminated agent ${agent.id}; pending escalation rejected.`,
            metadata: { request_id: escalation.id, agent_id: agent.id, action: escalation.action, approved: false },
          }),
        ),
      ];
      const entries = withLedger(state, drafts);
      return {
        ...state,
        swarm: { ...state.swarm, agents, leases },
        escalations: state.escalations.filter((escalation) => escalation.agentId !== agent.id),
        resolvedEscalations: [...state.resolvedEscalations, ...resolved],
        ledger: { ...state.ledger, entries },
        ...pushToast(
          state,
          "danger",
          `Kill-switch: ${agent.id} terminated · ${released} lease${released === 1 ? "" : "s"} released.`,
        ),
      };
    }

    case "releaseLease": {
      const lease = state.swarm.leases.find((item) => item.id === action.id);
      if (!lease) return state;
      const at = action.at ?? nowIso();
      const entries = withLedger(state, [
        userDraft(state, at, {
          action: "mcp.tool.release_paths",
          target: `lease:${lease.id}`,
          capability_tier: "L2_WORKFLOW",
          decision: "allow",
          reason: "Advisory path lease released by operator.",
          metadata: { lease_id: lease.id, agent_id: lease.agentId, paths: lease.paths },
        }),
      ]);
      return {
        ...state,
        swarm: { ...state.swarm, leases: state.swarm.leases.filter((item) => item.id !== lease.id) },
        ledger: { ...state.ledger, entries },
        ...pushToast(state, "ok", `Lease ${lease.id} released.`),
      };
    }

    case "tick": {
      const at = action.at ?? nowIso();
      // Paused agents freeze their heartbeats and their lease TTLs.
      const pausedAgents = new Set(
        state.swarm.agents.filter((agent) => agent.paused && !agent.killed).map((agent) => agent.id),
      );
      const leases = state.swarm.leases
        .map((lease) => (pausedAgents.has(lease.agentId) ? lease : { ...lease, ttlSecs: lease.ttlSecs - 1 }))
        .filter((lease) => lease.ttlSecs > 0);
      const agents = state.swarm.agents.map((agent) => {
        if (agent.killed) return agent;
        if (agent.paused) return agent;
        if (!agent.alive) return { ...agent, heartbeatAgeSec: Math.min(agent.heartbeatAgeSec + 1, 120) };
        return { ...agent, heartbeatAgeSec: (agent.heartbeatAgeSec + 1) % 10 };
      });
      const expired = state.escalations.filter((escalation) => escalation.timeoutSecs <= 1);
      const leasesUnchanged =
        leases.length === state.swarm.leases.length &&
        leases.every((lease, index) => lease.ttlSecs === state.swarm.leases[index].ttlSecs);
      const agentsUnchanged = agents.every(
        (agent, index) => agent.heartbeatAgeSec === state.swarm.agents[index].heartbeatAgeSec,
      );
      if (expired.length === 0 && leasesUnchanged && agentsUnchanged) {
        // Nothing observable changed (for example every agent is paused): keep the state identity.
        return state;
      }
      let next: StudioState = {
        ...state,
        swarm: { ...state.swarm, agents, leases },
        escalations: state.escalations.map((escalation) => ({
          ...escalation,
          timeoutSecs: Math.max(0, escalation.timeoutSecs - 1),
        })),
      };
      for (const escalation of expired) {
        next = reduceEscalationResolution(next, escalation, false, undefined, at, true);
      }
      return next;
    }

    case "resolveEscalation": {
      const escalation = state.escalations.find((item) => item.id === action.id);
      if (!escalation) return state;
      return reduceEscalationResolution(state, escalation, action.approved, action.note, action.at, false);
    }

    case "selectPatchTarget": {
      const target = state.patches.targets.find((item) => item.id === action.id);
      if (!target) return state;
      const targets = state.patches.targets.map((item) =>
        item.id === action.id ? { ...item, reviewed: true } : item,
      );
      return { ...state, patches: { ...state.patches, targets, selectedTargetId: target.id } };
    }

    case "togglePatchIncluded":
      return {
        ...state,
        patches: {
          ...state.patches,
          targets: state.patches.targets.map((target) =>
            target.id === action.id ? { ...target, included: !target.included } : target,
          ),
        },
      };

    case "previewAllIncluded":
      return {
        ...state,
        patches: {
          ...state.patches,
          targets: state.patches.targets.map((target) =>
            target.included ? { ...target, reviewed: true } : target,
          ),
        },
      };

    case "applyPatches": {
      const included = state.patches.targets.filter((target) => target.included && target.status !== "applied");
      if (included.length === 0) return state;
      if (included.some((target) => !target.reviewed)) return state;
      const at = action.at ?? nowIso();
      const txId = `tx-${String(state.patches.nextTx).padStart(4, "0")}`;
      const targetIds = included.map((target) => target.id);
      const targets = state.patches.targets.map((target) =>
        targetIds.includes(target.id) ? { ...target, status: "applied" as const, txId } : target,
      );
      const transaction = { id: txId, createdAt: at, targetIds, status: "applied" as const };
      const drafts: AuditDraft[] = included.map((target) =>
        userDraft(state, at, {
          action: target.action,
          target: target.path,
          capability_tier: target.tier,
          decision: "allow",
          reason: `Applied in ${txId}: ${target.summary}`,
          metadata: { tx_id: txId, adapter: target.adapter },
        }),
      );
      const entries = withLedger(state, drafts);
      return {
        ...state,
        patches: {
          ...state.patches,
          targets,
          transactions: [transaction, ...state.patches.transactions],
          nextTx: state.patches.nextTx + 1,
        },
        ledger: { ...state.ledger, entries },
        ...pushToast(state, "ok", `Applied ${included.length} target${included.length === 1 ? "" : "s"} · ${txId}. Undo is one click away.`),
      };
    }

    case "undoTransaction": {
      const transaction = state.patches.transactions.find((item) => item.id === action.txId);
      if (!transaction || transaction.status !== "applied") return state;
      const at = action.at ?? nowIso();
      const affected = new Set(transaction.targetIds);
      const targets = state.patches.targets.map((target) =>
        affected.has(target.id) ? { ...target, status: "undone" as const, txId: undefined } : target,
      );
      const transactions = state.patches.transactions.map((item) =>
        item.id === transaction.id ? { ...item, status: "undone" as const, undoneAt: at } : item,
      );
      const entries = withLedger(state, [
        userDraft(state, at, {
          action: "transaction.undo",
          target: `tx:${transaction.id}`,
          capability_tier: "L2_WORKFLOW",
          decision: "allow",
          reason: `Rolled back ${transaction.targetIds.length} target${transaction.targetIds.length === 1 ? "" : "s"} from verified backups.`,
          metadata: { tx_id: transaction.id, targets: transaction.targetIds },
        }),
      ]);
      return {
        ...state,
        patches: { ...state.patches, targets, transactions },
        ledger: { ...state.ledger, entries },
        ...pushToast(state, "ok", `Undid ${transaction.id} · backups restored byte-for-byte.`),
      };
    }

    case "verifyLedger": {
      const at = action.at ?? nowIso();
      const verification = verifyLedger(state.ledger.entries);
      return {
        ...state,
        ledger: { ...state.ledger, lastVerifiedAt: at },
        ...pushToast(
          state,
          verification.ok ? "ok" : "danger",
          verification.ok
            ? `Ledger verified · ${verification.entries} entries · head ${shortHash(verification.headHash ?? "", 10, 4)}.`
            : `Ledger verification failed at #${verification.brokenAt}: ${verification.reason}`,
        ),
      };
    }

    case "setDaemonSnapshot": {
      const snapshot = action.snapshot;
      const escalations = mergeDaemonPending(state, snapshot);
      return {
        ...state,
        daemon: snapshot,
        escalations,
      };
    }

    case "pushToast": {
      const toast = pushToast(state, action.tone, action.text);
      return { ...state, ...toast };
    }

    case "dismissToast":
      return { ...state, toasts: state.toasts.filter((toast) => toast.id !== action.id) };

    default:
      return state;
  }
}
