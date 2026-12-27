import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  MODEL_OPTIONS,
  saveAttachment,
  streamChat,
  type ChatAttachment,
  type ThinkingLevel,
} from "../lib/chat";
import { defaultPolicy, notify, outcome, stopManaged, type Policy } from "../lib/control";
import {
  answerSwarmQuestion,
  commitGitAll,
  createAntigravityConversation,
  createGitWorktree,
  discoverAgents,
  discoverModels,
  dismissSwarmQuestion,
  EMPTY_SWARM_SNAPSHOT,
  exportSwarmAudit,
  fetchDaemonSnapshot,
  fetchDeploymentsStatus,
  fetchGitDetails,
  fetchGitFileDiff,
  fetchLiveActivity,
  fetchProjects,
  fetchSessionTranscript,
  fetchSwarmSnapshot,
  focusAppWindow,
  isTauriRuntime,
  killProcessNative,
  launchInteractiveAgent,
  openExternalUrlNative,
  openLocalUrlNative,
  openPopoutWindow,
  postSwarmNote,
  readSessionFile,
  releaseSwarmLock,
  removeGitWorktree,
  resolveEscalationViaDaemon,
  runDockerAction,
  runQuickCommand,
  scanAllSessions,
  setPopoutAlwaysOnTop,
  setSwarmMode,
  updateRailConfig,
  verifySwarmTask,
  type AgentAdapterInfo,
  type CustomSessionSource,
  type DeploymentsSnapshot,
  type DiscoveredModels,
  type GitDetailsSnapshot,
  type LiveActivitySnapshot,
  type ProjectInfo,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
  type SwarmSnapshot,
  type SyncedAgentSession,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type { EdgeRailConfig, RailPreferences, RailTabId } from "../lib/types";
import { Connections, useTools } from "./Connections";
import type { Handoff } from "./Handoff";
import { Icon } from "./icons";
import { AttentionQueue, type AttentionItem } from "./rail/AttentionQueue";
import { ChatDetailView } from "./rail/ChatDetailView";
import { FolderTreeView } from "./rail/FolderTreeView";
import { RuntimePanel } from "./rail/RuntimePanel";
import { SettingsPanel } from "./rail/SettingsPanel";
import { SwarmPanel } from "./rail/SwarmPanel";
import {
  CHAT_STORAGE_KEY,
  DEFAULT_THREAD,
  folderName,
  loadChatThreads,
  loadCustomSources,
  loadDismissedExternal,
  mapPendingList,
  saveChatThreads,
  saveCustomSources,
  saveDismissedExternal,
  shortClock,
  type ChatMessage,
  type ChatThread,
  type LiveQuestion,
  type RailThemeClasses,
} from "./rail/types";
import { Review } from "./Review";

export { mapPendingList };

const TARGET_OPTIONS: QuickCommandTarget[] = [
  "codex",
  "claude",
  "gemini",
  "opencode",
  "copilot",
  "cursor-agent",
  "shell",
];

export interface AttentionCounts {
  waiting: number;
  approvals: number;
  questions: number;
  handoffs: number;
  running: number;
  failed: number;
}

export interface CommandRailProps {
  mode: "rail" | "popout";
  prefs: RailPreferences;
  onPrefsChange: (next: RailPreferences) => void;
  onAttention?: (counts: AttentionCounts) => void;
  initialTab?: RailTabId;
  hidden?: boolean;
  pinned?: boolean;
  onTogglePin?: () => void;
  onClose?: () => void;
  className?: string;
}

export function CommandRail({
  mode,
  prefs,
  onPrefsChange,
  onAttention,
  initialTab = "tasks",
  hidden = false,
  pinned = false,
  onTogglePin,
  onClose,
  className,
}: CommandRailProps) {
  const { config, showChatbox } = prefs;

  const [view, setView] = useState<"folders" | "swarm" | "chat">(() =>
    initialTab === "chats" ? "chat" : "folders",
  );
  const [swarm, setSwarm] = useState<SwarmSnapshot>(EMPTY_SWARM_SNAPSHOT);
  const [adapters, setAdapters] = useState<AgentAdapterInfo[]>([]);
  const [discoveredModels, setDiscoveredModels] = useState<DiscoveredModels>({
    modelsByAgent: {},
    defaultsByAgent: {},
  });
  const [customModelOpen, setCustomModelOpen] = useState(false);
  const [customModelDraft, setCustomModelDraft] = useState("");
  const [expandedFolders, setExpandedFolders] = useState<Record<string, boolean>>({});
  const [settingsOpen, setSettingsOpen] = useState(false);

  useEffect(() => {
    void discoverAgents().then(setAdapters);
    void discoverModels().then(setDiscoveredModels);
  }, [settingsOpen]);

  const targetOptions = useMemo<QuickCommandTarget[]>(() => {
    const base = new Set<string>([
      "codex",
      "gemini",
      "claude",
      "opencode",
      "copilot",
      "cursor-agent",
      "antigravity",
    ]);
    for (const a of adapters) {
      if (a.installed || a.id.startsWith("custom-")) base.add(a.id);
    }
    base.add("shell");
    return [...base] as QuickCommandTarget[];
  }, [adapters]);
  const [panel, setPanel] = useState<"tools" | "review" | "runtime" | null>(() =>
    initialTab === "deploy" ? "runtime" : null,
  );
  const [popoutOnTop, setPopoutOnTop] = useState(true);
  const [toast, setToast] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  // Live data & universal synced sessions
  const [projects, setProjects] = useState<ProjectInfo[]>([]);
  const [activeRepoRoot, setActiveRepoRoot] = useState<string | null>(
    () => loadChatThreads().find((t) => t.id === localStorage.getItem("fd.thread"))?.cwd ?? null,
  );
  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);
  const [syncedSessions, setSyncedSessions] = useState<SyncedAgentSession[]>([]);
  const [customSources, setCustomSources] = useState<CustomSessionSource[]>(loadCustomSources);
  const [dismissedExternal, setDismissedExternal] = useState<Record<string, number>>(loadDismissedExternal);
  const [questions, setQuestions] = useState<LiveQuestion[]>([]);

  // Per-chat / per-item isolated drafts (Option C safety guarantee)
  const [draftsByKey, setDraftsByKey] = useState<Record<string, string>>({});
  const setDraft = useCallback((key: string, value: string) => {
    setDraftsByKey((prev) => (prev[key] === value ? prev : { ...prev, [key]: value }));
  }, []);

  // Option C focus-lock ordering refs
  const queueFirstSeenRef = useRef<Map<string, number>>(new Map());
  const queueSeqRef = useRef(0);
  const [focusedQueueKey, setFocusedQueueKey] = useState<string | null>(null);

  // Workspace / Git
  const [gitDetails, setGitDetails] = useState<GitDetailsSnapshot | null>(null);
  const [selectedDiffFile, setSelectedDiffFile] = useState<string | null>(null);
  const [fileDiffText, setFileDiffText] = useState<string>("");
  const [diffLoading, setDiffLoading] = useState(false);
  const [showWtForm, setShowWtForm] = useState(false);
  const [newWtBranch, setNewWtBranch] = useState("");
  const [commitMsg, setCommitMsg] = useState("");
  const [deployments, setDeployments] = useState<DeploymentsSnapshot | null>(null);

  // Chats & transcripts
  const [selectedSessionKey, setSelectedSessionKey] = useState<string | null>(null);
  const [selectedSession, setSelectedSession] = useState<SyncedAgentSession | null>(null);
  const [transcript, setTranscript] = useState<SessionTranscriptEntry[]>([]);
  const [transcriptLoading, setTranscriptLoading] = useState(false);
  const persisted = useRef(new Map<string, ChatThread>());
  const [threads, setThreads] = useState<ChatThread[]>(() => loadChatThreads());
  const [activeThreadId, setActiveThreadId] = useState<string>(
    () => localStorage.getItem("fd.thread") ?? threads[0]?.id ?? "",
  );
  const [chatSettings, setChatSettings] = useState(false);
  const [largeText, setLargeText] = useState(() => localStorage.getItem("fd.largeChat") === "true");
  const [enterSend, setEnterSend] = useState(() => localStorage.getItem("fd.enterSend") !== "false");
  const [chatTarget, setChatTarget] = useState<QuickCommandTarget>("codex");
  const [chatModel, setChatModel] = useState<string>(() => localStorage.getItem("fd.model") || "auto");
  const [thinkingLevel, setThinkingLevel] = useState<ThinkingLevel>(() => {
    const saved = localStorage.getItem("fd.thinking");
    return saved === "low" || saved === "medium" || saved === "high" || saved === "xhigh"
      ? saved
      : "auto";
  });
  const [attachmentsByKey, setAttachmentsByKey] = useState<Record<string, ChatAttachment[]>>({});
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [confirmStop, setConfirmStop] = useState(false);
  const [notifications, setNotifications] = useState(() => localStorage.getItem("fd.notify") !== "off");
  const [sound, setSound] = useState(() => localStorage.getItem("fd.sound") !== "off");
  const [shortcut, setShortcut] = useState(() => localStorage.getItem("fd.shortcut") === "on");

  // Task launcher & handoffs
  const [showSpawn, setShowSpawn] = useState(false);
  const [spawnTarget, setSpawnTarget] = useState<QuickCommandTarget>("codex");
  const [spawnBranch, setSpawnBranch] = useState("");
  const [spawnPrompt, setSpawnPrompt] = useState("");
  const [dependency, setDependency] = useState("");
  const [policy, setPolicy] = useState<Policy>(defaultPolicy);
  const [fleet, setFleet] = useState<QuickCommandTarget[]>([]);
  const [fleetMode, setFleetMode] = useState(false);
  const [queue, setQueue] = useState<Record<string, Handoff>>(() => {
    try {
      return JSON.parse(localStorage.getItem("fd.queue") || "{}") ?? {};
    } catch {
      return {};
    }
  });

  const composer = useRef<HTMLTextAreaElement>(null);
  const chatEndRef = useRef<HTMLDivElement | null>(null);
  const repoVersion = useRef(0);
  const diffVersion = useRef(0);
  const activeRoot = useRef(activeRepoRoot);
  activeRoot.current = activeRepoRoot;

  const tools = useTools(!hidden || chatSettings);
  const { agents: installed, scan } = tools;

  const managed = useMemo(
    () => threads.filter((t) => t.state === "running" && t.target !== "shell"),
    [threads],
  );
  const waiting = useMemo(
    () => threads.filter((t) => t.state === "question" && !t.seen),
    [threads],
  );
  const failures = useMemo(
    () => threads.filter((t) => t.state === "failure" && !t.seen),
    [threads],
  );
  const externalQuestions = useMemo(
    () =>
      syncedSessions.filter((s) => {
        if (!s.needsReply) return false;
        const key = `${s.source}:${s.sessionId}`;
        return (dismissedExternal[key] ?? 0) < s.updatedAtMs;
      }),
    [syncedSessions, dismissedExternal],
  );
  const readyHandoffs = useMemo(
    () =>
      Object.entries(queue).flatMap(([queueKey, item]) => {
        if (item.paused) return [];
        const parent = threads.find((t) => t.id === item.parent && t.state === "complete");
        return parent ? [{ queueKey, item, parent }] : [];
      }),
    [queue, threads],
  );
  const pendingSwarmQuestions = useMemo(
    () => swarm.questions.filter((q) => q.status === "pending"),
    [swarm.questions],
  );
  const readyCount = readyHandoffs.length;

  // Build Option C focus-locked Attention Queue ordered strictly by firstSeen ascending.
  const attentionItems = useMemo<AttentionItem[]>(() => {
    const raw: AttentionItem[] = [];
    for (const q of questions) {
      raw.push({
        kind: "approval",
        key: q.key,
        request: q,
        projectName: "Permission",
        chatTitle: q.detail,
        agent: q.agent,
      });
    }
    for (const sq of pendingSwarmQuestions) {
      raw.push({
        kind: "swarm-question",
        key: `swarm:${sq.id}`,
        question: sq,
        projectName: sq.projectPath ? folderName(sq.projectPath) : "Workspace",
        chatTitle: "formadeck-mcp",
        agent: sq.agent,
      });
    }
    for (const t of failures) {
      raw.push({
        kind: "failure",
        key: `thread:${t.id}`,
        thread: t,
        projectName: t.cwd ? folderName(t.cwd) : "Workspace",
        chatTitle: t.title,
        agent: t.target,
      });
    }
    for (const t of waiting) {
      raw.push({
        kind: "managed-question",
        key: `thread:${t.id}`,
        thread: t,
        projectName: t.cwd ? folderName(t.cwd) : "Workspace",
        chatTitle: t.title,
        agent: t.target,
      });
    }
    for (const s of externalQuestions) {
      raw.push({
        kind: "external-question",
        key: `ext:${s.source}:${s.sessionId}`,
        session: s,
        projectName: s.projectName || s.source,
        chatTitle: s.shortId,
        agent: s.source,
      });
    }
    for (const { queueKey, item, parent } of readyHandoffs) {
      raw.push({
        kind: "handoff",
        key: `handoff:${queueKey}`,
        queueKey,
        item,
        parent,
        projectName: parent.cwd ? folderName(parent.cwd) : "Workspace",
        chatTitle: parent.title,
        agent: item.target,
      });
    }

    const seen = queueFirstSeenRef.current;
    const liveKeys = new Set(raw.map((r) => r.key));
    for (const k of [...seen.keys()]) {
      if (!liveKeys.has(k)) seen.delete(k);
    }
    for (const r of raw) {
      if (!seen.has(r.key)) {
        seen.set(r.key, ++queueSeqRef.current);
      }
    }
    return raw.sort((a, b) => (seen.get(a.key) ?? 0) - (seen.get(b.key) ?? 0));
  }, [questions, pendingSwarmQuestions, failures, waiting, externalQuestions, readyHandoffs]);

  // Keep focus locked to the user's current item even when new items append.
  useEffect(() => {
    if (attentionItems.length === 0) {
      if (focusedQueueKey !== null) setFocusedQueueKey(null);
      return;
    }
    if (!focusedQueueKey || !attentionItems.some((item) => item.key === focusedQueueKey)) {
      setFocusedQueueKey(attentionItems[0]!.key);
    }
  }, [attentionItems, focusedQueueKey]);

  const attentionCount = attentionItems.length;
  const chatSending =
    view === "chat" &&
    !selectedSessionKey &&
    threads.some((t) => t.id === activeThreadId && t.state === "running");

  const previousReady = useRef(readyCount);
  const seenExternal = useRef<Map<string, { status: string; updatedAtMs: number; needsReply: boolean }> | null>(null);

  useEffect(() => {
    if (mode === "rail" && readyCount > previousReady.current) notify("handoff");
    previousReady.current = readyCount;
  }, [mode, readyCount]);

  const observed = useMemo(
    () =>
      syncedSessions.filter(
        (s) => s.status === "active" && !threads.some((t) => t.session === s.sessionId),
      ),
    [syncedSessions, threads],
  );

  useEffect(() => {
    const approvals = questions.length;
    const questionCount = waiting.length + externalQuestions.length + pendingSwarmQuestions.length;
    const handoffs = readyCount;
    onAttention?.({
      waiting: approvals + questionCount + handoffs,
      approvals,
      questions: questionCount,
      handoffs,
      running: managed.length + observed.length,
      failed: failures.length,
    });
  }, [
    waiting.length,
    readyCount,
    questions.length,
    pendingSwarmQuestions.length,
    externalQuestions.length,
    managed.length,
    observed.length,
    failures.length,
    onAttention,
  ]);

  useEffect(() => {
    if (initialTab === "deploy") setPanel("runtime");
    else if (initialTab === "chats") setView("chat");
    else if (initialTab === "projects" || initialTab === "tasks") setView("folders");
  }, [initialTab]);

  useEffect(() => {
    if (chatSettings) void scan();
  }, [chatSettings, scan]);

  // Persist threads safely
  useEffect(() => {
    const changes = threads.filter((t) => persisted.current.get(t.id) !== t);
    if (!changes.length) return;
    const stored = localStorage.getItem(CHAT_STORAGE_KEY) ? loadChatThreads() : [];
    const merged = new Map(stored.map((t) => [t.id, t]));
    for (const t of changes) {
      if ((merged.get(t.id)?.updated ?? 0) <= (t.updated ?? 0)) merged.set(t.id, t);
    }
    const sorted = [...merged.values()].sort((a, b) => (b.updated ?? 0) - (a.updated ?? 0));
    if (
      JSON.stringify(sorted) !== localStorage.getItem(CHAT_STORAGE_KEY) &&
      !saveChatThreads(sorted)
    ) {
      setToast("Storage full. Chats may not persist.");
    }
    persisted.current = new Map(threads.map((t) => [t.id, t]));
  }, [threads]);

  // Sync threads & queue across rail and popout window
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === CHAT_STORAGE_KEY) {
        const incoming = loadChatThreads();
        setThreads((current) => {
          const combined = new Map(current.map((t) => [t.id, t]));
          for (const t of incoming) {
            const local = combined.get(t.id);
            if (!local || (t.updated ?? 0) > (local.updated ?? 0)) combined.set(t.id, t);
          }
          return [...combined.values()];
        });
      }
      if (event.key === "fd.queue") {
        setQueue(JSON.parse(event.newValue || "{}"));
      }
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);

  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? threads[0],
    [threads, activeThreadId],
  );

  useEffect(() => {
    if (activeThreadId) localStorage.setItem("fd.thread", activeThreadId);
    const saved = threads.find((t) => t.id === activeThreadId);
    if (saved && saved.target !== "shell") setChatTarget(saved.target);
  }, [activeThreadId]);

  useEffect(() => {
    if (view === "chat" && !selectedSessionKey) {
      chatEndRef.current?.scrollIntoView?.({ behavior: "smooth" });
    }
  }, [view, activeThread?.messages, selectedSessionKey]);

  const changeShortcut = async (enabled: boolean) => {
    try {
      await invoke("rail_shortcut", { enabled });
      setShortcut(enabled);
      localStorage.setItem("fd.shortcut", enabled ? "on" : "off");
    } catch {
      if (enabled) setShortcut(false);
      setToast("Shortcut unavailable. Check for conflicts in other apps.");
    }
  };

  useEffect(() => {
    if (mode !== "rail") return;
    if (shortcut && isTauriRuntime()) void changeShortcut(true);
    const summon = () => {
      setPanel(null);
      setSettingsOpen(false);
      setChatSettings(false);
      setShowSpawn(false);
      window.requestAnimationFrame(() => composer.current?.focus());
    };
    window.addEventListener("fd:summon", summon);
    return () => window.removeEventListener("fd:summon", summon);
  }, [mode]);

  const flash = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 2400);
  }, []);

  const refreshLive = useCallback(async () => {
    const live = await fetchLiveActivity();
    if (live) {
      setActivity(live);
      setActiveRepoRoot((cur) => cur ?? live.git?.root ?? null);
    }
  }, []);

  const refreshProjects = useCallback(async () => {
    const list = await fetchProjects();
    setProjects(list);
    if (list.length > 0) {
      setActiveRepoRoot((cur) => cur ?? list[0]!.path);
    }
  }, []);

  const refreshGit = useCallback(
    async (repoRoot?: string | null) => {
      const version = ++repoVersion.current;
      const root = repoRoot ?? activeRepoRoot;
      const res = await fetchGitDetails(root);
      if (version === repoVersion.current && root === activeRoot.current) {
        setGitDetails(res.ok ? res.data : null);
      }
    },
    [activeRepoRoot],
  );

  const refreshDeployments = useCallback(
    async (repoRoot?: string | null) => {
      const snap = await fetchDeploymentsStatus(repoRoot ?? activeRepoRoot);
      if (snap) setDeployments(snap);
    },
    [activeRepoRoot],
  );

  // Poll universal external sessions even while collapsed so external questions & completions notify.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let timer: number;
    const poll = async () => {
      const list = await scanAllSessions(customSources);
      if (disposed) return;
      if (seenExternal.current !== null && mode === "rail") {
        for (const s of list) {
          const key = `${s.source}:${s.sessionId}`;
          const prev = seenExternal.current.get(key);
          if (s.needsReply && (!prev || !prev.needsReply || s.updatedAtMs > prev.updatedAtMs)) {
            notify("question");
          } else if (prev && prev.status === "active" && s.status === "idle") {
            notify("complete");
          }
        }
      }
      seenExternal.current = new Map(
        list.map((s) => [
          `${s.source}:${s.sessionId}`,
          { status: s.status, updatedAtMs: s.updatedAtMs, needsReply: s.needsReply },
        ]),
      );
      setSyncedSessions(list);
      if (!disposed) timer = window.setTimeout(poll, 8000);
    };
    void poll();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [customSources, mode]);

  const refreshSwarm = useCallback(async () => {
    const snap = await fetchSwarmSnapshot();
    setSwarm(snap);
  }, []);

  // Poll formadeck-mcp Swarm hub so agent locks, blackboard notes, and ask_human stay live.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let timer: number;
    const poll = async () => {
      await refreshSwarm();
      if (!disposed) timer = window.setTimeout(poll, 4000);
    };
    void poll();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [refreshSwarm]);

  // Poll approval brokers independently.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let timer: number;
    let known = new Set<string>();
    const poll = async () => {
      try {
        const [embedded, snap] = await Promise.all([
          invoke<unknown[]>("pending_requests"),
          fetchDaemonSnapshot(),
        ]);
        if (disposed) return;
        const requests = new Map<string, LiveQuestion>();
        for (const q of [
          ...mapPendingList(snap.pending, "daemon"),
          ...mapPendingList(embedded, "embedded"),
        ]) {
          requests.set(q.key, q);
        }
        if (mode === "rail" && [...requests.keys()].some((id) => !known.has(id))) {
          notify("approval");
        }
        known = new Set(requests.keys());
        setQuestions([...requests.values()]);
      } catch {
        if (!disposed) setToast("Approval feed unavailable");
      } finally {
        if (!disposed) timer = window.setTimeout(poll, 3500);
      }
    };
    void poll();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [mode]);

  // Reconcile any managed runs interrupted by restart.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const previous = threads.filter((t) => t.state === "running").map((t) => t.id);
    if (!previous.length) return;
    void invoke<string[]>("active_runs")
      .then((ids) => {
        setThreads((prev) =>
          prev.map((t) =>
            t.state === "running" && previous.includes(t.id) && !ids.includes(t.id)
              ? { ...t, state: "stopped", detail: "Interrupted", updated: Date.now() }
              : t,
          ),
        );
      })
      .catch(() => setToast("Unable to verify active runs"));
  }, []);

  useEffect(() => {
    if (hidden) return;
    let disposed = false;
    let timer: number;
    const poll = async () => {
      await refreshLive();
      if (!disposed) timer = window.setTimeout(poll, 10000);
    };
    void poll();
    void refreshProjects();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [hidden, refreshLive, refreshProjects]);

  useEffect(() => {
    if (hidden) return;
    if (panel === "runtime") void refreshDeployments(activeRepoRoot);
  }, [hidden, panel, activeRepoRoot, refreshDeployments]);

  useEffect(() => {
    diffVersion.current++;
    setSelectedDiffFile(null);
    setGitDetails(null);
    setPanel((current) => (current === "review" ? null : current));
  }, [activeRepoRoot]);

  useEffect(() => {
    if (!hidden) void refreshGit(activeRepoRoot);
  }, [hidden, activeRepoRoot, refreshGit, managed.length]);

  const isLight = config.theme === "paper";
  const isGlass = config.theme === "glass";
  const shellCls = isLight
    ? "bg-[#f6f4ef]/97 text-[#1e211d] border-[#dad4c8]"
    : isGlass
      ? "bg-[#0d1220]/84 text-[#e9effa] border-white/15 backdrop-blur-2xl"
      : "bg-[#0c0f15]/97 text-[#e6edf3] border-white/[0.08]";
  const theme: RailThemeClasses = {
    borderCls: isLight ? "border-[#e0dbd0]" : "border-white/[0.065]",
    divideCls: isLight ? "divide-[#e0dbd0]" : "divide-white/[0.065]",
    mutedCls: isLight ? "text-[#656b61]" : "text-[#7d889c]",
    subtleBg: isLight ? "bg-black/[0.035]" : "bg-white/[0.03]",
    hoverBg: isLight ? "hover:bg-black/[0.05]" : "hover:bg-white/[0.05]",
    accentText: isLight ? "text-[#4e7c59]" : isGlass ? "text-[#7dd3fc]" : "text-[#8ea0ff]",
    accentLine: isLight ? "bg-[#4e7c59]" : isGlass ? "bg-[#7dd3fc]" : "bg-[#7c8cff]",
  };

  const patchConfig = (patch: Partial<EdgeRailConfig>) => {
    const nextConfig: EdgeRailConfig = { ...config, ...patch };
    onPrefsChange({ ...prefs, config: nextConfig });
    void updateRailConfig(nextConfig);
  };

  const changeQueue = (id: string, item: Handoff | null) => {
    const next = { ...queue };
    if (item) next[id] = item;
    else delete next[id];
    localStorage.setItem("fd.queue", JSON.stringify(next));
    setQueue(next);
  };

  const handleOpenSession = async (session: SyncedAgentSession) => {
    const key = `${session.source}:${session.sessionId}`;
    setSelectedSessionKey(key);
    setSelectedSession(session);
    if (session.projectPath) setActiveRepoRoot(session.projectPath);
    setView("chat");
    setPanel(null);
    setSettingsOpen(false);
    setTranscriptLoading(true);
    setTranscript([]);
    const customRoots = customSources.map((s) => s.folderPath);
    const res = session.transcriptPath
      ? await readSessionFile(session.transcriptPath, customRoots)
      : await fetchSessionTranscript(session.source, session.sessionId);
    setTranscriptLoading(false);
    setTranscript(res.ok ? res.entries : [{ role: "info", text: res.error, time: shortClock() }]);
  };

  const handleNewThread = (target: QuickCommandTarget = chatTarget, cwd: string | null = activeRepoRoot) => {
    const id = crypto.randomUUID();
    const thread: ChatThread = {
      id,
      title: `Chat ${threads.length + 1}`,
      target,
      cwd: cwd ?? undefined,
      messages: [],
    };
    setThreads((prev) => [thread, ...prev]);
    setActiveThreadId(id);
    if (cwd) setActiveRepoRoot(cwd);
    setSelectedSessionKey(null);
    setSelectedSession(null);
    setView("chat");
    setPanel(null);
    setSettingsOpen(false);
    window.requestAnimationFrame(() => composer.current?.focus());
  };

  const selectChatTarget = useCallback(
    (next: QuickCommandTarget) => {
      setChatTarget(next);
      setChatModel("auto");
      localStorage.setItem("fd.model", "auto");
      if (view === "chat" && activeThread && activeThread.messages.length === 0) {
        setThreads((prev) =>
          prev.map((t) => (t.id === activeThread.id ? { ...t, target: next } : t)),
        );
      }
    },
    [view, activeThread],
  );

  const addImageFiles = useCallback(
    (key: string, files: FileList | File[]) => {
      const list = Array.from(files).filter((f) => f.type.startsWith("image/") || /\.(png|jpe?g|webp|gif)$/i.test(f.name));
      for (const file of list.slice(0, 4)) {
        const reader = new FileReader();
        reader.onload = () => {
          const dataUrl = typeof reader.result === "string" ? reader.result : "";
          const idx = dataUrl.indexOf(",");
          if (idx === -1) return;
          const att: ChatAttachment = {
            id: crypto.randomUUID(),
            name: file.name || "image.png",
            dataBase64: dataUrl.slice(idx + 1),
            previewUrl: dataUrl,
          };
          setAttachmentsByKey((prev) => ({
            ...prev,
            [key]: [...(prev[key] ?? []), att].slice(0, 6),
          }));
        };
        reader.readAsDataURL(file);
      }
    },
    [],
  );

  const dispatchMessage = async (
    rawText: string,
    target: QuickCommandTarget,
    cwd?: string,
    source = activeThread,
    fresh = false,
    access = defaultPolicy,
    openChat = true,
    attachments: ChatAttachment[] = [],
  ) => {
    const text = rawText.trim();
    if (!text && attachments.length === 0) return;
    const root = cwd ?? activeRepoRoot ?? undefined;
    if (!fresh && source?.state === "running") return;
    const reuse =
      !fresh &&
      source &&
      (!source.messages.length ||
        (source.target === target && source.cwd === root && (source.session || target === "shell")));
    const thread = reuse && source ? source : DEFAULT_THREAD();
    const effective = thread.policy ?? access;
    const id = thread.id;
    const start = Date.now();
    const user: ChatMessage = {
      id: `u-${start}`,
      role: "user",
      text: text || `[${attachments.length} image(s)]`,
      target,
      ...(attachments.length > 0 && {
        images: attachments.map((a) => ({ name: a.name, previewUrl: a.previewUrl })),
      }),
      timestamp: shortClock(),
    };
    const reply: ChatMessage = { id: `a-${start}`, role: "assistant", text: "", target, timestamp: shortClock() };
    const next: ChatThread = {
      ...thread,
      state: "running",
      updated: start,
      seen: false,
      policy: effective,
      detail: "Starting…",
      cwd: root,
      target,
      title: thread.messages.length ? thread.title : (text || attachments[0]?.name || "Image chat").slice(0, 56),
      messages: [...thread.messages, user, reply],
    };
    setThreads((prev) => [next, ...prev.filter((t) => t.id !== id)]);
    setActiveThreadId(id);
    setSelectedSessionKey(null);
    setSelectedSession(null);
    setChatSettings(false);
    if (openChat && (!fresh || !fleetMode)) setView("chat");
    let finalState: ChatThread["state"] = "failure";
    let sessionId = thread.session;
    const update = (patch: Partial<ChatMessage>, session?: string, detail?: string) =>
      setThreads((prev) =>
        prev.map((t) =>
          t.id !== id
            ? t
            : {
                ...t,
                updated: Date.now(),
                detail: detail || t.detail,
                session: session || t.session,
                messages: t.messages.map((m) => (m.id === reply.id ? { ...m, ...patch } : m)),
              },
        ),
      );
    let output = "";
    try {
      if (target === "shell") {
        const res = await runQuickCommand(text, target, root);
        if (!res.ok) throw new Error(res.error);
        finalState = res.result.ok ? "complete" : "failure";
        update({ text: res.result.stdout || res.result.stderr || "(no output)", ok: res.result.ok });
      } else if (target === "antigravity") {
        const res = await createAntigravityConversation(
          root,
          text.slice(0, 56),
          chatModel !== "auto" ? chatModel : undefined,
          thinkingLevel !== "auto" ? thinkingLevel : undefined,
          text || "Analyze the attached image(s).",
        );
        if (!res.ok) throw new Error(res.error);
        const conv = res.data.conversation as Record<string, unknown> | undefined;
        const convId = typeof conv?.id === "string" ? conv.id : undefined;
        const launchedCli = res.data.launchedCli === true;
        finalState = "complete";
        update(
          {
            text: launchedCli
              ? String(res.data.message || "Launched Antigravity CLI (agy) in terminal.")
              : convId
                ? `Created Antigravity conversation (${convId.slice(0, 8)}) — running in Antigravity Projects.`
                : "Created conversation in Antigravity.",
            ok: true,
          },
          convId,
        );
      } else if (adapters.some((a) => a.id === target && a.mode === "interactive")) {
        if (text) {
          try {
            await navigator.clipboard?.writeText(text);
          } catch {
            // clipboard optional
          }
        }
        const res = await launchInteractiveAgent(target, root, thread.session);
        if (!res.ok) throw new Error(res.error);
        finalState = "complete";
        update({
          text: `${res.message}${text ? " — prompt copied to clipboard." : ""}`,
          ok: true,
        });
      } else {
        const savedImages: string[] = [];
        for (const att of attachments) {
          const saved = await saveAttachment(att.name, att.dataBase64);
          if (saved) savedImages.push(saved);
        }
        const streamOpts = {
          id,
          ...effective,
          ...(chatModel !== "auto" && { model: chatModel }),
          ...(thinkingLevel !== "auto" && { thinking: thinkingLevel }),
          ...(savedImages.length > 0 && { images: savedImages }),
        };
        await streamChat(
          target,
          text || "Analyze the attached image(s).",
          root,
          thread.session,
          (event) => {
            if (event.session) sessionId = event.session;
            if (event.delta) output += event.delta;
            update(
              {
                text: output,
                ...(event.tokens != null && { tokens: event.tokens }),
                ...(event.cost != null && { cost: event.cost }),
              },
              event.session,
              event.status,
            );
          },
          streamOpts,
        );
        finalState = outcome(true, output, Boolean(sessionId));
        update({ ok: true });
      }
    } catch (e) {
      if (String(e).startsWith("Stopped")) finalState = "stopped";
      update({ text: output + (output ? "\n" : "") + String(e), ok: false });
    } finally {
      update({ durationMs: Date.now() - start });
      setThreads((prev) =>
        prev.map((t) => (t.id === id ? { ...t, state: finalState, updated: Date.now() } : t)),
      );
      if (finalState !== "stopped" && target !== "shell") notify(finalState);
    }
  };

  const makeThreadFromExternal = (session: SyncedAgentSession): ChatThread | null => {
    const cli = session.resumableCli as QuickCommandTarget | null;
    if (!cli) return null;
    const thread: ChatThread = {
      id: crypto.randomUUID(),
      title: `${session.source}: ${session.projectName}`,
      target: cli,
      session: session.sessionId,
      cwd: session.projectPath ?? activeRepoRoot ?? undefined,
      policy: defaultPolicy,
      messages: session.lastMessage
        ? [
            {
              id: `ext-${session.sessionId}`,
              role: "assistant",
              target: cli,
              text: session.lastMessage,
              ok: true,
              timestamp: shortClock(),
            },
          ]
        : [],
    };
    setThreads((prev) => [thread, ...prev]);
    setActiveThreadId(thread.id);
    setChatTarget(cli);
    setSelectedSession(null);
    setSelectedSessionKey(null);
    if (session.projectPath) setActiveRepoRoot(session.projectPath);
    return thread;
  };

  const openThread = (thread: ChatThread) => {
    setSelectedSession(null);
    setSelectedSessionKey(null);
    setActiveThreadId(thread.id);
    if (thread.cwd) setActiveRepoRoot(thread.cwd);
    setView("chat");
    setPanel(null);
    setSettingsOpen(false);
  };

  const stop = async (id?: string) => {
    setConfirmStop(false);
    try {
      const n = await stopManaged(id);
      flash(n ? `Stop requested for ${n} run(s)` : "No matching active runs");
    } catch (err) {
      flash(String(err));
    }
  };

  const handleDismissExternal = (s: SyncedAgentSession) => {
    const key = `${s.source}:${s.sessionId}`;
    const next = { ...dismissedExternal, [key]: s.updatedAtMs };
    setDismissedExternal(next);
    saveDismissedExternal(next);
  };

  const handleResolve = async ({ key, source, id }: LiveQuestion, approved: boolean) => {
    setBusyKey(key);
    const note = draftsByKey[key]?.trim() || undefined;
    const res = await resolveEscalationViaDaemon(source, id, approved, note);
    setBusyKey(null);
    if (res.ok) {
      setQuestions((prev) => prev.filter((q) => q.key !== key));
      setDraft(key, "");
      flash(approved ? "Approved" : "Denied");
    } else {
      flash(res.error ?? "Failed resolving request");
    }
  };

  const handleCopyFocusExternal = (s: SyncedAgentSession, answer: string) => {
    const key = `ext:${s.source}:${s.sessionId}`;
    void (async () => {
      try {
        await navigator.clipboard.writeText(answer);
      } catch {
        flash("Clipboard blocked. Copy reply manually.");
        return;
      }
      setDraft(key, "");
      handleDismissExternal(s);
      await focusAppWindow(s.source);
      flash(`Reply copied · switched to ${s.source}`);
    })();
  };

  const handleViewDiff = async (filePath: string) => {
    const version = ++diffVersion.current;
    if (selectedDiffFile === filePath) {
      setSelectedDiffFile(null);
      return;
    }
    setSelectedDiffFile(filePath);
    setDiffLoading(true);
    setFileDiffText("");
    const res = await fetchGitFileDiff(activeRepoRoot, filePath);
    if (version !== diffVersion.current) return;
    setDiffLoading(false);
    setFileDiffText(res.ok ? res.diff : res.error);
  };

  const handleCreateWorktree = async (e: FormEvent) => {
    e.preventDefault();
    if (!newWtBranch.trim()) return;
    setBusyKey("wt-new");
    const res = await createGitWorktree(activeRepoRoot, newWtBranch.trim());
    setBusyKey(null);
    if (res.ok) {
      setNewWtBranch("");
      setShowWtForm(false);
      setActiveRepoRoot(res.worktree.path);
      flash(`Created ${res.worktree.branch}`);
      void refreshGit(res.worktree.path);
    } else {
      flash(res.error);
    }
  };

  const handleCommit = async (e: FormEvent) => {
    e.preventDefault();
    if (!commitMsg.trim()) return;
    setBusyKey("commit");
    const res = await commitGitAll(activeRepoRoot, commitMsg.trim());
    setBusyKey(null);
    if (res.ok) {
      setCommitMsg("");
      flash(res.summary);
      void refreshGit(activeRepoRoot);
      void refreshProjects();
    } else {
      flash(res.error);
    }
  };

  const handleSpawnTask = async (e: FormEvent) => {
    e.preventDefault();
    if (!spawnPrompt.trim()) return;
    if (fleetMode) {
      if (
        !fleet.length ||
        fleet.length + managed.length > 8 ||
        fleet.some((agent) => !installed.includes(agent))
      ) {
        flash("Choose installed agents within the eight-run limit.");
        return;
      }
      setShowSpawn(false);
      setSpawnPrompt("");
      setFleetMode(false);
      setFleet([]);
      await Promise.allSettled(
        fleet.map((target) =>
          dispatchMessage(spawnPrompt, target, activeRepoRoot ?? undefined, undefined, true, defaultPolicy, false),
        ),
      );
      return;
    }
    if (dependency) {
      changeQueue(crypto.randomUUID(), {
        parent: dependency,
        target: spawnTarget,
        prompt: spawnPrompt.trim(),
        paused: false,
      });
      setDependency("");
      setSpawnPrompt("");
      setShowSpawn(false);
      return;
    }
    let cwd = activeRepoRoot ?? undefined;
    if (spawnBranch.trim()) {
      setBusyKey("spawn");
      const wt = await createGitWorktree(activeRepoRoot, spawnBranch.trim());
      setBusyKey(null);
      if (!wt.ok) {
        flash(wt.error);
        return;
      }
      cwd = wt.worktree.path;
      setActiveRepoRoot(cwd);
      setSpawnBranch("");
    }
    const prompt = spawnPrompt;
    setSpawnPrompt("");
    setShowSpawn(false);
    await dispatchMessage(prompt, spawnTarget, cwd, undefined, true, policy, false);
  };

  const openTools = () => {
    setPanel("tools");
    setChatSettings(false);
    setSettingsOpen(false);
  };

  const openRuntime = () => {
    setPanel((cur) => (cur === "runtime" ? null : "runtime"));
    setChatSettings(false);
    setSettingsOpen(false);
  };

  const activeProjectName = activeRepoRoot
    ? folderName(activeRepoRoot)
    : gitDetails?.root
      ? folderName(gitDetails.root)
      : "Workspace";

  // Context-locked composer draft key & label
  const activeDraftKey =
    view === "chat"
      ? selectedSessionKey
        ? `ext:${selectedSessionKey}`
        : `thread:${activeThread?.id ?? "default"}`
      : `new:${activeRepoRoot ?? "global"}`;
  const activeDraft = draftsByKey[activeDraftKey] ?? "";
  const activeAttachments = attachmentsByKey[activeDraftKey] ?? [];
  const availableModels = useMemo(() => {
    const defaultId = discoveredModels.defaultsByAgent[chatTarget];
    const discovered = discoveredModels.modelsByAgent[chatTarget] ?? [];
    const fallback = (MODEL_OPTIONS[chatTarget] ?? [])
      .map((m) => m.value)
      .filter((v) => v !== "auto");
    const ids = [...new Set([...discovered, ...(discovered.length === 0 ? fallback : [])])];
    if (chatModel !== "auto" && !ids.includes(chatModel)) {
      ids.unshift(chatModel);
    }
    return [
      { value: "auto", label: defaultId ? `Auto (${defaultId})` : "Auto" },
      ...ids.map((id) => ({ value: id, label: id })),
      { value: "__custom__", label: "Custom model…" },
    ];
  }, [discoveredModels, chatTarget, chatModel]);

  const composerContextLabel =
    view === "chat" && selectedSession
      ? selectedSession.resumableCli
        ? `Resume ${selectedSession.source} via ${selectedSession.resumableCli} · ${selectedSession.projectName}`
        : `Copy reply & focus ${selectedSession.source} · ${selectedSession.projectName}`
      : view === "chat" && activeThread
        ? activeThread.messages.length === 0 || activeThread.target === chatTarget
          ? `Replying to ${chatTarget} · ${activeThread.cwd ? folderName(activeThread.cwd) : activeProjectName} · ${activeThread.title}`
          : `New ${chatTarget} chat · ${activeThread.cwd ? folderName(activeThread.cwd) : activeProjectName} (switching from ${activeThread.target})`
        : `New ${chatTarget} chat · ${activeProjectName}`;

  const runtimeActiveCount =
    (deployments?.localPorts.length ?? activity?.listeningPorts.length ?? 0) +
    (deployments?.dockerContainers.filter((c) => c.running).length ??
      activity?.dockerContainers.filter((c) => c.running).length ??
      0);

  const roundedEdge =
    mode === "popout"
      ? "rounded-xl border"
      : config.side === "left"
        ? "rounded-r-xl border border-l-0"
        : "rounded-l-xl border border-r-0";

  return (
    <aside
      hidden={hidden}
      data-testid="command-rail"
      onKeyDown={(e) => {
        if (e.key === "Escape" && panel) {
          e.preventDefault();
          setPanel(null);
        }
      }}
      className={cn(
        "deck flex h-full flex-col overflow-hidden text-[13px] shadow-2xl select-text",
        shellCls,
        roundedEdge,
        className,
      )}
      style={{ width: mode === "rail" ? config.width : "100%" }}
      data-attention={attentionCount > 0}
    >
      {/* Clean single header */}
      <header
        data-tauri-drag-region={mode === "popout" ? true : undefined}
        className={cn("flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2", theme.borderCls)}
      >
        <button
          type="button"
          onClick={() => {
            setSettingsOpen(false);
            setPanel(null);
            setView("folders");
          }}
          className="flex min-w-0 items-center gap-1.5 text-left"
          title="Projects"
        >
          <span className="mark" /> <strong>FormaDeck</strong>
        </button>

        <div className="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            aria-label="Runtime & deploys"
            aria-pressed={panel === "runtime"}
            title="Servers, Docker & CI"
            onClick={openRuntime}
            className={cn("connections-button", panel === "runtime" && theme.accentText)}
          >
            <Icon name="cloud" className="size-4" />
            {runtimeActiveCount > 0 ? <span /> : null}
          </button>
          <button
            type="button"
            aria-label="Connections"
            aria-pressed={panel === "tools"}
            title="Connections"
            onClick={openTools}
            className={cn("connections-button", panel === "tools" && theme.accentText)}
          >
            <Icon name="plug" className="size-4" />
            {tools.inventory.running.length > 0 ? <span /> : null}
          </button>
          {mode === "rail" && onTogglePin ? (
            <button
              type="button"
              aria-label={pinned ? "Unpin rail" : "Pin rail open"}
              title={pinned ? "Unpin rail" : "Pin open"}
              onClick={onTogglePin}
              className={cn("rounded p-1 transition-colors", theme.hoverBg, pinned ? theme.accentText : theme.mutedCls)}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          ) : null}
          {mode === "rail" ? (
            <button
              type="button"
              aria-label="Pop out window"
              title="Pop out"
              onClick={() => {
                if (isTauriRuntime()) {
                  void openPopoutWindow(panel === "runtime" ? "deploy" : view === "chat" ? "chats" : "projects").then(() =>
                    onClose?.(),
                  );
                }
              }}
              className={cn("rounded p-1 transition-colors", theme.hoverBg, theme.mutedCls)}
            >
              <Icon name="externalLink" className="h-3.5 w-3.5" />
            </button>
          ) : (
            <button
              type="button"
              aria-label={popoutOnTop ? "Disable always on top" : "Pin window on top"}
              title={popoutOnTop ? "Always on top: on" : "Always on top: off"}
              onClick={() => {
                const next = !popoutOnTop;
                setPopoutOnTop(next);
                void setPopoutAlwaysOnTop(next);
              }}
              className={cn("rounded p-1 transition-colors", theme.hoverBg, popoutOnTop ? theme.accentText : theme.mutedCls)}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          )}
          <button
            type="button"
            aria-label="Rail settings"
            aria-pressed={settingsOpen}
            title="Settings"
            onClick={() => {
              setPanel(null);
              setSettingsOpen((o) => !o);
            }}
            className={cn("rounded p-1 transition-colors", theme.hoverBg, settingsOpen ? theme.accentText : theme.mutedCls)}
          >
            <Icon name="settings" className="h-3.5 w-3.5" />
          </button>
          {onClose ? (
            <button
              type="button"
              aria-label="Collapse rail"
              onClick={onClose}
              className={cn("rounded p-1 transition-colors", theme.hoverBg, theme.mutedCls)}
            >
              <Icon name="x" className="h-3.5 w-3.5" />
            </button>
          ) : null}
        </div>
      </header>

      {toast ? (
        <div className={cn("shrink-0 border-b px-3 py-1 font-mono text-[12px]", theme.borderCls, theme.subtleBg, theme.accentText)}>
          {toast}
        </div>
      ) : null}

      {panel === "tools" ? (
        <Connections
          tools={tools}
          draft={activeDraft}
          back={() => setPanel(null)}
          github={() => setPanel("runtime")}
          select={(target) => {
            setChatTarget(target);
            setPanel(null);
            setShowSpawn(false);
            setSpawnTarget(target);
            setPolicy(defaultPolicy);
            if (chatSending || activeThread?.target !== target) handleNewThread(target);
            setView("chat");
            window.requestAnimationFrame(() => composer.current?.focus());
            flash(`${target} selected`);
          }}
        />
      ) : panel === "review" && gitDetails ? (
        <Review
          git={gitDetails}
          back={() => setPanel(null)}
          refresh={() => void refreshGit(activeRepoRoot)}
          draft={(text) => {
            if (!showChatbox) {
              flash("Enable the composer in Settings first.");
              return;
            }
            const target = chatTarget === "shell" ? "codex" : chatTarget;
            setChatTarget(target);
            const targetKey = `new:${activeRepoRoot ?? "global"}`;
            setDraftsByKey((prev) => ({
              ...prev,
              [targetKey]: prev[targetKey] ? `${prev[targetKey]}\n\n${text}` : text,
            }));
            setPanel(null);
            setView("folders");
            flash("Draft prepared. Check the destination before sending.");
          }}
        />
      ) : panel === "runtime" ? (
        <RuntimePanel
          theme={theme}
          threads={threads}
          recentEvents={activity?.recentEvents ?? []}
          terminalTasks={activity?.terminalTasks ?? []}
          auditEntries={swarm.audit}
          deployments={deployments}
          fallbackPorts={activity?.listeningPorts ?? []}
          fallbackContainers={activity?.dockerContainers ?? []}
          onBack={() => setPanel(null)}
          onOpenThread={openThread}
          onRefreshDeployments={() => {
            void refreshDeployments(activeRepoRoot);
            void refreshSwarm();
          }}
          onOpenExternal={(url) => void openExternalUrlNative(url)}
          onOpenLocal={(url) => void openLocalUrlNative(url)}
          onKillPort={(pid, port) => {
            void (async () => {
              const res = await killProcessNative(pid);
              flash(res.ok ? `Closed :${port}` : (res.error ?? "Failed"));
              void refreshDeployments(activeRepoRoot);
            })();
          }}
          onDockerAction={(name, action) => {
            void (async () => {
              const res = await runDockerAction(name, action);
              flash(res.ok ? `${action}ed ${name}` : (res.error ?? "Failed"));
              void refreshDeployments(activeRepoRoot);
            })();
          }}
          onExportAudit={(format) => {
            void (async () => {
              const res = await exportSwarmAudit(format);
              if (!res.ok) {
                flash(res.error);
                return;
              }
              try {
                await navigator.clipboard.writeText(res.data);
                flash(`Copied ${format.toUpperCase()} audit export`);
              } catch {
                flash(`Prepared ${format.toUpperCase()} audit (${res.data.length} chars)`);
              }
            })();
          }}
        />
      ) : settingsOpen ? (
        <SettingsPanel
          mode={mode}
          theme={theme}
          prefs={prefs}
          onPatchConfig={patchConfig}
          onToggleChatbox={() => onPrefsChange({ ...prefs, showChatbox: !showChatbox })}
          onOpenTools={openTools}
          onBack={() => setSettingsOpen(false)}
          shortcut={shortcut}
          onChangeShortcut={(v) => void changeShortcut(v)}
          sound={sound}
          onChangeSound={(v) => {
            setSound(v);
            localStorage.setItem("fd.sound", v ? "on" : "off");
          }}
          notifications={notifications}
          onChangeNotifications={(v) => {
            setNotifications(v);
            localStorage.setItem("fd.notify", v ? "on" : "off");
          }}
          customSources={customSources}
          onSaveCustomSources={(next) => {
            setCustomSources(next);
            saveCustomSources(next);
            flash("Updated custom sources");
          }}
        />
      ) : (
        <>
          {/* Clean 3-view top switcher: Projects (home) · Swarm · Audit */}
          <nav
            aria-label="Primary views"
            className={cn("flex shrink-0 items-center border-b px-2", theme.borderCls)}
          >
            <button
              type="button"
              data-testid="view-projects"
              aria-current={panel === null && view !== "swarm" ? "page" : undefined}
              onClick={() => {
                setPanel(null);
                setView("folders");
              }}
              className={cn(
                "relative flex-1 py-1.5 text-center text-[12px] font-medium transition-colors",
                panel === null && view !== "swarm" ? theme.accentText : theme.mutedCls,
                theme.hoverBg,
              )}
            >
              Projects
            </button>
            <button
              type="button"
              data-testid="view-swarm"
              aria-current={view === "swarm" ? "page" : undefined}
              onClick={() => {
                setPanel(null);
                setView("swarm");
                void refreshSwarm();
              }}
              className={cn(
                "relative flex-1 py-1.5 text-center text-[12px] font-medium transition-colors",
                view === "swarm" ? theme.accentText : theme.mutedCls,
                theme.hoverBg,
              )}
            >
              Swarm{swarm.locks.length > 0 ? ` (${swarm.locks.length})` : ""}
            </button>
            <button
              type="button"
              data-testid="view-audit"
              onClick={openRuntime}
              className={cn(
                "relative flex-1 py-1.5 text-center text-[12px] font-medium transition-colors",
                theme.mutedCls,
                theme.hoverBg,
              )}
            >
              Audit{runtimeActiveCount > 0 ? ` (${runtimeActiveCount})` : ""}
            </button>
          </nav>

          {/* Option C Focus-Locked Attention Queue Bar (only visible when ≥1 item waits) */}
          <AttentionQueue
            theme={theme}
            items={attentionItems}
            focusedKey={focusedQueueKey}
            onFocusKey={setFocusedQueueKey}
            draftsByKey={draftsByKey}
            onDraftChange={setDraft}
            busyKey={busyKey}
            onResolvePermission={(q, approved) => void handleResolve(q, approved)}
            onReplyThread={(t, answer) => {
              if (!t.session) return;
              setDraft(`thread:${t.id}`, "");
              if (t.cwd) setActiveRepoRoot(t.cwd);
              void dispatchMessage(answer, t.target, t.cwd, t, false, defaultPolicy, false);
            }}
            onDismissThread={(id) =>
              setThreads((prev) =>
                prev.map((row) => (row.id === id ? { ...row, seen: true, updated: Date.now() } : row)),
              )
            }
            onReplyExternal={(s, answer) => {
              setDraft(`ext:${s.source}:${s.sessionId}`, "");
              handleDismissExternal(s);
              const created = makeThreadFromExternal(s);
              if (created) {
                void dispatchMessage(answer, created.target, created.cwd, created, false, defaultPolicy, true);
              }
            }}
            onCopyFocusExternal={handleCopyFocusExternal}
            onDismissExternal={handleDismissExternal}
            onAnswerSwarmQuestion={(id, answer) => {
              void (async () => {
                const res = await answerSwarmQuestion(id, answer);
                if (res.ok) {
                  setDraft(`swarm:${id}`, "");
                  flash("Answer delivered to agent");
                  void refreshSwarm();
                } else {
                  flash(res.error);
                }
              })();
            }}
            onDismissSwarmQuestion={(id) => {
              void dismissSwarmQuestion(id).then(() => refreshSwarm());
            }}
            onChangeQueue={changeQueue}
            onLaunchHandoff={(queueKey, item, parent, prompt) => {
              if (
                !parent.cwd ||
                parent.state !== "complete" ||
                localStorage.getItem("fd.queue") !== JSON.stringify(queue)
              ) {
                flash("Check the original workspace and queue before launching.");
                return;
              }
              changeQueue(queueKey, null);
              setActiveRepoRoot(parent.cwd);
              void dispatchMessage(prompt, item.target, parent.cwd, undefined, true);
            }}
            onOpenThread={openThread}
            onOpenSession={(s) => void handleOpenSession(s)}
          />

          {/* Primary body: Folder Tree, Swarm Hub, OR focused Chat Detail */}
          <div className={cn("rail-body flex-1 overflow-y-auto", largeText && view === "chat" && "large-chat")}>
            {view === "swarm" ? (
              <SwarmPanel
                theme={theme}
                snapshot={swarm}
                activeRepoRoot={activeRepoRoot}
                onSetMode={(nextMode) => {
                  void setSwarmMode(nextMode).then((res) => {
                    if (res.ok) {
                      setSwarm((prev) => ({ ...prev, mode: res.mode }));
                      flash(res.mode === "autonomous" ? "Swarm: Autonomous (AFK)" : "Swarm: In-the-Loop");
                    } else {
                      flash(res.error);
                    }
                  });
                }}
                onReleaseLock={(lockId) => {
                  void releaseSwarmLock(lockId).then(() => refreshSwarm());
                }}
                onPostNote={(projectPath, kind, body) => {
                  void postSwarmNote(projectPath, "human", kind, body).then((res) => {
                    if (res.ok) void refreshSwarm();
                    else flash(res.error);
                  });
                }}
                onVerifyHandoff={(projectPath, command, handoffId) => {
                  void verifySwarmTask(projectPath, command, handoffId).then((res) => {
                    if (res.ok) {
                      flash(res.receipt.ok ? "Verification passed" : `Failed (exit ${res.receipt.exitCode})`);
                      void refreshSwarm();
                    } else {
                      flash(res.error);
                    }
                  });
                }}
                onFlash={flash}
              />
            ) : view === "chat" ? (
              <ChatDetailView
                theme={theme}
                activeProjectName={activeProjectName}
                chatTarget={chatTarget}
                activeThread={activeThread}
                selectedSession={selectedSession}
                transcript={transcript}
                transcriptLoading={transcriptLoading}
                onBack={() => {
                  setView("folders");
                  setSelectedSessionKey(null);
                  setSelectedSession(null);
                }}
                onNewThread={() => handleNewThread(chatTarget, activeThread?.cwd ?? activeRepoRoot)}
                onStopRun={(id) => void stop(id)}
                onResumeExternal={(s) => {
                  makeThreadFromExternal(s);
                  window.requestAnimationFrame(() => composer.current?.focus());
                  flash(`Ready to resume ${s.source} in FormaDeck`);
                }}
                chatEndRef={chatEndRef}
              />
            ) : (
              <FolderTreeView
                theme={theme}
                projects={projects}
                activeRepoRoot={activeRepoRoot}
                gitDetails={gitDetails}
                threads={threads}
                syncedSessions={syncedSessions}
                dismissedExternal={dismissedExternal}
                expandedFolders={expandedFolders}
                onToggleFolder={(id, path) => {
                  setExpandedFolders((prev) => ({ ...prev, [id]: !(prev[id] ?? true) }));
                  if (path) setActiveRepoRoot(path);
                }}
                onSelectRepo={(path) => setActiveRepoRoot(path)}
                onNewChatInFolder={(path) => handleNewThread(chatTarget, path)}
                onOpenThread={openThread}
                onOpenSession={(s) => void handleOpenSession(s)}
                onOpenReview={() => setPanel("review")}
                onRefresh={() => {
                  void refreshProjects();
                  void refreshGit(activeRepoRoot);
                }}
                showSpawn={showSpawn}
                onToggleSpawn={(folderPath) => {
                  if (folderPath) setActiveRepoRoot(folderPath);
                  setShowSpawn((v) => !v);
                  setPolicy(defaultPolicy);
                  setFleetMode(false);
                  setFleet([]);
                  setDependency("");
                }}
                fleetMode={fleetMode}
                onFleetModeChange={setFleetMode}
                fleet={fleet}
                onFleetChange={setFleet}
                installed={installed}
                spawnTarget={spawnTarget}
                onSpawnTargetChange={setSpawnTarget}
                spawnBranch={spawnBranch}
                onSpawnBranchChange={setSpawnBranch}
                spawnPrompt={spawnPrompt}
                onSpawnPromptChange={setSpawnPrompt}
                dependency={dependency}
                onDependencyChange={setDependency}
                policy={policy}
                onPolicyChange={setPolicy}
                onSpawnTask={(e) => void handleSpawnTask(e)}
                selectedDiffFile={selectedDiffFile}
                diffLoading={diffLoading}
                fileDiffText={fileDiffText}
                onViewDiff={(path) => void handleViewDiff(path)}
                showWtForm={showWtForm}
                onToggleWtForm={() => setShowWtForm((v) => !v)}
                newWtBranch={newWtBranch}
                onNewWtBranchChange={setNewWtBranch}
                busyKey={busyKey}
                onCreateWorktree={(e) => void handleCreateWorktree(e)}
                onRemoveWorktree={(path, branch) => {
                  void (async () => {
                    const res = await removeGitWorktree(activeRepoRoot, path);
                    flash(res.ok ? `Removed ${branch}` : (res.error ?? "Failed"));
                    if (res.ok) void refreshGit(activeRepoRoot);
                  })();
                }}
                commitMsg={commitMsg}
                onCommitMsgChange={setCommitMsg}
                onCommit={(e) => void handleCommit(e)}
              />
            )}
          </div>

          {/* Active managed runs bar */}
          {managed.length > 0 ? (
            <div className="between monitor">
              {confirmStop ? (
                <>
                  <b>Stop all managed agents?</b>
                  <button onClick={() => setConfirmStop(false)}>Cancel</button>
                  <button className="danger" onClick={() => void stop()}>
                    Confirm stop
                  </button>
                </>
              ) : (
                <>
                  <button onClick={() => setView("folders")}>◌ {managed.length} running</button>
                  {view === "chat" && activeThread?.state === "running" && activeThread.target !== "shell" ? (
                    <button onClick={() => void stop(activeThread.id)}>
                      Stop {activeThread.target}
                    </button>
                  ) : null}
                  <button className="danger" onClick={() => setConfirmStop(true)}>
                    Stop all…
                  </button>
                </>
              )}
            </div>
          ) : null}

          {/* Context-locked persistent bottom composer */}
          {showChatbox ? (
            <form
              className="composer"
              onDragOver={(e) => {
                if (e.dataTransfer.types.includes("Files")) e.preventDefault();
              }}
              onDrop={(e) => {
                if (e.dataTransfer.files?.length) {
                  e.preventDefault();
                  addImageFiles(activeDraftKey, e.dataTransfer.files);
                }
              }}
              onSubmit={(e) => {
                e.preventDefault();
                if ((!activeDraft.trim() && activeAttachments.length === 0) || chatSending) return;
                const msg = activeDraft;
                const atts = activeAttachments;
                if (view === "chat" && selectedSession) {
                  if (selectedSession.resumableCli) {
                    setDraft(activeDraftKey, "");
                    setAttachmentsByKey((prev) => ({ ...prev, [activeDraftKey]: [] }));
                    const created = makeThreadFromExternal(selectedSession);
                    if (created) {
                      void dispatchMessage(msg, created.target, created.cwd, created, false, defaultPolicy, true, atts);
                    }
                  } else {
                    handleCopyFocusExternal(selectedSession, msg.trim());
                  }
                  return;
                }
                setDraft(activeDraftKey, "");
                setAttachmentsByKey((prev) => ({ ...prev, [activeDraftKey]: [] }));
                if (view !== "chat") {
                  void dispatchMessage(msg, chatTarget, activeRepoRoot ?? undefined, undefined, true, defaultPolicy, true, atts);
                } else {
                  const cwd = activeThread?.cwd ?? activeRepoRoot ?? undefined;
                  void dispatchMessage(msg, chatTarget, cwd, activeThread, false, defaultPolicy, true, atts);
                }
              }}
              onKeyDown={(e) => {
                if (e.key === "Escape" && chatSettings) {
                  e.preventDefault();
                  setChatSettings(false);
                }
              }}
            >
              {chatSettings ? (
                <section className="chat-options" aria-label="Chat preferences">
                  <div className="flex items-center justify-between">
                    <strong>Local agents</strong>
                    <button type="button" onClick={scan}>
                      Rescan
                    </button>
                  </div>
                  {TARGET_OPTIONS.filter((a) => a !== "shell").map((agent) => (
                    <button
                      className="connection"
                      key={agent}
                      type="button"
                      disabled={!installed.includes(agent) || chatSending}
                      onClick={() => {
                        selectChatTarget(agent);
                        setChatSettings(false);
                        flash(`${agent} selected. Send a prompt to verify login.`);
                      }}
                    >
                      <span>{agent}</span>
                      <small>
                        {!installed.includes(agent)
                          ? "Not found"
                          : chatTarget === agent
                            ? "Selected"
                            : "Connect"}
                      </small>
                    </button>
                  ))}
                  <button type="button" className="link-action" onClick={openTools}>
                    All connections &amp; custom apps →
                  </button>
                  <strong className="mt-3 block">Chat settings</strong>
                  <label>
                    Large chat text
                    <input
                      type="checkbox"
                      checked={largeText}
                      onChange={(e) => {
                        setLargeText(e.target.checked);
                        localStorage.setItem("fd.largeChat", String(e.target.checked));
                      }}
                    />
                  </label>
                  <label>
                    Enter to send prompts
                    <input
                      type="checkbox"
                      checked={enterSend}
                      onChange={(e) => {
                        setEnterSend(e.target.checked);
                        localStorage.setItem("fd.enterSend", String(e.target.checked));
                      }}
                    />
                  </label>
                  <p>
                    {chatTarget === "shell"
                      ? "Shell runs local commands. Use the arrow to execute."
                      : "Install and sign in to the selected CLI locally. Each chat keeps its own draft."}
                  </p>
                </section>
              ) : null}

              <div
                data-testid="composer-context"
                className={cn("composer-context truncate", theme.mutedCls)}
                title={composerContextLabel}
              >
                {composerContextLabel}
              </div>

              {activeAttachments.length > 0 ? (
                <div className="mb-1.5 flex flex-wrap gap-1.5">
                  {activeAttachments.map((att) => (
                    <div
                      key={att.id}
                      data-testid="attachment-chip"
                      className={cn("flex items-center gap-1 rounded border px-1.5 py-0.5 text-[11px]", theme.borderCls, theme.subtleBg)}
                    >
                      <img src={att.previewUrl} alt={att.name} className="h-5 w-5 rounded object-cover" />
                      <span className="max-w-[96px] truncate">{att.name}</span>
                      <button
                        type="button"
                        aria-label={`Remove ${att.name}`}
                        onClick={() =>
                          setAttachmentsByKey((prev) => ({
                            ...prev,
                            [activeDraftKey]: (prev[activeDraftKey] ?? []).filter((a) => a.id !== att.id),
                          }))
                        }
                        className={cn("hover:text-[#ff6b7a]", theme.mutedCls)}
                      >
                        <Icon name="x" className="h-3 w-3" />
                      </button>
                    </div>
                  ))}
                </div>
              ) : null}

              <input
                ref={fileInputRef}
                data-testid="image-file-input"
                type="file"
                accept="image/*"
                multiple
                className="hidden"
                onChange={(e) => {
                  if (e.target.files?.length) addImageFiles(activeDraftKey, e.target.files);
                  e.target.value = "";
                }}
              />

              <textarea
                ref={composer}
                data-testid="rail-chat-input"
                aria-label="Message"
                rows={2}
                style={{ fontSize: largeText ? 16 : 14 }}
                value={activeDraft}
                onChange={(e) => setDraft(activeDraftKey, e.target.value)}
                onPaste={(e) => {
                  const files = e.clipboardData?.files;
                  if (files?.length) {
                    const imgs = Array.from(files).filter((f) => f.type.startsWith("image/"));
                    if (imgs.length > 0) addImageFiles(activeDraftKey, imgs);
                  }
                }}
                onKeyDown={(e) => {
                  if (
                    e.key === "Enter" &&
                    !e.nativeEvent.isComposing &&
                    !e.shiftKey &&
                    chatTarget !== "shell" &&
                    (enterSend || e.ctrlKey || e.metaKey)
                  ) {
                    e.preventDefault();
                    e.currentTarget.form?.requestSubmit();
                  }
                }}
                placeholder={
                  view === "chat" && selectedSession && !selectedSession.resumableCli
                    ? `Reply to copy & focus ${selectedSession.source}…`
                    : chatTarget === "shell"
                      ? "Run a local shell command…"
                      : `Message ${chatTarget}…`
                }
              />
              {customModelOpen ? (
                <div className="mb-1.5 flex gap-1">
                  <input
                    aria-label="Custom model ID"
                    placeholder="e.g. gpt-6.3-astra"
                    value={customModelDraft}
                    onChange={(e) => setCustomModelDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        const val = customModelDraft.trim();
                        if (val) {
                          setChatModel(val);
                          localStorage.setItem("fd.model", val);
                        }
                        setCustomModelOpen(false);
                        setCustomModelDraft("");
                      } else if (e.key === "Escape") {
                        setCustomModelOpen(false);
                      }
                    }}
                    className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-0.5 font-mono text-[11px]", theme.borderCls)}
                  />
                  <button
                    type="button"
                    onClick={() => {
                      const val = customModelDraft.trim();
                      if (val) {
                        setChatModel(val);
                        localStorage.setItem("fd.model", val);
                      }
                      setCustomModelOpen(false);
                      setCustomModelDraft("");
                    }}
                    className={cn("rounded border px-2 py-0.5 text-[11px]", theme.borderCls, theme.hoverBg)}
                  >
                    Set
                  </button>
                </div>
              ) : null}

              <div className="tools flex-wrap">
                {view === "chat" && activeThread?.target === chatTarget && activeThread?.policy?.writable ? (
                  <strong className="text-amber-400">Write</strong>
                ) : null}
                <select
                  aria-label="Target agent"
                  disabled={chatSending || Boolean(view === "chat" && selectedSession)}
                  value={chatTarget}
                  onChange={(e) => selectChatTarget(e.target.value as QuickCommandTarget)}
                >
                  {targetOptions.map((opt) => (
                    <option key={opt} value={opt}>
                      {opt}
                    </option>
                  ))}
                </select>
                {chatTarget !== "shell" ? (
                  <>
                    <select
                      aria-label="Model"
                      disabled={chatSending}
                      value={chatModel}
                      onChange={(e) => {
                        if (e.target.value === "__custom__") {
                          setCustomModelOpen(true);
                          return;
                        }
                        setCustomModelOpen(false);
                        setChatModel(e.target.value);
                        localStorage.setItem("fd.model", e.target.value);
                      }}
                    >
                      {availableModels.map((m) => (
                        <option key={m.value} value={m.value}>
                          {m.label}
                        </option>
                      ))}
                    </select>
                    <select
                      aria-label="Thinking level"
                      disabled={chatSending}
                      value={thinkingLevel}
                      onChange={(e) => {
                        const lvl = e.target.value as ThinkingLevel;
                        setThinkingLevel(lvl);
                        localStorage.setItem("fd.thinking", lvl);
                      }}
                    >
                      <option value="auto">Think: Auto</option>
                      <option value="low">Low</option>
                      <option value="medium">Medium</option>
                      <option value="high">High</option>
                      <option value="xhigh">XHigh</option>
                    </select>
                  </>
                ) : null}
                <button
                  type="button"
                  aria-label="Attach image"
                  title="Attach image (or paste / drop)"
                  disabled={chatSending || chatTarget === "shell"}
                  onClick={() => fileInputRef.current?.click()}
                >
                  <Icon name="image" className="size-4" />
                </button>
                <button
                  type="button"
                  aria-label="Chat settings"
                  title="Chat settings"
                  aria-expanded={chatSettings}
                  onClick={() => setChatSettings((v) => !v)}
                >
                  <Icon name="settings" className="size-4" />
                </button>
                <button
                  type="submit"
                  aria-label={chatTarget === "shell" ? "Run command" : "Send message"}
                  disabled={chatSending || (!activeDraft.trim() && activeAttachments.length === 0)}
                >
                  <Icon name="send" className="size-4" />
                </button>
              </div>
            </form>
          ) : null}
        </>
      )}
    </aside>
  );
}
