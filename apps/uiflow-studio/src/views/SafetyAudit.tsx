import { useMemo } from "react";
import { UnifiedDiff } from "../components/DiffView";
import { Icon } from "../components/icons";
import { Badge, Button, EmptyState, Eyebrow, Panel, Stat, ViewHeader, type Tone } from "../components/ui";
import { cn, formatClock, shortHash } from "../lib/format";
import { GENESIS_HASH, verifyLedger } from "../lib/ledger";
import type { AuditDecision, CapabilityTier, PatchTarget, StudioState } from "../lib/types";
import { useStudio } from "../state/StudioContext";

const TIER_TONE: Record<CapabilityTier, Tone> = {
  L1_THEME: "accent",
  L2_WORKFLOW: "info",
  L3_SHIM: "warn",
};

const DECISION_TONE: Record<AuditDecision, Tone> = {
  allow: "ok",
  deny: "danger",
  escalated: "warn",
  error: "danger",
};

const PATCH_STATUS_TONE: Record<PatchTarget["status"], Tone> = {
  pending: "neutral",
  applied: "ok",
  undone: "warn",
};

function daemonPolicyId(policy: unknown): string | null {
  if (!policy || typeof policy !== "object") return null;
  const record = policy as Record<string, unknown>;
  const nested = [record.policy, record.summary, record.active_policy, record.activePolicy].find(
    (value): value is Record<string, unknown> => Boolean(value) && typeof value === "object",
  );
  const id = nested?.policy_id ?? record.policy_id ?? nested?.id ?? record.id;
  return typeof id === "string" && id.length > 0 ? id : null;
}

function policyInfo(state: StudioState): { id: string; backedByDaemon: boolean } {
  const id = daemonPolicyId(state.daemon.policy);
  if (state.daemon.connected && id) {
    return { id, backedByDaemon: true };
  }
  return { id: "oss-default", backedByDaemon: false };
}

function PatchPanel() {
  const { state, dispatch } = useStudio();
  const { targets, selectedTargetId } = state.patches;
  const selected = targets.find((target) => target.id === selectedTargetId) ?? targets[0];
  const pendingIncluded = targets.filter((target) => target.included && target.status !== "applied");
  const reviewedIncluded = pendingIncluded.filter((target) => target.reviewed);
  const unreviewed = pendingIncluded.filter((target) => !target.reviewed);
  const canApply = pendingIncluded.length > 0 && unreviewed.length === 0;
  const reviewedTotal = targets.filter((target) => target.reviewed).length;

  return (
    <Panel className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-accent/30 bg-accent/10 text-accent-soft">
            <Icon name="layers" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Target-by-target diff preview</h2>
            <p className="text-[10px] text-faint">
              Staged projection · every included target must be previewed before Apply unlocks.
            </p>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <Badge tone="neutral" mono>
            {reviewedTotal}/{targets.length} previewed
          </Badge>
          <Badge tone={pendingIncluded.length > 0 ? "accent" : "ok"} mono>
            {pendingIncluded.length} staged
          </Badge>
        </div>
      </div>

      <div className="grid gap-0 lg:grid-cols-[310px_minmax(0,1fr)]">
        <div className="divide-y divide-line-soft/70 border-b border-line-soft lg:border-b-0 lg:border-r">
          {targets.map((target) => {
            const active = target.id === selected?.id;
            return (
              <div
                key={target.id}
                className={cn(
                  "flex items-start gap-2 px-3 py-2.5 transition-colors",
                  active ? "bg-accent/8" : "hover:bg-ink-900/50",
                )}
              >
                <button
                  type="button"
                  aria-pressed={target.included}
                  aria-label={`Include ${target.path} in apply`}
                  title={target.included ? "Included in apply" : "Excluded from apply"}
                  onClick={() => dispatch({ type: "togglePatchIncluded", id: target.id })}
                  className={cn(
                    "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded border transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
                    target.included
                      ? "border-accent bg-accent text-ink-950"
                      : "border-line bg-ink-900 text-transparent hover:border-ink-700",
                  )}
                >
                  <Icon name="check" className="h-2.5 w-2.5" strokeWidth={2.8} />
                </button>
                <button
                  type="button"
                  aria-label={`Preview ${target.path}`}
                  aria-pressed={active}
                  onClick={() => dispatch({ type: "selectPatchTarget", id: target.id })}
                  className="min-w-0 flex-1 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate text-[11px] font-medium text-fg">{target.adapter}</span>
                    <Badge tone={PATCH_STATUS_TONE[target.status]} mono>
                      {target.status}
                    </Badge>
                  </div>
                  <div className="mt-0.5 truncate font-mono text-[10px] text-muted" title={target.path}>
                    {target.path}
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-1">
                    <Badge tone={TIER_TONE[target.tier]} mono>
                      {target.tier}
                    </Badge>
                    {target.reviewed ? (
                      <Badge tone="ok">
                        <Icon name="eye" className="h-2.5 w-2.5" />
                        previewed
                      </Badge>
                    ) : (
                      <Badge tone="muted">
                        <Icon name="eyeOff" className="h-2.5 w-2.5" />
                        not previewed
                      </Badge>
                    )}
                    {target.txId ? (
                      <Badge tone="neutral" mono>
                        {target.txId}
                      </Badge>
                    ) : null}
                  </div>
                </button>
              </div>
            );
          })}
        </div>

        <div className="min-w-0 p-3.5">
          {selected ? (
            <div className="space-y-3">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-xs font-semibold text-fg">{selected.adapter}</span>
                    <Badge tone={TIER_TONE[selected.tier]} mono>
                      {selected.tier}
                    </Badge>
                    <code className="font-mono text-[10px] text-faint">{selected.action}</code>
                  </div>
                  <div className="mt-0.5 truncate font-mono text-[11px] text-muted">{selected.path}</div>
                  <p className="mt-1 text-[11px] text-muted">{selected.summary}</p>
                </div>
                <Badge tone={selected.reviewed ? "ok" : "warn"}>
                  {selected.reviewed ? "Previewed · review recorded" : "Preview required"}
                </Badge>
              </div>

              <UnifiedDiff before={selected.before} after={selected.after} path={selected.path} maxHeightClass="max-h-80" />

              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line-soft bg-ink-900/50 px-2.5 py-2 text-[10px] text-faint">
                <span className="flex items-center gap-1.5">
                  <Icon name="lock" className="h-3 w-3 shrink-0 text-muted" />
                  Apply writes one WAL transaction with pre-image backups. Undo restores backups byte-for-byte.
                </span>
                {selected.status !== "pending" ? (
                  <Badge tone={PATCH_STATUS_TONE[selected.status]}>
                    {selected.status}
                    {selected.txId ? ` · ${selected.txId}` : ""}
                  </Badge>
                ) : null}
              </div>
            </div>
          ) : (
            <div className="px-3 py-10 text-center text-[11px] text-faint">No patch targets staged.</div>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line-soft bg-ink-900/40 px-3.5 py-2.5">
        <div className="min-w-0 text-[11px]">
          {pendingIncluded.length === 0 ? (
            <span className="text-faint">All included targets are already applied. Toggle a target to stage it again.</span>
          ) : canApply ? (
            <span className="flex items-center gap-1.5 text-ok">
              <Icon name="check" className="h-3.5 w-3.5" />
              {reviewedIncluded.length}/{pendingIncluded.length} included targets previewed — ready to apply.
            </span>
          ) : (
            <span className="flex flex-wrap items-center gap-1.5 text-warn">
              <Icon name="alert" className="h-3.5 w-3.5 shrink-0" />
              <span>
                Preview required before Apply:{" "}
                {unreviewed.map((target, index) => (
                  <span key={target.id}>
                    {index > 0 ? ", " : ""}
                    <button
                      type="button"
                      className="font-mono underline decoration-dotted underline-offset-2 hover:text-fg"
                      onClick={() => dispatch({ type: "selectPatchTarget", id: target.id })}
                    >
                      {target.path}
                    </button>
                  </span>
                ))}
              </span>
            </span>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Button
            size="xs"
            variant="secondary"
            icon="eye"
            disabled={pendingIncluded.length === 0 || unreviewed.length === 0}
            onClick={() => dispatch({ type: "previewAllIncluded" })}
          >
            Preview all
          </Button>
          <Button
            size="xs"
            variant="primary"
            icon="check"
            aria-label="Apply included patches"
            disabled={!canApply}
            onClick={() => dispatch({ type: "applyPatches" })}
          >
            Apply {pendingIncluded.length > 0 ? `${pendingIncluded.length} target${pendingIncluded.length === 1 ? "" : "s"}` : "patches"}
          </Button>
        </div>
      </div>
    </Panel>
  );
}

function UndoTimeline() {
  const { state, dispatch } = useStudio();
  const { transactions, targets } = state.patches;
  const pathOf = (id: string) => targets.find((target) => target.id === id)?.path ?? id;

  return (
    <Panel className="flex flex-col overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-info/30 bg-info/10 text-info">
            <Icon name="undo" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Undo timeline</h2>
            <p className="text-[10px] text-faint">One click rolls back a whole WAL transaction from verified backups.</p>
          </div>
        </div>
        <Badge tone="neutral" mono>
          {transactions.length} tx
        </Badge>
      </div>

      {transactions.length === 0 ? (
        <div className="px-3.5 py-6">
          <EmptyState
            icon="undo"
            title="No transactions yet"
            description="Apply a previewed patch set to create a transaction. Every apply becomes a one-click undo entry here."
          />
        </div>
      ) : (
        <div className="relative divide-y divide-line-soft/70">
          {transactions.map((tx, index) => (
            <div key={tx.id} className="flex items-start gap-3 px-3.5 py-3">
              <div className="flex flex-col items-center pt-0.5">
                <span
                  className={cn(
                    "flex h-5 w-5 items-center justify-center rounded-full border",
                    tx.status === "applied"
                      ? "border-ok/40 bg-ok/10 text-ok"
                      : "border-line bg-ink-800 text-faint",
                  )}
                >
                  <Icon name={tx.status === "applied" ? "check" : "undo"} className="h-3 w-3" />
                </span>
                {index < transactions.length - 1 ? <span className="mt-1 h-full w-px flex-1 bg-line-soft" /> : null}
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="font-mono text-[11px] font-semibold text-fg">{tx.id}</span>
                  <Badge tone={tx.status === "applied" ? "ok" : "muted"}>{tx.status}</Badge>
                  <span className="ml-auto font-mono text-[10px] text-faint">{formatClock(tx.createdAt)}</span>
                </div>
                <div className="mt-1.5 flex flex-wrap gap-1">
                  {tx.targetIds.map((id) => (
                    <code key={id} className="rounded border border-line-soft bg-ink-950/70 px-1.5 py-0.5 font-mono text-[10px] text-muted">
                      {pathOf(id)}
                    </code>
                  ))}
                </div>
                <div className="mt-1.5 flex items-center justify-between gap-2">
                  <span className="text-[10px] text-faint">
                    {tx.targetIds.length} target{tx.targetIds.length === 1 ? "" : "s"}
                    {tx.status === "undone" && tx.undoneAt ? ` · rolled back ${formatClock(tx.undoneAt)} from backups` : " · backups retained"}
                  </span>
                  {tx.status === "applied" ? (
                    <Button
                      size="xs"
                      variant="secondary"
                      icon="undo"
                      aria-label={`Undo ${tx.id}`}
                      onClick={() => dispatch({ type: "undoTransaction", txId: tx.id })}
                    >
                      Undo
                    </Button>
                  ) : null}
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}

function PolicyPanel() {
  const { state } = useStudio();
  const policy = policyInfo(state);
  return (
    <Panel className="overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-warn/30 bg-warn/10 text-warn">
            <Icon name="shield" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Active policy</h2>
            <p className="text-[10px] text-faint">
              {policy.backedByDaemon ? "Verified against uiflowd /v1/policy/active." : "Bundled OSS default policy."}
            </p>
          </div>
        </div>
        <Badge tone={policy.backedByDaemon ? "mint" : "neutral"} mono>
          {policy.backedByDaemon ? "uiflowd live" : "local default"}
        </Badge>
      </div>

      <div className="space-y-2.5 px-3.5 py-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-faint">policy_id</span>
          <code className="rounded border border-line-soft bg-ink-950/70 px-1.5 py-0.5 font-mono text-[10px] text-fg">
            {policy.id}
          </code>
        </div>

        <div className="panel-inset divide-y divide-line-soft/70 px-2.5 text-[10px]">
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">License mode</span>
            <span className="flex items-center gap-1.5 text-muted">
              <span className="h-1.5 w-1.5 rounded-full bg-ok" />
              OSS · local-first
            </span>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">L1_THEME</span>
            <Badge tone="ok">auto-allow within ceiling</Badge>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">L2_WORKFLOW</span>
            <Badge tone="ok">auto-allow within ceiling</Badge>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">L3_SHIM</span>
            <Badge tone="warn">HOOTL approval · opt-in</Badge>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">Approval timeout</span>
            <span className="font-mono text-muted">300 s → fallback deny</span>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">Network surface</span>
            <span className="font-mono text-muted">loopback 127.0.0.1 only</span>
          </div>
          <div className="flex items-center justify-between gap-2 py-2">
            <span className="text-faint">Audit chain</span>
            <span className="font-mono text-muted">SHA-256 · ed25519 optional</span>
          </div>
        </div>

        <p className="flex items-start gap-1.5 text-[10px] leading-relaxed text-faint">
          <Icon name="info" className="mt-0.5 h-3 w-3 shrink-0" />
          <span>
            Policy is read from <span className="font-mono text-muted">~/.uiflow/policy.toml</span>. The admin token stays in the Rust
            bridge and is never exposed to the webview.
          </span>
        </p>
      </div>
    </Panel>
  );
}

function LedgerPanel() {
  const { state, dispatch } = useStudio();
  const entries = state.ledger.entries;
  const verification = useMemo(() => verifyLedger(entries), [entries]);
  const headHash = verification.headHash ?? GENESIS_HASH;
  const recent = useMemo(() => [...entries].reverse().slice(0, 8), [entries]);

  return (
    <Panel className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-ok/30 bg-ok/10 text-ok">
            <Icon name="lock" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Hash-chained audit ledger</h2>
            <p className="text-[10px] text-faint">
              Every decision appends one entry linked by prev_hash. The chain is recomputed locally to verify it.
            </p>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <Badge tone={verification.ok ? "ok" : "danger"} mono>
            <Icon name={verification.ok ? "check" : "alert"} className="h-2.5 w-2.5" />
            {verification.ok ? "chain verified" : `tampered at #${verification.brokenAt}`}
          </Badge>
          <Badge tone="neutral" mono>
            {entries.length} entries
          </Badge>
          <Button
            size="xs"
            variant="secondary"
            icon="shield"
            aria-label="Verify ledger chain"
            onClick={() => dispatch({ type: "verifyLedger" })}
          >
            Verify chain
          </Button>
        </div>
      </div>

      <div className="grid gap-3 px-3.5 py-3 md:grid-cols-[minmax(0,1fr)_220px]">
        <div className="panel-inset min-w-0 px-3 py-2">
          <Eyebrow>Head entry_hash</Eyebrow>
          <div className="mt-1 truncate font-mono text-[11px] text-fg" title={headHash} data-testid="ledger-head">
            {shortHash(headHash, 20, 12)}
          </div>
          <div className="mt-1 text-[10px] text-faint">
            {verification.ok
              ? `seq 0 → ${entries.length - 1} linked from genesis ${shortHash(GENESIS_HASH, 8, 4)}`
              : `verification failed: ${verification.reason ?? "unknown"}`}
          </div>
        </div>
        <div className="panel-inset px-3 py-2">
          <Eyebrow>Last verification</Eyebrow>
          <div className="mt-1 font-mono text-[11px] text-fg">
            {state.ledger.lastVerifiedAt ? formatClock(state.ledger.lastVerifiedAt) : "not run yet"}
          </div>
          <div className="mt-1 text-[10px] text-faint">
            {state.daemon.audit?.verified === true
              ? `uiflowd reports verified · head ${shortHash(state.daemon.audit.latest_hash ?? "", 8, 4)}`
              : state.daemon.connected
                ? "uiflowd audit head attached"
                : "local ledger · offline demo"}
          </div>
        </div>
      </div>

      <div className="overflow-x-auto border-t border-line-soft">
        <table className="w-full min-w-[720px] border-collapse text-left text-[11px]" aria-label="Audit ledger entries">
          <thead>
            <tr className="border-b border-line bg-ink-900/70 text-[10px] uppercase tracking-wider text-faint">
              <th className="px-3 py-2 font-medium">Seq</th>
              <th className="px-3 py-2 font-medium">Time</th>
              <th className="px-3 py-2 font-medium">Action</th>
              <th className="px-3 py-2 font-medium">Target</th>
              <th className="px-3 py-2 font-medium">Tier</th>
              <th className="px-3 py-2 font-medium">Decision</th>
              <th className="px-3 py-2 font-medium">entry_hash</th>
            </tr>
          </thead>
          <tbody>
            {recent.map((entry) => (
              <tr key={entry.entry_hash} className="border-b border-line-soft/60 align-top last:border-b-0">
                <td className="px-3 py-2 font-mono text-[10px] text-faint">#{entry.seq}</td>
                <td className="px-3 py-2 font-mono text-[10px] text-faint">{formatClock(entry.timestamp_rfc3339)}</td>
                <td className="px-3 py-2">
                  <div className="font-mono text-[10px] text-fg">{entry.action}</div>
                  <div className="mt-0.5 max-w-[260px] truncate text-[10px] text-faint" title={entry.reason}>
                    {entry.reason}
                  </div>
                </td>
                <td className="max-w-[200px] px-3 py-2">
                  <span className="block truncate font-mono text-[10px] text-muted" title={entry.target}>
                    {entry.target}
                  </span>
                </td>
                <td className="px-3 py-2">
                  <Badge tone={TIER_TONE[entry.capability_tier]} mono>
                    {entry.capability_tier}
                  </Badge>
                </td>
                <td className="px-3 py-2">
                  <Badge tone={DECISION_TONE[entry.decision]} mono>
                    {entry.decision}
                  </Badge>
                </td>
                <td className="px-3 py-2 font-mono text-[10px] text-faint" title={entry.entry_hash}>
                  {shortHash(entry.entry_hash, 8, 4)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="border-t border-line-soft px-3.5 py-1.5 text-[10px] text-faint">
        Showing the latest {recent.length} of {entries.length} entries · all {entries.length} entries are verified client-side
      </div>
    </Panel>
  );
}

function SyncPanel() {
  const { state, refreshDaemon } = useStudio();
  const tiers = [
    {
      name: "OSS",
      tone: "ok" as Tone,
      badge: "Active",
      headline: "Local-first Studio",
      description: "Everything on this canvas runs against your machine. No account, no telemetry, no background process.",
      features: ["All 5 Studio views", "Local demo seeds + imports", "Hash-chained audit ledger", "One-click undo timeline"],
      footer: "Full feature set. Works offline.",
    },
    {
      name: "Pro",
      tone: "accent" as Tone,
      badge: "Optional",
      headline: "Personal cloud sync",
      description: "Opt-in encrypted sync for settings, themes, and custom shaders across your machines.",
      features: ["E2E-encrypted theme + ergonomics sync", "Private shader library", "Priority registry models"],
      footer: "Not connected — never required.",
    },
    {
      name: "Team",
      tone: "info" as Tone,
      badge: "Optional",
      headline: "Shared workspace",
      description: "Opt-in shared policy bundles and audit export for teams that coordinate multiple agents.",
      features: ["Shared policy bundles", "Audit ledger export", "Team registry channels"],
      footer: "Not connected — never required.",
    },
  ];

  return (
    <Panel className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line-soft px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="flex h-6 w-6 items-center justify-center rounded-md border border-mint/30 bg-mint/10 text-mint">
            <Icon name="inbox" className="h-3.5 w-3.5" />
          </span>
          <div>
            <h2 className="text-xs font-semibold text-fg">Sync status</h2>
            <p className="text-[10px] text-faint">Non-intrusive: local OSS is always primary. Cloud tiers stay off until you connect them.</p>
          </div>
        </div>
        <div className="flex items-center gap-1.5">
          <Badge tone={state.daemon.connected ? "ok" : "neutral"} mono>
            uiflowd {state.daemon.connected ? "connected" : "offline"}
          </Badge>
          <Button size="xs" variant="ghost" icon="refresh" aria-label="Refresh daemon snapshot" onClick={() => void refreshDaemon()}>
            Refresh
          </Button>
        </div>
      </div>

      <div className="grid gap-3 px-3.5 py-3.5 md:grid-cols-3">
        {tiers.map((tier) => (
          <div key={tier.name} className="panel-inset flex flex-col px-3 py-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="text-sm font-semibold tracking-tight text-fg">{tier.name}</span>
                <Badge tone={tier.tone} mono>
                  {tier.badge}
                </Badge>
              </div>
              <Icon name={tier.name === "OSS" ? "cpu" : tier.name === "Pro" ? "zap" : "network"} className="h-4 w-4 text-faint" />
            </div>
            <div className="mt-1 text-[11px] font-medium text-muted">{tier.headline}</div>
            <p className="mt-1 text-[10px] leading-relaxed text-faint">{tier.description}</p>
            <ul className="mt-2.5 space-y-1">
              {tier.features.map((feature) => (
                <li key={feature} className="flex items-start gap-1.5 text-[10px] text-muted">
                  <Icon name="check" className="mt-0.5 h-2.5 w-2.5 shrink-0 text-ok" strokeWidth={2.4} />
                  {feature}
                </li>
              ))}
            </ul>
            <div className="mt-3 border-t border-line-soft pt-2 text-[10px] text-faint">{tier.footer}</div>
          </div>
        ))}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line-soft px-3.5 py-2 text-[10px] text-faint">
        <span>
          {state.daemon.connected
            ? `uiflowd health: ${state.daemon.health?.service ?? "uiflowd"} · ${state.daemon.health?.status ?? "ok"} · schema ${state.daemon.health?.schema_version ?? "1.0.0"}`
            : state.daemon.error ?? "uiflowd not attached — browser preview uses local demo data."}
        </span>
        <span className="font-mono">{state.daemon.checkedAt ? `checked ${formatClock(state.daemon.checkedAt)}` : "no snapshot yet"}</span>
      </div>
    </Panel>
  );
}

export function SafetyAudit() {
  const { state } = useStudio();
  const { targets, transactions } = state.patches;
  const pendingIncluded = targets.filter((target) => target.included && target.status !== "applied");
  const reviewedIncluded = pendingIncluded.filter((target) => target.reviewed);

  return (
    <div className="space-y-4">
      <ViewHeader
        eyebrow="Safety, Policy & Audit · WAL patcher + ledger"
        title="Safety, Policy & Audit"
        description="Review every staged target as a unified diff before Apply unlocks. Roll back any transaction with one click, verify the hash-chained audit ledger, inspect the active policy, and check optional sync tiers without leaving local-first OSS."
        actions={
          <>
            <Badge tone="warn" mono>
              apply gated by preview
            </Badge>
            <Badge tone="ok" mono>
              1-click undo
            </Badge>
          </>
        }
      />

      <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
        <Stat
          label="Previewed included"
          value={`${reviewedIncluded.length}/${pendingIncluded.length}`}
          hint="diff review gate"
          tone={pendingIncluded.length > 0 && reviewedIncluded.length === pendingIncluded.length ? "ok" : "warn"}
        />
        <Stat label="Applied targets" value={targets.filter((target) => target.status === "applied").length} hint="included in tx" tone="accent" />
        <Stat label="Undo transactions" value={transactions.length} hint="one click each" />
        <Stat
          label="Ledger entries"
          value={state.ledger.entries.length}
          hint={state.ledger.lastVerifiedAt ? `verified ${formatClock(state.ledger.lastVerifiedAt)}` : "not verified yet"}
          tone="ok"
        />
      </div>

      <PatchPanel />

      <div className="grid gap-4 xl:grid-cols-2">
        <UndoTimeline />
        <PolicyPanel />
      </div>

      <LedgerPanel />
      <SyncPanel />
    </div>
  );
}
