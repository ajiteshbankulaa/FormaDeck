import { useState, type FormEvent } from "react";
import type { QuickCommandTarget, SwarmHandoffInfo, SwarmSnapshot } from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import {
  buildClonedWorkers,
  buildPresetWorkers,
  buildShardedWorkers,
  getWorkerDeps,
  type MissionPresetId,
  type SwarmMission,
  type SwarmMissionDraft,
  type SwarmWorkerDraft,
  type WorkerStatus,
} from "./missions";
import { folderName, formatAge, type RailThemeClasses } from "./types";

interface SwarmPanelProps {
  theme: RailThemeClasses;
  snapshot: SwarmSnapshot;
  missions: SwarmMission[];
  activeRepoRoot: string | null;
  repoConnected: boolean;
  installedAgents: QuickCommandTarget[];
  targetOptions: QuickCommandTarget[];
  onConnectRepo: () => void;
  onCreateMission: (draft: SwarmMissionDraft) => void;
  onStartMissionWorker: (missionId: string, workerId: string) => void;
  onRetryMissionWorker?: (missionId: string, workerId: string) => void;
  onToggleMissionAutoChain?: (missionId: string) => void;
  onOpenMissionWorkerChat: (threadId: string) => void;
  onStopMission: (missionId: string) => void;
  onDismissMission: (missionId: string) => void;
  onSetMode: (mode: "hitl" | "autonomous") => void;
  onReleaseLock: (lockId: string) => void;
  onPostNote: (projectPath: string, kind: string, body: string) => void;
  onVerifyHandoff: (projectPath: string, command: string, handoffId?: string) => void;
  onLaunchSwarmHandoff: (handoff: SwarmHandoffInfo) => void;
  onFlash: (msg: string) => void;
}

const MCP_SNIPPET = JSON.stringify(
  { mcpServers: { formadeck: { url: "http://127.0.0.1:17779/mcp" } } },
  null,
  2,
);

const PRESETS: Array<{ id: MissionPresetId; label: string }> = [
  { id: "build-review", label: "Build + Review" },
  { id: "fullstack-split", label: "Full-Stack Split" },
  { id: "parallel-audit", label: "Parallel Audit" },
  { id: "fan-out-synth", label: "Fan-Out + Synth" },
  { id: "custom", label: "Custom" },
];

const WORKER_DOT: Record<WorkerStatus, string> = {
  queued: "var(--fd-muted)",
  running: "var(--fd-working)",
  question: "var(--fd-info)",
  complete: "var(--fd-ok)",
  failed: "var(--fd-err)",
  stopped: "var(--fd-muted)",
};

const WORKER_LABEL: Record<WorkerStatus, string> = {
  queued: "Waiting",
  running: "Running",
  question: "Needs reply",
  complete: "Done",
  failed: "Failed",
  stopped: "Stopped",
};

export function SwarmPanel({
  theme,
  snapshot,
  missions,
  activeRepoRoot,
  repoConnected,
  installedAgents,
  targetOptions,
  onConnectRepo,
  onCreateMission,
  onStartMissionWorker,
  onRetryMissionWorker,
  onToggleMissionAutoChain,
  onOpenMissionWorkerChat,
  onStopMission,
  onDismissMission,
  onSetMode,
  onReleaseLock,
  onPostNote,
  onVerifyHandoff,
  onLaunchSwarmHandoff,
  onFlash,
}: SwarmPanelProps) {
  const { mutedCls } = theme;
  const [showMcp, setShowMcp] = useState(false);
  const [builderOpen, setBuilderOpen] = useState(false);
  const [preset, setPreset] = useState<MissionPresetId>("build-review");
  const [goal, setGoal] = useState("");
  const [isolateWorktrees, setIsolateWorktrees] = useState(false);
  const [autoChain, setAutoChain] = useState(true);
  const [maxParallel, setMaxParallel] = useState<number>(6);
  const [missionVerifyCmd, setMissionVerifyCmd] = useState("npm test");
  const [workers, setWorkers] = useState<SwarmWorkerDraft[]>(() =>
    buildPresetWorkers("build-review", "", installedAgents),
  );
  // Bulk Fan-Out state
  const [bulkOpen, setBulkOpen] = useState(false);
  const [bulkMode, setBulkMode] = useState<"targets" | "clone">("targets");
  const [bulkTargets, setBulkTargets] = useState("");
  const [bulkCloneCount, setBulkCloneCount] = useState(8);
  const [bulkRolePrefix, setBulkRolePrefix] = useState("Shard");
  const [bulkTemplate, setBulkTemplate] = useState("Audit {{target}} for bugs, edge cases, and quick fixes.");
  const [bulkAgentStrategy, setBulkAgentStrategy] = useState<"round-robin" | QuickCommandTarget>("round-robin");
  const [bulkAddSynth, setBulkAddSynth] = useState(true);
  const [bulkReplace, setBulkReplace] = useState(true);
  // Mission card filter state
  const [missionFilters, setMissionFilters] = useState<Record<string, "all" | WorkerStatus>>({});
  const [noteKind, setNoteKind] = useState<"finding" | "decision" | "warning">("finding");
  const [noteBody, setNoteBody] = useState("");
  const [verifyCmd, setVerifyCmd] = useState("npm test");

  const activeRepoLabel = activeRepoRoot ? folderName(activeRepoRoot) : "Workspace";
  const isLive = repoConnected || snapshot.connectedAgents.length > 0;
  const agentChoices = targetOptions.filter((t) => t !== "shell");

  const applyPreset = (nextPreset: MissionPresetId) => {
    setPreset(nextPreset);
    setWorkers(buildPresetWorkers(nextPreset, goal, installedAgents));
  };

  const updateWorker = (id: string, patch: Partial<SwarmWorkerDraft>) => {
    setWorkers((prev) => prev.map((w) => (w.id === id ? { ...w, ...patch } : w)));
  };

  const addWorker = () => {
    if (workers.length >= 100) return;
    const nextIdx = workers.length + 1;
    const nextId = `w-${Date.now()}-${nextIdx}`;
    const fallbackAgent = agentChoices[workers.length % Math.max(1, agentChoices.length)] ?? "codex";
    setWorkers((prev) => [
      ...prev,
      {
        id: nextId,
        role: `Worker ${nextIdx}`,
        agent: fallbackAgent,
        task: goal.trim() || "",
        filesText: "",
        afterWorkerId: null,
      },
    ]);
  };

  const distributeAgents = () => {
    const pool = installedAgents.filter((a) => a !== "shell");
    const effective = pool.length > 0 ? pool : agentChoices;
    if (effective.length === 0) return;
    setWorkers((prev) =>
      prev.map((w, idx) => ({ ...w, agent: effective[idx % effective.length]! })),
    );
    onFlash(`Distributed ${workers.length} workers across ${effective.length} agents`);
  };

  const handleGenerateBulk = () => {
    const generated =
      bulkMode === "targets"
        ? buildShardedWorkers({
            targets: bulkTargets.split(/\r?\n/),
            template: bulkTemplate,
            rolePrefix: bulkRolePrefix,
            agentStrategy: bulkAgentStrategy,
            available: installedAgents,
            addSynthesizer: bulkAddSynth,
          })
        : buildClonedWorkers({
            count: bulkCloneCount,
            rolePrefix: bulkRolePrefix,
            task: bulkTemplate || goal.trim() || "Execute your assigned subtask.",
            agentStrategy: bulkAgentStrategy,
            available: installedAgents,
            addSynthesizer: bulkAddSynth,
          });
    if (generated.length === 0) {
      onFlash(bulkMode === "targets" ? "Paste at least one target line." : "Choose at least 1 worker.");
      return;
    }
    setPreset("custom");
    setWorkers((prev) => (bulkReplace ? generated : [...prev, ...generated].slice(0, 100)));
    setBulkOpen(false);
    onFlash(`Generated ${generated.length} workers`);
  };

  const removeWorker = (id: string) => {
    setWorkers((prev) =>
      prev
        .filter((w) => w.id !== id)
        .map((w) => {
          const nextIds = w.afterWorkerIds?.filter((depId) => depId !== id);
          return {
            ...w,
            afterWorkerId: w.afterWorkerId === id ? (nextIds?.[0] ?? null) : w.afterWorkerId,
            ...(w.afterWorkerIds && { afterWorkerIds: nextIds }),
          };
        }),
    );
  };

  const handleMissionSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!goal.trim() || workers.length === 0) return;
    onCreateMission({
      goal: goal.trim(),
      isolateWorktrees,
      autoChain,
      maxParallel,
      verifyCmd: missionVerifyCmd.trim(),
      workers: workers.map((w) => ({
        ...w,
        role: w.role.trim() || "Worker",
        task: w.task.trim() || goal.trim(),
      })),
    });
    setGoal("");
    setBuilderOpen(false);
    setBulkOpen(false);
    setPreset("build-review");
    setWorkers(buildPresetWorkers("build-review", "", installedAgents));
  };

  const handlePost = (e: FormEvent) => {
    e.preventDefault();
    if (!noteBody.trim()) return;
    onPostNote(activeRepoRoot ?? "", noteKind, noteBody.trim());
    setNoteBody("");
  };

  const copyConfig = () => {
    void navigator.clipboard
      ?.writeText(MCP_SNIPPET)
      .then(() => onFlash("Copied formadeck-mcp config"))
      .catch(() => onFlash("Clipboard blocked — copy manually"));
  };

  return (
    <div data-testid="swarm-panel" className="space-y-4 px-3.5 py-3">
      {/* Live Status, Connect & + New Swarm Task */}
      <section
        className="space-y-2.5 rounded-xl border p-3"
        style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <span
              className="h-2 w-2 shrink-0 rounded-full"
              style={{ background: isLive ? "var(--fd-ok)" : "var(--fd-muted)" }}
            />
            <span className="truncate text-[13px] font-semibold">
              Multi-agent hub · {activeRepoLabel}
            </span>
          </div>
          <button
            type="button"
            onClick={() => setShowMcp((v) => !v)}
            className="fd-pill shrink-0 py-0.5 text-[10.5px]"
          >
            {showMcp ? "Hide JSON" : "Manual JSON"}
          </button>
        </div>

        <p className={cn("text-[11.5px] leading-snug", mutedCls)}>
          Coordinate multiple agent platforms on one shared goal without file conflicts.
        </p>

        {snapshot.connectedAgents.length > 0 ? (
          <div className="flex flex-wrap items-center gap-1.5">
            {snapshot.connectedAgents.map((agent) => (
              <span key={agent} className="fd-tag-pill" style={{ color: "var(--fd-ok)" }}>
                ● {agent}
              </span>
            ))}
          </div>
        ) : null}

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            data-testid="new-swarm-task-btn"
            onClick={() => {
              if (!builderOpen) {
                setWorkers(buildPresetWorkers(preset, goal, installedAgents));
              }
              setBuilderOpen((v) => !v);
            }}
            className="primary py-1 text-[11.5px]"
          >
            {builderOpen ? "Cancel task" : "+ New Swarm Task"}
          </button>
          {repoConnected ? (
            <span
              className="fd-pill py-1 text-[11px]"
              style={{
                color: "var(--fd-ok)",
                borderColor: "color-mix(in srgb, var(--fd-ok) 35%, var(--fd-border))",
              }}
            >
              <Icon name="check" className="h-3 w-3" />
              <span>MCP connected</span>
            </span>
          ) : (
            <button
              type="button"
              data-testid="swarm-connect-repo"
              disabled={!activeRepoRoot}
              onClick={onConnectRepo}
              className="fd-pill py-1 text-[11px]"
            >
              Connect {activeRepoLabel}
            </button>
          )}
        </div>

        {showMcp ? (
          <div
            className="space-y-1.5 rounded-lg border p-2"
            style={{ background: "var(--fd-code-bg)", borderColor: "var(--fd-border)" }}
          >
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <code className="truncate font-mono">{snapshot.endpoint}</code>
              <button
                type="button"
                onClick={copyConfig}
                className="fd-pill py-0.5 text-[10.5px]"
              >
                Copy JSON
              </button>
            </div>
            <pre className="overflow-x-auto font-mono text-[10.5px] leading-snug opacity-85">
              {MCP_SNIPPET}
            </pre>
            <p className={cn("text-[10.5px] leading-relaxed", mutedCls)}>
              Tools: claim_files, release_files, list_locks, post_note, read_blackboard, ask_human, get_question_answer, delegate_handoff, list_handoffs, verify_task
            </p>
          </div>
        ) : null}
      </section>

      {/* Inline Swarm Task Builder */}
      {builderOpen ? (
        <form
          data-testid="swarm-task-builder"
          onSubmit={handleMissionSubmit}
          className="space-y-3 rounded-xl border p-3"
          style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border-strong)" }}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12.5px] font-semibold">New swarm task</span>
            <span className="fd-branch-pill">{activeRepoLabel}</span>
          </div>

          <textarea
            aria-label="Mission goal"
            rows={2}
            placeholder="Describe the shared mission goal…"
            value={goal}
            onChange={(e) => setGoal(e.target.value)}
            className="w-full"
          />

          <div className="flex flex-wrap gap-1.5">
            {PRESETS.map((p) => (
              <button
                key={p.id}
                type="button"
                data-testid={`mission-preset-${p.id}`}
                aria-pressed={preset === p.id}
                onClick={() => applyPreset(p.id)}
                className="fd-pill py-0.5 text-[11px]"
                style={
                  preset === p.id
                    ? { background: "var(--fd-pill-active)", borderColor: "var(--fd-border-strong)" }
                    : undefined
                }
              >
                {p.label}
              </button>
            ))}
          </div>

          <div className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-1.5">
              <span className={cn("text-[11px] font-medium", mutedCls)}>
                Workers ({workers.length})
              </span>
              <div className="flex flex-wrap items-center gap-1">
                <button
                  type="button"
                  data-testid="toggle-bulk-fanout"
                  onClick={() => setBulkOpen((v) => !v)}
                  className="fd-pill py-0.5 text-[10.5px]"
                  style={
                    bulkOpen
                      ? { background: "var(--fd-pill-active)", borderColor: "var(--fd-border-strong)" }
                      : undefined
                  }
                >
                  {bulkOpen ? "Close bulk" : "+ Bulk Fan-Out"}
                </button>
                {workers.length > 1 ? (
                  <button
                    type="button"
                    onClick={distributeAgents}
                    title="Round-robin workers across installed agents"
                    className="fd-pill py-0.5 text-[10.5px]"
                  >
                    Distribute
                  </button>
                ) : null}
                {workers.length < 100 ? (
                  <button
                    type="button"
                    data-testid="add-swarm-worker"
                    onClick={addWorker}
                    className="fd-pill py-0.5 text-[10.5px]"
                  >
                    + Add worker
                  </button>
                ) : null}
              </div>
            </div>

            {bulkOpen ? (
              <div
                data-testid="bulk-fanout-panel"
                className="space-y-2 rounded-lg border p-2.5"
                style={{ background: "var(--fd-bg)", borderColor: "var(--fd-border-strong)" }}
              >
                <div className="fd-seg-track">
                  <button
                    type="button"
                    aria-pressed={bulkMode === "targets"}
                    onClick={() => setBulkMode("targets")}
                    className="fd-seg-item text-[11px]"
                    style={bulkMode === "targets" ? { background: "var(--fd-pill-active)" } : undefined}
                  >
                    Paste targets (1/line)
                  </button>
                  <button
                    type="button"
                    aria-pressed={bulkMode === "clone"}
                    onClick={() => setBulkMode("clone")}
                    className="fd-seg-item text-[11px]"
                    style={bulkMode === "clone" ? { background: "var(--fd-pill-active)" } : undefined}
                  >
                    Clone N copies
                  </button>
                </div>

                {bulkMode === "targets" ? (
                  <textarea
                    aria-label="Bulk targets"
                    rows={4}
                    placeholder={"One file, folder, or task per line…\nsrc/components/rail/AttentionQueue.tsx\nsrc/components/rail/SwarmPanel.tsx"}
                    value={bulkTargets}
                    onChange={(e) => setBulkTargets(e.target.value)}
                    className="w-full font-mono text-[10.5px]"
                  />
                ) : (
                  <div className="flex flex-wrap items-center gap-1.5">
                    {[4, 8, 12, 20].map((n) => (
                      <button
                        key={n}
                        type="button"
                        onClick={() => setBulkCloneCount(n)}
                        className="fd-pill py-0.5 text-[10.5px]"
                        style={
                          bulkCloneCount === n
                            ? { background: "var(--fd-pill-active)", borderColor: "var(--fd-border-strong)" }
                            : undefined
                        }
                      >
                        {n}
                      </button>
                    ))}
                    <input
                      type="number"
                      min={1}
                      max={100}
                      aria-label="Clone worker count"
                      value={bulkCloneCount}
                      onChange={(e) => setBulkCloneCount(Number(e.target.value) || 1)}
                      className="w-16 py-0.5 font-mono text-[11px]"
                    />
                  </div>
                )}

                <div className="flex items-center gap-1.5">
                  <input
                    aria-label="Bulk role prefix"
                    placeholder="Role prefix"
                    value={bulkRolePrefix}
                    onChange={(e) => setBulkRolePrefix(e.target.value)}
                    className="w-24 py-1 text-[11px]"
                  />
                  <select
                    aria-label="Bulk agent strategy"
                    value={bulkAgentStrategy}
                    onChange={(e) =>
                      setBulkAgentStrategy(e.target.value as "round-robin" | QuickCommandTarget)
                    }
                    className="min-w-0 flex-1 py-1 text-[11px]"
                  >
                    <option value="round-robin">Round-robin installed</option>
                    {agentChoices.map((opt) => (
                      <option key={opt} value={opt}>
                        All {opt}
                      </option>
                    ))}
                  </select>
                </div>

                <input
                  aria-label="Bulk task template"
                  placeholder={bulkMode === "targets" ? "Template (use {{target}})" : "Shared task for each copy"}
                  value={bulkTemplate}
                  onChange={(e) => setBulkTemplate(e.target.value)}
                  className="w-full py-1 text-[11px]"
                />

                <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                  <div className="flex flex-wrap items-center gap-3">
                    <label className="flex cursor-pointer items-center gap-1.5">
                      <input
                        type="checkbox"
                        checked={bulkAddSynth}
                        onChange={(e) => setBulkAddSynth(e.target.checked)}
                      />
                      <span>+ Synthesizer</span>
                    </label>
                    <label className="flex cursor-pointer items-center gap-1.5">
                      <input
                        type="checkbox"
                        checked={bulkReplace}
                        onChange={(e) => setBulkReplace(e.target.checked)}
                      />
                      <span>Replace list</span>
                    </label>
                  </div>
                  <button
                    type="button"
                    data-testid="generate-bulk-workers"
                    onClick={handleGenerateBulk}
                    className="primary py-1 text-[11px]"
                  >
                    Generate workers
                  </button>
                </div>
              </div>
            ) : null}

            <div className={cn("space-y-2", workers.length > 4 && "max-h-72 overflow-y-auto pr-0.5")}>
              {workers.map((w, idx) => {
                const multiDeps = w.afterWorkerIds && w.afterWorkerIds.length > 1;
                return (
                  <div
                    key={w.id}
                    className="space-y-1.5 rounded-lg border p-2"
                    style={{ background: "var(--fd-bg)", borderColor: "var(--fd-border)" }}
                  >
                    <div className="flex items-center gap-1.5">
                      <input
                        aria-label={`Worker ${idx + 1} role`}
                        placeholder="Role (e.g. Backend)"
                        value={w.role}
                        onChange={(e) => updateWorker(w.id, { role: e.target.value })}
                        className="min-w-0 flex-1 py-1 text-[11.5px]"
                      />
                      <select
                        aria-label={`Worker ${idx + 1} agent`}
                        value={w.agent}
                        onChange={(e) => updateWorker(w.id, { agent: e.target.value as QuickCommandTarget })}
                        className="shrink-0 py-1 text-[11px]"
                      >
                        {agentChoices.map((opt) => (
                          <option key={opt} value={opt}>
                            {opt}
                          </option>
                        ))}
                      </select>
                      {workers.length > 1 ? (
                        <button
                          type="button"
                          aria-label={`Remove worker ${w.role}`}
                          onClick={() => removeWorker(w.id)}
                          className="fd-icon-btn h-6 w-6 hover:text-[#ff6b7a]"
                        >
                          <Icon name="x" className="h-3 w-3" />
                        </button>
                      ) : null}
                    </div>
                    <input
                      aria-label={`Worker ${idx + 1} task`}
                      placeholder="Subtask (defaults to mission goal)"
                      value={w.task}
                      onChange={(e) => updateWorker(w.id, { task: e.target.value })}
                      className="w-full py-1 text-[11.5px]"
                    />
                    <div className="flex items-center gap-1.5">
                      {multiDeps ? (
                        <button
                          type="button"
                          onClick={() =>
                            updateWorker(w.id, { afterWorkerId: null, afterWorkerIds: undefined })
                          }
                          title="Click to clear multi-worker dependency"
                          className="fd-pill shrink-0 py-0.5 text-[10.5px]"
                        >
                          After {w.afterWorkerIds!.length} workers ×
                        </button>
                      ) : (
                        <select
                          aria-label={`Worker ${idx + 1} execution`}
                          value={w.afterWorkerId ?? ""}
                          onChange={(e) =>
                            updateWorker(w.id, {
                              afterWorkerId: e.target.value || null,
                              afterWorkerIds: e.target.value ? [e.target.value] : undefined,
                            })
                          }
                          className="shrink-0 py-1 text-[11px]"
                        >
                          <option value="">Parallel</option>
                          {workers
                            .filter((other) => other.id !== w.id)
                            .map((other) => (
                              <option key={other.id} value={other.id}>
                                After: {other.role || "Worker"}
                              </option>
                            ))}
                        </select>
                      )}
                      <input
                        aria-label={`Worker ${idx + 1} files`}
                        placeholder="File scope (optional, comma-sep)"
                        value={w.filesText}
                        onChange={(e) => updateWorker(w.id, { filesText: e.target.value })}
                        className="min-w-0 flex-1 py-1 font-mono text-[10.5px]"
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          <div className="space-y-2 border-t pt-2" style={{ borderColor: "var(--fd-border)" }}>
            <label className="between cursor-pointer text-[11.5px]">
              <span>Auto-chain dependent stages</span>
              <span className="fd-switch">
                <input
                  type="checkbox"
                  checked={autoChain}
                  onChange={(e) => setAutoChain(e.target.checked)}
                />
                <span className="fd-switch-thumb" />
              </span>
            </label>
            <label className="between cursor-pointer text-[11.5px]">
              <span>Isolate parallel workers in git worktrees</span>
              <span className="fd-switch">
                <input
                  type="checkbox"
                  checked={isolateWorktrees}
                  onChange={(e) => setIsolateWorktrees(e.target.checked)}
                />
                <span className="fd-switch-thumb" />
              </span>
            </label>
            <label className="between text-[11.5px]">
              <span>Max parallel workers</span>
              <select
                aria-label="Max parallel workers"
                value={String(maxParallel)}
                onChange={(e) => setMaxParallel(Number(e.target.value))}
                className="py-0.5 text-[11px]"
              >
                <option value="2">2</option>
                <option value="4">4</option>
                <option value="6">6</option>
                <option value="12">12</option>
                <option value="0">Unlimited</option>
              </select>
            </label>
            <div className="flex items-center gap-1.5">
              <input
                aria-label="Mission verify command"
                placeholder="Verify command (optional, e.g. npm test)"
                value={missionVerifyCmd}
                onChange={(e) => setMissionVerifyCmd(e.target.value)}
                className="min-w-0 flex-1 py-1 font-mono text-[11px]"
              />
              <button
                type="submit"
                data-testid="launch-swarm-btn"
                disabled={!goal.trim() || workers.length === 0}
                className="primary shrink-0"
              >
                Launch Swarm ({workers.length})
              </button>
            </div>
          </div>
        </form>
      ) : null}

      {/* Active & Recent Mission Cards */}
      {missions.length > 0 ? (
        <section className="space-y-2.5" data-testid="swarm-missions">
          <div className={cn("text-[11.5px] font-medium", mutedCls)}>
            Active missions · <span className="font-mono">{missions.length}</span>
          </div>
          {missions.map((mission) => {
            const doneCount = mission.workers.filter((w) => w.status === "complete").length;
            const runningCount = mission.workers.filter((w) => w.status === "running").length;
            const queuedCount = mission.workers.filter((w) => w.status === "queued").length;
            const failedCount = mission.workers.filter((w) => w.status === "failed").length;
            const anyRunning = runningCount > 0;
            const pct = mission.workers.length > 0 ? Math.round((doneCount / mission.workers.length) * 100) : 0;
            const autoChainOn = mission.autoChain !== false;
            const activeFilter = missionFilters[mission.id] ?? "all";
            const visibleWorkers =
              activeFilter === "all"
                ? mission.workers
                : mission.workers.filter((w) => w.status === activeFilter);
            return (
              <div
                key={mission.id}
                data-testid={`mission-card-${mission.id}`}
                className="space-y-2 rounded-xl border p-3"
                style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="truncate text-[12.5px] font-semibold">{mission.title}</div>
                    <div className={cn("text-[11px]", mutedCls)}>
                      {mission.projectPath ? folderName(mission.projectPath) : "Workspace"} ·{" "}
                      {doneCount}/{mission.workers.length} done
                      {runningCount > 0 ? ` · ${runningCount} active` : ""}
                      {queuedCount > 0 ? ` · ${queuedCount} queued` : ""}
                      {failedCount > 0 ? ` · ${failedCount} failed` : ""}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {onToggleMissionAutoChain ? (
                      <button
                        type="button"
                        onClick={() => onToggleMissionAutoChain(mission.id)}
                        aria-pressed={autoChainOn}
                        title="Toggle auto-chaining of dependent workers"
                        className="fd-pill py-0.5 text-[10.5px]"
                        style={
                          autoChainOn
                            ? { color: "var(--fd-ok)", borderColor: "color-mix(in srgb, var(--fd-ok) 35%, var(--fd-border))" }
                            : undefined
                        }
                      >
                        {autoChainOn ? "Auto-chain" : "Manual"}
                      </button>
                    ) : null}
                    {mission.verifyCmd ? (
                      <button
                        type="button"
                        onClick={() =>
                          onVerifyHandoff(mission.projectPath ?? "", mission.verifyCmd)
                        }
                        className="fd-pill py-0.5 text-[10.5px]"
                      >
                        Verify
                      </button>
                    ) : null}
                    {anyRunning ? (
                      <button
                        type="button"
                        onClick={() => onStopMission(mission.id)}
                        className="fd-pill py-0.5 text-[10.5px] text-[#ff6b7a]"
                      >
                        Stop
                      </button>
                    ) : (
                      <button
                        type="button"
                        aria-label={`Dismiss mission ${mission.title}`}
                        onClick={() => onDismissMission(mission.id)}
                        className="fd-icon-btn h-6 w-6"
                      >
                        <Icon name="x" className="h-3 w-3" />
                      </button>
                    )}
                  </div>
                </div>

                <div
                  className="h-1 w-full overflow-hidden rounded-full"
                  style={{ background: "var(--fd-bg)" }}
                >
                  <div
                    className="h-full transition-all duration-300"
                    style={{
                      width: `${pct}%`,
                      background: failedCount > 0 ? "var(--fd-err)" : "var(--fd-ok)",
                    }}
                  />
                </div>

                {mission.workers.length > 6 ? (
                  <div className="flex flex-wrap gap-1">
                    {(["all", "running", "queued", "complete", "failed"] as const).map((f) => (
                      <button
                        key={f}
                        type="button"
                        onClick={() => setMissionFilters((prev) => ({ ...prev, [mission.id]: f }))}
                        className="fd-pill py-0.5 text-[10px] capitalize"
                        style={
                          activeFilter === f
                            ? { background: "var(--fd-pill-active)", borderColor: "var(--fd-border-strong)" }
                            : undefined
                        }
                      >
                        {f === "complete" ? "Done" : f}
                      </button>
                    ))}
                  </div>
                ) : null}

                <ul className={cn("space-y-1.5", mission.workers.length > 6 && "max-h-64 overflow-y-auto pr-0.5")}>
                  {visibleWorkers.map((w) => {
                    const depIds = getWorkerDeps(w);
                    const deps = depIds
                      .map((id) => mission.workers.find((o) => o.id === id))
                      .filter((o): o is typeof w => Boolean(o));
                    const depReady = deps.every((d) => d.status === "complete");
                    const canManualStart = w.status === "queued" && depReady;
                    const canRetry = (w.status === "failed" || w.status === "stopped") && Boolean(onRetryMissionWorker);
                    return (
                      <li
                        key={w.id}
                        className="flex items-center justify-between gap-2 rounded-lg px-2 py-1"
                        style={{ background: "var(--fd-bg)" }}
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <span
                            className="h-1.5 w-1.5 shrink-0 rounded-full"
                            style={{ background: WORKER_DOT[w.status] }}
                          />
                          <span className="truncate text-[12px] font-medium">{w.role}</span>
                          <span className="fd-tag-pill shrink-0">{w.agent}</span>
                        </div>
                        <div className="flex shrink-0 items-center gap-1.5 text-[11px]">
                          {canRetry ? (
                            <button
                              type="button"
                              onClick={() => onRetryMissionWorker?.(mission.id, w.id)}
                              className="fd-pill py-0.5 text-[10.5px] text-[#fbbf24]"
                            >
                              Retry
                            </button>
                          ) : null}
                          {canManualStart ? (
                            <button
                              type="button"
                              onClick={() => onStartMissionWorker(mission.id, w.id)}
                              className="fd-pill py-0.5 text-[10.5px]"
                            >
                              Start
                            </button>
                          ) : w.threadId ? (
                            <button
                              type="button"
                              onClick={() => onOpenMissionWorkerChat(w.threadId!)}
                              className="hover:underline"
                              style={{ color: "var(--fd-text)" }}
                            >
                              {WORKER_LABEL[w.status]} · Open
                            </button>
                          ) : (
                            <span className={mutedCls}>
                              {deps.length > 1
                                ? `After ${deps.length} workers`
                                : deps.length === 1
                                  ? `After ${deps[0]!.role}`
                                  : WORKER_LABEL[w.status]}
                            </span>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              </div>
            );
          })}
        </section>
      ) : null}

      {/* Operating Mode */}
      <section className="space-y-2 border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
        <div className={cn("text-[11.5px] font-medium", mutedCls)}>When an agent has a question</div>
        <div className="fd-seg-track">
          <button
            type="button"
            data-testid="swarm-mode-hitl"
            aria-pressed={snapshot.mode === "hitl"}
            onClick={() => onSetMode("hitl")}
            className="fd-seg-item"
          >
            Ask me first
          </button>
          <button
            type="button"
            data-testid="swarm-mode-autonomous"
            aria-pressed={snapshot.mode === "autonomous"}
            onClick={() => onSetMode("autonomous")}
            className="fd-seg-item"
          >
            Autonomous (AFK)
          </button>
        </div>
        <p className={cn("text-[11.5px] leading-snug", mutedCls)}>
          {snapshot.mode === "autonomous"
            ? "Runs dependent swarm workers automatically and uses agent fallbacks."
            : "Pauses questions & next swarm steps until you approve or reply."}
        </p>
      </section>

      {/* Shared Notes */}
      <section className="space-y-2 border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
        <div className={cn("text-[11.5px] font-medium", mutedCls)}>
          Shared notes · <span className="font-mono">{snapshot.notes.length}</span>
        </div>
        <form onSubmit={handlePost} className="flex items-center gap-1.5">
          <select
            aria-label="Note kind"
            value={noteKind}
            onChange={(e) => setNoteKind(e.target.value as "finding" | "decision" | "warning")}
            className="shrink-0"
          >
            <option value="finding">Note</option>
            <option value="decision">Decision</option>
            <option value="warning">Warning</option>
          </select>
          <input
            aria-label="Shared note"
            placeholder="Post context all agents should see…"
            value={noteBody}
            onChange={(e) => setNoteBody(e.target.value)}
            className="min-w-0 flex-1"
          />
          <button type="submit" disabled={!noteBody.trim()} className="primary shrink-0">
            Post
          </button>
        </form>

        {snapshot.notes.length === 0 ? (
          <p className={cn("text-[11.5px]", mutedCls)}>
            No notes yet. Decisions and warnings posted here are shared across all agents.
          </p>
        ) : (
          <ul className="space-y-2.5 pt-1">
            {snapshot.notes.slice(0, 12).map((n) => (
              <li key={n.id} className="space-y-0.5 text-[12px]">
                <div className="flex items-center gap-2">
                  <strong className="font-semibold">{n.authorAgent}</strong>
                  <span className="fd-tag-pill">{n.kind === "finding" ? "note" : n.kind}</span>
                  <span className={cn("ml-auto font-mono text-[10.5px]", mutedCls)}>
                    {formatAge(Math.max(0, Math.floor((Date.now() - n.createdAtMs) / 1000)))} ago
                  </span>
                </div>
                <p className="leading-snug opacity-90">{n.body}</p>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* Progressive Disclosure: File Locks */}
      <section className="border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
        {snapshot.locks.length === 0 ? (
          <div
            data-testid="swarm-locks-empty"
            className={cn("flex items-center justify-between text-[11.5px]", mutedCls)}
          >
            <span>
              File locks · <span className="font-mono">0</span>
            </span>
            <span>No files locked</span>
          </div>
        ) : (
          <div className="space-y-2">
            <div className={cn("text-[11.5px] font-medium", mutedCls)}>
              File locks · <span className="font-mono">{snapshot.locks.length}</span>
            </div>
            <ul className="space-y-1.5">
              {snapshot.locks.map((lock) => (
                <li key={lock.id} className="flex items-center justify-between gap-2 py-0.5">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      className="inline-block h-1.5 w-1.5 shrink-0 rounded-full"
                      style={{ background: "var(--fd-ok)" }}
                    />
                    <span className="truncate text-[12px] font-medium">
                      {lock.ownerAgent}
                      <span className={cn("font-normal", mutedCls)}>
                        {" "}· {lock.projectPath ? folderName(lock.projectPath) : "workspace"}
                      </span>
                    </span>
                    <span className="fd-branch-pill">{lock.files.join(", ")}</span>
                  </div>
                  <button
                    type="button"
                    onClick={() => onReleaseLock(lock.id)}
                    className={cn("shrink-0 text-[11px] hover:text-[#ff6b7a]", mutedCls)}
                  >
                    Release
                  </button>
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>

      {/* Verify & Progressive Disclosure Handoffs */}
      <section className="space-y-2 border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
        <div className={cn("text-[11.5px] font-medium", mutedCls)}>
          Verify &amp; handoffs · <span style={{ color: "var(--fd-text)" }}>{activeRepoLabel}</span>
        </div>
        <div className="flex items-center gap-1.5">
          <input
            aria-label="Verify command"
            value={verifyCmd}
            onChange={(e) => setVerifyCmd(e.target.value)}
            placeholder="npm test"
            className="min-w-0 flex-1 font-mono text-[11.5px]"
          />
          <button
            type="button"
            disabled={!verifyCmd.trim()}
            onClick={() => onVerifyHandoff(activeRepoRoot ?? "", verifyCmd.trim())}
            className="fd-pill shrink-0 py-1.5"
          >
            <Icon name="check" className="h-3 w-3" />
            <span>Verify</span>
          </button>
        </div>

        {snapshot.handoffs.length === 0 ? (
          <div data-testid="swarm-handoffs-empty" className={cn("text-[11.5px]", mutedCls)}>
            No queued handoffs
          </div>
        ) : (
          <ul className="space-y-2 pt-1">
            {snapshot.handoffs.slice(0, 10).map((h) => (
              <li key={h.id} className="space-y-1 text-[12px]">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium">
                    {h.fromAgent} → {h.toAgent}
                    <span className={cn("font-normal", mutedCls)}> · {h.status}</span>
                  </span>
                  {h.receipt ? (
                    <span
                      className="fd-tag-pill"
                      style={{ color: h.receipt.ok ? "var(--fd-ok)" : "var(--fd-err)" }}
                    >
                      {h.receipt.hash.slice(0, 8)}
                    </span>
                  ) : null}
                </div>
                <p className={cn("leading-snug", mutedCls)}>{h.spec}</p>
                <div className="flex flex-wrap items-center gap-1.5">
                  {h.status === "queued" ? (
                    <button
                      type="button"
                      onClick={() => onLaunchSwarmHandoff(h)}
                      className="fd-pill py-0.5 text-[11px]"
                    >
                      Launch {h.toAgent}
                    </button>
                  ) : null}
                  {h.verifyCmd ? (
                    <button
                      type="button"
                      onClick={() => onVerifyHandoff(h.projectPath, h.verifyCmd!, h.id)}
                      className="fd-pill py-0.5 text-[11px]"
                    >
                      Run `{h.verifyCmd}`
                    </button>
                  ) : null}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
