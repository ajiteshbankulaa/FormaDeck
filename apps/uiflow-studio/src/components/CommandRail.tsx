import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  commitGitAll,
  createGitWorktree,
  fetchDaemonSnapshot,
  fetchDeploymentsStatus,
  fetchGitDetails,
  fetchGitFileDiff,
  fetchLiveActivity,
  isTauriRuntime,
  fetchProjects,
  fetchSessionTranscript,
  focusAppWindow,
  killProcessNative,
  openExternalUrlNative,
  openLocalUrlNative,
  openPopoutWindow,
  quitAppNative,
  removeGitWorktree,
  resolveEscalationViaDaemon,
  runDockerAction,
  runQuickCommand,
  setPopoutAlwaysOnTop,
  updateRailConfig,
  type DeploymentsSnapshot,
  type GitDetailsSnapshot,
  type LiveActivitySnapshot,
  type LiveAgentSession,
  type ProjectInfo,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type {
  EdgeRailConfig,
  RailHandleStyle,
  RailPreferences,
  RailSide,
  RailTabId,
  RailTheme,
  RailTrigger,
} from "../lib/types";
import { Icon, type IconName } from "./icons";

import { Connections, useTools } from "./Connections";
import { Review, Diff, totals } from "./Review";
import { streamChat } from "../lib/chat";

import { ReviewHandoff, type Handoff } from "./Handoff";
import { invoke } from "@tauri-apps/api/core";
import { attentionSound, defaultPolicy, notify, outcome, statusLabel, stopManaged, type Policy } from "../lib/control";

interface LiveQuestion {
  id: string;
  agent: string;
  question: string;
  detail: string;
  source: "embedded" | "daemon";
}

interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  target: QuickCommandTarget;
  text: string;
  ok?: boolean;
  exitCode?: number;
  tokens?: number;
  cost?: number;
  durationMs?: number;
  timestamp: string;
}

interface ChatThread {
  state?: keyof typeof statusLabel;
  policy?: Policy;
  updated?: number;
  seen?: boolean;
  detail?: string;
  session?: string;
  cwd?: string;
  id: string;
  title: string;
  target: QuickCommandTarget;
  messages: ChatMessage[];
}

const CHAT_STORAGE_KEY = "formadeck.railChat.v1";

const DEFAULT_THREAD = (): ChatThread => ({
  id: crypto.randomUUID(),
  title: "General",
  target: "codex",
  messages: [],
});

function loadChatThreads(): ChatThread[] {
  if (typeof window === "undefined") return [DEFAULT_THREAD()];
  try {
    const raw = window.localStorage.getItem(CHAT_STORAGE_KEY);
    if (!raw) return [DEFAULT_THREAD()];
    const parsed = JSON.parse(raw) as unknown;
    if (Array.isArray(parsed) && parsed.length > 0) {
      return parsed.filter(
        (t): t is ChatThread =>
          Boolean(t && typeof t === "object" && "id" in t && "messages" in t && Array.isArray((t as ChatThread).messages)),
      );
    }
  } catch {
    // ignore storage errors
  }
  return [DEFAULT_THREAD()];
}

function saveChatThreads(threads: ChatThread[]) {
  if (typeof window === "undefined") return false;
  try {
    window.localStorage.setItem(CHAT_STORAGE_KEY, JSON.stringify(threads));
  } catch {
    return false;
  }
  return true;
}

function formatAge(secs: number): string {
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m`;
  return `${Math.floor(secs / 3600)}h`;
}

function shortClock(): string {
  const now = new Date();
  return `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`;
}

function folderName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function mapPendingList(raw: unknown[] | undefined, source: "embedded" | "daemon"): LiveQuestion[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item) => {
      if (!item || typeof item !== "object") return null;
      const obj = item as Record<string, unknown>;
      const req = (obj.request && typeof obj.request === "object"
        ? (obj.request as Record<string, unknown>)
        : obj) as Record<string, unknown>;
      const meta = (req.metadata && typeof req.metadata === "object"
        ? (req.metadata as Record<string, unknown>)
        : {}) as Record<string, unknown>;
      const id =
        typeof req.request_id === "string"
          ? req.request_id
          : typeof req.id === "string"
            ? req.id
            : "";
      if (!id) return null;
      return {
        id,
        agent:
          typeof meta.agent_id === "string"
            ? meta.agent_id
            : typeof req.source === "string"
              ? req.source
              : "Agent",
        question:
          typeof req.summary === "string"
            ? req.summary
            : typeof req.reason === "string"
              ? req.reason
              : "Approval requested",
        detail: [req.action, req.target, req.severity].filter(x => typeof x === "string").join(" · ") || "Pending action",
        source,
      };
    })
    .filter((x): x is LiveQuestion => x !== null);
}

const TAB_META: Array<{ id: RailTabId; label: string; icon: IconName }> = [
  { id: "tasks", label: "Inbox", icon: "terminal" },
  { id: "chats", label: "Agents", icon: "chat" },
  { id: "deploy", label: "Activity", icon: "cloud" },
  { id: "projects", label: "Workspace", icon: "folder" },
];

const TARGET_OPTIONS: QuickCommandTarget[] = ["codex", "claude", "gemini", "opencode", "copilot", "cursor-agent", "shell"];

export interface CommandRailProps {
  mode: "rail" | "popout";
  prefs: RailPreferences;
  onPrefsChange: (next: RailPreferences) => void;
  onAttention?: (counts: {waiting: number; running: number; failed: number}) => void;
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
  const [popoutOnTop, setPopoutOnTop] = useState(true);
  const [toast, setToast] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  // Live data
  const [projects, setProjects] = useState<ProjectInfo[]>([]);
  const [activeRepoRoot, setActiveRepoRoot] = useState<string | null>(() => loadChatThreads().find(t => t.id === localStorage.getItem("fd.thread"))?.cwd ?? null);
  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);
  const [questions, setQuestions] = useState<LiveQuestion[]>([]);
  const [replyNotes, setReplyNotes] = useState<Record<string, string>>({});

  // Projects / Git details
  const [gitDetails, setGitDetails] = useState<GitDetailsSnapshot | null>(null);
  const [selectedDiffFile, setSelectedDiffFile] = useState<string | null>(null);
  const [fileDiffText, setFileDiffText] = useState<string>("");
  const [diffLoading, setDiffLoading] = useState(false);
  const [showWtForm, setShowWtForm] = useState(false);
  const [newWtBranch, setNewWtBranch] = useState("");
  const [commitMsg, setCommitMsg] = useState("");

  // Deploy / Cloud
  const [deployments, setDeployments] = useState<DeploymentsSnapshot | null>(null);

  // Chats (live sessions + local threads)
  const [selectedSessionKey, setSelectedSessionKey] = useState<string | null>(null);
  const [selectedSession, setSelectedSession] = useState<LiveAgentSession | null>(null);
  const [transcript, setTranscript] = useState<SessionTranscriptEntry[]>([]);
  const [transcriptLoading, setTranscriptLoading] = useState(false);
  const persisted = useRef(new Map<string, ChatThread>());
  const [threads, setThreads] = useState<ChatThread[]>(() => loadChatThreads());
  const [activeThreadId, setActiveThreadId] = useState<string>(() => localStorage.getItem("fd.thread") ?? threads[0]?.id ?? "");
  const [chatInput, setChatInput] = useState("");
  const [chatSettings, setChatSettings] = useState(false);
  const [largeText, setLargeText] = useState(() => localStorage.getItem("fd.largeChat") === "true");
  const [enterSend, setEnterSend] = useState(() => localStorage.getItem("fd.enterSend") === "true");
  const [chatTarget, setChatTarget] = useState<QuickCommandTarget>("codex");
  const [dependency, setDependency] = useState("");
  const [queue, setQueue] = useState<Record<string,Handoff>>(() => {
    try { return JSON.parse(localStorage.getItem("fd.queue") || "{}") ?? {}; } catch { return {}; }
  });
  const changeQueue = (id:string, item:Handoff | null) => {
    const next = {...queue};
    if (item) next[id] = item;
    else delete next[id];
    localStorage.setItem("fd.queue",JSON.stringify(next));
    setQueue(next);
  };
  const readyCount = Object.values(queue).filter(item => !item.paused && threads.some(t => t.id === item.parent && t.state === "complete")).length;
  const [policy, setPolicy] = useState<Policy>(defaultPolicy);
  const [confirmStop, setConfirmStop] = useState(false);
  const [notifications, setNotifications] = useState(() => localStorage.getItem("fd.notify") !== "off");
  const managed = threads.filter(t => t.state === "running" && t.target !== "shell");
  const waiting = threads.filter(t => t.state === "question" && !t.seen);
  const failures = threads.filter(t => t.state === "failure" && !t.seen);
  const attentionCount = readyCount + questions.length + waiting.length + failures.length;
  const chatSending = threads.some(t => t.id === activeThreadId && t.state === "running");
  useEffect(() => {
    onAttention?.({waiting: waiting.length + readyCount + questions.length, running: managed.length, failed: failures.length});
  }, [waiting.length, readyCount, questions.length, managed.length, failures.length, onAttention]);
  const [panel,setPanel] = useState<"tools" | "review" | null>(null);
  const tools = useTools(!hidden || chatSettings);
  const {agents:installed, scan} = tools;
  const [shortcut, setShortcut] = useState(() => localStorage.getItem("fd.shortcut") === "on");
  const composer = useRef<HTMLTextAreaElement>(null);
  const changeShortcut = async (enabled:boolean) => {
    try {
      await invoke("rail_shortcut", {enabled});
      setShortcut(enabled);
      localStorage.setItem("fd.shortcut",enabled ? "on" : "off");
    } catch {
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
  const [sound,setSound] = useState(() => localStorage.getItem("fd.sound") !== "off");
  const [fleet,setFleet] = useState<QuickCommandTarget[]>([]);
  const [fleetMode,setFleetMode] = useState(false);
  const repoVersion = useRef(0);
  const diffVersion = useRef(0);
  const activeRoot = useRef(activeRepoRoot);
  activeRoot.current = activeRepoRoot;
  useEffect(() => {
    if (chatSettings) void scan();
  }, [chatSettings,scan]);
  useEffect(() => {
    if (!hidden && attentionCount > 0 && visibleTabs.tasks) {
      setActiveTab("tasks");
      setSettingsOpen(false);
      setPanel(null);
      setShowSpawn(false);
    }
  }, [hidden]);
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === CHAT_STORAGE_KEY) {
        const incoming = loadChatThreads();
        setThreads(current => {
          const combined = new Map(current.map(t => [t.id,t]));
          for (const t of incoming) {
            const local = combined.get(t.id);
            if (!local || (t.updated ?? 0) > (local.updated ?? 0)) combined.set(t.id,t);
          }
          return [...combined.values()];
        });
      }
      if (event.key === "fd.queue") setQueue(JSON.parse(event.newValue || "{}"));
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  const chatEndRef = useRef<HTMLDivElement | null>(null);

  // Tasks launcher
  const [showSpawn, setShowSpawn] = useState(false);
  const [spawnTarget, setSpawnTarget] = useState<QuickCommandTarget>("codex");
  const [spawnBranch, setSpawnBranch] = useState("");
  const [spawnPrompt, setSpawnPrompt] = useState("");

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab]);

  // Ensure activeTab stays valid when a tab is hidden in Settings.
  useEffect(() => {
    if (!visibleTabs[activeTab] && enabledTabs.length > 0) {
      setActiveTab(enabledTabs[0]!.id);
    }
  }, [activeTab, enabledTabs, visibleTabs]);

  useEffect(() => {
    const changes = threads.filter(t => persisted.current.get(t.id) !== t);
    if (!changes.length) return;
    const stored = localStorage.getItem(CHAT_STORAGE_KEY) ? loadChatThreads() : [];
    const merged = new Map(stored.map(t => [t.id,t]));
    for (const t of changes) {
      if ((merged.get(t.id)?.updated ?? 0) <= (t.updated ?? 0)) merged.set(t.id,t);
    }
    const sorted = [...merged.values()].sort((a,b) => (b.updated ?? 0) - (a.updated ?? 0));
    if (JSON.stringify(sorted) !== localStorage.getItem(CHAT_STORAGE_KEY) && !saveChatThreads(sorted)) {
      setToast("Storage full. Chats may not persist.");
    }
    persisted.current = new Map(threads.map(t => [t.id,t]));
  }, [threads]);

  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? threads[0],
    [threads, activeThreadId],
  );

  useEffect(() => {
    if (activeThreadId) localStorage.setItem("fd.thread", activeThreadId);
    const saved = threads.find(t => t.id === activeThreadId);
    if (saved && saved.target !== "shell") setChatTarget(saved.target);
  }, [activeThreadId]);

  useEffect(() => {
    if (activeTab === "chats" && !selectedSessionKey) {
      chatEndRef.current?.scrollIntoView?.({ behavior: "smooth" });
    }
  }, [activeTab, activeThread?.messages, selectedSessionKey]);

  const flash = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 2400);
  }, []);

  const refreshLive = useCallback(async () => {
    const live = await fetchLiveActivity();
    if (live) {
      setActivity(live);
      setActiveRepoRoot(cur => cur ?? live.git?.root ?? null);
    }
  }, []);

  // Poll the approval brokers independently from expensive process discovery.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    let timer: number;
    let known = new Set<string>();
    const poll = async () => {
      try {
        const [embedded, snap] = await Promise.all([
          invoke<unknown[]>("pending_requests"), fetchDaemonSnapshot()
        ]);
        if (disposed) return;
        const requests = new Map<string, LiveQuestion>();
        for (const q of [...mapPendingList(snap.pending, "daemon"), ...mapPendingList(embedded, "embedded")]) {
          requests.set(q.id, q);
        }
        if (mode === "rail" && [...requests.keys()].some(id => !known.has(id))) notify("approval");
        known = new Set(requests.keys());
        setQuestions([...requests.values()]);
      } catch {
        if (!disposed) setToast("Approval feed unavailable");
      } finally {
        if (!disposed) timer = window.setTimeout(poll, 3500);
      }
    };
    void poll();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [mode]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const previous = threads.filter(t => t.state === "running").map(t => t.id);
    if (!previous.length) return;
    void invoke<string[]>("active_runs").then(ids => {
      setThreads(prev => prev.map(t => t.state === "running" && previous.includes(t.id) && !ids.includes(t.id)
        ? {...t, state:"stopped", detail:"Interrupted", updated:Date.now()} : t));
    }).catch(() => setToast("Unable to verify active runs"));
  }, []);

  const refreshProjects = useCallback(async () => {
    const list = await fetchProjects();
    setProjects(list);
    if (list.length > 0) {
      setActiveRepoRoot((cur) => cur ?? list[0]!.path);
    }
  }, []);

  const refreshGit = useCallback(async (repoRoot?: string | null) => {
    const version = ++repoVersion.current;
    const root = repoRoot ?? activeRepoRoot;
    const res = await fetchGitDetails(root);
    if (version === repoVersion.current && root === activeRoot.current) setGitDetails(res.ok ? res.data : null);
  }, [activeRepoRoot]);

  const refreshDeployments = useCallback(async (repoRoot?: string | null) => {
    const snap = await fetchDeploymentsStatus(repoRoot ?? activeRepoRoot);
    if (snap) setDeployments(snap);
  }, [activeRepoRoot]);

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
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [hidden, refreshLive, refreshProjects]);

  useEffect(() => {
    if (hidden) return;
    if (activeTab === "deploy") {
      void refreshDeployments(activeRepoRoot);
    }
  }, [hidden, activeTab, activeRepoRoot, refreshProjects, refreshGit, refreshDeployments]);

  useEffect(() => {
    diffVersion.current++;
    setSelectedDiffFile(null);
    setGitDetails(null);
    setPanel(current => current === "review" ? null : current);
  }, [activeRepoRoot]);
  useEffect(() => {
    if (!hidden) void refreshGit(activeRepoRoot);
  },[hidden, activeRepoRoot,refreshGit,managed.length]);
  const isLight = config.theme === "paper";
  const isGlass = config.theme === "glass";
  const shellCls = isLight
    ? "bg-[#f6f4ef]/97 text-[#1e211d] border-[#dad4c8]"
    : isGlass
      ? "bg-[#0d1220]/84 text-[#e9effa] border-white/15 backdrop-blur-2xl"
      : "bg-[#0c0f15]/97 text-[#e6edf3] border-white/[0.08]";
  const borderCls = isLight ? "border-[#e0dbd0]" : "border-white/[0.065]";
  const divideCls = isLight ? "divide-[#e0dbd0]" : "divide-white/[0.065]";
  const mutedCls = isLight ? "text-[#656b61]" : "text-[#7d889c]";
  const subtleBg = isLight ? "bg-black/[0.035]" : "bg-white/[0.03]";
  const hoverBg = isLight ? "hover:bg-black/[0.05]" : "hover:bg-white/[0.05]";
  const accentText = isLight ? "text-[#4e7c59]" : isGlass ? "text-[#7dd3fc]" : "text-[#8ea0ff]";
  const accentLine = isLight ? "bg-[#4e7c59]" : isGlass ? "bg-[#7dd3fc]" : "bg-[#7c8cff]";

  const patchConfig = (patch: Partial<EdgeRailConfig>) => {
    const nextConfig: EdgeRailConfig = { ...config, ...patch };
    const nextPrefs: RailPreferences = { ...prefs, config: nextConfig };
    onPrefsChange(nextPrefs);
    void updateRailConfig(nextConfig);
  };

  const toggleTabVisibility = (id: RailTabId) => {
    const currentlyOn = visibleTabs[id];
    const onCount = Object.values(visibleTabs).filter(Boolean).length;
    if (currentlyOn && onCount <= 1) {
      flash("Keep at least one tab visible");
      return;
    }
    onPrefsChange({
      ...prefs,
      visibleTabs: { ...visibleTabs, [id]: !currentlyOn },
    });
  };

  const handleOpenSession = async (session: LiveAgentSession) => {
    const key = `${session.source}:${session.sessionId}`;
    setSelectedSessionKey(key);
    setSelectedSession(session);
    setTranscriptLoading(true);
    setTranscript([]);
    const res = await fetchSessionTranscript(session.source, session.sessionId);
    setTranscriptLoading(false);
    if (res.ok) {
      setTranscript(res.entries);
    } else {
      setTranscript([{ role: "info", text: res.error, time: shortClock() }]);
    }
  };

  const handleNewThread = (target:QuickCommandTarget = chatTarget) => {
    const id = `t-${Date.now()}`;
    const thread: ChatThread = {
      id,
      title: `Chat ${threads.length + 1}`,
      target,
      messages: [],
    };
    setThreads((prev) => [thread, ...prev]);
    setActiveThreadId(id);
    setSelectedSessionKey(null);
    setSelectedSession(null);
  };

  const dispatchMessage = async (rawText: string, target: QuickCommandTarget, cwd?: string, source = activeThread, fresh = false, access = defaultPolicy) => {
    const text = rawText.trim();
    if (!text) return;
    const root = cwd ?? activeRepoRoot ?? undefined;
    if (!fresh && source?.state === "running") return;
    const reuse = !fresh && source && (!source.messages.length ||
      (source.target === target && source.cwd === root && (source.session || target === "shell")));
    const thread = reuse && source ? source : DEFAULT_THREAD();
    const effective = thread.policy ?? access;
    const id = thread.id;
    const start = Date.now();
    const user: ChatMessage = { id: "u-" + start, role: "user", text, target, timestamp: shortClock() };
    const reply: ChatMessage = { id: "a-" + start, role: "assistant", text: "", target, timestamp: shortClock() };
    const next: ChatThread = { ...thread, state:"running", updated:start, seen:false, policy:effective, detail:"Starting…", cwd: root, target, title: thread.messages.length ? thread.title : text.slice(0, 56),
      messages: [...thread.messages, user, reply] };
    setThreads(prev => [next, ...prev.filter(t => t.id !== id)]);
    setActiveThreadId(id);
    setSelectedSessionKey(null);
    setSelectedSession(null);
    setChatSettings(false);
    if (visibleTabs.chats && (!fresh || !fleetMode)) setActiveTab("chats");
    let finalState: ChatThread["state"] = "failure";
    let sessionId = thread.session;
    const update = (patch: Partial<ChatMessage>, session?: string, detail?: string) =>
      setThreads(prev => prev.map(t => t.id !== id ? t : {
        ...t, updated: Date.now(), detail: detail || t.detail, session: session || t.session,
        messages: t.messages.map(m => m.id === reply.id ? { ...m, ...patch } : m),
      }));
    let output = "";
    try {
      if (target === "shell") {
        const res = await runQuickCommand(text, target, root);
        if (!res.ok) throw new Error(res.error);
        finalState = res.result.ok ? "complete" : "failure";
        update({text: res.result.stdout || res.result.stderr || "(no output)", ok: res.result.ok});
      } else {
        await streamChat(target, text, root, thread.session, event => {
          if (event.session) sessionId = event.session;
          if (event.delta) output += event.delta;
          update({text:output, ...(event.tokens != null && {tokens:event.tokens}), ...(event.cost != null && {cost:event.cost})}, event.session, event.status);
        }, { id, ...effective });
        finalState = outcome(true, output, Boolean(sessionId));
        update({ ok: true });
      }
    } catch (e) {
      if (String(e).startsWith("Stopped")) finalState = "stopped";
      update({text: output + (output ? "\n" : "") + String(e), ok: false});
    } finally {
      update({ durationMs: Date.now() - start });
      setThreads(prev => prev.map(t => t.id === id ? { ...t, state: finalState, updated: Date.now() } : t));
      if (finalState !== "stopped" && target !== "shell") notify(finalState);
    }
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
      flash(n ? "Stop requested for " + n + " run(s)" : "No matching active runs");
    } catch (err) { flash(String(err)); }
  };

  const handleChatSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!chatInput.trim() || chatSending) return;
    const msg = chatInput;
    setChatInput("");
    await dispatchMessage(msg, chatTarget);
  };

  const handleResolve = async (id: string, approved: boolean) => {
    setBusyKey(id);
    const note = replyNotes[id]?.trim() || undefined;
    const res = await resolveEscalationViaDaemon(id, approved, note);
    setBusyKey(null);
    if (res.ok) {
      setQuestions((prev) => prev.filter((q) => q.id !== id));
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
      if (!fleet.length || fleet.length + managed.length > 8 || fleet.some(agent => !installed.includes(agent))) {
        flash("Choose installed agents within the eight-run limit.");
        return;
      }
      setShowSpawn(false);
      setSpawnPrompt("");
      setFleetMode(false);
      setFleet([]);
      await Promise.allSettled(fleet.map(target => dispatchMessage(spawnPrompt,target,activeRepoRoot ?? undefined,undefined,true,defaultPolicy)));
      return;
    }
    if (dependency) {
      changeQueue(crypto.randomUUID(), {parent: dependency, target: spawnTarget, prompt: spawnPrompt.trim(), paused:false});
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
  const openTools = () => {setPanel("tools");setChatSettings(false);setSettingsOpen(false);};
  const observed = (activity?.agentSessions ?? []).filter(s => s.status === "active" && !threads.some(t=>t.session===s.sessionId));
  const activeProjectName = activeRepoRoot
    ? folderName(activeRepoRoot)
    : gitDetails?.root
      ? folderName(gitDetails.root)
      : "No project";
  const activeBranch = gitDetails?.branch || (activity?.git?.root === activeRepoRoot ? activity?.git?.branch : "") || "";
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
      onKeyDown={e => { if (e.key === "Escape" && panel) {e.preventDefault();setPanel(null);} }}
      className={cn(
        "deck flex h-full flex-col overflow-hidden text-[13px] shadow-2xl select-text",
        shellCls,
        roundedEdge,
        className,
      )}
      style={{ width: mode === "rail" ? config.width : "100%" }}
      data-attention={attentionCount > 0}
    >
      {/* Header — 1 clean row */}
      <header
        data-tauri-drag-region={mode === "popout" ? true : undefined}
        className={cn("flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2", borderCls)}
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
            <Icon name="plug" className="size-4"/>{tools.inventory.running.length > 0 && <span/>}
          </button>
          {mode === "rail" && onTogglePin ? (
            <button
              type="button"
              aria-label={pinned ? "Unpin rail" : "Pin rail open"}
              title={pinned ? "Unpin rail" : "Pin open"}
              onClick={onTogglePin}
              className={cn("rounded p-1 transition-colors", hoverBg, pinned ? accentText : mutedCls)}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          ) : null}
          {mode === "rail" ? (
            <button
              type="button"
              aria-label="Pop out window"
              title="Pop out"
              onClick={() => { if (isTauriRuntime()) void openPopoutWindow(activeTab).then(() => onClose?.()); }}
              className={cn("rounded p-1 transition-colors", hoverBg, mutedCls)}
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
              className={cn("rounded p-1 transition-colors", hoverBg, popoutOnTop ? accentText : mutedCls)}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          )}
          <button
            type="button"
            aria-label="Rail settings"
            aria-pressed={settingsOpen}
            title="Settings"
            onClick={() => {setPanel(null);setSettingsOpen(o => !o);}}
            className={cn("rounded p-1 transition-colors", hoverBg, settingsOpen ? accentText : mutedCls)}
          >
            <Icon name="settings" className="h-3.5 w-3.5" />
          </button>
          {onClose ? (
            <button
              type="button"
              aria-label="Collapse rail"
              onClick={onClose}
              className={cn("rounded p-1 transition-colors", hoverBg, mutedCls)}
            >
              <Icon name="x" className="h-3.5 w-3.5" />
            </button>
          ) : null}
        </div>
      </header>

      {/* Toast feedback strip */}
      {toast ? (
        <div className={cn("shrink-0 border-b px-3 py-1 font-mono text-[12px]", borderCls, subtleBg, accentText)}>
          {toast}
        </div>
      ) : null}

      {/* Main body: either inline Settings or Tabbed Workspace */}
      {panel === "tools" ?
        <Connections tools={tools} draft={chatInput} back={()=>setPanel(null)}
          github={()=>{setPanel(null);setActiveTab("deploy");}}
          select={target=>{setChatTarget(target);setPanel(null);if (chatSending) handleNewThread(target);flash(target + " selected");}}/>
        : panel === "review" && gitDetails ?
        <Review git={gitDetails} back={()=>setPanel(null)} refresh={()=>void refreshGit(activeRepoRoot)}
          draft={text=>{
            if (!showChatbox) {flash("Enable the composer in Settings first.");return;}
            setChatInput(prev=>prev ? prev+"\n\n"+text : text);
            if (chatTarget === "shell") setChatTarget("codex");
            setPanel(null);setActiveTab("chats");setSelectedSession(null);setSelectedSessionKey(null);
            flash("Draft prepared. Check the destination before sending.");
          }}/>
        : settingsOpen ? (
        <div className="flex-1 space-y-4 overflow-y-auto px-3.5 py-3 text-[13px]">
          <div className="flex items-center justify-between">
            <span className="font-semibold tracking-tight">Settings</span>
            <button
              type="button"
              onClick={() => setSettingsOpen(false)}
              className={cn("text-[12px] underline-offset-2 hover:underline", mutedCls)}
            >
              Back
            </button>
          </div>

          <section className="space-y-1.5">
            <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
              Trigger Style
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {(["hover", "click"] as RailTrigger[]).map((t) => (
                <button
                  key={t}
                  type="button"
                  aria-pressed={config.trigger === t}
                  data-testid={`trigger-${t}`}
                  onClick={() => patchConfig({ trigger: t })}
                  className={cn(
                    "rounded-md border px-2.5 py-1.5 text-left transition-colors",
                    config.trigger === t ? cn("border-current", accentText, subtleBg) : cn(borderCls, hoverBg),
                  )}
                >
                  {t === "hover" ? "Hover on edge" : "Click to open"}
                </button>
              ))}
            </div>
          </section>

          <section className="space-y-1.5">
            <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
              Screen Edge
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {(["left", "right"] as RailSide[]).map((s) => (
                <button
                  key={s}
                  type="button"
                  aria-pressed={config.side === s}
                  data-testid={`side-${s}`}
                  onClick={() => patchConfig({ side: s })}
                  className={cn(
                    "rounded-md border px-2.5 py-1.5 text-left capitalize transition-colors",
                    config.side === s ? cn("border-current", accentText, subtleBg) : cn(borderCls, hoverBg),
                  )}
                >
                  {s} edge
                </button>
              ))}
            </div>
          </section>

          <section className="space-y-1.5">
            <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
              Handle Style
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {(["minimal", "strip"] as RailHandleStyle[]).map((h) => (
                <button
                  key={h}
                  type="button"
                  aria-pressed={config.handleStyle === h}
                  onClick={() => patchConfig({ handleStyle: h })}
                  className={cn(
                    "rounded-md border px-2.5 py-1.5 text-left transition-colors",
                    config.handleStyle === h ? cn("border-current", accentText, subtleBg) : cn(borderCls, hoverBg),
                  )}
                >
                  {h === "minimal" ? "Minimal line" : "Icon strip"}
                </button>
              ))}
            </div>
          </section>

          <section className="space-y-1.5">
            <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
              Appearance
            </div>
            <div className="grid grid-cols-3 gap-1.5">
              {(["obsidian", "glass", "paper"] as RailTheme[]).map((th) => (
                <button
                  key={th}
                  type="button"
                  aria-pressed={config.theme === th}
                  onClick={() => patchConfig({ theme: th })}
                  className={cn(
                    "rounded-md border px-2 py-1.5 capitalize transition-colors",
                    config.theme === th ? cn("border-current", accentText, subtleBg) : cn(borderCls, hoverBg),
                  )}
                >
                  {th}
                </button>
              ))}
            </div>
          </section>

          <section className="space-y-1.5">
            <div className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
              Visible Tabs &amp; Modules
            </div>
            <div className={cn("divide-y rounded-md border", borderCls, divideCls)}>
              {TAB_META.map((tab) => (
                <label
                  key={tab.id}
                  className="flex cursor-pointer items-center justify-between px-2.5 py-1.5"
                >
                  <span className="flex items-center gap-2">
                    <Icon name={tab.icon} className={cn("h-3 w-3", mutedCls)} />
                    <span>{tab.label}</span>
                  </span>
                  <input
                    type="checkbox"
                    checked={visibleTabs[tab.id]}
                    data-testid={`toggle-tab-${tab.id}`}
                    onChange={() => toggleTabVisibility(tab.id)}
                  />
                </label>
              ))}
              <label className="flex cursor-pointer items-center justify-between px-2.5 py-1.5">
                <span className="flex items-center gap-2">
                  <Icon name="send" className={cn("h-3 w-3", mutedCls)} />
                  <span>Bottom Chatbox</span>
                </span>
                <input
                  type="checkbox"
                  checked={showChatbox}
                  onChange={() => onPrefsChange({ ...prefs, showChatbox: !showChatbox })}
                />
              </label>
            </div>
          </section>

          <section className="space-y-1">
            <div className="flex items-center justify-between text-[12px]">
              <span className={mutedCls}>Width</span>
              <span className="font-mono">{config.width}px</span>
            </div>
            <input
              type="range"
              min={320}
              max={480}
              step={10}
              value={config.width}
              onChange={(e) => patchConfig({ width: Number(e.target.value) })}
              className="h-1.5 w-full cursor-pointer"
            />
          </section>

          <button className="link-action" onClick={openTools}>Manage connections →</button>
          {mode === "rail" && <label className="between">Summon with Ctrl / ⌘ + Shift + Space
            <input type="checkbox" checked={shortcut} onChange={e => void changeShortcut(e.target.checked)}/>
          </label>}
          <label className="between">Play attention sound
            <input type="checkbox" checked={sound} onChange={e => {
              setSound(e.target.checked);
              localStorage.setItem("fd.sound", e.target.checked ? "on" : "off");
            }}/>
          </label>
          <button className="link-action" onClick={() => void attentionSound(false,true)}>Preview sound</button>
          <label className="between">Desktop notifications
            <input type="checkbox" checked={notifications} onChange={e => {
              setNotifications(e.target.checked);
              localStorage.setItem("fd.notify", e.target.checked ? "on" : "off");
            }}/>
          </label>
          <section className="space-y-2">
            <strong>FormaDeck Pro · Sandbox</strong>
            <p>US$12 / month · Test checkout only. Local chat stays free.</p>
            <button className="rounded-lg border px-3 py-2" onClick={async () => {
              const result = await openLocalUrlNative("http://127.0.0.1:4242/");
              if (!result.ok) flash(result.error ?? "Cannot open checkout.");
            }}>Open local Stripe test checkout</button>
            <p className={mutedCls}>Requires the local billing server on port 4242.</p>
          </section>
          <div className={cn("border-t pt-3", borderCls)}>
            <button
              type="button"
              onClick={() => void quitAppNative()}
              className={cn(
                "flex w-full items-center justify-center gap-1.5 rounded-md border px-2.5 py-1.5 text-[13px] text-[#ff6b6b] transition-colors",
                borderCls,
                hoverBg,
              )}
            >
              <Icon name="power" className="h-3 w-3" />
              <span>Quit FormaDeck</span>
            </button>
          </div>
        </div>
      ) : (
        <>
          <div className="workspace">
            <div className="min-w-0 flex-1">
              {projects.length === 0 && <strong>{activeProjectName}</strong>}
              {projects.length > 0 && <select aria-label="Switch project" value={activeRepoRoot ?? ""} onChange={e => {
              setActiveRepoRoot(e.target.value);
              setGitDetails(null);
              setSelectedDiffFile(null);
            }}>
              {!projects.some(p => p.path === activeRepoRoot) && <option value={activeRepoRoot ?? ""}>{activeProjectName}</option>}
              {projects.map(p => <option key={p.path} value={p.path}>{p.name}</option>)}
              </select>}
              <p className="truncate">{isTauriRuntime() ? activeBranch || "No branch selected" : "Browser preview · Desktop tools offline"}</p>
            </div>
            {gitDetails && changes && <button className="change-count" onClick={()=>setPanel("review")} aria-label="Review workspace changes">
              <Icon name="branch" className="size-4"/>{gitDetails.files.length} files <em>+{changes.plus}</em> <i>−{changes.minus}</i>
            </button>}
          </div>
          <nav
            role="tablist"
            aria-label="Command rail sections"
            className={cn("flex shrink-0 items-center border-b px-2", borderCls)}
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
                    selected ? "" : mutedCls,
                    hoverBg,
                  )}
                >
                  <Icon name={tab.icon} className="h-3 w-3" />
                  <span>{tab.label}</span>
                  {badgeCount > 0 ? (
                    <span className={cn("font-mono text-[12px]", tab.id === "tasks" && questions.length > 0 ? "text-[#f5b955]" : mutedCls)}>
                      {badgeCount}
                    </span>
                  ) : null}
                  {selected ? (
                    <span className={cn("absolute bottom-0 left-2 right-2 h-[1.5px] rounded-full", accentLine)} />
                  ) : null}
                </button>
              );
            })}
          </nav>

          {/* Active tab content */}
          <div className={cn("rail-body flex-1 overflow-y-auto", largeText && activeTab === "chats" && "large-chat")}>
            {activeTab === "projects" ? (
              <div className={cn("divide-y", divideCls)}>
                {visibleTabs.tasks && questions.length > 0 && (
                  <button className="attention" onClick={() => setActiveTab("tasks")}>Review pending approvals ({questions.length}) →</button>
                )}
                {visibleTabs.chats && activity?.agentSessions.some(a => a.status === "active") && <section>
                  <h3 className="px-3 py-2">Active agents</h3>
                  {activity.agentSessions.filter(a => a.status === "active").slice(0,3).map(a =>
                    <button key={a.source + a.sessionId} className="agent" onClick={() => { setActiveTab("chats"); void handleOpenSession(a); }}>
                      <b>{a.source}</b><span className="truncate">{a.summary}</span>{formatAge(a.updatedSecsAgo)}
                    </button>)}
                </section>}
                <section>
                  <div className="flex items-center justify-between px-3 py-1.5">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      Projects
                    </span>
                    <button
                      type="button"
                      aria-label="Refresh projects"
                      onClick={() => {
                        void refreshProjects();
                        void refreshGit(activeRepoRoot);
                      }}
                      className={cn("rounded p-0.5", hoverBg, mutedCls)}
                    >
                      <Icon name="refresh" className="h-3 w-3" />
                    </button>
                  </div>
                  {projects.length === 0 ? (
                    <p className={cn("px-3 pb-2.5 text-[13px]", mutedCls)}>
                      No local git repositories discovered yet.
                    </p>
                  ) : (
                    <ul className={cn("divide-y", divideCls)}>
                      {projects.map((p) => {
                        const active =
                          activeRepoRoot?.toLowerCase().replace(/\\/g, "/") ===
                          p.path.toLowerCase().replace(/\\/g, "/");
                        return (
                          <li key={p.path}>
                            <button
                              type="button"
                              onClick={() => {
                                setActiveRepoRoot(p.path);
                                setSelectedDiffFile(null);
                              }}
                              className={cn(
                                "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                                active ? subtleBg : hoverBg,
                              )}
                            >
                              <div className="min-w-0">
                                <div className="flex items-center gap-1.5">
                                  <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", active ? accentLine : "bg-transparent")} />
                                  <span className="truncate font-medium">{p.name}</span>
                                </div>
                                {p.lastCommit ? (
                                  <div className={cn("truncate pl-3 text-[12px]", mutedCls)}>
                                    {p.lastCommit}
                                  </div>
                                ) : null}
                              </div>
                              <div className="flex shrink-0 items-center gap-2 font-mono text-[12px]">
                                <span className={mutedCls}>{p.branch}</span>
                                {p.changedFiles > 0 ? (
                                  <span className="text-[#f5b955]">{p.changedFiles}</span>
                                ) : null}
                              </div>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </section>

                {/* Worktrees */}
                <section className="px-3 py-2">
                  <div className="mb-1.5 flex items-center justify-between">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      Worktrees ({gitDetails?.worktrees.length ?? 0})
                    </span>
                    <button
                      type="button"
                      onClick={() => setShowWtForm((v) => !v)}
                      className={cn("flex items-center gap-0.5 text-[12px]", accentText)}
                    >
                      <Icon name="plus" className="h-3 w-3" />
                      <span>New</span>
                    </button>
                  </div>
                  {showWtForm ? (
                    <form onSubmit={(e) => void handleCreateWorktree(e)} className="mb-2 flex gap-1.5">
                      <input
                        value={newWtBranch}
                        onChange={(e) => setNewWtBranch(e.target.value)}
                        placeholder="feat/my-branch"
                        className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 font-mono text-[12px] focus:outline-none", borderCls)}
                      />
                      <button
                        type="submit"
                        disabled={busyKey === "wt-new"}
                        className={cn("rounded px-2 py-1 text-[12px] font-medium text-[#0b0d11]", accentLine)}
                      >
                        Add
                      </button>
                    </form>
                  ) : null}
                  <div className="space-y-1">
                    {(gitDetails?.worktrees ?? []).map((wt) => (
                      <div key={wt.path} className="flex items-center justify-between gap-2 text-[13px]">
                        <button
                          type="button"
                          onClick={() => setActiveRepoRoot(wt.path)}
                          className="flex min-w-0 items-center gap-1.5 truncate text-left hover:underline"
                        >
                          <Icon name="branch" className={cn("h-3 w-3 shrink-0", wt.isMain ? accentText : mutedCls)} />
                          <span className="truncate font-mono text-[12px]">{wt.branch}</span>
                          <span className={cn("font-mono text-[12px]", mutedCls)}>{wt.head}</span>
                        </button>
                        {!wt.isMain ? (
                          <button
                            type="button"
                            aria-label={`Remove ${wt.branch}`}
                            onClick={() => {
                              void (async () => {
                                const res = await removeGitWorktree(activeRepoRoot, wt.path);
                                flash(res.ok ? `Removed ${wt.branch}` : (res.error ?? "Failed"));
                                if (res.ok) void refreshGit(activeRepoRoot);
                              })();
                            }}
                            className={cn("rounded p-0.5 hover:text-[#ff6b6b]", mutedCls)}
                          >
                            <Icon name="trash" className="h-3 w-3" />
                          </button>
                        ) : null}
                      </div>
                    ))}
                  </div>
                </section>

                {/* Changed files & inline diff + commit */}
                <section className="px-3 py-2">
                  <div className="mb-1.5 flex items-center justify-between">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      Changes ({gitDetails?.files.length ?? 0})
                    </span>
                  </div>
                  {(gitDetails?.files.length ?? 0) === 0 ? (
                    <p className={cn("text-[13px]", mutedCls)}>{gitDetails ? "Working tree clean." : "Git status unavailable."}</p>
                  ) : (
                    <>
                      <ul className={cn("divide-y", divideCls)}>
                        {(gitDetails?.files ?? []).map((file) => {
                          const open = selectedDiffFile === file.path;
                          return (
                            <li key={file.path} className="py-1">
                              <button
                                type="button"
                                onClick={() => void handleViewDiff(file.path)}
                                className="flex w-full items-center justify-between gap-2 text-left"
                              >
                                <span className="min-w-0 truncate font-mono text-[12px]">
                                  {file.path}
                                </span>
                                <span className="flex shrink-0 items-center gap-1.5 font-mono text-[12px]">
                                  {file.added > 0 ? <span className="text-[#4ade80]">+{file.added}</span> : null}
                                  {file.removed > 0 ? <span className="text-[#ff6b6b]">-{file.removed}</span> : null}
                                  <span className={mutedCls}>{file.status}</span>
                                </span>
                              </button>
                              {open ? (
                                <Diff text={diffLoading ? "Loading diff…" : fileDiffText}/>
                              ) : null}
                            </li>
                          );
                        })}
                      </ul>
                      <form onSubmit={(e) => void handleCommit(e)} className="mt-2 flex gap-1.5">
                        <input
                          value={commitMsg}
                          onChange={(e) => setCommitMsg(e.target.value)}
                          placeholder="Commit message…"
                          className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 text-[13px] focus:outline-none", borderCls)}
                        />
                        <button
                          type="submit"
                          disabled={busyKey === "commit" || !commitMsg.trim()}
                          className={cn("rounded border px-2 py-1 text-[12px] font-medium disabled:opacity-40", borderCls, hoverBg)}
                        >
                          Commit all
                        </button>
                      </form>
                    </>
                  )}
                </section>
              </div>
            ) : null}

            {activeTab === "chats" ? (
              <div className={cn("flex h-full flex-col divide-y", divideCls)}>
                {/* Chats list (local threads + live agent sessions) */}
                <div className="max-h-[31%] shrink-0 overflow-y-auto">
                  <div className="flex items-center justify-between px-3 py-1.5">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      Conversations
                    </span>
                    <button
                      type="button"
                      onClick={()=>handleNewThread()}
                      className={cn("flex items-center gap-0.5 text-[12px]", accentText)}
                    >
                      <Icon name="plus" className="h-3 w-3" />
                      <span>New</span>
                    </button>
                  </div>
                  <ul className={cn("divide-y", divideCls)}>
                    {threads.map((th) => {
                      const active = !selectedSessionKey && th.id === activeThread?.id;
                      return (
                        <li key={th.id}>
                          <button
                            type="button"
                            onClick={() => {
                              setSelectedSessionKey(null);
                              setSelectedSession(null);
                              setActiveThreadId(th.id);
                              if (th.cwd) setActiveRepoRoot(th.cwd);
                            }}
                            className={cn(
                              "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                              active ? subtleBg : hoverBg,
                            )}
                          >
                            <span className="truncate font-medium">{th.title}</span>
                            <span className={cn("shrink-0 font-mono text-[12px]", mutedCls)}>
                              {th.target} · {th.state ? statusLabel[th.state] : "New"}
                            </span>
                          </button>
                        </li>
                      );
                    })}
                    {(activity?.agentSessions ?? []).map((s) => {
                      const key = `${s.source}:${s.sessionId}`;
                      const active = selectedSessionKey === key;
                      return (
                        <li key={key}>
                          <button
                            type="button"
                            onClick={() => void handleOpenSession(s)}
                            className={cn(
                              "flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition-colors",
                              active ? subtleBg : hoverBg,
                            )}
                          >
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", s.status === "active" ? "bg-[#4ade80]" : "bg-[#64748b]")} />
                                <span className="truncate font-medium">{s.source}</span>
                                <span className={cn("font-mono text-[12px]", mutedCls)}>{s.sessionId}</span>
                              </div>
                              <div className={cn("truncate pl-3 text-[12px]", mutedCls)}>{s.summary}</div>
                            </div>
                            <span className={cn("shrink-0 font-mono text-[12px]", mutedCls)}>
                              {formatAge(s.updatedSecsAgo)}
                            </span>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                </div>

                {/* Chat info + transcript or active thread messages */}
                <div className="flex-1 overflow-y-auto px-3 py-2">
                  {selectedSession ? (
                    <div className="space-y-2">
                      <div className={cn("flex items-center justify-between border-b pb-1.5 text-[12px]", borderCls)}>
                        <div className="min-w-0">
                          <span className="font-semibold">{selectedSession.source}</span>
                          <span className={cn("ml-1.5 font-mono text-[12px]", mutedCls)}>
                            {selectedSession.workspace} · {selectedSession.status}
                          </span>
                        </div>
                        <button
                          type="button"
                          onClick={() => void focusAppWindow(selectedSession.source)}
                          className={cn("shrink-0 text-[12px] hover:underline", accentText)}
                        >
                          Focus
                        </button>
                      </div>
                      {transcriptLoading ? (
                        <p className={cn("text-[13px]", mutedCls)}>Loading transcript…</p>
                      ) : (
                        <div className="space-y-1.5">
                          {transcript.map((entry, idx) => (
                            <div key={idx} className="text-[12px]">
                              <div className={cn("flex items-center justify-between font-mono text-[12px]", mutedCls)}>
                                <span>{entry.role}</span>
                                <span>{entry.time}</span>
                              </div>
                              <p className="leading-snug">{entry.text}</p>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  ) : (
                    <div className="space-y-2">
                      {(activeThread?.messages.length ?? 0) === 0 ? (
                        <p className={cn("text-[13px]", mutedCls)}>
                          Send a message below to run a command or prompt {chatTarget} in {activeProjectName}.
                        </p>
                      ) : (
                        activeThread?.messages.map((m) => (
                          <div key={m.id} className={"message " + m.role}>
                            <div className={cn("flex items-center justify-between font-mono text-[12px]", mutedCls)}>
                              <span>
                                {m.role === "user" ? `you → ${m.target}` : m.target}
                                {m.cost !== undefined ? " · $" + m.cost.toFixed(4) : ""}
                                {m.tokens !== undefined ? " · " + m.tokens + " output tokens" : ""}
                                {m.durationMs !== undefined ? ` · ${m.durationMs}ms` : ""}
                              </span>
                              <span>{m.timestamp}</span>
                            </div>
                            <pre
                              className={cn(
                                "whitespace-pre-wrap break-words rounded border px-2 py-1.5 font-mono text-[12px] leading-relaxed",
                                borderCls,
                                m.role === "user" ? subtleBg : "bg-transparent",
                                m.ok === false && "text-[#ff8f8f]",
                              )}
                            >
                              {m.text}
                            </pre>
                          </div>
                        ))
                      )}
                      {activeThread?.state === "running" ? (
                        <p className={cn("font-mono text-[12px]", accentText)}>{activeThread.detail}</p>
                      ) : null}
                      <div ref={chatEndRef} />
                    </div>
                  )}
                </div>
              </div>
            ) : null}

            {activeTab === "tasks" ? (
              <div className={cn("divide-y", divideCls)}>
                <section className="inbox-head">
                  <div className="min-w-0">
                    <h2>{attentionCount ? attentionCount + (attentionCount === 1 ? " decision" : " decisions") : managed.length ? "In progress" : "Inbox clear"}</h2>
                    <small>{managed.length} managed · {observed.length} observed</small>
                  </div>
                  <button className="primary" onClick={() => {setShowSpawn(v=>!v);setPolicy(defaultPolicy);setFleetMode(false);setFleet([]);setDependency("");}}>
                    {showSpawn ? "Cancel" : "＋ New task"}
                  </button>
                </section>
                {!showSpawn && [...waiting, ...failures].map(t => (
                  <section key={t.id} className="request">
                    <div className="between"><b>{t.target} · {t.state === "question" ? "Question" : "Failed"}</b>
                      <button onClick={() => setThreads(prev => prev.map(row => row.id === t.id ? {...row, seen:true, updated:Date.now()} : row))}>Dismiss</button></div>
                    <small>{t.cwd ?? t.title}</small>
                    <p>{t.messages[t.messages.length - 1]?.text}</p>
                    {t.state === "question" ? <form onSubmit={e => {
                      e.preventDefault();
                      const answer = replyNotes[t.id]?.trim();
                      if (!answer || !t.session) return;
                      if (t.cwd !== (activeRepoRoot ?? undefined) && !t.cwd) {flash("Return to the original workspace first.");return;}
                      setReplyNotes(prev => ({...prev, [t.id]:""}));
                      setActiveRepoRoot(t.cwd ?? null);
                      void dispatchMessage(answer,t.target,t.cwd,t);
                    }}>
                      <textarea aria-label={"Reply to " + t.target} placeholder="Write a reply…" value={replyNotes[t.id] ?? ""}
                        onChange={e => setReplyNotes(prev => ({...prev,[t.id]:e.target.value}))}/>
                      <div className="between"><small>Resume {t.target} · {t.policy?.writable ? "Workspace write" : t.target === "codex" ? "Read only" : t.policy?.plan ? "Plan mode" : "CLI policy"}</small>
                        <button className="primary" disabled={!replyNotes[t.id]?.trim()}>Send reply ↑</button></div>
                    </form> : <button onClick={() => openThread(t)}>View conversation →</button>}
                  </section>
                ))}
                {!showSpawn && Object.entries(queue).map(([key,item]) => {
                  const parent = threads.find(t => t.id === item.parent);
                  return <ReviewHandoff key={key} item={item} parent={parent}
                    change={value => changeQueue(key,value)}
                    launch={prompt => {
                      if (!parent?.cwd || parent.state !== "complete" || localStorage.getItem("fd.queue") !== JSON.stringify(queue)) {
                        flash("Check the original workspace and queue before launching.");
                        return;
                      }
                      changeQueue(key,null);
                      setActiveRepoRoot(parent.cwd);
                      void dispatchMessage(prompt,item.target,parent.cwd,undefined,true);
                    }}/>;
                })}
                {/* Pending approvals */}
                <section className={cn("px-3 py-2",!showSpawn && !questions.length && "sr-only")}>
                  <div className="mb-1.5 flex items-center justify-between">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      {showSpawn ? "Launch a managed task" : "Permissions"}
                    </span>
                  </div>
                  {showSpawn ? (
                    <form onSubmit={(e) => void handleSpawnTask(e)} className={cn("launcher mb-2 space-y-1.5 rounded border p-2", borderCls, subtleBg)}>
                      <div className="switcher">
                        <button type="button" aria-pressed={!fleetMode} onClick={()=>setFleetMode(false)}>Single agent</button>
                        <button type="button" aria-pressed={fleetMode} onClick={()=>{setFleetMode(true);setDependency("");setSpawnBranch("");}}>Parallel review</button>
                      </div>
                      {fleetMode ? <fieldset className="fleet-options">
                        {installed.length ? installed.map(agent=><label key={agent}>
                          <input type="checkbox" checked={fleet.includes(agent)}
                            onChange={e=>setFleet(prev=>e.target.checked ? [...prev,agent] : prev.filter(a=>a!==agent))}/> {agent}
                        </label>) : <button type="button" onClick={openTools}>Find installed agents →</button>}
                        <p className="detail">Each selected agent receives this task in the same folder. Codex is read only. Other CLIs use their own permissions. Each run has a 3 minute limit and can incur charges.</p>
                      </fieldset> : <div className="flex gap-1.5">
                        <select
                          value={spawnTarget}
                          onChange={(e) => {setSpawnTarget(e.target.value as QuickCommandTarget);setPolicy(defaultPolicy);}}
                          className={cn("rounded border bg-transparent px-1.5 py-1 text-[12px]", borderCls)}
                        >
                          {TARGET_OPTIONS.filter(t => t !== "shell").map((opt) => (
                            <option key={opt} value={opt} className="bg-[#12151c] text-white">
                              {opt}
                            </option>
                          ))}
                        </select>
                        <input
                          disabled={Boolean(dependency)}
                          value={spawnBranch}
                          onChange={(e) => setSpawnBranch(e.target.value)}
                          placeholder="Optional new branch"
                          className={cn("min-w-0 flex-1 rounded border bg-transparent px-2 py-1 font-mono text-[12px]", borderCls)}
                        />
                      </div>}
                      <textarea rows={3}
                        value={spawnPrompt}
                        onChange={(e) => setSpawnPrompt(e.target.value)}
                        placeholder="Describe the task…"
                        className={cn("w-full rounded border bg-transparent px-2 py-1 text-[13px]", borderCls)}
                      />
                      {!fleetMode && <>
                      <label className="between">Start
                        <select aria-label="Task dependency" value={dependency} onChange={e => {setDependency(e.target.value);setPolicy(defaultPolicy);setSpawnBranch("");}}>
                          <option value="">Now</option>
                          {threads.filter(t => t.cwd && t.target !== "shell" && (t.state === "running" || t.state === "complete" || t.state === "question")).map(t =>
                            <option key={t.id} value={t.id}>After {t.target} · {t.title}</option>)}
                        </select>
                      </label>
                      {!dependency && <div className="between">
                        {spawnTarget === "claude" ? <select aria-label="Claude permissions" value={policy.plan ? "plan" : "default"} onChange={e=>setPolicy({...policy,plan:e.target.value==="plan"})}>
                          <option value="default">CLI policy</option><option value="plan">Plan mode</option>
                        </select> : <select aria-label="Task access" disabled={spawnTarget !== "codex"} value={spawnTarget === "codex" ? String(policy.writable) : "cli"}
                          onChange={e => setPolicy({...policy, writable:e.target.value === "true"})}>
                          {spawnTarget === "codex" ? <><option value="false">Read only</option><option value="true">Workspace write</option></> : <option value="cli">CLI policy</option>}
                        </select>}
                        <select aria-label="Runtime limit" value={policy.timeout} onChange={e => setPolicy({...policy,timeout:Number(e.target.value)})}>
                          {[1,3,10,30].map(n => <option key={n} value={60*n}>{n} min limit</option>)}
                        </select>
                      </div>}
                      {!dependency && spawnTarget==="claude" && <label className="between">Estimated spend per turn
                        <select aria-label="Claude estimated limit" value={policy.budget ?? ""} onChange={e=>setPolicy({...policy,budget:Number(e.target.value)||undefined})}>
                          <option value="">No limit</option>
                          {[1,3,5,10,25].map(n=><option key={n} value={n}>USD {n}</option>)}
                        </select>
                      </label>}
                      <p className="detail">{dependency ? "Review before launch in the parent workspace. No automatic sharing." : spawnTarget === "codex" ? "Applies to this Codex session, including replies." : spawnTarget === "claude" ? "Claude estimates spend. Actual cost can exceed the limit, which resets on each reply." : "File and network access follow your local CLI configuration."}</p>
                      </>}
                      <button
                        type="submit"
                        disabled={busyKey === "spawn" || !spawnPrompt.trim() || (fleetMode && !fleet.length)}
                        className={cn("w-full rounded py-1 text-[12px] font-medium text-[#0b0d11] disabled:opacity-40", accentLine)}
                      >
                        {fleetMode ? "Launch " + fleet.length + " agents" : dependency ? "Queue for review" : "Run Task"}
                      </button>
                    </form>
                  ) : null}
                  {questions.length === 0 ? (
                    <p className={cn("text-[13px]", mutedCls)}>No pending approvals.</p>
                  ) : (
                    <div className="space-y-2">
                      {questions.map((q) => (
                        <div key={q.id} className={cn("space-y-1.5 rounded border p-2", borderCls, subtleBg)}>
                          <div className="space-y-1 break-words text-[12px]">
                            <span className="block font-semibold text-[#f5b955]">{q.agent}</span>
                            <span className={cn("font-mono text-[12px]", mutedCls)}>{q.detail}</span>
                          </div>
                          <p className="text-[13px] leading-snug">{q.question}</p>
                          <small>{q.source} · {q.id}</small>
                          <input
                            value={replyNotes[q.id] ?? ""}
                            onChange={(e) => setReplyNotes((prev) => ({ ...prev, [q.id]: e.target.value }))}
                            placeholder="Optional note…"
                            className={cn("w-full rounded border bg-transparent px-2 py-1 text-[12px]", borderCls)}
                          />
                          <div className="flex gap-1.5">
                            <button
                              type="button"
                              disabled={busyKey === q.id}
                              onClick={() => void handleResolve(q.id, true)}
                              className="flex-1 rounded bg-[#4ade80]/20 py-1 text-[12px] font-medium text-[#4ade80] hover:bg-[#4ade80]/30"
                            >
                              Allow once
                            </button>
                            <button
                              type="button"
                              disabled={busyKey === q.id}
                              onClick={() => void handleResolve(q.id, false)}
                              className="flex-1 rounded bg-[#ff6b6b]/20 py-1 text-[12px] font-medium text-[#ff6b6b] hover:bg-[#ff6b6b]/30"
                            >
                              Deny
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </section>

                {(managed.length > 0 || observed.length > 0) && <section className="px-3 py-2">
                  <div className="between"><h3>Live sessions</h3></div>
                  {managed.map(t => <div className="run-row" key={t.id}>
                    <button className="min-w-0 text-left" onClick={() => openThread(t)}>
                      <b>{t.target} · {t.detail}</b><small>{t.title}</small>
                      <small>{t.policy?.writable ? "Workspace write" : t.target === "codex" ? "Read only" : t.policy?.plan ? "Plan mode" : "CLI policy"} · {(t.policy?.timeout ?? 180)/60} min</small>
                    </button>
                    <button className="danger" onClick={() => void stop(t.id)}>Stop</button>
                  </div>)}
                  {observed.slice(0,4).map(a =>
                    <button key={a.source + a.sessionId} className="run-row" onClick={() => {setActiveTab("chats");void handleOpenSession(a);}}>
                      <span><b>{a.source} · Observed</b><small>{a.summary}</small></span>
                      <small>View →</small>
                    </button>)}
                </section>}
                {!showSpawn && <section className="inbox-links">
                  <button className="quick-link" onClick={openTools}><Icon name="plug" className="size-5"/>
                    <span><b>Connections</b><small>{tools.inventory.running.slice(0,4).join(" · ") || "Add an app or select an agent"}</small></span>
                    <span>{installed.length} CLIs ›</span>
                  </button>
                  {gitDetails && <button className="quick-link" onClick={()=>setPanel("review")}><Icon name="branch" className="size-5"/>
                    <span><b>Review changes</b><small>{gitDetails.files[0]?.path || "View recent commits"}</small></span><span>{gitDetails.files.length} files ›</span>
                  </button>}
                </section>}
                {!showSpawn && threads.some(t=>t.updated && t.state !== "running") && <section className="px-3 py-2">
                  <h3>Latest results</h3>
                  {threads.filter(t=>t.updated && t.state !== "running").sort((a,b)=>b.updated!-a.updated!).slice(0,3).map(t=>
                    <button className="run-row" key={t.id} onClick={()=>openThread(t)}>
                      <span><b>{t.target} · {t.state && statusLabel[t.state]}</b><small>{t.messages.at(-1)?.text || t.title}</small></span>
                      <small>{new Date(t.updated!).toLocaleTimeString([], {hour:"2-digit",minute:"2-digit"})}</small>
                    </button>)}
                </section>}
                {/* Active terminal tasks */}
                <details className="terminal-list">
                  <summary>Observed terminals ({activity?.terminalTasks.length ?? 0})</summary><section className="px-3 py-2">
                  <div className={cn("mb-1.5 text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                    Observed terminals ({activity?.terminalTasks.length ?? 0})
                  </div>
                  {(activity?.terminalTasks.length ?? 0) === 0 ? (
                    <p className={cn("text-[13px]", mutedCls)}>No active terminal builds.</p>
                  ) : (
                    <ul className={cn("divide-y", divideCls)}>
                      {(activity?.terminalTasks ?? []).map((task) => (
                        <li key={task.pid} className="flex items-start justify-between gap-2 py-1.5">
                          <div className="min-w-0">
                            <div className="flex items-center gap-1.5">
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#4ade80]" />
                              <span className="font-mono text-[12px] font-medium">{task.name}</span>
                              <span className={cn("font-mono text-[12px]", mutedCls)}>
                                {formatAge(task.elapsedSecs)}
                              </span>
                            </div>
                            <div className={cn("truncate pl-3 font-mono text-[12px]", mutedCls)}>
                              {task.commandLine}
                            </div>
                          </div>
                          <small>Observed</small>
                        </li>
                      ))}
                    </ul>
                  )}
                </section></details>
              </div>
            ) : null}

            {activeTab === "deploy" ? (
              <div className={cn("divide-y", divideCls)}>
                <section className="px-3 py-2">
                  <h3>Recent runs</h3>
                  <p className="detail">{threads.filter(t => t.state === "complete").length} completed threads · {threads.flatMap(t => t.messages).reduce((n,m) => n + (m.tokens ?? 0),0).toLocaleString()} reported output tokens</p>
                  {threads.some(t=>t.messages.some(m=>m.cost != null)) && <p className="detail">Reported cost: ${threads.flatMap(t=>t.messages).reduce((sum,m)=>sum+(m.cost ?? 0),0).toFixed(4)} · reporting agents only</p>}
                  {threads.filter(t => t.updated).sort((a,b) => b.updated! - a.updated!).map(t =>
                    <button key={t.id} className="run-row" onClick={() => openThread(t)}>
                      <span><b>{t.target} · {t.state && statusLabel[t.state]}</b><small>{t.title}</small></span>
                      <small>{new Date(t.updated!).toLocaleTimeString()}</small>
                    </button>)}
                  {activity?.recentEvents.map(e => <p key={e.id}>{e.source} · {e.summary}</p>)}
                  {!threads.some(t => t.updated) && !activity?.recentEvents.length && <p>No activity recorded.</p>}
                </section>
                {/* Cloud & CI */}
                <section className="px-3 py-2">
                  <div className="mb-1.5 flex items-center justify-between">
                    <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                      Cloud &amp; CI
                    </span>
                    <button
                      type="button"
                      aria-label="Refresh deployments"
                      onClick={() => void refreshDeployments(activeRepoRoot)}
                      className={cn("rounded p-0.5", hoverBg, mutedCls)}
                    >
                      <Icon name="refresh" className="h-3 w-3" />
                    </button>
                  </div>
                  {(deployments?.targets.length ?? 0) > 0 ? (
                    <div className="mb-2 space-y-1">
                      {deployments?.targets.map((t) => (
                        <div key={`${t.provider}-${t.configFile}`} className="flex items-center justify-between text-[13px]">
                          <span className="font-medium">{t.provider}</span>
                          <span className={cn("font-mono text-[12px]", mutedCls)}>{t.configFile}</span>
                        </div>
                      ))}
                    </div>
                  ) : null}
                  {(deployments?.ciRuns.length ?? 0) === 0 ? (
                    <p className={cn("text-[13px]", mutedCls)}>
                      No recent GitHub Actions runs found.
                    </p>
                  ) : (
                    <ul className={cn("divide-y", divideCls)}>
                      {deployments?.ciRuns.map((run) => {
                        const dot =
                          run.conclusion === "success"
                            ? "bg-[#4ade80]"
                            : run.conclusion === "failure"
                              ? "bg-[#ff6b6b]"
                              : "bg-[#f5b955]";
                        return (
                          <li key={run.id} className="py-1.5">
                            <button
                              type="button"
                              onClick={() => run.url && void openExternalUrlNative(run.url)}
                              className="flex w-full items-center justify-between gap-2 text-left hover:opacity-85"
                            >
                              <div className="flex min-w-0 items-center gap-1.5">
                                <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", dot)} />
                                <span className="truncate font-medium">{run.title}</span>
                              </div>
                              <span className={cn("shrink-0 font-mono text-[12px]", mutedCls)}>
                                {run.branch}
                              </span>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </section>

                {/* Localhost ports */}
                <section className="px-3 py-2">
                  <div className={cn("mb-1.5 text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                    Local Servers ({deployments?.localPorts.length ?? activity?.listeningPorts.length ?? 0})
                  </div>
                  {((deployments?.localPorts ?? activity?.listeningPorts ?? []).length === 0) ? (
                    <p className={cn("text-[13px]", mutedCls)}>No listening dev ports.</p>
                  ) : (
                    <ul className={cn("divide-y", divideCls)}>
                      {(deployments?.localPorts ?? activity?.listeningPorts ?? []).map((port) => (
                        <li key={`${port.port}-${port.pid}`} className="flex items-center justify-between gap-2 py-1">
                          <button
                            type="button"
                            onClick={() => void openLocalUrlNative(port.url)}
                            className="flex min-w-0 items-center gap-1.5 text-left hover:underline"
                          >
                            <span className="font-mono text-[12px] font-semibold">{port.port}</span>
                            <span className={cn("truncate text-[12px]", mutedCls)}>{port.processName}</span>
                          </button>
                          <button
                            type="button"
                            aria-label={`Stop port ${port.port}`}
                            onClick={() => {
                              void (async () => {
                                const res = await killProcessNative(port.pid);
                                flash(res.ok ? `Closed :${port.port}` : (res.error ?? "Failed"));
                                void refreshDeployments(activeRepoRoot);
                              })();
                            }}
                            className={cn("rounded p-0.5 hover:text-[#ff6b6b]", mutedCls)}
                          >
                            <Icon name="x" className="h-3 w-3" />
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>

                {/* Docker containers */}
                <section className="px-3 py-2">
                  <div className={cn("mb-1.5 text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
                    Docker ({deployments?.dockerContainers.length ?? activity?.dockerContainers.length ?? 0})
                  </div>
                  {((deployments?.dockerContainers ?? activity?.dockerContainers ?? []).length === 0) ? (
                    <p className={cn("text-[13px]", mutedCls)}>Docker engine idle.</p>
                  ) : (
                    <ul className={cn("divide-y", divideCls)}>
                      {(deployments?.dockerContainers ?? activity?.dockerContainers ?? []).map((c) => (
                        <li key={c.name} className="flex items-center justify-between gap-2 py-1">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", c.running ? "bg-[#4ade80]" : "bg-[#64748b]")} />
                            <span className="truncate font-mono text-[12px]">{c.name}</span>
                          </div>
                          <div className="flex shrink-0 items-center gap-1">
                            <button
                              type="button"
                              aria-label={c.running ? `Stop ${c.name}` : `Start ${c.name}`}
                              onClick={() => {
                                void (async () => {
                                  const res = await runDockerAction(c.name, c.running ? "stop" : "start");
                                  flash(res.ok ? `${c.running ? "Stopped" : "Started"} ${c.name}` : (res.error ?? "Failed"));
                                  void refreshDeployments(activeRepoRoot);
                                })();
                              }}
                              className={cn("rounded p-0.5", hoverBg, mutedCls)}
                            >
                              <Icon name={c.running ? "pause" : "play"} className="h-3 w-3" />
                            </button>
                            <button
                              type="button"
                              aria-label={`Restart ${c.name}`}
                              onClick={() => {
                                void (async () => {
                                  const res = await runDockerAction(c.name, "restart");
                                  flash(res.ok ? `Restarted ${c.name}` : (res.error ?? "Failed"));
                                  void refreshDeployments(activeRepoRoot);
                                })();
                              }}
                              className={cn("rounded p-0.5", hoverBg, mutedCls)}
                            >
                              <Icon name="refresh" className="h-3 w-3" />
                            </button>
                          </div>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
              </div>
            ) : null}
          </div>

          {managed.length > 0 && <div className="between monitor">
            {confirmStop ? <>
              <b>Stop all managed agents?</b>
              <button onClick={() => setConfirmStop(false)}>Cancel</button>
              <button className="danger" onClick={() => void stop()}>Confirm stop</button>
            </> : <>
              <button onClick={() => setActiveTab("tasks")}>● {managed.length} running</button>
              {activeThread?.state === "running" && activeThread.target !== "shell" && <button onClick={() => void stop(activeThread.id)}>Stop {activeThread.target}</button>}
              <button className="danger" onClick={() => setConfirmStop(true)}>Stop all…</button>
            </>}
          </div>}
          {showChatbox ? (
            <form className="composer" onSubmit={handleChatSubmit}
              onKeyDown={e => {
                if (e.key === "Escape" && chatSettings) {
                  e.preventDefault();
                  setChatSettings(false);
                }
              }}>
              {chatSettings && <section className="chat-options" aria-label="Chat preferences">
                <div className="flex items-center justify-between"><strong>Local agents</strong><button type="button" onClick={scan}>Rescan</button></div>
                {TARGET_OPTIONS.filter(a => a !== "shell").map(agent =>
                  <button className="connection" key={agent} type="button" disabled={!installed.includes(agent) || chatSending}
                    onClick={() => { setChatTarget(agent); setChatSettings(false); flash(agent + " selected. Send a prompt to verify login."); }}>
                    <span>{agent}</span><small>{!installed.includes(agent) ? "Not found" : chatTarget === agent ? "Selected" : "Connect"}</small>
                  </button>)}
                <button type="button" className="link-action" onClick={openTools}>All connections & custom apps →</button>
                <strong className="block mt-3">Chat settings</strong>
                <label>Large chat text<input type="checkbox" checked={largeText} onChange={e => {
                  setLargeText(e.target.checked);
                  localStorage.setItem("fd.largeChat", String(e.target.checked));
                }} /></label>
                <label>Enter to send prompts<input type="checkbox" checked={enterSend} onChange={e => {
                  setEnterSend(e.target.checked);
                  localStorage.setItem("fd.enterSend", String(e.target.checked));
                }} /></label>
                <p>{chatTarget === "shell" ? "Shell runs local commands. Use the arrow to execute." : "Install and sign in to the selected CLI locally. Switching agents or projects starts a new conversation."}</p>
              </section>}
              <textarea ref={composer} data-testid="rail-chat-input" aria-label="Message" rows={2}
                style={{fontSize: largeText ? 16 : 14}}
                value={chatInput} onChange={e => setChatInput(e.target.value)}
                onKeyDown={e => {
                  if (e.key === "Enter" && !e.nativeEvent.isComposing && !e.shiftKey && chatTarget !== "shell" && (enterSend || e.ctrlKey || e.metaKey)) {
                    e.preventDefault();
                    e.currentTarget.form?.requestSubmit();
                  }
                }}
                placeholder={chatTarget === "shell" ? "Run a local shell command…" : "Ask " + chatTarget + " about your project…"} />
              <div className="tools">
                {activeThread?.target === chatTarget && activeThread?.policy?.writable && <strong className="text-amber-400">Write</strong>}
                <select aria-label="Target agent" disabled={chatSending} value={chatTarget} onChange={e => setChatTarget(e.target.value as QuickCommandTarget)}>
                  {TARGET_OPTIONS.map(opt => <option key={opt} value={opt}>{opt}</option>)}
                </select>
                <button type="button" aria-label="Chat settings" title="Chat settings" aria-expanded={chatSettings} onClick={() => setChatSettings(v => !v)}>
                  <Icon name="settings" className="size-4" />
                </button>
                <small>{chatSending ? "Running…" : chatTarget === "shell" ? "Local command" : enterSend ? "Enter" : "Ctrl / ⌘ + Enter"}</small>
                <button type="submit" aria-label={chatTarget === "shell" ? "Run command" : "Send message"} disabled={chatSending || !chatInput.trim()}>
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
