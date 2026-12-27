import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { streamChat } from "../lib/chat";
import { defaultPolicy, notify, outcome, stopManaged, type Policy } from "../lib/control";
import {
  commitGitAll,
  createGitWorktree,
  fetchDaemonSnapshot,
  fetchDeploymentsStatus,
  fetchGitDetails,
  fetchGitFileDiff,
  fetchLiveActivity,
  fetchProjects,
  fetchSessionTranscript,
  focusAppWindow,
  isTauriRuntime,
  killProcessNative,
  openExternalUrlNative,
  openLocalUrlNative,
  openPopoutWindow,
  readSessionFile,
  removeGitWorktree,
  resolveEscalationViaDaemon,
  runDockerAction,
  runQuickCommand,
  scanAllSessions,
  setPopoutAlwaysOnTop,
  updateRailConfig,
  type CustomSessionSource,
  type DeploymentsSnapshot,
  type GitDetailsSnapshot,
  type LiveActivitySnapshot,
  type ProjectInfo,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
  type SyncedAgentSession,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type { EdgeRailConfig, RailPreferences, RailTabId } from "../lib/types";
import { Connections, useTools } from "./Connections";
import type { Handoff } from "./Handoff";
import { Icon, type IconName } from "./icons";
import { ActivityTab } from "./rail/ActivityTab";
import { AgentsTab } from "./rail/AgentsTab";
import { InboxTab } from "./rail/InboxTab";
import { SettingsPanel } from "./rail/SettingsPanel";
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
import { WorkspaceTab } from "./rail/WorkspaceTab";
import { Review, totals } from "./Review";

export { mapPendingList };

const TAB_META: Array<{ id: RailTabId; label: string; icon: IconName }> = [
  { id: "tasks", label: "Inbox", icon: "terminal" },
  { id: "chats", label: "Agents", icon: "chat" },
  { id: "deploy", label: "Activity", icon: "cloud" },
  { id: "projects", label: "Workspace", icon: "folder" },
];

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
  const { config, visibleTabs, showChatbox } = prefs;
  const enabledTabs = useMemo(() => TAB_META.filter((t) => visibleTabs[t.id]), [visibleTabs]);

  const [activeTab, setActiveTab] = useState<RailTabId>(initialTab);
  const [settingsOpen, setSettingsOpen] = useState(false);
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
  const [replyNotes, setReplyNotes] = useState<Record<string, string>>({});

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
  const [chatInput, setChatInput] = useState("");
  const [chatSettings, setChatSettings] = useState(false);
  const [largeText, setLargeText] = useState(() => localStorage.getItem("fd.largeChat") === "true");
  const [enterSend, setEnterSend] = useState(() => localStorage.getItem("fd.enterSend") === "true");
  const [chatTarget, setChatTarget] = useState<QuickCommandTarget>("codex");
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

  const managed = threads.filter((t) => t.state === "running" && t.target !== "shell");
  const waiting = threads.filter((t) => t.state === "question" && !t.seen);
  const failures = threads.filter((t) => t.state === "failure" && !t.seen);
  const externalQuestions = useMemo(
    () =>
      syncedSessions.filter((s) => {
        if (!s.needsReply) return false;
        const key = `${s.source}:${s.sessionId}`;
        return (dismissedExternal[key] ?? 0) < s.updatedAtMs;
      }),
    [syncedSessions, dismissedExternal],
  );
  const readyCount = Object.values(queue).filter(
    (item) => !item.paused && threads.some((t) => t.id === item.parent && t.state === "complete"),
  ).length;
  const attentionCount =
    readyCount + questions.length + waiting.length + failures.length + externalQuestions.length;
  const chatSending = threads.some((t) => t.id === activeThreadId && t.state === "running");

  const previousReady = useRef(readyCount);
  const seenExternal = useRef<Map<string, { status: string; updatedAtMs: number; needsReply: boolean }> | null>(null);
  const prevAttention = useRef(attentionCount);
  const hadNewAttentionWhileHidden = useRef(false);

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
    const questionCount = waiting.length + externalQuestions.length;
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
    externalQuestions.length,
    managed.length,
    observed.length,
    failures.length,
    onAttention,
  ]);

  useEffect(() => {
    if (hidden && attentionCount > prevAttention.current) {
      hadNewAttentionWhileHidden.current = true;
    }
    prevAttention.current = attentionCount;
  }, [hidden, attentionCount]);

  useEffect(() => {
    if (!hidden && hadNewAttentionWhileHidden.current && visibleTabs.tasks) {
      hadNewAttentionWhileHidden.current = false;
      setActiveTab("tasks");
      setSettingsOpen(false);
      setPanel(null);
      setShowSpawn(false);
    }
  }, [hidden, visibleTabs.tasks]);

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    if (!visibleTabs[activeTab] && enabledTabs.length > 0) {
      setActiveTab(enabledTabs[0]!.id);
    }
  }, [activeTab, enabledTabs, visibleTabs]);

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
    if (activeTab === "chats" && !selectedSessionKey) {
      chatEndRef.current?.scrollIntoView?.({ behavior: "smooth" });
    }
  }, [activeTab, activeThread?.messages, selectedSessionKey]);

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
      setActiveTab("tasks");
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
    if (activeTab === "deploy") void refreshDeployments(activeRepoRoot);
  }, [hidden, activeTab, activeRepoRoot, refreshDeployments]);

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

  const toggleTabVisibility = (id: RailTabId) => {
    const currentlyOn = visibleTabs[id];
    const onCount = Object.values(visibleTabs).filter(Boolean).length;
    if (currentlyOn && onCount <= 1) {
      flash("Keep at least one tab visible");
      return;
    }
    onPrefsChange({ ...prefs, visibleTabs: { ...visibleTabs, [id]: !currentlyOn } });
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
    setActiveTab("chats");
    setTranscriptLoading(true);
    setTranscript([]);
    const customRoots = customSources.map((s) => s.folderPath);
    const res = session.transcriptPath
      ? await readSessionFile(session.transcriptPath, customRoots)
      : await fetchSessionTranscript(session.source, session.sessionId);
    setTranscriptLoading(false);
    setTranscript(res.ok ? res.entries : [{ role: "info", text: res.error, time: shortClock() }]);
  };

  const handleNewThread = (target: QuickCommandTarget = chatTarget) => {
    const id = crypto.randomUUID();
    const thread: ChatThread = {
      id,
      title: `Chat ${threads.length + 1}`,
      target,
      cwd: activeRepoRoot ?? undefined,
      messages: [],
    };
    setThreads((prev) => [thread, ...prev]);
    setActiveThreadId(id);
    setSelectedSessionKey(null);
    setSelectedSession(null);
  };

  const dispatchMessage = async (
    rawText: string,
    target: QuickCommandTarget,
    cwd?: string,
    source = activeThread,
    fresh = false,
    access = defaultPolicy,
  ) => {
    const text = rawText.trim();
    if (!text) return;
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
    const user: ChatMessage = { id: `u-${start}`, role: "user", text, target, timestamp: shortClock() };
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
      title: thread.messages.length ? thread.title : text.slice(0, 56),
      messages: [...thread.messages, user, reply],
    };
    setThreads((prev) => [next, ...prev.filter((t) => t.id !== id)]);
    setActiveThreadId(id);
    setSelectedSessionKey(null);
    setSelectedSession(null);
    setChatSettings(false);
    if (visibleTabs.chats && (!fresh || !fleetMode)) setActiveTab("chats");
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
      } else {
        await streamChat(
          target,
          text,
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
          { id, ...effective },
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
    setActiveTab("chats");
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
    const note = replyNotes[key]?.trim() || undefined;
    const res = await resolveEscalationViaDaemon(source, id, approved, note);
    setBusyKey(null);
    if (res.ok) {
      setQuestions((prev) => prev.filter((q) => q.key !== key));
      setReplyNotes((prev) => ({ ...prev, [key]: "" }));
      flash(approved ? "Approved" : "Denied");
    } else {
      flash(res.error ?? "Failed resolving request");
    }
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
          dispatchMessage(spawnPrompt, target, activeRepoRoot ?? undefined, undefined, true, defaultPolicy),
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
    await dispatchMessage(prompt, spawnTarget, cwd, undefined, true, policy);
  };

  const changes = gitDetails && totals(gitDetails);
  const openTools = () => {
    setPanel("tools");
    setChatSettings(false);
    setSettingsOpen(false);
  };
  const activeProjectName = activeRepoRoot
    ? folderName(activeRepoRoot)
    : gitDetails?.root
      ? folderName(gitDetails.root)
      : "No project";
  const activeBranch =
    gitDetails?.branch || (activity?.git?.root === activeRepoRoot ? activity?.git?.branch : "") || "";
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
      {/* Header */}
      <header
        data-tauri-drag-region={mode === "popout" ? true : undefined}
        className={cn("flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2", theme.borderCls)}
      >
        <button
          type="button"
          onClick={() => {
            setSettingsOpen(false);
            if (visibleTabs.projects) setActiveTab("projects");
          }}
          className="flex min-w-0 items-center gap-1.5 text-left"
          title={activeRepoRoot ?? "Projects"}
        >
          <span className="mark" /> <strong>FormaDeck</strong>
        </button>

        <div className="flex shrink-0 items-center gap-0.5">
          <button type="button" aria-label="Connections" title="Connections" onClick={openTools} className="connections-button">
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
                if (isTauriRuntime()) void openPopoutWindow(activeTab).then(() => onClose?.());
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
          draft={chatInput}
          back={() => setPanel(null)}
          github={() => {
            setPanel(null);
            setActiveTab("deploy");
          }}
          select={(target) => {
            setChatTarget(target);
            setPanel(null);
            setShowSpawn(false);
            setSpawnTarget(target);
            setPolicy(defaultPolicy);
            if (chatSending || activeThread?.target !== target) handleNewThread(target);
            if (visibleTabs.chats) setActiveTab("chats");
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
            setChatInput((prev) => (prev ? `${prev}\n\n${text}` : text));
            const target = chatTarget === "shell" ? "codex" : chatTarget;
            setChatTarget(target);
            if (chatSending || activeThread?.target !== target || activeThread?.policy?.writable) {
              handleNewThread(target);
            }
            setPanel(null);
            setActiveTab("chats");
            setSelectedSession(null);
            setSelectedSessionKey(null);
            flash("Draft prepared. Check the destination before sending.");
          }}
        />
      ) : settingsOpen ? (
        <SettingsPanel
          mode={mode}
          theme={theme}
          prefs={prefs}
          onPatchConfig={patchConfig}
          onToggleTab={toggleTabVisibility}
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
          <div className="workspace">
            <div className="min-w-0 flex-1">
              {projects.length === 0 ? <strong>{activeProjectName}</strong> : null}
              {projects.length > 0 ? (
                <select
                  aria-label="Switch project"
                  value={activeRepoRoot ?? ""}
                  onChange={(e) => {
                    setActiveRepoRoot(e.target.value);
                    setGitDetails(null);
                    setSelectedDiffFile(null);
                  }}
                >
                  {!projects.some((p) => p.path === activeRepoRoot) ? (
                    <option value={activeRepoRoot ?? ""}>{activeProjectName}</option>
                  ) : null}
                  {projects.map((p) => (
                    <option key={p.path} value={p.path}>
                      {p.name}
                    </option>
                  ))}
                </select>
              ) : null}
              <p className="truncate">
                {isTauriRuntime() ? activeBranch || "No branch selected" : "Browser preview · Desktop tools offline"}
              </p>
            </div>
            {gitDetails && changes ? (
              <button className="change-count" onClick={() => setPanel("review")} aria-label="Review workspace changes">
                <Icon name="branch" className="size-4" />
                {gitDetails.files.length} files <em>+{changes.plus}</em> <i>−{changes.minus}</i>
              </button>
            ) : null}
          </div>

          <nav
            role="tablist"
            aria-label="Command rail sections"
            className={cn("flex shrink-0 items-center border-b px-2", theme.borderCls)}
          >
            {enabledTabs.map((tab) => {
              const selected = activeTab === tab.id;
              const badgeCount =
                tab.id === "tasks"
                  ? attentionCount
                  : tab.id === "projects"
                    ? (gitDetails?.files.length ?? 0)
                    : 0;
              return (
                <button
                  key={tab.id}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  data-testid={`rail-tab-${tab.id}`}
                  onClick={() => setActiveTab(tab.id)}
                  className={cn(
                    "relative flex flex-1 items-center justify-center gap-1 px-1.5 py-2 text-[13px] font-medium transition-colors",
                    selected ? "" : theme.mutedCls,
                    theme.hoverBg,
                  )}
                >
                  <Icon name={tab.icon} className="h-3 w-3" />
                  <span>{tab.label}</span>
                  {badgeCount > 0 ? (
                    <span className={cn("font-mono text-[12px]", tab.id === "tasks" && attentionCount > 0 ? "text-[#f5b955]" : theme.mutedCls)}>
                      {badgeCount}
                    </span>
                  ) : null}
                  {selected ? (
                    <span className={cn("absolute bottom-0 left-2 right-2 h-[1.5px] rounded-full", theme.accentLine)} />
                  ) : null}
                </button>
              );
            })}
          </nav>

          <div className={cn("rail-body flex-1 overflow-y-auto", largeText && activeTab === "chats" && "large-chat")}>
            {activeTab === "projects" ? (
              <WorkspaceTab
                theme={theme}
                projects={projects}
                activeRepoRoot={activeRepoRoot}
                onSelectRepo={(path) => {
                  setActiveRepoRoot(path);
                  setSelectedDiffFile(null);
                }}
                gitDetails={gitDetails}
                threads={threads}
                syncedSessions={syncedSessions}
                questions={questions}
                showInboxLink={visibleTabs.tasks}
                showChatsLink={visibleTabs.chats}
                onOpenInbox={() => setActiveTab("tasks")}
                onOpenSession={(s) => void handleOpenSession(s)}
                onRefresh={() => {
                  void refreshProjects();
                  void refreshGit(activeRepoRoot);
                }}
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
            ) : null}

            {activeTab === "chats" ? (
              <AgentsTab
                theme={theme}
                activeRepoRoot={activeRepoRoot}
                activeProjectName={activeProjectName}
                chatTarget={chatTarget}
                threads={threads}
                activeThread={activeThread}
                syncedSessions={syncedSessions}
                selectedSessionKey={selectedSessionKey}
                selectedSession={selectedSession}
                transcript={transcript}
                transcriptLoading={transcriptLoading}
                onNewThread={() => handleNewThread()}
                onSelectThread={openThread}
                onOpenSession={(s) => void handleOpenSession(s)}
                onResumeExternal={(s) => {
                  makeThreadFromExternal(s);
                  window.requestAnimationFrame(() => composer.current?.focus());
                  flash(`Ready to resume ${s.source} in FormaDeck`);
                }}
                chatEndRef={chatEndRef}
              />
            ) : null}

            {activeTab === "tasks" ? (
              <InboxTab
                theme={theme}
                attentionCount={attentionCount}
                managed={managed}
                observed={observed}
                waiting={waiting}
                failures={failures}
                externalQuestions={externalQuestions}
                questions={questions}
                threads={threads}
                queue={queue}
                replyNotes={replyNotes}
                onReplyNoteChange={(key, val) => setReplyNotes((prev) => ({ ...prev, [key]: val }))}
                onDismissThread={(id) =>
                  setThreads((prev) =>
                    prev.map((row) => (row.id === id ? { ...row, seen: true, updated: Date.now() } : row)),
                  )
                }
                onReplyThread={(t, answer) => {
                  if (!t.session) return;
                  if (t.cwd !== (activeRepoRoot ?? undefined) && !t.cwd) {
                    flash("Return to the original workspace first.");
                    return;
                  }
                  setReplyNotes((prev) => ({ ...prev, [t.id]: "" }));
                  setActiveRepoRoot(t.cwd ?? null);
                  void dispatchMessage(answer, t.target, t.cwd, t);
                }}
                onDismissExternal={handleDismissExternal}
                onReplyExternal={(s, answer) => {
                  const key = `ext:${s.source}:${s.sessionId}`;
                  setReplyNotes((prev) => ({ ...prev, [key]: "" }));
                  handleDismissExternal(s);
                  const created = makeThreadFromExternal(s);
                  if (created) {
                    void dispatchMessage(answer, created.target, created.cwd, created);
                  }
                }}
                onCopyFocusExternal={(s, answer) => {
                  const key = `ext:${s.source}:${s.sessionId}`;
                  void (async () => {
                    try {
                      await navigator.clipboard.writeText(answer);
                    } catch {
                      flash("Clipboard blocked. Copy reply manually.");
                      return;
                    }
                    setReplyNotes((prev) => ({ ...prev, [key]: "" }));
                    handleDismissExternal(s);
                    await focusAppWindow(s.source);
                    flash(`Reply copied · switched to ${s.source}`);
                  })();
                }}
                onChangeQueue={changeQueue}
                onLaunchHandoff={(key, item, parent, prompt) => {
                  if (
                    !parent.cwd ||
                    parent.state !== "complete" ||
                    localStorage.getItem("fd.queue") !== JSON.stringify(queue)
                  ) {
                    flash("Check the original workspace and queue before launching.");
                    return;
                  }
                  changeQueue(key, null);
                  setActiveRepoRoot(parent.cwd);
                  void dispatchMessage(prompt, item.target, parent.cwd, undefined, true);
                }}
                onResolvePermission={(q, approved) => void handleResolve(q, approved)}
                busyKey={busyKey}
                showSpawn={showSpawn}
                onToggleSpawn={() => {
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
                onStopRun={(id) => void stop(id)}
                onOpenThread={openThread}
                onOpenSession={(s) => void handleOpenSession(s)}
                onOpenTools={openTools}
                onOpenReview={() => setPanel("review")}
                runningTools={tools.inventory.running}
                gitDetails={gitDetails}
                terminalTasks={activity?.terminalTasks ?? []}
              />
            ) : null}

            {activeTab === "deploy" ? (
              <ActivityTab
                theme={theme}
                threads={threads}
                recentEvents={activity?.recentEvents ?? []}
                deployments={deployments}
                fallbackPorts={activity?.listeningPorts ?? []}
                fallbackContainers={activity?.dockerContainers ?? []}
                onOpenThread={openThread}
                onRefreshDeployments={() => void refreshDeployments(activeRepoRoot)}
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
              />
            ) : null}
          </div>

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
                  <button onClick={() => setActiveTab("tasks")}>● {managed.length} running</button>
                  {activeThread?.state === "running" && activeThread.target !== "shell" ? (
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

          {showChatbox ? (
            <form
              className="composer"
              onSubmit={(e) => {
                e.preventDefault();
                if (!chatInput.trim() || chatSending) return;
                const msg = chatInput;
                setChatInput("");
                void dispatchMessage(msg, chatTarget);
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
                        setChatTarget(agent);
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
                      : "Install and sign in to the selected CLI locally. Switching agents or projects starts a new conversation."}
                  </p>
                </section>
              ) : null}
              <textarea
                ref={composer}
                data-testid="rail-chat-input"
                aria-label="Message"
                rows={2}
                style={{ fontSize: largeText ? 16 : 14 }}
                value={chatInput}
                onChange={(e) => setChatInput(e.target.value)}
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
                  chatTarget === "shell"
                    ? "Run a local shell command…"
                    : `Ask ${chatTarget} about your project…`
                }
              />
              <div className="tools">
                {activeThread?.target === chatTarget && activeThread?.policy?.writable ? (
                  <strong className="text-amber-400">Write</strong>
                ) : null}
                <select
                  aria-label="Target agent"
                  disabled={chatSending}
                  value={chatTarget}
                  onChange={(e) => setChatTarget(e.target.value as QuickCommandTarget)}
                >
                  {TARGET_OPTIONS.map((opt) => (
                    <option key={opt} value={opt}>
                      {opt}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  aria-label="Chat settings"
                  title="Chat settings"
                  aria-expanded={chatSettings}
                  onClick={() => setChatSettings((v) => !v)}
                >
                  <Icon name="settings" className="size-4" />
                </button>
                <small>
                  {chatSending
                    ? "Running…"
                    : chatTarget === "shell"
                      ? "Local command"
                      : enterSend
                        ? "Enter"
                        : "Ctrl / ⌘ + Enter"}
                </small>
                <button
                  type="submit"
                  aria-label={chatTarget === "shell" ? "Run command" : "Send message"}
                  disabled={chatSending || !chatInput.trim()}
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
