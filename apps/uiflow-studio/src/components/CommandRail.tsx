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
  connectRepoMcp,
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
  fetchProjectScripts,
  fetchProjects,
  fetchSessionTranscript,
  fetchSwarmSnapshot,
  focusAppWindow,
  getProjectPolicy,
  isRepoMcpConnected,
  isTauriRuntime,
  killProcessNative,
  launchInteractiveAgent,
  launchProjectScript,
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
  sendRemoteEscalation,
  setPopoutAlwaysOnTop,
  setSwarmMode,
  streamAntigravityConversation,
  updateRailConfig,
  verifySwarmTask,
  type AgentAdapterInfo,
  type CustomSessionSource,
  type DeploymentsSnapshot,
  type DiscoveredModels,
  type GitDetailsSnapshot,
  type LiveActivitySnapshot,
  type ProjectInfo,
  type ProjectScriptInfo,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
  type SwarmHandoffInfo,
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
import { SettingsPanel, type SettingsTab } from "./rail/SettingsPanel";
import {
  buildWorkerPrompt,
  getWorkerDeps,
  loadSwarmMissions,
  saveSwarmMissions,
  type SwarmMission,
  type SwarmMissionDraft,
  type SwarmWorker,
  type WorkerStatus,
} from "./rail/missions";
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
  onAutoExpand?: () => void;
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
  onAutoExpand,
  initialTab = "tasks",
  hidden = false,
  pinned = false,
  onTogglePin,
  onClose,
  className,
}: CommandRailProps) {
  const { config, showChatbox } = prefs;

  const [view, setView] = useState<"folders" | "swarm" | "runtime" | "chat">(() =>
    initialTab === "chats"
      ? "chat"
      : initialTab === "swarm"
        ? "swarm"
        : initialTab === "runtime" || initialTab === "deploy"
          ? "runtime"
          : "folders",
  );
  const [swarm, setSwarm] = useState<SwarmSnapshot>(EMPTY_SWARM_SNAPSHOT);
  const [missions, setMissions] = useState<SwarmMission[]>(() => loadSwarmMissions());
  const [repoMcpConnected, setRepoMcpConnected] = useState(false);
  const [projectScripts, setProjectScripts] = useState<ProjectScriptInfo[]>([]);
  const [scriptRunning, setScriptRunning] = useState<string | null>(null);
  const [scriptResult, setScriptResult] = useState<{ name: string; ok: boolean; output: string } | null>(null);
  const [adapters, setAdapters] = useState<AgentAdapterInfo[]>([]);
  const [discoveredModels, setDiscoveredModels] = useState<DiscoveredModels>({
    modelsByAgent: {},
    defaultsByAgent: {},
  });
  const [customModelOpen, setCustomModelOpen] = useState(false);
  const [customModelDraft, setCustomModelDraft] = useState("");
  const [expandedFolders, setExpandedFolders] = useState<Record<string, boolean>>({});
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("rail");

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
  const [panel, setPanel] = useState<"tools" | "review" | null>(null);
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

  const tools = useTools(!hidden);
  const { agents: installed } = tools;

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
  const managedSessionIds = useMemo(() => {
    const ids = new Set<string>();
    for (const t of threads) {
      if (t.session) ids.add(t.session);
      for (const p of t.pastSessions ?? []) ids.add(p);
    }
    return ids;
  }, [threads]);
  const managedSessionIdsRef = useRef(managedSessionIds);
  managedSessionIdsRef.current = managedSessionIds;
  const visibleSyncedSessions = useMemo(
    () => syncedSessions.filter((s) => !managedSessionIds.has(s.sessionId)),
    [syncedSessions, managedSessionIds],
  );
  const externalQuestions = useMemo(
    () =>
      visibleSyncedSessions.filter((s) => {
        if (!s.needsReply) return false;
        const key = `${s.source}:${s.sessionId}`;
        return (dismissedExternal[key] ?? 0) < s.updatedAtMs;
      }),
    [visibleSyncedSessions, dismissedExternal],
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
      visibleSyncedSessions.filter((s) => s.status === "active"),
    [visibleSyncedSessions],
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
    if (initialTab === "deploy" || initialTab === "runtime") {
      setPanel(null);
      setView("runtime");
    } else if (initialTab === "swarm") {
      setPanel(null);
      setView("swarm");
    } else if (initialTab === "chats") {
      setPanel(null);
      setView("chat");
    } else if (initialTab === "projects" || initialTab === "tasks") {
      setPanel(null);
      setView("folders");
    }
  }, [initialTab]);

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
        let shouldExpand = false;
        for (const s of list) {
          if (managedSessionIdsRef.current.has(s.sessionId)) continue;
          const key = `${s.source}:${s.sessionId}`;
          const prev = seenExternal.current.get(key);
          if (s.needsReply && (!prev || !prev.needsReply || s.updatedAtMs > prev.updatedAtMs)) {
            notify("question");
            shouldExpand = true;
          } else if (prev && prev.status === "active" && s.status === "idle") {
            notify("complete");
          }
        }
        if (shouldExpand) onAutoExpand?.();
      }
      seenExternal.current = new Map(
        list.map((s) => [
          `${s.source}:${s.sessionId}`,
          { status: s.status, updatedAtMs: s.updatedAtMs, needsReply: s.needsReply },
        ]),
      );
      setSyncedSessions(list);
      if (!disposed) timer = window.setTimeout(poll, 3000);
    };
    void poll();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [customSources, mode, onAutoExpand]);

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
          onAutoExpand?.();
          const newest = [...requests.values()].find((q) => !known.has(q.key));
          if (newest) {
            void sendRemoteEscalation("approval", `${newest.agent} requested approval`, newest.question, "");
          }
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
    if (view === "runtime") {
      void refreshDeployments(activeRepoRoot);
      void fetchProjectScripts(activeRepoRoot).then(setProjectScripts);
    }
    if (view === "swarm") {
      void isRepoMcpConnected(activeRepoRoot).then(setRepoMcpConnected);
    }
  }, [hidden, view, activeRepoRoot, refreshDeployments]);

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
    ? "border-[var(--fd-border)]"
    : isGlass
      ? "border-[var(--fd-border)] backdrop-blur-2xl"
      : "border-[var(--fd-border)]";
  const theme: RailThemeClasses = {
    borderCls: "border-[var(--fd-border)]",
    divideCls: "divide-[var(--fd-border)]",
    mutedCls: "text-[var(--fd-muted)]",
    subtleBg: "bg-[var(--fd-surface)]",
    hoverBg: isLight ? "hover:bg-black/[0.045]" : "hover:bg-white/[0.045]",
    accentText: "text-[var(--fd-text)]",
    accentLine: "bg-[var(--fd-cta-bg)]",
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
    const repoPolicy = root ? await getProjectPolicy(root) : null;
    if (repoPolicy && target === "shell" && (!repoPolicy.allowShell || repoPolicy.profile === "review-only")) {
      flash(`Shell commands blocked by ${folderName(root!)} policy (${repoPolicy.profile}).`);
      return;
    }
    const reuse =
      !fresh &&
      source &&
      (!source.messages.length ||
        (source.target === target && source.cwd === root && (source.session || target === "shell")));
    const thread = reuse && source ? source : DEFAULT_THREAD();
    const basePolicy = thread.policy ?? access;
    const effective: Policy = repoPolicy
      ? {
          ...basePolicy,
          timeout: Math.min(basePolicy.timeout, repoPolicy.maxRuntimeSecs),
          writable: repoPolicy.profile === "review-only" ? false : basePolicy.writable,
          ...(target === "claude" && repoPolicy.spendCapUsd > 0
            ? { budget: Math.max(1, Math.min(100, Math.round(repoPolicy.spendCapUsd))) }
            : {}),
        }
      : basePolicy;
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
      pendingQuestions: undefined,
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
    if (openChat && (!fresh || !fleetMode)) setView("chat");
    let finalState: ChatThread["state"] = "failure";
    let sessionId = thread.session;
    let receivedQuestions: import("../lib/daemon").StructuredQuestion[] = [];
    const update = (
      patch: Partial<ChatMessage>,
      session?: string,
      detail?: string,
      pendingQuestions?: import("../lib/daemon").StructuredQuestion[],
    ) =>
      setThreads((prev) =>
        prev.map((t) => {
          if (t.id !== id) return t;
          const pastSessions =
            session && t.session && session !== t.session
              ? [...new Set([...(t.pastSessions ?? []), t.session])]
              : t.pastSessions;
          return {
            ...t,
            updated: Date.now(),
            detail: detail || t.detail,
            session: session || t.session,
            ...(pastSessions !== t.pastSessions && { pastSessions }),
            ...(pendingQuestions !== undefined && { pendingQuestions }),
            messages: t.messages.map((m) => (m.id === reply.id ? { ...m, ...patch } : m)),
          };
        }),
      );
    let output = "";
    try {
      if (target === "shell") {
        const res = await runQuickCommand(text, target, root);
        if (!res.ok) throw new Error(res.error);
        finalState = res.result.ok ? "complete" : "failure";
        update({ text: res.result.stdout || res.result.stderr || "(no output)", ok: res.result.ok });
      } else if (target === "antigravity") {
        const latestPrompt = text || "Analyze the attached image(s).";
        const agPrompt =
          thread.messages.length > 0
            ? [
                "Continue this conversation:",
                ...thread.messages
                  .slice(-6)
                  .map((m) => `${m.role === "user" ? "User" : "Assistant"}: ${m.text.slice(0, 1200)}`),
                `Latest user message:\n${latestPrompt}`,
              ].join("\n\n")
            : latestPrompt;
        await streamAntigravityConversation(
          root,
          next.title,
          chatModel !== "auto" ? chatModel : undefined,
          thinkingLevel !== "auto" ? thinkingLevel : undefined,
          agPrompt,
          thread.session,
          effective.timeout,
          (event) => {
            if (event.session) sessionId = event.session;
            if (event.delta) output += event.delta;
            if (event.questions && event.questions.length > 0) {
              receivedQuestions = event.questions;
            }
            update(
              {
                text: output,
                ...(event.tokens != null && { tokens: event.tokens }),
              },
              event.session,
              event.status,
              event.questions && event.questions.length > 0 ? event.questions : undefined,
            );
          },
        );
        finalState =
          receivedQuestions.length > 0 ? "question" : outcome(true, output, Boolean(sessionId));
        update({ ok: true });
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
      if (finalState !== "stopped" && target !== "shell") {
        notify(finalState);
        if (finalState === "failure" || finalState === "question") {
          void sendRemoteEscalation(
            finalState,
            `${target} ${finalState === "failure" ? "failed" : "needs input"}`,
            output.slice(0, 280) || next.title,
            root ? folderName(root) : "",
          );
        }
      }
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
    setSettingsOpen(false);
  };

  const openRuntime = () => {
    setPanel(null);
    setSettingsOpen(false);
    setView("runtime");
    void refreshDeployments(activeRepoRoot);
  };

  const handleDeleteThread = (id: string) => {
    setThreads((prev) => {
      const next = prev.filter((t) => t.id !== id);
      if (activeThreadId === id) {
        setActiveThreadId(next[0]?.id ?? "");
      }
      return next;
    });
    setView("folders");
    flash("Chat deleted");
  };

  const handleTogglePinProject = (path: string) => {
    const norm = path.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
    const exists = prefs.pinnedProjects.some(
      (p) => p.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase() === norm,
    );
    const next = exists
      ? prefs.pinnedProjects.filter(
          (p) => p.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase() !== norm,
        )
      : [...prefs.pinnedProjects, path];
    onPrefsChange({ ...prefs, pinnedProjects: next });
  };

  const handleHideProject = (path: string) => {
    const norm = path.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
    if (
      prefs.hiddenProjects.some(
        (p) => p.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase() === norm,
      )
    ) {
      return;
    }
    onPrefsChange({ ...prefs, hiddenProjects: [...prefs.hiddenProjects, path] });
    flash("Project hidden · restore in Settings → Rail");
  };

  const handleRestoreProject = (path: string) => {
    onPrefsChange({
      ...prefs,
      hiddenProjects: prefs.hiddenProjects.filter((p) => p !== path),
    });
  };

  const handleLaunchSwarmHandoff = (handoff: SwarmHandoffInfo) => {
    const candidate = handoff.toAgent.toLowerCase();
    const matched = targetOptions.find((t) => t.toLowerCase() === candidate) ?? chatTarget;
    const cwd = handoff.projectPath || activeRepoRoot || undefined;
    if (cwd) setActiveRepoRoot(cwd);
    const prompt = handoff.verifyCmd
      ? `${handoff.spec}\n\nVerify with: ${handoff.verifyCmd}`
      : handoff.spec;
    void dispatchMessage(prompt, matched, cwd, undefined, true, defaultPolicy, true);
  };

  const handleConnectRepoMcp = () => {
    if (!activeRepoRoot) {
      flash("Select a project folder first.");
      return;
    }
    void connectRepoMcp(activeRepoRoot).then((res) => {
      if (res.ok) {
        setRepoMcpConnected(true);
        flash(`Connected ${folderName(activeRepoRoot)} (.mcp.json)`);
      } else {
        flash(res.error);
      }
    });
  };

  const launchedWorkersRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    saveSwarmMissions(missions);
  }, [missions]);

  const launchMissionWorkerInternal = useCallback(
    async (mission: SwarmMission, worker: SwarmWorker, priorOutput?: string) => {
      const launchKey = `${mission.id}:${worker.id}`;
      launchedWorkersRef.current.add(launchKey);
      let cwd = worker.worktreePath ?? mission.projectPath ?? activeRepoRoot ?? undefined;
      if (mission.isolateWorktrees && mission.projectPath && !worker.worktreePath && getWorkerDeps(worker).length === 0) {
        const idx = mission.workers.findIndex((w) => w.id === worker.id);
        if (idx > 0) {
          const slug = `swarm-${mission.id.slice(-5)}-${worker.role.toLowerCase().replace(/[^a-z0-9]+/g, "-").slice(0, 18)}`;
          const wt = await createGitWorktree(mission.projectPath, slug);
          if (wt.ok) {
            cwd = wt.worktree.path;
          }
        }
      }
      const notesSummary = swarm.notes
        .slice(0, 5)
        .map((n) => `[${n.kind}] ${n.authorAgent}: ${n.body}`)
        .join("\n");
      const threadId = crypto.randomUUID();
      const stub: ChatThread = {
        id: threadId,
        title: `${mission.title} · ${worker.role}`,
        target: worker.agent,
        cwd,
        messages: [],
      };
      setMissions((prev) =>
        prev.map((m) =>
          m.id !== mission.id
            ? m
            : {
                ...m,
                workers: m.workers.map((w) =>
                  w.id === worker.id
                    ? { ...w, threadId, worktreePath: cwd, status: "running" }
                    : w,
                ),
              },
        ),
      );
      const prompt = buildWorkerPrompt(mission, worker, priorOutput, notesSummary);
      void dispatchMessage(prompt, worker.agent, cwd, stub, false, defaultPolicy, false);
    },
    [activeRepoRoot, swarm.notes],
  );

  // Deterministic wave + multi-dependency auto-chain scheduler.
  useEffect(() => {
    if (missions.length === 0) return;
    const toAutoLaunch: Array<{ mission: SwarmMission; worker: SwarmWorker; priorOutput: string }> = [];
    let changed = false;

    const nextMissions = missions.map((m) => {
      let missionChanged = false;
      const updatedWorkers = m.workers.map((w) => {
        if (!w.threadId) return w;
        const thread = threads.find((t) => t.id === w.threadId);
        if (!thread?.state) return w;
        const mapped: WorkerStatus =
          thread.state === "running"
            ? "running"
            : thread.state === "question"
              ? "question"
              : thread.state === "complete"
                ? "complete"
                : thread.state === "failure"
                  ? "failed"
                  : thread.state === "stopped"
                    ? "stopped"
                    : w.status;
        if (mapped !== w.status) {
          missionChanged = true;
          return { ...w, status: mapped };
        }
        return w;
      });
      const updatedMission = missionChanged ? { ...m, workers: updatedWorkers } : m;
      if (missionChanged) changed = true;

      const limit = m.maxParallel && m.maxParallel > 0 ? m.maxParallel : Infinity;
      let runningCount = updatedWorkers.filter(
        (w) =>
          w.status === "running" ||
          (w.status === "queued" && launchedWorkersRef.current.has(`${m.id}:${w.id}`)),
      ).length;

      const autoChainEnabled = m.autoChain !== false;
      for (const w of updatedWorkers) {
        if (runningCount >= limit) break;
        const launchKey = `${m.id}:${w.id}`;
        if (w.status !== "queued" || launchedWorkersRef.current.has(launchKey)) continue;
        const depIds = getWorkerDeps(w);
        if (depIds.length === 0) {
          launchedWorkersRef.current.add(launchKey);
          runningCount++;
          toAutoLaunch.push({ mission: updatedMission, worker: w, priorOutput: "" });
        } else if (autoChainEnabled) {
          const deps = depIds
            .map((id) => updatedWorkers.find((d) => d.id === id))
            .filter((d): d is SwarmWorker => Boolean(d));
          if (deps.length === depIds.length && deps.every((d) => d.status === "complete")) {
            const combined = deps
              .map((dep) => {
                const depThread = dep.threadId ? threads.find((t) => t.id === dep.threadId) : undefined;
                const lastText =
                  depThread?.messages
                    .slice()
                    .reverse()
                    .find((msg) => msg.role === "assistant" && msg.text.trim())?.text ?? "";
                return lastText ? `### ${dep.role} (${dep.agent})\n${lastText.slice(0, 1000)}` : "";
              })
              .filter(Boolean)
              .join("\n\n");
            launchedWorkersRef.current.add(launchKey);
            runningCount++;
            toAutoLaunch.push({ mission: updatedMission, worker: w, priorOutput: combined });
          }
        }
      }
      return updatedMission;
    });

    if (changed) {
      setMissions(nextMissions);
    }
    for (const item of toAutoLaunch) {
      void launchMissionWorkerInternal(item.mission, item.worker, item.priorOutput);
    }
  }, [threads, missions]);

  const handleCreateMission = (draft: SwarmMissionDraft) => {
    const missionId = `msn-${Date.now()}`;
    const autoChain = draft.autoChain ?? true;
    const maxParallel = draft.maxParallel ?? 6;
    const workers: SwarmWorker[] = draft.workers.map((wd) => {
      const deps = getWorkerDeps(wd);
      return {
        id: wd.id,
        role: wd.role,
        agent: wd.agent,
        task: wd.task,
        files: wd.filesText
          .split(",")
          .map((f) => f.trim())
          .filter(Boolean),
        afterWorkerId: deps[0] ?? null,
        ...(deps.length > 0 && { afterWorkerIds: deps }),
        useWorktree: draft.isolateWorktrees,
        status: "queued",
      };
    });
    const mission: SwarmMission = {
      id: missionId,
      title: draft.goal.slice(0, 56),
      goal: draft.goal,
      projectPath: activeRepoRoot,
      isolateWorktrees: draft.isolateWorktrees,
      verifyCmd: draft.verifyCmd,
      autoChain,
      maxParallel,
      createdAtMs: Date.now(),
      workers,
    };
    setMissions((prev) => [mission, ...prev]);
    const roster = workers
      .slice(0, 6)
      .map((w) => `${w.role} (${w.agent})`)
      .join(", ");
    const suffix = workers.length > 6 ? `, +${workers.length - 6} more` : "";
    void postSwarmNote(
      activeRepoRoot ?? "",
      "human",
      "decision",
      `Swarm mission started: ${mission.title} — [${roster}${suffix}]`,
    ).then(() => refreshSwarm());

    const limit = maxParallel > 0 ? maxParallel : workers.length;
    const initial = workers.filter((w) => getWorkerDeps(w).length === 0).slice(0, limit);
    for (const w of initial) {
      void launchMissionWorkerInternal(mission, w);
    }
    flash(`Launched swarm (${initial.length} started, ${workers.length - initial.length} queued)`);
  };

  const handleStartMissionWorker = (missionId: string, workerId: string) => {
    const mission = missions.find((m) => m.id === missionId);
    const worker = mission?.workers.find((w) => w.id === workerId);
    if (!mission || !worker) return;
    const depIds = getWorkerDeps(worker);
    const combined = depIds
      .map((id) => {
        const dep = mission.workers.find((w) => w.id === id);
        const depThread = dep?.threadId ? threads.find((t) => t.id === dep.threadId) : undefined;
        const lastText =
          depThread?.messages
            .slice()
            .reverse()
            .find((msg) => msg.role === "assistant" && msg.text.trim())?.text ?? "";
        return dep && lastText ? `### ${dep.role} (${dep.agent})\n${lastText.slice(0, 1000)}` : "";
      })
      .filter(Boolean)
      .join("\n\n");
    void launchMissionWorkerInternal(mission, worker, combined);
  };

  const handleRetryMissionWorker = (missionId: string, workerId: string) => {
    launchedWorkersRef.current.delete(`${missionId}:${workerId}`);
    setMissions((prev) =>
      prev.map((m) =>
        m.id !== missionId
          ? m
          : {
              ...m,
              workers: m.workers.map((w) =>
                w.id === workerId ? { ...w, status: "queued", threadId: undefined } : w,
              ),
            },
      ),
    );
    handleStartMissionWorker(missionId, workerId);
  };

  const handleToggleMissionAutoChain = (missionId: string) => {
    setMissions((prev) =>
      prev.map((m) =>
        m.id === missionId ? { ...m, autoChain: m.autoChain === false } : m,
      ),
    );
  };

  const handleStopMission = (missionId: string) => {
    const mission = missions.find((m) => m.id === missionId);
    if (!mission) return;
    for (const w of mission.workers) {
      if (w.status === "running" && w.threadId) void stop(w.threadId);
    }
    flash("Stopping swarm workers…");
  };

  const handleDismissMission = (missionId: string) => {
    setMissions((prev) => prev.filter((m) => m.id !== missionId));
  };

  const handleRunProjectScript = (script: ProjectScriptInfo) => {
    if (!activeRepoRoot) {
      flash("Select a project folder first.");
      return;
    }
    if (script.kind === "server") {
      void launchProjectScript(activeRepoRoot, script.name).then((res) => {
        flash(res.ok ? res.message : res.error);
        if (res.ok) window.setTimeout(() => void refreshDeployments(activeRepoRoot), 2500);
      });
      return;
    }
    setScriptRunning(script.name);
    setScriptResult(null);
    void runQuickCommand(script.command, "shell", activeRepoRoot).then((res) => {
      setScriptRunning(null);
      if (res.ok) {
        const out = (res.result.stdout || res.result.stderr || "").trim().slice(0, 600);
        setScriptResult({ name: script.name, ok: res.result.ok, output: out });
        flash(res.result.ok ? `${script.name} passed` : `${script.name} failed`);
      } else {
        setScriptResult({ name: script.name, ok: false, output: res.error });
        flash(res.error);
      }
    });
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

  const supportsThinking = chatTarget === "codex" || chatTarget === "antigravity";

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
            aria-label="Connections"
            aria-pressed={panel === "tools"}
            title="Connections"
            onClick={openTools}
            className="fd-icon-btn"
          >
            <Icon name="plug" className="h-4 w-4" />
          </button>
          {mode === "rail" && onTogglePin ? (
            <button
              type="button"
              aria-label={pinned ? "Unpin rail" : "Pin rail open"}
              aria-pressed={pinned}
              title={pinned ? "Unpin rail" : "Pin open"}
              onClick={onTogglePin}
              className="fd-icon-btn"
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
                  const targetTab =
                    view === "swarm"
                      ? "swarm"
                      : view === "runtime"
                        ? "runtime"
                        : view === "chat"
                          ? "chats"
                          : "projects";
                  void openPopoutWindow(targetTab).then(() => onClose?.());
                }
              }}
              className="fd-icon-btn"
            >
              <Icon name="externalLink" className="h-3.5 w-3.5" />
            </button>
          ) : (
            <button
              type="button"
              aria-label={popoutOnTop ? "Disable always on top" : "Pin window on top"}
              aria-pressed={popoutOnTop}
              title={popoutOnTop ? "Always on top: on" : "Always on top: off"}
              onClick={() => {
                const next = !popoutOnTop;
                setPopoutOnTop(next);
                void setPopoutAlwaysOnTop(next);
              }}
              className="fd-icon-btn"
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
              setSettingsTab("rail");
              setSettingsOpen((o) => !o);
            }}
            className="fd-icon-btn"
          >
            <Icon name="settings" className="h-3.5 w-3.5" />
          </button>
          {onClose ? (
            <button
              type="button"
              aria-label="Collapse rail"
              onClick={onClose}
              className="fd-icon-btn"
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
          github={openRuntime}
          onManageAgents={() => {
            setPanel(null);
            setSettingsTab("agents");
            setSettingsOpen(true);
          }}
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
      ) : settingsOpen ? (
        <SettingsPanel
          mode={mode}
          theme={theme}
          prefs={prefs}
          tools={tools}
          initialTab={settingsTab}
          onPatchConfig={patchConfig}
          onToggleChatbox={() => onPrefsChange({ ...prefs, showChatbox: !showChatbox })}
          onToggleAutoExpand={() =>
            onPrefsChange({ ...prefs, autoExpandOnQuestion: !prefs.autoExpandOnQuestion })
          }
          onRestoreProject={handleRestoreProject}
          onSelectAgent={(target) => {
            selectChatTarget(target);
            setSettingsOpen(false);
            setView("chat");
            window.requestAnimationFrame(() => composer.current?.focus());
            flash(`${target} selected`);
          }}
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
          largeText={largeText}
          onChangeLargeText={(v) => {
            setLargeText(v);
            localStorage.setItem("fd.largeChat", String(v));
          }}
          enterSend={enterSend}
          onChangeEnterSend={(v) => {
            setEnterSend(v);
            localStorage.setItem("fd.enterSend", String(v));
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
          {/* Unified persistent 3-pill navigation: Projects · Swarm · Runtime */}
          <div className="shrink-0 px-3 pt-2 pb-1">
            <nav aria-label="Primary views" className="fd-seg-track">
              <button
                type="button"
                data-testid="view-projects"
                aria-current={panel === null && (view === "folders" || view === "chat") ? "page" : undefined}
                onClick={() => {
                  setPanel(null);
                  setView("folders");
                }}
                className="fd-seg-item"
              >
                Projects
              </button>
              <button
                type="button"
                data-testid="view-swarm"
                aria-current={panel === null && view === "swarm" ? "page" : undefined}
                onClick={() => {
                  setPanel(null);
                  setView("swarm");
                  void refreshSwarm();
                }}
                className="fd-seg-item"
              >
                <span>Swarm</span>
                {swarm.locks.length > 0 ? <span className="fd-seg-count">{swarm.locks.length}</span> : null}
              </button>
              <button
                type="button"
                data-testid="view-runtime"
                aria-current={panel === null && view === "runtime" ? "page" : undefined}
                onClick={openRuntime}
                className="fd-seg-item"
              >
                <span>Runtime</span>
                {runtimeActiveCount > 0 ? <span className="fd-seg-count">{runtimeActiveCount}</span> : null}
              </button>
            </nav>
          </div>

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
              if (!t.session && t.target !== "antigravity") {
                flash("This chat has no resumable session yet — open it to send a new message.");
                return;
              }
              setDraft(`thread:${t.id}`, "");
              if (t.cwd) setActiveRepoRoot(t.cwd);
              void dispatchMessage(answer, t.target, t.cwd, t, false, defaultPolicy, false);
            }}
            onDismissThread={(id) =>
              setThreads((prev) =>
                prev.map((row) =>
                  row.id === id
                    ? { ...row, seen: true, pendingQuestions: undefined, updated: Date.now() }
                    : row,
                ),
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
            onReplyExternalInFormadeck={(s, answer) => {
              setDraft(`ext:${s.source}:${s.sessionId}`, "");
              handleDismissExternal(s);
              const thread: ChatThread = {
                id: crypto.randomUUID(),
                title: `${s.source}: ${s.projectName}`,
                target: "antigravity",
                session: s.sessionId,
                cwd: s.projectPath ?? activeRepoRoot ?? undefined,
                policy: defaultPolicy,
                messages: s.lastMessage
                  ? [
                      {
                        id: `ext-${s.sessionId}`,
                        role: "assistant",
                        target: "antigravity",
                        text: s.lastMessage,
                        ok: true,
                        timestamp: shortClock(),
                      },
                    ]
                  : [],
              };
              setThreads((prev) => [thread, ...prev]);
              setActiveThreadId(thread.id);
              setChatTarget("antigravity");
              setSelectedSession(null);
              setSelectedSessionKey(null);
              if (s.projectPath) setActiveRepoRoot(s.projectPath);
              void dispatchMessage(answer, "antigravity", thread.cwd, thread, false, defaultPolicy, true);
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
                missions={missions}
                activeRepoRoot={activeRepoRoot}
                repoConnected={repoMcpConnected}
                installedAgents={installed}
                targetOptions={targetOptions}
                onConnectRepo={handleConnectRepoMcp}
                onCreateMission={handleCreateMission}
                onStartMissionWorker={handleStartMissionWorker}
                onRetryMissionWorker={handleRetryMissionWorker}
                onToggleMissionAutoChain={handleToggleMissionAutoChain}
                onOpenMissionWorkerChat={(threadId) => {
                  const found = threads.find((t) => t.id === threadId);
                  if (found) openThread(found);
                }}
                onStopMission={handleStopMission}
                onDismissMission={handleDismissMission}
                onSetMode={(nextMode) => {
                  void setSwarmMode(nextMode).then((res) => {
                    if (res.ok) {
                      setSwarm((prev) => ({ ...prev, mode: res.mode }));
                      flash(res.mode === "autonomous" ? "Swarm: Autonomous (AFK)" : "Swarm: Ask me first");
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
                onLaunchSwarmHandoff={handleLaunchSwarmHandoff}
                onFlash={flash}
              />
            ) : view === "runtime" ? (
              <RuntimePanel
                theme={theme}
                activeRepoRoot={activeRepoRoot}
                projectScripts={projectScripts}
                scriptRunning={scriptRunning}
                scriptResult={scriptResult}
                onRunProjectScript={handleRunProjectScript}
                threads={threads}
                recentEvents={activity?.recentEvents ?? []}
                auditEntries={swarm.audit}
                deployments={deployments}
                fallbackPorts={activity?.listeningPorts ?? []}
                fallbackContainers={activity?.dockerContainers ?? []}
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
                onExportAudit={(format, download) => {
                  void (async () => {
                    const res = await exportSwarmAudit(format);
                    if (!res.ok) {
                      flash(res.error);
                      return;
                    }
                    if (download) {
                      const blob = new Blob([res.data], {
                        type: format === "csv" ? "text/csv;charset=utf-8" : "application/json;charset=utf-8",
                      });
                      const url = URL.createObjectURL(blob);
                      const a = document.createElement("a");
                      a.href = url;
                      a.download = `formadeck-audit.${format}`;
                      a.click();
                      URL.revokeObjectURL(url);
                      flash(`Downloaded formadeck-audit.${format}`);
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
                onDeleteThread={handleDeleteThread}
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
                pinnedProjects={prefs.pinnedProjects}
                hiddenProjects={prefs.hiddenProjects}
                onTogglePinProject={handleTogglePinProject}
                onHideProject={handleHideProject}
                activeRepoRoot={activeRepoRoot}
                gitDetails={gitDetails}
                threads={threads}
                syncedSessions={visibleSyncedSessions}
                dismissedExternal={dismissedExternal}
                expandedFolders={expandedFolders}
                onToggleFolder={(id, path, currentlyExpanded) => {
                  setExpandedFolders((prev) => ({ ...prev, [id]: !currentlyExpanded }));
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
                targetOptions={targetOptions}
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

          {/* Context-locked persistent bottom composer (shown only on Projects & Chat) */}
          {showChatbox && (view === "folders" || view === "chat") ? (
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
            >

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

              <div className="tools">
                <div className="tools-left">
                  {view === "chat" && activeThread?.target === chatTarget && activeThread?.policy?.writable ? (
                    <span className="fd-tag-pill shrink-0" style={{ color: "var(--fd-warn)" }}>Write</span>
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
                  ) : null}
                  {supportsThinking ? (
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
                  ) : null}
                </div>
                <div className="tools-right">
                  <button
                    type="button"
                    aria-label="Attach image"
                    title="Attach image (or paste / drop)"
                    disabled={chatSending || chatTarget === "shell"}
                    onClick={() => fileInputRef.current?.click()}
                    className="fd-icon-btn h-7 w-7"
                  >
                    <Icon name="paperclip" className="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="submit"
                    aria-label={chatTarget === "shell" ? "Run command" : "Send message"}
                    disabled={chatSending || (!activeDraft.trim() && activeAttachments.length === 0)}
                    className="composer-send-btn"
                  >
                    <Icon name="arrowUp" className="h-3.5 w-3.5" strokeWidth={2.2} />
                  </button>
                </div>
              </div>
            </form>
          ) : null}
        </>
      )}
    </aside>
  );
}
