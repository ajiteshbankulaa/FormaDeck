import type { QuickCommandTarget } from "../../lib/daemon";

export type WorkerStatus = "queued" | "running" | "question" | "complete" | "failed" | "stopped";

export interface SwarmWorker {
  id: string;
  role: string;
  agent: QuickCommandTarget;
  task: string;
  files: string[];
  afterWorkerId: string | null;
  afterWorkerIds?: string[];
  useWorktree: boolean;
  worktreePath?: string;
  threadId?: string;
  status: WorkerStatus;
}

export interface SwarmMission {
  id: string;
  title: string;
  goal: string;
  projectPath: string | null;
  isolateWorktrees: boolean;
  verifyCmd: string;
  autoChain?: boolean;
  maxParallel?: number;
  createdAtMs: number;
  workers: SwarmWorker[];
}

export type MissionPresetId = "build-review" | "fullstack-split" | "parallel-audit" | "fan-out-synth" | "custom";

export interface SwarmWorkerDraft {
  id: string;
  role: string;
  agent: QuickCommandTarget;
  task: string;
  filesText: string;
  afterWorkerId: string | null;
  afterWorkerIds?: string[];
}

export interface SwarmMissionDraft {
  goal: string;
  isolateWorktrees: boolean;
  verifyCmd: string;
  autoChain?: boolean;
  maxParallel?: number;
  workers: SwarmWorkerDraft[];
}

export function getWorkerDeps(w: { afterWorkerId?: string | null; afterWorkerIds?: string[] }): string[] {
  const out: string[] = [];
  if (w.afterWorkerIds && w.afterWorkerIds.length > 0) {
    for (const id of w.afterWorkerIds) {
      if (id && !out.includes(id)) out.push(id);
    }
  }
  if (w.afterWorkerId && !out.includes(w.afterWorkerId)) {
    out.push(w.afterWorkerId);
  }
  return out;
}

const MISSIONS_STORAGE_KEY = "fd.swarmMissions.v1";

export function loadSwarmMissions(): SwarmMission[] {
  if (typeof window === "undefined") return [];
  try {
    const raw = window.localStorage.getItem(MISSIONS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed)
      ? parsed.filter(
          (m): m is SwarmMission =>
            Boolean(m && typeof m === "object" && "id" in m && "workers" in m && Array.isArray((m as SwarmMission).workers)),
        )
      : [];
  } catch {
    return [];
  }
}

export function saveSwarmMissions(missions: SwarmMission[]): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(MISSIONS_STORAGE_KEY, JSON.stringify(missions.slice(0, 20)));
  } catch {
    // ignore storage quota errors
  }
}

function pickAgents(available: QuickCommandTarget[], count: number): QuickCommandTarget[] {
  const pool: QuickCommandTarget[] = [
    ...available.filter((a) => a !== "shell"),
    "codex",
    "claude",
    "gemini",
    "cursor-agent",
    "antigravity",
  ];
  const unique = [...new Set(pool)];
  const result: QuickCommandTarget[] = [];
  for (let i = 0; i < count; i++) {
    result.push(unique[i % unique.length]!);
  }
  return result;
}

export function buildPresetWorkers(
  preset: MissionPresetId,
  goal: string,
  available: QuickCommandTarget[],
): SwarmWorkerDraft[] {
  const [a1, a2, a3] = pickAgents(available, 3);
  const w1 = "w-1";
  const w2 = "w-2";
  const g = goal.trim();

  if (preset === "build-review") {
    return [
      {
        id: w1,
        role: "Implementer",
        agent: a1!,
        task: g || "Implement the requested changes cleanly with tests.",
        filesText: "",
        afterWorkerId: null,
      },
      {
        id: w2,
        role: "Reviewer",
        agent: a2!,
        task: g ? `Review implementation, edge cases, and tests for: ${g}` : "Review the changes for bugs and missing tests.",
        filesText: "",
        afterWorkerId: w1,
      },
    ];
  }
  if (preset === "fullstack-split") {
    return [
      {
        id: w1,
        role: "Backend",
        agent: a1!,
        task: g ? `Build backend / API / data changes for: ${g}` : "Handle backend / API changes.",
        filesText: "",
        afterWorkerId: null,
      },
      {
        id: w2,
        role: "Frontend",
        agent: a2!,
        task: g ? `Build UI / UX changes for: ${g}` : "Handle frontend / UI changes.",
        filesText: "",
        afterWorkerId: null,
      },
      {
        id: "w-3",
        role: "Reviewer",
        agent: a3!,
        task: g ? `Verify integration & run checks for: ${g}` : "Verify integration across backend and frontend.",
        filesText: "",
        afterWorkerId: w1,
      },
    ];
  }
  if (preset === "parallel-audit") {
    return [
      {
        id: w1,
        role: "Architecture Audit",
        agent: a1!,
        task: g || "Audit structure, correctness, and risks.",
        filesText: "",
        afterWorkerId: null,
      },
      {
        id: w2,
        role: "UX & Edge-Case Audit",
        agent: a2!,
        task: g || "Audit UX clarity, edge cases, and missing tests.",
        filesText: "",
        afterWorkerId: null,
      },
    ];
  }
  if (preset === "fan-out-synth") {
    return buildClonedWorkers({
      count: 4,
      rolePrefix: "Shard",
      task: g || "Analyze your assigned shard and return concise findings.",
      agentStrategy: "round-robin",
      available,
      addSynthesizer: true,
      synthAgent: a1,
    });
  }
  return [
    {
      id: w1,
      role: "Worker 1",
      agent: a1!,
      task: g,
      filesText: "",
      afterWorkerId: null,
    },
  ];
}

export function buildShardedWorkers(opts: {
  targets: string[];
  template: string;
  rolePrefix: string;
  agentStrategy: "round-robin" | QuickCommandTarget;
  available: QuickCommandTarget[];
  addSynthesizer: boolean;
  synthAgent?: QuickCommandTarget;
}): SwarmWorkerDraft[] {
  const cleanTargets = opts.targets.map((t) => t.trim()).filter(Boolean).slice(0, 100);
  if (cleanTargets.length === 0) return [];
  const agents =
    opts.agentStrategy === "round-robin"
      ? pickAgents(opts.available, cleanTargets.length)
      : cleanTargets.map(() => opts.agentStrategy as QuickCommandTarget);
  const stamp = Date.now().toString(36);
  const workers: SwarmWorkerDraft[] = cleanTargets.map((target, i) => {
    const id = `shard-${stamp}-${i + 1}`;
    const label = target.split(/[\\/]/).filter(Boolean).pop() || target;
    const taskBody = opts.template.trim()
      ? opts.template.replace(/\{\{target\}\}/g, target)
      : `Work on: ${target}`;
    return {
      id,
      role: `${opts.rolePrefix.trim() || "Shard"} ${label}`.slice(0, 40),
      agent: agents[i]!,
      task: taskBody,
      filesText: target,
      afterWorkerId: null,
    };
  });
  if (opts.addSynthesizer && workers.length > 0) {
    const synthId = `synth-${stamp}`;
    const deps = workers.map((w) => w.id);
    workers.push({
      id: synthId,
      role: "Synthesizer",
      agent: opts.synthAgent ?? agents[0]!,
      task: `Synthesize outputs from all ${workers.length} upstream workers into one cohesive summary and action plan.`,
      filesText: "",
      afterWorkerId: deps[0] ?? null,
      afterWorkerIds: deps,
    });
  }
  return workers;
}

export function buildClonedWorkers(opts: {
  count: number;
  rolePrefix: string;
  task: string;
  agentStrategy: "round-robin" | QuickCommandTarget;
  available: QuickCommandTarget[];
  addSynthesizer: boolean;
  synthAgent?: QuickCommandTarget;
}): SwarmWorkerDraft[] {
  const count = Math.max(1, Math.min(100, Math.floor(opts.count) || 1));
  const agents =
    opts.agentStrategy === "round-robin"
      ? pickAgents(opts.available, count)
      : Array.from({ length: count }, () => opts.agentStrategy as QuickCommandTarget);
  const stamp = Date.now().toString(36);
  const prefix = opts.rolePrefix.trim() || "Worker";
  const workers: SwarmWorkerDraft[] = Array.from({ length: count }, (_, i) => ({
    id: `clone-${stamp}-${i + 1}`,
    role: `${prefix} ${i + 1}`,
    agent: agents[i]!,
    task: opts.task.trim(),
    filesText: "",
    afterWorkerId: null,
  }));
  if (opts.addSynthesizer && workers.length > 0) {
    const synthId = `synth-${stamp}`;
    const deps = workers.map((w) => w.id);
    workers.push({
      id: synthId,
      role: "Synthesizer",
      agent: opts.synthAgent ?? agents[0]!,
      task: `Combine and deduplicate outputs from all ${workers.length} upstream workers into one prioritized result.`,
      filesText: "",
      afterWorkerId: deps[0] ?? null,
      afterWorkerIds: deps,
    });
  }
  return workers;
}

export function buildWorkerPrompt(
  mission: SwarmMission,
  worker: SwarmWorker,
  priorOutput?: string,
  notesSummary?: string,
): string {
  const siblings = mission.workers
    .filter((w) => w.id !== worker.id)
    .map(
      (w) =>
        `- ${w.role} (${w.agent})${w.files.length > 0 ? ` [scope: ${w.files.join(", ")}]` : ""}`,
    )
    .join("\n");

  const lines: string[] = [
    `# Swarm Mission: ${mission.title}`,
    `Shared goal: ${mission.goal}`,
    `Your role: ${worker.role} (${worker.agent})`,
    `Your task: ${worker.task}`,
  ];
  if (worker.files.length > 0) {
    lines.push(`File scope: ${worker.files.join(", ")}`);
  }
  if (siblings) {
    lines.push("", "Other swarm workers:", siblings);
  }
  if (priorOutput?.trim()) {
    lines.push("", "Prior worker output (context):", priorOutput.trim().slice(0, 3000));
  }
  if (notesSummary?.trim()) {
    lines.push("", "Shared notes:", notesSummary.trim().slice(0, 600));
  }
  if (mission.verifyCmd.trim()) {
    lines.push("", `Verification command: \`${mission.verifyCmd.trim()}\``);
  }
  lines.push("", "Coordinate via formadeck-mcp (`claim_files` / `post_note`) if connected.");
  return lines.join("\n");
}
