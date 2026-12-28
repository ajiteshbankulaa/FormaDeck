import type { QuickCommandTarget } from "../../lib/daemon";

export type WorkerStatus = "queued" | "running" | "question" | "complete" | "failed" | "stopped";

export interface SwarmWorker {
  id: string;
  role: string;
  agent: QuickCommandTarget;
  task: string;
  files: string[];
  afterWorkerId: string | null;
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
  createdAtMs: number;
  workers: SwarmWorker[];
}

export type MissionPresetId = "build-review" | "fullstack-split" | "parallel-audit" | "custom";

export interface SwarmWorkerDraft {
  id: string;
  role: string;
  agent: QuickCommandTarget;
  task: string;
  filesText: string;
  afterWorkerId: string | null;
}

export interface SwarmMissionDraft {
  goal: string;
  isolateWorktrees: boolean;
  verifyCmd: string;
  workers: SwarmWorkerDraft[];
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
    lines.push("", "Prior worker output (context):", priorOutput.trim().slice(0, 1200));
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
