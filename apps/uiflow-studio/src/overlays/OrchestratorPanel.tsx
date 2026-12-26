import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Icon } from "../components/icons";
import {
  commitGitAll,
  createGitWorktree,
  fetchDaemonSnapshot,
  fetchGitDetails,
  fetchGitFileDiff,
  fetchLiveActivity,
  fetchSessionTranscript,
  focusAppWindow,
  focusStudioWindow,
  killProcessNative,
  openLocalUrlNative,
  openPopoutWindow,
  removeGitWorktree,
  resolveEscalationViaDaemon,
  runDockerAction,
  runQuickCommand,
  setPopoutAlwaysOnTop,
  type GitDetailsSnapshot,
  type LiveActivitySnapshot,
  type QuickCommandTarget,
  type SessionTranscriptEntry,
} from "../lib/daemon";
import { cn } from "../lib/format";
import type { EdgeDrawerStyle, EdgeExpandMode } from "../lib/types";

export type OrchestratorTab = "agents" | "chat" | "diff" | "runtime";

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
  durationMs?: number;
  timestamp: string;
}

interface ChatThread {
  id: string;
  title: string;
  target: QuickCommandTarget;
  messages: ChatMessage[];
}

const CHAT_STORAGE_KEY = "formadeck.miniChat.v1";

const DEFAULT_THREAD = (): ChatThread => ({
  id: `t-${Date.now()}`,
  title: "Thread 1",
  target: "codex",
  messages: [],
});

function loadChatThreads(): ChatThread[] {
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
  try {
    window.localStorage.setItem(CHAT_STORAGE_KEY, JSON.stringify(threads.slice(0, 12)));
  } catch {
    // ignore storage errors
  }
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

function folderLabel(path: string): string {
  const normalized = path.replace(/[\\/]+$/, "");
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function mapPendingList(raw: unknown[] | undefined, source: "embedded" | "daemon"): LiveQuestion[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .map((item, idx) => {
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
            : `esc-${source}-${idx}`;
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
        detail: typeof req.action === "string" ? req.action : "Pending action",
        source,
      };
    })
    .filter((x): x is LiveQuestion => x !== null);
}

export interface OrchestratorPanelProps {
  mode: "drawer" | "popout";
  aesthetic: string;
  initialTab?: OrchestratorTab;
  edgeStyle?: EdgeDrawerStyle;
  expandMode?: EdgeExpandMode;
  pinned?: boolean;
  onTogglePin?: () => void;
  onEdgeStyleChange?: (style: EdgeDrawerStyle) => void;
  onExpandModeChange?: (mode: EdgeExpandMode) => void;
  className?: string;
}

export function OrchestratorPanel({
  mode,
  aesthetic,
  initialTab = "agents",
  edgeStyle = "minimal",
  expandMode = "hover",
  pinned = false,
  onTogglePin,
  onEdgeStyleChange,
  onExpandModeChange,
  className,
}: OrchestratorPanelProps) {
  const [activeTab, setActiveTab] = useState<OrchestratorTab>(initialTab);
  const [customizing, setCustomizing] = useState(false);
  const [popoutOnTop, setPopoutOnTop] = useState(true);
  const [toast, setToast] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);

  const [activity, setActivity] = useState<LiveActivitySnapshot | null>(null);
  const [questions, setQuestions] = useState<LiveQuestion[]>([]);
  const [replyNotes, setReplyNotes] = useState<Record<string, string>>({});

  // Project / Worktree context shared across Agents, Chat, and Diff tabs
  const [activeRepoRoot, setActiveRepoRoot] = useState<string | null>(null);
  const [gitDetails, setGitDetails] = useState<GitDetailsSnapshot | null>(null);
  const [gitError, setGitError] = useState<string | null>(null);
  const [selectedDiffFile, setSelectedDiffFile] = useState<string | null>(null);
  const [fileDiffText, setFileDiffText] = useState<string>("");
  const [diffLoading, setDiffLoading] = useState(false);
  const [newWorktreeBranch, setNewWorktreeBranch] = useState("");
  const [showWorktreeForm, setShowWorktreeForm] = useState(false);
  const [commitMessage, setCommitMessage] = useState("");
  const [gitCmdOutput, setGitCmdOutput] = useState<string | null>(null);

  // Agents tab: session transcript peek + spawn task form
  const [expandedSessionKey, setExpandedSessionKey] = useState<string | null>(null);
  const [transcriptMap, setTranscriptMap] = useState<Record<string, SessionTranscriptEntry[]>>({});
  const [transcriptLoading, setTranscriptLoading] = useState<string | null>(null);
  const [showSpawnForm, setShowSpawnForm] = useState(false);
  const [spawnAgent, setSpawnAgent] = useState<QuickCommandTarget>("codex");
  const [spawnBranch, setSpawnBranch] = useState("");
  const [spawnCreateWorktree, setSpawnCreateWorktree] = useState(false);
  const [spawnPrompt, setSpawnPrompt] = useState("");
  const [spawnOutput, setSpawnOutput] = useState<string | null>(null);

  // Mini-Chat tab: persistent multi-turn threads
  const [threads, setThreads] = useState<ChatThread[]>(() => loadChatThreads());
  const [activeThreadId, setActiveThreadId] = useState<string>(() => loadChatThreads()[0]?.id ?? "");
  const [chatInput, setChatInput] = useState("");
  const [chatSending, setChatSending] = useState(false);
  const chatEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    saveChatThreads(threads);
  }, [threads]);

  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? threads[0],
    [threads, activeThreadId],
  );

  useEffect(() => {
    if (activeTab === "chat") {
      chatEndRef.current?.scrollIntoView?.({ behavior: "smooth" });
    }
  }, [activeTab, activeThread?.messages.length]);

  const flashToast = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 2600);
  }, []);

  const pollLive = useCallback(async () => {
    const live = await fetchLiveActivity();
    let merged: LiveQuestion[] = [];
    if (live) {
      setActivity(live);
      merged = mapPendingList(live.pendingEscalations, "embedded");
      setActiveRepoRoot((cur) => cur ?? live.git?.root ?? null);
    }
    const snap = await fetchDaemonSnapshot();
    if (snap.connected && Array.isArray(snap.pending)) {
      const seen = new Set(merged.map((q) => q.id));
      for (const q of mapPendingList(snap.pending, "daemon")) {
        if (!seen.has(q.id)) merged.push(q);
      }
    }
    setQuestions(merged);
  }, []);

  const loadGit = useCallback(async (repo?: string | null) => {
    const res = await fetchGitDetails(repo);
    if (res.ok) {
      setGitDetails(res.data);
      setGitError(null);
      setActiveRepoRoot((cur) => cur ?? res.data.root);
    } else {
      setGitError(res.error);
    }
  }, []);

  useEffect(() => {
    void pollLive();
    const timer = window.setInterval(() => void pollLive(), 3500);
    return () => window.clearInterval(timer);
  }, [pollLive]);

  useEffect(() => {
    void loadGit(activeRepoRoot);
  }, [activeRepoRoot, loadGit]);

  useEffect(() => {
    if (activeTab === "diff") {
      void loadGit(activeRepoRoot);
    }
  }, [activeTab, activeRepoRoot, loadGit]);

  const handleResolve = useCallback(
    async (id: string, approved: boolean) => {
      const note = replyNotes[id]?.trim();
      await resolveEscalationViaDaemon(id, approved, note || undefined);
      setQuestions((prev) => prev.filter((q) => q.id !== id));
      setReplyNotes((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      flashToast(approved ? "Approved" : "Denied");
      void pollLive();
    },
    [replyNotes, flashToast, pollLive],
  );

  // Keyboard-fast triage: Y / N approves or denies the top pending request
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if (activeTab !== "agents" || questions.length === 0) return;
      const top = questions[0];
      if (!top) return;
      if (e.key === "y" || e.key === "Y") {
        e.preventDefault();
        void handleResolve(top.id, true);
      } else if (e.key === "n" || e.key === "N") {
        e.preventDefault();
        void handleResolve(top.id, false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeTab, questions, handleResolve]);

  const handleToggleSession = async (source: string, sessionId: string) => {
    const key = `${source}:${sessionId}`;
    if (expandedSessionKey === key) {
      setExpandedSessionKey(null);
      return;
    }
    setExpandedSessionKey(key);
    setTranscriptLoading(key);
    const res = await fetchSessionTranscript(source, sessionId);
    setTranscriptLoading(null);
    if (res.ok) {
      setTranscriptMap((prev) => ({ ...prev, [key]: res.entries }));
    } else {
      setTranscriptMap((prev) => ({
        ...prev,
        [key]: [{ role: "info", text: res.error, time: "" }],
      }));
    }
  };

  const handleSpawnTask = async (e: FormEvent) => {
    e.preventDefault();
    const prompt = spawnPrompt.trim();
    if (!prompt || busyAction) return;
    setBusyAction("spawn");
    setSpawnOutput(null);
    let targetCwd = activeRepoRoot ?? activity?.git?.root ?? undefined;
    if (spawnCreateWorktree && spawnBranch.trim()) {
      const wt = await createGitWorktree(targetCwd ?? null, spawnBranch.trim());
      if (!wt.ok) {
        setBusyAction(null);
        flashToast(wt.error);
        setSpawnOutput(wt.error);
        return;
      }
      targetCwd = wt.worktree.path;
      setActiveRepoRoot(wt.worktree.path);
      flashToast(`Worktree ${wt.worktree.branch} created`);
      void loadGit(wt.worktree.path);
    }
    const res = await runQuickCommand(prompt, spawnAgent, targetCwd);
    setBusyAction(null);
    if (res.ok) {
      setSpawnOutput(res.result.stdout || res.result.stderr || `exit ${res.result.exitCode}`);
      if (res.result.ok) {
        setSpawnPrompt("");
        setSpawnBranch("");
        setSpawnCreateWorktree(false);
        flashToast(`Dispatched to ${spawnAgent}`);
      }
    } else {
      setSpawnOutput(res.error);
      flashToast(res.error);
    }
    void pollLive();
  };

  const handleCreateThread = () => {
    const next: ChatThread = {
      id: `t-${Date.now()}`,
      title: `Thread ${threads.length + 1}`,
      target: activeThread?.target ?? "codex",
      messages: [],
    };
    setThreads((prev) => [next, ...prev]);
    setActiveThreadId(next.id);
  };

  const handleClearThread = () => {
    if (!activeThread) return;
    setThreads((prev) =>
      prev.map((t) => (t.id === activeThread.id ? { ...t, messages: [] } : t)),
    );
  };

  const handleChangeThreadTarget = (target: QuickCommandTarget) => {
    if (!activeThread) return;
    setThreads((prev) =>
      prev.map((t) => (t.id === activeThread.id ? { ...t, target } : t)),
    );
  };

  const handleSendChat = async (e: FormEvent) => {
    e.preventDefault();
    const prompt = chatInput.trim();
    if (!prompt || chatSending || !activeThread) return;
    const threadId = activeThread.id;
    const target = activeThread.target;
    const userMsg: ChatMessage = {
      id: `m-u-${Date.now()}`,
      role: "user",
      target,
      text: prompt,
      timestamp: shortClock(),
    };
    setChatInput("");
    setChatSending(true);
    setThreads((prev) =>
      prev.map((t) =>
        t.id === threadId
          ? {
              ...t,
              title: t.messages.length === 0 ? prompt.slice(0, 24) : t.title,
              messages: [...t.messages, userMsg],
            }
          : t,
      ),
    );
    const res = await runQuickCommand(prompt, target, activeRepoRoot ?? activity?.git?.root);
    const assistantMsg: ChatMessage = res.ok
      ? {
          id: `m-a-${Date.now()}`,
          role: "assistant",
          target,
          text: res.result.stdout || res.result.stderr || "(no output)",
          ok: res.result.ok,
          exitCode: res.result.exitCode,
          durationMs: res.result.durationMs,
          timestamp: shortClock(),
        }
      : {
          id: `m-a-${Date.now()}`,
          role: "assistant",
          target,
          text: res.error,
          ok: false,
          timestamp: shortClock(),
        };
    setThreads((prev) =>
      prev.map((t) =>
        t.id === threadId ? { ...t, messages: [...t.messages, assistantMsg] } : t,
      ),
    );
    setChatSending(false);
    void pollLive();
  };

  const handleToggleDiffFile = async (filePath: string) => {
    if (selectedDiffFile === filePath) {
      setSelectedDiffFile(null);
      setFileDiffText("");
      return;
    }
    setSelectedDiffFile(filePath);
    setDiffLoading(true);
    const res = await fetchGitFileDiff(activeRepoRoot ?? gitDetails?.root, filePath);
    setDiffLoading(false);
    setFileDiffText(res.ok ? res.diff : res.error);
  };

  const handleCreateWorktree = async (e: FormEvent) => {
    e.preventDefault();
    const br = newWorktreeBranch.trim();
    if (!br || busyAction) return;
    setBusyAction("wt:create");
    const res = await createGitWorktree(activeRepoRoot ?? gitDetails?.root, br);
    setBusyAction(null);
    if (res.ok) {
      setNewWorktreeBranch("");
      setShowWorktreeForm(false);
      setActiveRepoRoot(res.worktree.path);
      flashToast(`Created worktree ${res.worktree.branch}`);
      void loadGit(res.worktree.path);
    } else {
      flashToast(res.error);
    }
  };

  const handleRemoveWorktree = async (wtPath: string, branch: string) => {
    setBusyAction(`wt:rm:${wtPath}`);
    const res = await removeGitWorktree(gitDetails?.worktrees[0]?.path ?? activeRepoRoot, wtPath);
    setBusyAction(null);
    if (res.ok) {
      flashToast(`Removed ${branch}`);
      const fallback = gitDetails?.worktrees[0]?.path ?? null;
      if (activeRepoRoot === wtPath) setActiveRepoRoot(fallback);
      void loadGit(fallback);
    } else {
      flashToast(res.error ?? "Failed removing worktree");
    }
  };

  const handleCommit = async (e: FormEvent) => {
    e.preventDefault();
    const msg = commitMessage.trim();
    if (!msg || busyAction) return;
    setBusyAction("git:commit");
    const res = await commitGitAll(activeRepoRoot ?? gitDetails?.root, msg);
    setBusyAction(null);
    if (res.ok) {
      setCommitMessage("");
      setSelectedDiffFile(null);
      setFileDiffText("");
      flashToast(res.summary);
      void loadGit(activeRepoRoot);
      void pollLive();
    } else {
      flashToast(res.error);
    }
  };

  const handleGitQuick = async (label: string, cmd: string) => {
    setBusyAction(`git:${label}`);
    setGitCmdOutput(null);
    const res = await runQuickCommand(cmd, "shell", activeRepoRoot ?? gitDetails?.root);
    setBusyAction(null);
    if (res.ok) {
      flashToast(res.result.ok ? `${label} ok` : `${label} failed`);
      if (label === "Tests") {
        setGitCmdOutput(res.result.stdout || res.result.stderr || `exit ${res.result.exitCode}`);
      }
      void loadGit(activeRepoRoot);
    } else {
      flashToast(res.error);
    }
  };

  const handleDocker = async (container: string, action: "start" | "stop" | "restart") => {
    setBusyAction(`${container}:${action}`);
    const res = await runDockerAction(container, action);
    setBusyAction(null);
    flashToast(res.ok ? `${container} ${action}ed` : res.error ?? "Docker failed");
    void pollLive();
  };

  const handleKillPid = async (pid: number, label: string) => {
    setBusyAction(`kill:${pid}`);
    const res = await killProcessNative(pid);
    setBusyAction(null);
    flashToast(res.ok ? `Stopped ${label}` : res.error ?? "Kill failed");
    void pollLive();
  };

  const handleOpenUrl = async (url: string) => {
    const res = await openLocalUrlNative(url);
    if (!res.ok) flashToast(res.error ?? "Could not open URL");
  };

  const handleTogglePopoutTop = async () => {
    const next = !popoutOnTop;
    setPopoutOnTop(next);
    await setPopoutAlwaysOnTop(next);
  };

  const handleClosePopout = async () => {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch {
      // ignore outside Tauri
    }
  };

  const isLight = aesthetic === "paper";
  const hasAlerts = questions.length > 0;
  const sessions = activity?.agentSessions ?? [];
  const ports = activity?.listeningPorts ?? [];
  const terminalTasks = activity?.terminalTasks ?? [];
  const containers = activity?.dockerContainers ?? [];
  const hasActiveWork =
    sessions.some((s) => s.status === "active") || terminalTasks.length > 0;

  const surfaceCls = isLight
    ? "bg-[#f6f4ef]/96 text-[#1e211d] border-[#d6d0c4]"
    : edgeStyle === "glass" || aesthetic === "glass"
      ? "bg-[#0e1424]/82 text-[#e8eef7] border-white/16 backdrop-blur-2xl"
      : "bg-[#0c0f15]/96 text-[#e6edf3] border-white/[0.09]";
  const dividerCls = isLight ? "border-[#e3ddd0]" : "border-white/[0.07]";
  const divideCls = isLight ? "divide-[#e3ddd0]" : "divide-white/[0.07]";
  const mutedCls = isLight ? "text-[#676d63]" : "text-[#7d889c]";
  const rowHoverCls = isLight ? "hover:bg-black/[0.035]" : "hover:bg-white/[0.04]";
  const accentTextCls = isLight ? "text-[#4e7c59]" : "text-[#7c8cff]";
  const accentBorderCls = isLight ? "border-[#4e7c59]" : "border-[#7c8cff]";
  const inputCls = cn(
    "w-full border-b bg-transparent py-1 text-[11px] outline-none placeholder:opacity-45",
    dividerCls,
  );
  const statusDotColor = hasAlerts
    ? "bg-[#f5b955]"
    : hasActiveWork
      ? "bg-[#4ade80]"
      : isLight
        ? "bg-[#8d9489]"
        : "bg-[#4b5568]";

  const runtimeCount = ports.length + containers.filter((c) => c.running).length;
  const tabs: Array<{ id: OrchestratorTab; label: string; count?: number; alert?: boolean }> = [
    {
      id: "agents",
      label: "Agents",
      count: hasAlerts ? questions.length : sessions.filter((s) => s.status === "active").length || undefined,
      alert: hasAlerts,
    },
    { id: "chat", label: "Chat" },
    {
      id: "diff",
      label: "Diff",
      count: gitDetails?.files.length || activity?.git?.changedFiles || undefined,
    },
    {
      id: "runtime",
      label: "Runtime",
      count: runtimeCount || undefined,
    },
  ];

  const worktrees = gitDetails?.worktrees ?? [];

  return (
    <aside
      data-testid="orchestrator-panel"
      className={cn(
        "flex flex-col overflow-hidden border",
        mode === "drawer"
          ? "h-[560px] flex-1 rounded-l-xl border-r-0 shadow-[-18px_0_48px_-14px_rgba(0,0,0,0.65)]"
          : "h-screen w-screen rounded-xl shadow-[0_24px_64px_-16px_rgba(0,0,0,0.75)]",
        surfaceCls,
        className,
      )}
    >
      {/* Header */}
      <div
        data-tauri-drag-region={mode === "popout" ? true : undefined}
        className={cn(
          "flex items-center justify-between gap-2 border-b px-3.5 py-2",
          dividerCls,
          mode === "popout" && "cursor-grab active:cursor-grabbing",
        )}
      >
        <div className="flex min-w-0 items-center gap-2">
          <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", statusDotColor, hasAlerts && "animate-pulse")} />
          {worktrees.length > 0 ? (
            <select
              aria-label="Active worktree"
              value={activeRepoRoot ?? worktrees[0]?.path ?? ""}
              onChange={(e) => setActiveRepoRoot(e.target.value)}
              className="min-w-0 max-w-[165px] truncate bg-transparent text-[11.5px] font-semibold tracking-tight outline-none"
            >
              {worktrees.map((wt) => (
                <option key={wt.path} value={wt.path} className="bg-[#12151c] text-[#e6edf3]">
                  {folderLabel(wt.path)} ({wt.branch})
                </option>
              ))}
            </select>
          ) : (
            <span className="truncate text-[11.5px] font-semibold tracking-tight">
              {activity?.git?.root ? folderLabel(activity.git.root) : "Orchestrator"}
            </span>
          )}
          {toast ? (
            <span className={cn("shrink-0 truncate text-[10px]", accentTextCls)}>{toast}</span>
          ) : null}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {mode === "drawer" ? (
            <>
              <button
                type="button"
                title="Pop out into floating window"
                onClick={() => void openPopoutWindow(activeTab)}
                className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls)}
              >
                <Icon name="externalLink" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Customize drawer"
                onClick={() => setCustomizing((v) => !v)}
                className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls, customizing && accentTextCls)}
              >
                <Icon name="sliders" className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Pin drawer open"
                onClick={() => onTogglePin?.()}
                className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls, pinned && accentTextCls)}
              >
                <Icon name="pin" className="h-3.5 w-3.5" />
              </button>
            </>
          ) : (
            <button
              type="button"
              title={popoutOnTop ? "Unpin always on top" : "Pin always on top"}
              onClick={() => void handleTogglePopoutTop()}
              className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls, popoutOnTop && accentTextCls)}
            >
              <Icon name="pin" className="h-3.5 w-3.5" />
            </button>
          )}
          <button
            type="button"
            title="Open FormaDeck Studio"
            onClick={() => void focusStudioWindow()}
            className={cn("rounded px-1.5 py-0.5 text-[10px] font-medium transition-colors", mutedCls, rowHoverCls)}
          >
            Studio
          </button>
          {mode === "popout" ? (
            <button
              type="button"
              title="Close pop-out"
              onClick={() => void handleClosePopout()}
              className={cn("rounded p-1 transition-colors", mutedCls, rowHoverCls)}
            >
              <Icon name="x" className="h-3.5 w-3.5" />
            </button>
          ) : null}
        </div>
      </div>

      {/* Inline drawer customize strip */}
      {mode === "drawer" && customizing ? (
        <div className={cn("flex items-center justify-between border-b px-3.5 py-2 text-[10.5px]", dividerCls, isLight ? "bg-black/[0.025]" : "bg-white/[0.02]")}>
          <div className="flex items-center gap-2.5">
            <span className={mutedCls}>Handle</span>
            {(["minimal", "glass", "strip"] as EdgeDrawerStyle[]).map((st) => (
              <button
                key={st}
                type="button"
                onClick={() => onEdgeStyleChange?.(st)}
                className={cn(
                  "capitalize transition-colors",
                  edgeStyle === st ? cn("font-semibold underline underline-offset-4", accentTextCls) : mutedCls,
                )}
              >
                {st}
              </button>
            ))}
          </div>
          <div className="flex items-center gap-2">
            {(["hover", "click"] as EdgeExpandMode[]).map((em) => (
              <button
                key={em}
                type="button"
                onClick={() => onExpandModeChange?.(em)}
                className={cn(
                  "capitalize transition-colors",
                  expandMode === em ? cn("font-semibold underline underline-offset-4", accentTextCls) : mutedCls,
                )}
              >
                {em}
              </button>
            ))}
          </div>
        </div>
      ) : null}

      {/* Minimalist 4-tab bar */}
      <nav aria-label="Orchestrator tabs" className={cn("flex items-center border-b px-3.5", dividerCls)}>
        {tabs.map((tab) => {
          const isActive = activeTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={isActive}
              onClick={() => setActiveTab(tab.id)}
              className={cn(
                "-mb-px flex items-center gap-1.5 border-b-2 px-2.5 py-2 text-[11px] font-medium transition-colors",
                isActive
                  ? cn(accentBorderCls, isLight ? "text-[#1e211d]" : "text-white")
                  : cn("border-transparent", mutedCls, isLight ? "hover:text-[#1e211d]" : "hover:text-[#e6edf3]"),
              )}
            >
              <span>{tab.label}</span>
              {tab.count !== undefined ? (
                <span
                  className={cn(
                    "font-mono text-[9.5px] tabular-nums",
                    tab.alert ? "text-[#f5b955]" : mutedCls,
                  )}
                >
                  {tab.count}
                </span>
              ) : null}
            </button>
          );
        })}
      </nav>

      {/* TAB 1: AGENTS (Triage Inbox) */}
      {activeTab === "agents" ? (
        <div className={cn("flex-1 divide-y overflow-y-auto", divideCls)}>
          {questions.length > 0 ? (
            <section className="space-y-2.5 px-3.5 py-3">
              <div className="flex items-center justify-between text-[10px] font-medium uppercase tracking-[0.1em] text-[#f5b955]">
                <span>Needs you · {questions.length}</span>
                <span className={cn("font-mono normal-case tracking-normal", mutedCls)}>Y / N</span>
              </div>
              {questions.map((q) => (
                <div key={q.id} className="space-y-1.5 border-l-2 border-[#f5b955] pl-2.5">
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="text-[11px] font-semibold">{q.question}</span>
                    <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>{q.agent}</span>
                  </div>
                  <div className={cn("font-mono text-[10px]", mutedCls)}>{q.detail}</div>
                  <input
                    type="text"
                    placeholder="Optional reply or note…"
                    value={replyNotes[q.id] ?? ""}
                    onChange={(e) => setReplyNotes((p) => ({ ...p, [q.id]: e.target.value }))}
                    className={inputCls}
                  />
                  <div className="flex items-center gap-3 pt-0.5 text-[10.5px] font-medium">
                    <button
                      type="button"
                      onClick={() => void handleResolve(q.id, true)}
                      className="text-[#4ade80] hover:underline"
                    >
                      Approve
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleResolve(q.id, false)}
                      className={cn("hover:underline", mutedCls)}
                    >
                      Deny
                    </button>
                  </div>
                </div>
              ))}
            </section>
          ) : null}

          {/* Spawn new agent task */}
          <section className="px-3.5 py-2.5">
            <div className="flex items-center justify-between">
              <span className={cn("text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Dispatch
              </span>
              <button
                type="button"
                onClick={() => setShowSpawnForm((v) => !v)}
                className={cn("inline-flex items-center gap-1 text-[10.5px] font-medium hover:underline", accentTextCls)}
              >
                <Icon name="plus" className="h-3 w-3" />
                <span>{showSpawnForm ? "Hide" : "New Task"}</span>
              </button>
            </div>

            {showSpawnForm ? (
              <form onSubmit={(e) => void handleSpawnTask(e)} className="mt-2.5 space-y-2">
                <div className="flex items-center gap-3">
                  <select
                    aria-label="Task agent"
                    value={spawnAgent}
                    onChange={(e) => setSpawnAgent(e.target.value as QuickCommandTarget)}
                    className={cn("bg-transparent text-[11px] font-medium outline-none", accentTextCls)}
                  >
                    <option value="codex" className="bg-[#12151c] text-[#e6edf3]">Codex</option>
                    <option value="gemini" className="bg-[#12151c] text-[#e6edf3]">Gemini</option>
                    <option value="claude" className="bg-[#12151c] text-[#e6edf3]">Claude</option>
                    <option value="opencode" className="bg-[#12151c] text-[#e6edf3]">OpenCode</option>
                  </select>
                  <label className="inline-flex cursor-pointer items-center gap-1.5 text-[10.5px]">
                    <input
                      type="checkbox"
                      checked={spawnCreateWorktree}
                      onChange={(e) => setSpawnCreateWorktree(e.target.checked)}
                      className="accent-[#7c8cff]"
                    />
                    <span className={mutedCls}>Isolated worktree</span>
                  </label>
                </div>
                {spawnCreateWorktree ? (
                  <input
                    type="text"
                    placeholder="Branch name, e.g. feat/fix-nav"
                    value={spawnBranch}
                    onChange={(e) => setSpawnBranch(e.target.value)}
                    className={cn(inputCls, "font-mono")}
                  />
                ) : null}
                <input
                  type="text"
                  placeholder={`Prompt for ${spawnAgent}…`}
                  value={spawnPrompt}
                  onChange={(e) => setSpawnPrompt(e.target.value)}
                  className={inputCls}
                />
                <div className="flex items-center justify-end gap-2">
                  <button
                    type="submit"
                    disabled={busyAction === "spawn" || !spawnPrompt.trim()}
                    className={cn("text-[10.5px] font-semibold hover:underline disabled:opacity-35", accentTextCls)}
                  >
                    {busyAction === "spawn" ? "Dispatching…" : "Dispatch"}
                  </button>
                </div>
                {spawnOutput ? (
                  <pre className={cn("max-h-24 overflow-y-auto whitespace-pre-wrap break-words font-mono text-[9.5px] opacity-80", mutedCls)}>
                    {spawnOutput}
                  </pre>
                ) : null}
              </form>
            ) : null}
          </section>

          {/* Active & Recent Sessions with Transcript Peek */}
          <section className="px-3.5 py-2.5">
            <div className="mb-1.5 flex items-center justify-between">
              <span className={cn("text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Sessions
              </span>
              <button
                type="button"
                onClick={() => void focusAppWindow("Antigravity")}
                className={cn("text-[10px] hover:underline", accentTextCls)}
              >
                Focus IDE
              </button>
            </div>
            {sessions.length > 0 ? (
              <div className={cn("divide-y", divideCls)}>
                {sessions.map((s) => {
                  const key = `${s.source}:${s.sessionId}`;
                  const isExpanded = expandedSessionKey === key;
                  const entries = transcriptMap[key] ?? [];
                  return (
                    <div key={key} className="py-1.5">
                      <button
                        type="button"
                        onClick={() => void handleToggleSession(s.source, s.sessionId)}
                        className={cn("flex w-full items-center justify-between gap-2 rounded px-1 py-1 text-left transition-colors", rowHoverCls)}
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", s.status === "active" ? "bg-[#4ade80]" : "bg-[#566074]")} />
                          <span className={cn("shrink-0 text-[10px] font-semibold", accentTextCls)}>
                            {s.source}
                          </span>
                          <span className="min-w-0 truncate text-[11px]">{s.summary}</span>
                        </div>
                        <span className={cn("shrink-0 font-mono text-[9.5px] tabular-nums", mutedCls)}>
                          {formatAge(s.updatedSecsAgo)}
                        </span>
                      </button>

                      {isExpanded ? (
                        <div className={cn("mt-1.5 space-y-1 border-l pl-2.5 font-mono text-[9.5px]", dividerCls)}>
                          {transcriptLoading === key ? (
                            <div className={mutedCls}>Loading recent steps…</div>
                          ) : entries.length > 0 ? (
                            entries.slice(-10).map((entry, idx) => (
                              <div key={`${idx}-${entry.time}`} className="flex items-baseline gap-2">
                                <span className={cn("shrink-0 opacity-65", accentTextCls)}>{entry.role}</span>
                                <span className="min-w-0 flex-1 break-words opacity-85">{entry.text}</span>
                                {entry.time ? (
                                  <span className={cn("shrink-0 tabular-nums opacity-55", mutedCls)}>{entry.time}</span>
                                ) : null}
                              </div>
                            ))
                          ) : (
                            <div className={mutedCls}>No transcript entries found</div>
                          )}
                          <div className="pt-1">
                            <button
                              type="button"
                              onClick={() => void focusAppWindow(s.source)}
                              className={cn("font-sans text-[10px] hover:underline", accentTextCls)}
                            >
                              Focus {s.source}
                            </button>
                          </div>
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ) : (
              <div className={cn("py-2 text-[10.5px]", mutedCls)}>
                No recent Antigravity or Codex sessions detected
              </div>
            )}
          </section>

          {/* Recent Live Hook Events */}
          {(activity?.recentEvents.length ?? 0) > 0 ? (
            <section className="px-3.5 py-2.5">
              <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Recent Events
              </div>
              <div className="space-y-1">
                {activity!.recentEvents.slice(0, 6).map((ev) => (
                  <div key={ev.id} className="flex items-baseline justify-between gap-2 text-[10.5px]">
                    <span className="min-w-0 truncate">
                      <span className={cn("mr-1.5 font-medium", accentTextCls)}>{ev.source}</span>
                      <span className={mutedCls}>{ev.summary}</span>
                    </span>
                  </div>
                ))}
              </div>
            </section>
          ) : null}
        </div>
      ) : null}

      {/* TAB 2: MINI-CHAT */}
      {activeTab === "chat" ? (
        <div className="flex flex-1 flex-col overflow-hidden">
          <div className={cn("flex items-center justify-between gap-2 border-b px-3.5 py-2 text-[10.5px]", dividerCls)}>
            <div className="flex min-w-0 items-center gap-2">
              <select
                aria-label="Chat thread"
                value={activeThread?.id ?? ""}
                onChange={(e) => setActiveThreadId(e.target.value)}
                className="min-w-0 max-w-[140px] truncate bg-transparent font-medium outline-none"
              >
                {threads.map((t) => (
                  <option key={t.id} value={t.id} className="bg-[#12151c] text-[#e6edf3]">
                    {t.title}
                  </option>
                ))}
              </select>
              <button
                type="button"
                onClick={handleCreateThread}
                className={cn("shrink-0 hover:underline", accentTextCls)}
              >
                + New
              </button>
              <button
                type="button"
                onClick={handleClearThread}
                className={cn("shrink-0 hover:underline", mutedCls)}
              >
                Clear
              </button>
            </div>
            <select
              aria-label="Chat target"
              value={activeThread?.target ?? "codex"}
              onChange={(e) => handleChangeThreadTarget(e.target.value as QuickCommandTarget)}
              className={cn("bg-transparent font-mono text-[10px] font-semibold outline-none", accentTextCls)}
            >
              <option value="codex" className="bg-[#12151c] text-[#e6edf3]">Codex</option>
              <option value="gemini" className="bg-[#12151c] text-[#e6edf3]">Gemini</option>
              <option value="claude" className="bg-[#12151c] text-[#e6edf3]">Claude</option>
              <option value="opencode" className="bg-[#12151c] text-[#e6edf3]">OpenCode</option>
              <option value="shell" className="bg-[#12151c] text-[#e6edf3]">Shell</option>
            </select>
          </div>

          <div className={cn("flex-1 divide-y overflow-y-auto px-3.5", divideCls)}>
            {activeThread && activeThread.messages.length > 0 ? (
              activeThread.messages.map((m) => (
                <div key={m.id} className="py-2.5">
                  <div className="mb-1 flex items-center justify-between text-[9.5px]">
                    <span className={cn("font-mono uppercase tracking-wider", m.role === "user" ? mutedCls : accentTextCls)}>
                      {m.role === "user" ? "You" : m.target}
                    </span>
                    <span className={cn("font-mono tabular-nums", mutedCls)}>
                      {m.exitCode !== undefined ? `exit ${m.exitCode} · ${m.durationMs ?? 0}ms · ` : ""}
                      {m.timestamp}
                    </span>
                  </div>
                  <pre
                    className={cn(
                      "whitespace-pre-wrap break-words text-[11px] leading-relaxed",
                      m.role === "assistant" && "font-mono text-[10px]",
                      m.ok === false && "text-[#ff6b6b]",
                    )}
                  >
                    {m.text}
                  </pre>
                </div>
              ))
            ) : (
              <div className={cn("flex h-full flex-col items-center justify-center py-10 text-center text-[11px]", mutedCls)}>
                <p>Send a prompt to {activeThread?.target ?? "codex"} or run a shell command.</p>
                {activeRepoRoot ? (
                  <p className="mt-1 font-mono text-[9.5px] opacity-65">cwd: {folderLabel(activeRepoRoot)}</p>
                ) : null}
              </div>
            )}
            <div ref={chatEndRef} />
          </div>

          <form onSubmit={(e) => void handleSendChat(e)} className={cn("flex items-center gap-2 border-t px-3.5 py-2.5", dividerCls)}>
            <input
              type="text"
              value={chatInput}
              onChange={(e) => setChatInput(e.target.value)}
              placeholder={
                (activeThread?.target ?? "codex") === "shell"
                  ? "Run shell command…"
                  : `Message ${activeThread?.target ?? "codex"}…`
              }
              className="min-w-0 flex-1 bg-transparent font-mono text-[11px] outline-none placeholder:opacity-45"
            />
            <button
              type="submit"
              disabled={chatSending || !chatInput.trim()}
              className={cn("text-[10.5px] font-semibold disabled:opacity-35", accentTextCls)}
            >
              {chatSending ? "…" : "Send"}
            </button>
          </form>
        </div>
      ) : null}

      {/* TAB 3: DIFF & WORKTREES */}
      {activeTab === "diff" ? (
        <div className={cn("flex-1 divide-y overflow-y-auto", divideCls)}>
          <section className="space-y-2 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[10px]">
              <span className={cn("flex items-center gap-1.5 font-mono font-medium")}>
                <Icon name="branch" className={cn("h-3 w-3", accentTextCls)} />
                <span>{gitDetails?.branch ?? activity?.git?.branch ?? "—"}</span>
              </span>
              <button
                type="button"
                onClick={() => setShowWorktreeForm((v) => !v)}
                className={cn("font-medium hover:underline", accentTextCls)}
              >
                {showWorktreeForm ? "Cancel" : "+ Worktree"}
              </button>
            </div>

            {showWorktreeForm ? (
              <form onSubmit={(e) => void handleCreateWorktree(e)} className="flex items-center gap-2">
                <input
                  type="text"
                  placeholder="new-branch-name"
                  value={newWorktreeBranch}
                  onChange={(e) => setNewWorktreeBranch(e.target.value)}
                  className={cn(inputCls, "font-mono")}
                />
                <button
                  type="submit"
                  disabled={busyAction === "wt:create" || !newWorktreeBranch.trim()}
                  className={cn("shrink-0 text-[10.5px] font-semibold disabled:opacity-35", accentTextCls)}
                >
                  Create
                </button>
              </form>
            ) : null}

            {worktrees.length > 1 ? (
              <div className="space-y-0.5 pt-0.5">
                {worktrees.map((wt) => {
                  const selected = (activeRepoRoot ?? gitDetails?.root) === wt.path;
                  return (
                    <div key={wt.path} className={cn("flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10px]", rowHoverCls)}>
                      <button
                        type="button"
                        onClick={() => setActiveRepoRoot(wt.path)}
                        className={cn("min-w-0 truncate text-left font-mono", selected ? accentTextCls : mutedCls)}
                      >
                        {wt.branch} · {folderLabel(wt.path)}
                      </button>
                      {!wt.isMain ? (
                        <button
                          type="button"
                          disabled={busyAction === `wt:rm:${wt.path}`}
                          onClick={() => void handleRemoveWorktree(wt.path, wt.branch)}
                          className={cn("shrink-0 text-[9.5px] hover:text-[#ff6b6b]", mutedCls)}
                        >
                          Remove
                        </button>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ) : null}
          </section>

          {/* Changed files & inline diff */}
          <section className="px-3.5 py-2.5">
            <div className="mb-1.5 flex items-center justify-between text-[10px]">
              <span className={cn("font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Changes · {gitDetails?.files.length ?? 0}
              </span>
              <button
                type="button"
                onClick={() => void loadGit(activeRepoRoot)}
                className={cn("hover:underline", mutedCls)}
              >
                Refresh
              </button>
            </div>
            {gitError ? (
              <div className={cn("text-[10.5px]", mutedCls)}>{gitError}</div>
            ) : gitDetails && gitDetails.files.length > 0 ? (
              <div className={cn("divide-y", divideCls)}>
                {gitDetails.files.map((f) => {
                  const open = selectedDiffFile === f.path;
                  return (
                    <div key={f.path} className="py-1">
                      <button
                        type="button"
                        onClick={() => void handleToggleDiffFile(f.path)}
                        className={cn("flex w-full items-center justify-between gap-2 rounded px-1 py-0.5 text-left font-mono text-[10.5px]", rowHoverCls)}
                      >
                        <span className="flex min-w-0 items-center gap-2">
                          <span className={cn("w-4 shrink-0 text-[9.5px] opacity-70", f.status.includes("?") ? "text-[#4ade80]" : "text-[#f5b955]")}>
                            {f.status}
                          </span>
                          <span className="truncate">{f.path}</span>
                        </span>
                        <span className="shrink-0 tabular-nums text-[9.5px]">
                          {f.added > 0 ? <span className="text-[#4ade80]">+{f.added}</span> : null}
                          {f.removed > 0 ? <span className="ml-1.5 text-[#ff6b6b]">-{f.removed}</span> : null}
                        </span>
                      </button>
                      {open ? (
                        <div className={cn("mt-1.5 max-h-48 overflow-auto border-l pl-2 font-mono text-[9.5px] leading-snug", dividerCls)}>
                          {diffLoading ? (
                            <div className={mutedCls}>Loading diff…</div>
                          ) : (
                            fileDiffText.split("\n").map((line, i) => {
                              const cls = line.startsWith("+") && !line.startsWith("+++")
                                ? "text-[#4ade80]"
                                : line.startsWith("-") && !line.startsWith("---")
                                  ? "text-[#ff6b6b]"
                                  : line.startsWith("@@")
                                    ? mutedCls
                                    : "opacity-80";
                              return (
                                <div key={i} className={cn("whitespace-pre", cls)}>
                                  {line || " "}
                                </div>
                              );
                            })
                          )}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ) : (
              <div className={cn("py-1 text-[10.5px]", mutedCls)}>Working tree clean</div>
            )}
          </section>

          {/* Commit & Quick Actions */}
          <section className="space-y-2.5 px-3.5 py-2.5">
            <form onSubmit={(e) => void handleCommit(e)} className="flex items-center gap-2">
              <input
                type="text"
                placeholder="Commit message…"
                value={commitMessage}
                onChange={(e) => setCommitMessage(e.target.value)}
                className={inputCls}
              />
              <button
                type="submit"
                disabled={busyAction === "git:commit" || !commitMessage.trim()}
                className={cn("shrink-0 text-[10.5px] font-semibold hover:underline disabled:opacity-35", accentTextCls)}
              >
                Commit
              </button>
            </form>
            <div className="flex flex-wrap items-center gap-3 text-[10.5px]">
              <button
                type="button"
                disabled={busyAction === "git:Fetch"}
                onClick={() => void handleGitQuick("Fetch", "git fetch --quiet")}
                className={cn("hover:underline", accentTextCls)}
              >
                {busyAction === "git:Fetch" ? "Fetching…" : "Fetch"}
              </button>
              <button
                type="button"
                disabled={busyAction === "git:Tests"}
                onClick={() => void handleGitQuick("Tests", "cargo test --workspace")}
                className={cn("hover:underline", accentTextCls)}
              >
                {busyAction === "git:Tests" ? "Testing…" : "Run Tests"}
              </button>
              <button
                type="button"
                onClick={() => void focusAppWindow("Antigravity")}
                className={cn("hover:underline", mutedCls)}
              >
                Antigravity
              </button>
              <button
                type="button"
                onClick={() => void focusAppWindow("VS Code")}
                className={cn("hover:underline", mutedCls)}
              >
                VS Code
              </button>
            </div>
            {gitCmdOutput ? (
              <pre className={cn("max-h-24 overflow-auto whitespace-pre-wrap break-words font-mono text-[9.5px]", mutedCls)}>
                {gitCmdOutput}
              </pre>
            ) : null}
          </section>

          {/* Recent Commits */}
          {gitDetails && gitDetails.recentCommits.length > 0 ? (
            <section className="px-3.5 py-2.5">
              <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Recent Commits
              </div>
              <div className="space-y-1">
                {gitDetails.recentCommits.map((c) => (
                  <div key={c.hash} className="flex items-baseline justify-between gap-2 text-[10.5px]">
                    <span className="min-w-0 truncate">
                      <span className={cn("mr-1.5 font-mono text-[9.5px]", accentTextCls)}>{c.hash}</span>
                      <span>{c.message}</span>
                    </span>
                    <span className={cn("shrink-0 font-mono text-[9.5px]", mutedCls)}>{c.relativeTime}</span>
                  </div>
                ))}
              </div>
            </section>
          ) : null}
        </div>
      ) : null}

      {/* TAB 4: RUNTIME (Ports, Builds, Docker) */}
      {activeTab === "runtime" ? (
        <div className={cn("flex-1 divide-y overflow-y-auto", divideCls)}>
          {/* Listening Dev Ports */}
          <section className="px-3.5 py-2.5">
            <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
              Listening Ports · {ports.length}
            </div>
            {ports.length > 0 ? (
              <div className="space-y-1">
                {ports.map((p) => (
                  <div key={`${p.port}-${p.pid}`} className={cn("group flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10.5px]", rowHoverCls)}>
                    <span className="flex min-w-0 items-center gap-2 font-mono">
                      <span className={cn("tabular-nums font-semibold", accentTextCls)}>:{p.port}</span>
                      <span className="truncate">{p.processName}</span>
                    </span>
                    <span className="flex shrink-0 items-center gap-2.5 text-[10px]">
                      <button
                        type="button"
                        onClick={() => void handleOpenUrl(p.url)}
                        className={cn("hover:underline", accentTextCls)}
                      >
                        Open ↗
                      </button>
                      <button
                        type="button"
                        disabled={busyAction === `kill:${p.pid}`}
                        onClick={() => void handleKillPid(p.pid, `:${p.port}`)}
                        className={cn("hover:text-[#ff6b6b] hover:underline", mutedCls)}
                      >
                        Kill
                      </button>
                    </span>
                  </div>
                ))}
              </div>
            ) : (
              <div className={cn("text-[10.5px]", mutedCls)}>No localhost dev ports listening</div>
            )}
          </section>

          {/* Active Terminals & Builds */}
          <section className="px-3.5 py-2.5">
            <div className="mb-1.5 flex items-center justify-between">
              <span className={cn("text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
                Builds &amp; Terminals · {terminalTasks.length}
              </span>
              <button
                type="button"
                onClick={() => void focusAppWindow("Windows Terminal")}
                className={cn("text-[10px] hover:underline", accentTextCls)}
              >
                Focus
              </button>
            </div>
            {terminalTasks.length > 0 ? (
              <div className="space-y-1">
                {terminalTasks.slice(0, 6).map((t) => (
                  <div key={t.pid} className={cn("group flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10.5px]", rowHoverCls)}>
                    <span className="min-w-0 truncate font-mono">
                      <span className="mr-1.5 opacity-60">{t.name}</span>
                      {t.commandLine}
                    </span>
                    <span className="flex shrink-0 items-center gap-2 text-[9.5px]">
                      <span className={cn("font-mono tabular-nums group-hover:hidden", mutedCls)}>
                        {formatAge(t.elapsedSecs)}
                      </span>
                      <button
                        type="button"
                        disabled={busyAction === `kill:${t.pid}`}
                        onClick={() => void handleKillPid(t.pid, t.name)}
                        className="hidden text-[#ff6b6b] hover:underline group-hover:inline"
                      >
                        Kill
                      </button>
                    </span>
                  </div>
                ))}
              </div>
            ) : (
              <div className={cn("text-[10.5px]", mutedCls)}>No active build commands detected</div>
            )}
          </section>

          {/* Docker Containers */}
          <section className="px-3.5 py-2.5">
            <div className={cn("mb-1.5 text-[10px] font-medium uppercase tracking-[0.1em]", mutedCls)}>
              Docker · {containers.length}
            </div>
            {containers.length > 0 ? (
              <div className="space-y-1">
                {containers.map((c) => (
                  <div key={c.name} className={cn("group flex items-center justify-between gap-2 rounded px-1 py-0.5 text-[10.5px]", rowHoverCls)}>
                    <span className="flex min-w-0 items-center gap-1.5 font-mono">
                      <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", c.running ? "bg-[#4ade80]" : "bg-[#566074]")} />
                      <span className="truncate">{c.name}</span>
                    </span>
                    <span className="flex shrink-0 items-center gap-2 text-[9.5px]">
                      <span className={cn("group-hover:hidden", mutedCls)}>{c.running ? "running" : "stopped"}</span>
                      {c.running ? (
                        <>
                          <button
                            type="button"
                            disabled={busyAction !== null}
                            onClick={() => void handleDocker(c.name, "stop")}
                            className={cn("hidden hover:underline group-hover:inline", mutedCls)}
                          >
                            Stop
                          </button>
                          <button
                            type="button"
                            disabled={busyAction !== null}
                            onClick={() => void handleDocker(c.name, "restart")}
                            className={cn("hidden hover:underline group-hover:inline", accentTextCls)}
                          >
                            Restart
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          disabled={busyAction !== null}
                          onClick={() => void handleDocker(c.name, "start")}
                          className="hidden text-[#4ade80] hover:underline group-hover:inline"
                        >
                          Start
                        </button>
                      )}
                    </span>
                  </div>
                ))}
              </div>
            ) : (
              <div className={cn("text-[10.5px]", mutedCls)}>Engine idle or no containers</div>
            )}
          </section>
        </div>
      ) : null}
    </aside>
  );
}
