import { useState } from "react";
import { Companion } from "../components/Companion";
import { UnifiedDiff } from "../components/DiffView";
import { Icon } from "../components/icons";
import { Badge, Button, EmptyState, Eyebrow, Panel, Stat, ViewHeader, type Tone } from "../components/ui";
import { cn, formatClock, formatMinutes, humanizeState, pct } from "../lib/format";
import type { Escalation, Severity, SwarmAgent } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const SEVERITY_TONE: Record<Severity, Tone> = {
  debug: "neutral",
  info: "info",
  warn: "warn",
  error: "danger",
  critical: "danger",
};

function agentStatus(agent: SwarmAgent): { label: string; tone: Tone } {
  if (agent.killed) return { label: "Killed", tone: "danger" };
  if (agent.paused) return { label: "Paused", tone: "warn" };
  if (!agent.alive) return { label: "Heartbeat lost", tone: "muted" };
  return { label: "Alive", tone: "ok" };
}

function AgentNode({
  agent,
  root,
  selected,
  onSelect,
}: {
  agent: SwarmAgent;
  root?: boolean;
  selected: boolean;
  onSelect: () => void;
}) {
  const status = agentStatus(agent);
  const dotTone =
    status.tone === "ok"
      ? "bg-ok"
      : status.tone === "warn"
        ? "bg-warn"
        : status.tone === "danger"
          ? "bg-danger"
          : "bg-faint";
  return (
    <button
      type="button"
      aria-pressed={selected}
      aria-label={`Select agent ${agent.id}`}
      onClick={onSelect}
      data-testid={`agent-node-${agent.id}`}
      className={cn(
        "group relative w-full rounded-lg border bg-ink-900/80 px-2.5 py-2 text-left transition-all duration-200 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
        selected ? "border-accent/70 shadow-[0_0_0_1px_rgba(139,147,255,0.25),0_14px_30px_-20px_rgba(139,147,255,0.5)]" : "border-line hover:border-ink-700",
        agent.killed && "opacity-50",
        agent.paused && !agent.killed && "border-warn/40",
        !agent.alive && !agent.killed && "border-dashed",
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className="relative flex h-6 w-6 shrink-0 items-center justify-center rounded-md border" style={{ borderColor: `${agent.accent}66`, background: `${agent.accent}18`, color: agent.accent }}>
            <Icon name={root ? "cpu" : "bot"} className="h-3.5 w-3.5" />
            {agent.alive && !agent.paused && !agent.killed ? (
              <span className="anim-ring absolute inset-0 rounded-md border" style={{ borderColor: agent.accent }} />
            ) : null}
          </span>
          <span className="min-w-0">
            <span className="block truncate font-mono text-[11px] font-medium text-fg">{agent.id}</span>
            <span className="block truncate text-[10px] text-faint">{agent.role}</span>
          </span>
        </div>
        <span className="flex items-center gap-1">
          <span className={cn("h-1.5 w-1.5 rounded-full", dotTone)} />
          <span className="font-mono text-[9px] text-faint">{status.label}</span>
        </span>
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-1">
        {agent.capabilities.slice(0, 2).map((capability) => (
          <span key={capability} className="rounded border border-line-soft bg-ink-950/70 px-1.5 py-0.5 font-mono text-[9px] text-muted">
            {capability}
          </span>
        ))}
        {agent.capabilities.length > 2 ? (
          <span className="font-mono text-[9px] text-faint">+{agent.capabilities.length - 2}</span>
        ) : null}
        <span className="ml-auto font-mono text-[9px] text-faint">{humanizeState(agent.visualState)}</span>
      </div>
    </button>
  );
}

function TopologyPanel() {
  const { state, dispatch } = useStudio();
  const { agents, selectedAgentId } = state.swarm;
  const root = agents.find((agent) => agent.parentId === null) ?? agents[0];
  const knownIds = new Set(agents.map((agent) => agent.id));
  const workers = agents.filter(
    (agent) =>
      agent !== root &&
      (agent.parentId === null || agent.parentId === root?.id || !knownIds.has(agent.parentId ?? "")),
  );
  const childrenOf = (id: string) => agents.filter((agent) => agent !== root && agent.parentId === id);
  const alive = agents.filter((agent) => agent.alive && !agent.killed).length;

  return (
    <Panel className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-accent/30 bg-accent/10 text-accent-soft">
            <Icon name="network" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Swarm topology</h2>
            <p className="text-[10px] text-faint">MCP registrations, heartbeat liveness, and parent links.</p>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2 text-[10px] text-faint">
          <span className="flex items-center gap-1"><span className="h-1.5 w-1.5 rounded-full bg-ok" /> alive</span>
          <span className="flex items-center gap-1"><span className="h-1.5 w-1.5 rounded-full bg-warn" /> paused</span>
          <span className="flex items-center gap-1"><span className="h-1.5 w-1.5 rounded-full bg-danger" /> killed</span>
          <span className="flex items-center gap-1"><span className="h-1.5 w-1.5 rounded-full bg-faint" /> lost</span>
          <Badge tone={alive === agents.length ? "ok" : "warn"} mono className="ml-1">
            {alive}/{agents.length} alive
          </Badge>
        </div>
      </div>

      <div className="dot-stage overflow-x-auto px-4 py-4">
        <div className="mx-auto min-w-[860px] max-w-5xl">
          {root ? (
            <div className="flex justify-center">
              <div className="w-[232px]">
                <AgentNode
                  agent={root}
                  root
                  selected={selectedAgentId === root.id}
                  onSelect={() => dispatch({ type: "selectAgent", id: root.id })}
                />
              </div>
            </div>
          ) : null}

          {workers.length > 0 ? (
            <>
              <svg
                viewBox="0 0 1000 56"
                preserveAspectRatio="none"
                className="h-14 w-full overflow-visible"
                aria-hidden="true"
              >
                {workers.map((worker, index) => {
                  const x = ((index + 0.5) / workers.length) * 1000;
                  const dim = worker.killed || !worker.alive;
                  return (
                    <path
                      key={worker.id}
                      d={`M500 0 C500 28 ${x} 24 ${x} 56`}
                      fill="none"
                      stroke={dim ? "#3a404b" : worker.accent}
                      strokeOpacity={dim ? 0.6 : 0.55}
                      strokeWidth="1.6"
                      strokeDasharray={dim ? "4 5" : "6 4"}
                      className={dim ? undefined : "anim-dash"}
                    />
                  );
                })}
              </svg>
              <div
                className="grid items-start gap-3"
                style={{ gridTemplateColumns: `repeat(${workers.length}, minmax(0, 1fr))` }}
              >
                {workers.map((worker) => {
                  const children = childrenOf(worker.id);
                  return (
                    <div key={worker.id} className="flex min-w-0 flex-col" data-testid={`agent-column-${worker.id}`}>
                      <AgentNode
                        agent={worker}
                        selected={selectedAgentId === worker.id}
                        onSelect={() => dispatch({ type: "selectAgent", id: worker.id })}
                      />
                      {children.length > 0 ? (
                        <div className="flex flex-col" data-testid={`children-of-${worker.id}`}>
                          {children.map((child) => {
                            const dim = child.killed || !child.alive;
                            return (
                              <div key={child.id} className="flex flex-col">
                                <svg viewBox="0 0 100 24" preserveAspectRatio="none" className="h-6 w-full" aria-hidden="true">
                                  <path
                                    d="M50 0 V24"
                                    fill="none"
                                    stroke={dim ? "#3a404b" : child.accent}
                                    strokeOpacity={dim ? 0.6 : 0.55}
                                    strokeWidth="1.6"
                                    vectorEffect="non-scaling-stroke"
                                    strokeDasharray={dim ? "4 5" : "6 4"}
                                    className={dim ? undefined : "anim-dash"}
                                  />
                                </svg>
                                <AgentNode
                                  agent={child}
                                  selected={selectedAgentId === child.id}
                                  onSelect={() => dispatch({ type: "selectAgent", id: child.id })}
                                />
                              </div>
                            );
                          })}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            </>
          ) : null}
        </div>
      </div>
    </Panel>
  );
}

function LeasesPanel() {
  const { state, dispatch } = useStudio();
  const { leases } = state.swarm;
  return (
    <Panel className="overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-mint/30 bg-mint/10 text-mint">
            <Icon name="branch" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Active path leases</h2>
            <p className="text-[10px] text-faint">Advisory normalized prefixes with TTL; conflicts are rejected at grant time.</p>
          </div>
        </div>
        <Badge tone="neutral" mono>
          {leases.length} active
        </Badge>
      </div>

      {leases.length === 0 ? (
        <div className="px-3.5 py-6 text-center text-[11px] text-faint">No active leases — every agent path is unlocked.</div>
      ) : (
        <div className="divide-y divide-line-soft/70">
          {leases.map((lease) => {
            const remainingPct = pct(lease.ttlSecs, 0, lease.initialTtlSecs);
            const barTone = remainingPct > 50 ? "bg-ok" : remainingPct > 25 ? "bg-warn" : "bg-danger";
            return (
              <div key={lease.id} className="flex flex-col gap-2 px-3.5 py-2.5 md:flex-row md:items-center md:justify-between">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {lease.paths.map((path) => (
                      <code key={path} className="rounded border border-line-soft bg-ink-950/80 px-1.5 py-0.5 font-mono text-[10px] text-fg">
                        {path}
                      </code>
                    ))}
                    <span className="text-[10px] text-faint">· {lease.reason}</span>
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-2 font-mono text-[10px] text-faint">
                    <span className="text-muted">{lease.agentId}</span>
                    <span>{lease.id}</span>
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-3">
                  <div className="w-28">
                    <div className="flex items-center justify-between font-mono text-[10px] text-muted">
                      <span>TTL {formatMinutes(lease.ttlSecs)}</span>
                      <span className="text-faint">{remainingPct}%</span>
                    </div>
                    <div className="mt-1 h-1 w-full overflow-hidden rounded-full bg-ink-700">
                      <div className={cn("h-full rounded-full transition-all duration-500", barTone)} style={{ width: `${remainingPct}%` }} />
                    </div>
                  </div>
                  <Button
                    size="xs"
                    variant="ghost"
                    icon="x"
                    aria-label={`Release lease ${lease.id}`}
                    onClick={() => dispatch({ type: "releaseLease", id: lease.id })}
                  >
                    Release
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </Panel>
  );
}

function AgentInspector() {
  const { state, dispatch } = useStudio();
  const agent = state.swarm.agents.find((item) => item.id === state.swarm.selectedAgentId) ?? state.swarm.agents[0];
  const [confirmKillId, setConfirmKillId] = useState<string | null>(null);

  if (!agent) {
    return (
      <Panel className="p-4">
        <EmptyState icon="bot" title="No agents registered" description="Agents appear here after calling swarm_register over MCP." />
      </Panel>
    );
  }
  const status = agentStatus(agent);
  const confirming = confirmKillId === agent.id;
  const agentLeases = state.swarm.leases.filter((lease) => lease.agentId === agent.id);
  const agentEscalations = state.escalations.filter((escalation) => escalation.agentId === agent.id);

  return (
    <Panel className="flex flex-col overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-line bg-ink-800 text-muted">
            <Icon name="bot" className="h-3.5 w-3.5" />
          </span>
          <h2 className="text-xs font-semibold text-fg">Agent control</h2>
        </div>
        <Badge tone={status.tone}>
          <span
            className={cn(
              "h-1.5 w-1.5 rounded-full",
              status.tone === "ok" ? "bg-ok" : status.tone === "warn" ? "bg-warn" : status.tone === "danger" ? "bg-danger" : "bg-faint",
            )}
          />
          {status.label}
        </Badge>
      </div>

      <div className="space-y-3 px-3.5 py-3">
        <div className="flex items-center gap-3">
          <div className="dot-stage flex h-24 w-24 shrink-0 items-center justify-center rounded-lg border border-line-soft bg-ink-950/70">
            <Companion state={agent.visualState} size={84} />
          </div>
          <div className="min-w-0">
            <div className="truncate font-mono text-[13px] font-semibold text-fg">{agent.id}</div>
            <div className="mt-0.5 text-[11px] text-faint">{agent.role}</div>
            <div className="mt-1.5 flex flex-wrap gap-1">
              {agent.capabilities.map((capability) => (
                <span key={capability} className="rounded border border-line-soft bg-ink-900 px-1.5 py-0.5 font-mono text-[9px] text-muted">
                  {capability}
                </span>
              ))}
            </div>
          </div>
        </div>

        <div className="panel-inset divide-y divide-line-soft/70 px-2.5 py-1 text-[10px]">
          <div className="flex items-center justify-between py-1.5">
            <span className="text-faint">parent</span>
            <span className="font-mono text-muted">{agent.parentId ?? "— orchestrator"}</span>
          </div>
          <div className="flex items-center justify-between py-1.5">
            <span className="text-faint">pid / session</span>
            <span className="truncate font-mono text-muted">
              {agent.killed ? "terminated" : agent.pid} · {agent.sessionId}
            </span>
          </div>
          <div className="flex items-center justify-between py-1.5">
            <span className="text-faint">heartbeat age</span>
            <span className={cn("font-mono", agent.heartbeatAgeSec > 30 ? "text-warn" : "text-muted")}>{agent.heartbeatAgeSec}s</span>
          </div>
          <div className="flex items-center justify-between py-1.5">
            <span className="text-faint">leases / pending</span>
            <span className="font-mono text-muted">
              {agentLeases.length} · {agentEscalations.length}
            </span>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-1.5">
          <Button
            variant={agent.paused ? "primary" : "secondary"}
            icon={agent.paused ? "play" : "pause"}
            aria-label={agent.paused ? `Resume agent ${agent.id}` : `Pause agent ${agent.id}`}
            disabled={agent.killed}
            onClick={() => dispatch({ type: "togglePauseAgent", id: agent.id })}
          >
            {agent.paused ? "Resume" : "Pause"}
          </Button>
          {confirming ? (
            <Button
              variant="danger"
              icon="power"
              aria-label={`Confirm kill agent ${agent.id}`}
              onClick={() => {
                dispatch({ type: "killAgent", id: agent.id });
                setConfirmKillId(null);
              }}
            >
              Confirm kill
            </Button>
          ) : (
            <Button
              variant="danger"
              icon="power"
              aria-label={`Kill-switch agent ${agent.id}`}
              disabled={agent.killed}
              onClick={() => setConfirmKillId(agent.id)}
            >
              Kill-switch
            </Button>
          )}
        </div>
        {confirming ? (
          <div className="flex items-center justify-between gap-2 rounded-md border border-danger/35 bg-danger/10 px-2.5 py-1.5 text-[10px] text-danger">
            <span>Kill-switch releases {agentLeases.length} lease(s) and rejects {agentEscalations.length} pending request(s).</span>
            <button type="button" className="underline decoration-dotted" onClick={() => setConfirmKillId(null)}>
              cancel
            </button>
          </div>
        ) : (
          <p className="text-[10px] leading-relaxed text-faint">
            Pause freezes heartbeats and lease consumption. Kill-switch terminates the Studio session, releases leases, and rejects
            pending HOOTL requests for this agent. Both actions are written to the audit ledger.
          </p>
        )}
      </div>
    </Panel>
  );
}

function EscalationCard({ escalation, onResolve }: { escalation: Escalation; onResolve: (id: string, approved: boolean, note?: string) => Promise<void> }) {
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const urgent = escalation.timeoutSecs <= 60;
  const decide = async (approved: boolean) => {
    if (busy) return;
    setBusy(true);
    try {
      await onResolve(escalation.id, approved, note);
    } finally {
      setBusy(false);
    }
  };

  return (
    <article
      className="space-y-2.5 rounded-lg border border-line bg-ink-900/70 p-3"
      data-testid={`escalation-${escalation.id}`}
      aria-label={`Escalation ${escalation.id}`}
    >
      <div className="flex flex-wrap items-center gap-1.5">
        <Badge tone={SEVERITY_TONE[escalation.severity]} mono>
          {escalation.severity}
        </Badge>
        <Badge tone="warn" mono>
          {escalation.tier}
        </Badge>
        {escalation.source === "daemon" ? <Badge tone="mint">uiflowd live</Badge> : null}
        <span className="ml-auto flex items-center gap-1 font-mono text-[10px]">
          <Icon name="clock" className={cn("h-3 w-3", urgent ? "text-danger" : "text-faint")} />
          <span className={urgent ? "text-danger" : "text-muted"}>{formatMinutes(escalation.timeoutSecs)}</span>
        </span>
      </div>

      <div>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <code className="font-mono text-[11px] font-semibold text-fg">{escalation.action}</code>
          <span className="text-[10px] text-faint">on</span>
          <code className="font-mono text-[10px] text-muted">{escalation.target}</code>
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 font-mono text-[10px] text-faint">
          <span>{escalation.id}</span>
          <span>agent <span className="text-muted">{escalation.agentId}</span></span>
          <span>{formatClock(escalation.createdAt)}</span>
        </div>
      </div>

      <p className="text-[11px] leading-relaxed text-muted">{escalation.reason}</p>

      <details open className="group rounded-lg border border-line-soft bg-ink-950/50">
        <summary className="flex cursor-pointer list-none items-center justify-between gap-2 px-2.5 py-1.5 text-[10px] text-muted focus-visible:outline-2 focus-visible:outline-accent">
          <span className="flex min-w-0 items-center gap-1.5">
            <Icon name="code" className="h-3 w-3 shrink-0 text-faint" />
            <span className="truncate font-mono">{escalation.diff.path}</span>
          </span>
          <span className="shrink-0 text-faint group-open:hidden">Show diff</span>
          <span className="hidden shrink-0 text-faint group-open:inline">Hide diff</span>
        </summary>
        <div className="px-1.5 pb-1.5">
          <UnifiedDiff
            before={escalation.diff.before}
            after={escalation.diff.after}
            path={escalation.diff.path}
            maxHeightClass="max-h-48"
            showHeader={false}
          />
        </div>
      </details>

      <input
        aria-label={`Decision note for ${escalation.id}`}
        value={note}
        onChange={(event) => setNote(event.target.value)}
        placeholder="Optional note for the audit ledger…"
        className="field font-mono text-[10px]"
      />

      <div className="flex items-center gap-2">
        <Button
          variant="ok"
          icon="check"
          aria-label={`Approve ${escalation.id}`}
          disabled={busy}
          onClick={() => void decide(true)}
          className="flex-1"
        >
          Approve
        </Button>
        <Button
          variant="danger"
          icon="x"
          aria-label={`Reject ${escalation.id}`}
          disabled={busy}
          onClick={() => void decide(false)}
          className="flex-1"
        >
          Reject
        </Button>
      </div>
    </article>
  );
}

export function MissionControl() {
  const { state, resolveEscalation } = useStudio();
  const { agents, leases } = state.swarm;
  const alive = agents.filter((agent) => agent.alive && !agent.killed).length;

  return (
    <div className="space-y-4">
      <ViewHeader
        eyebrow="Multi-Agent Mission Control · HOOTL queue"
        title="Multi-Agent Mission Control"
        description="Watch the swarm topology and advisory path leases in real time. Review L3_SHIM escalations with their proposed diff, approve or reject them into the audit ledger, and pause or kill any agent session."
        actions={
          <>
            <span className="flex items-center gap-1.5 rounded-full border border-ok/30 bg-ok/10 px-2.5 py-1 text-[10px] font-medium text-ok">
              <span className="relative flex h-1.5 w-1.5">
                <span className="anim-ring absolute inline-flex h-full w-full rounded-full bg-ok" />
                <span className="relative inline-flex h-1.5 w-1.5 rounded-full bg-ok" />
              </span>
              {state.daemon.connected ? "uiflowd live" : "live simulation"}
            </span>
            <Badge tone="neutral" mono>
              {state.daemon.baseUrl.replace(/^https?:\/\//, "")}
            </Badge>
          </>
        }
      />

      <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
        <Stat label="Agents alive" value={`${alive}/${agents.length}`} hint="heartbeat TTL 30s" tone={alive === agents.length ? "ok" : "warn"} />
        <Stat label="Active leases" value={leases.length} hint="advisory path prefixes" tone="accent" />
        <Stat label="Pending HOOTL" value={state.escalations.length} hint="awaiting human decision" tone={state.escalations.length > 0 ? "warn" : "ok"} />
        <Stat label="Resolved" value={state.resolvedEscalations.length} hint="this Studio session" />
      </div>

      <TopologyPanel />

      <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_380px]">
        <div className="min-w-0 space-y-4">
          <LeasesPanel />
          <AgentInspector />
        </div>

        <Panel className="flex min-w-0 flex-col overflow-hidden">
          <div className="flex items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
            <div className="flex items-center gap-2">
              <span className="flex h-6 w-6 items-center justify-center rounded-md border border-warn/30 bg-warn/10 text-warn">
                <Icon name="shield" className="h-3.5 w-3.5" />
              </span>
              <div>
                <h2 className="text-xs font-semibold text-fg">HOOTL escalation queue</h2>
                <p className="text-[10px] text-faint">Human-out-of-the-loop approvals · admin-token only</p>
              </div>
            </div>
            <Badge tone={state.escalations.length > 0 ? "warn" : "ok"} mono>
              {state.escalations.length} pending
            </Badge>
          </div>

          <div className="space-y-2.5 px-3 py-3">
            {state.escalations.length === 0 ? (
              <EmptyState
                icon="shield"
                title="Queue clear"
                description={`No pending HOOTL requests. ${state.resolvedEscalations.length} decision(s) were recorded in the hash-chained audit ledger this session.`}
              />
            ) : (
              state.escalations.map((escalation) => (
                <EscalationCard key={escalation.id} escalation={escalation} onResolve={resolveEscalation} />
              ))
            )}
          </div>

          {state.resolvedEscalations.length > 0 ? (
            <div className="mt-auto border-t border-line-soft px-3.5 py-2.5">
              <Eyebrow>Resolved this session</Eyebrow>
              <div className="mt-1.5 space-y-1">
                {state.resolvedEscalations.slice(-4).reverse().map((item) => (
                  <div key={`${item.id}-${item.at}`} className="flex items-center gap-2 text-[10px]">
                    <Badge tone={item.approved ? "ok" : "danger"}>{item.approved ? "approved" : "rejected"}</Badge>
                    <span className="truncate font-mono text-muted">{item.id}</span>
                    <span className="ml-auto shrink-0 font-mono text-faint">{formatClock(item.at)}</span>
                  </div>
                ))}
              </div>
            </div>
          ) : null}
        </Panel>
      </div>
    </div>
  );
}
