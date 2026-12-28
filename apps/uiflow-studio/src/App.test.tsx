import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { App } from "./App";

describe("FormaDeck Edge Command Rail", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("renders collapsed edge handle by default and expands to the folder tree on hover", async () => {
    render(<App />);
    const handle = screen.getByTestId("edge-handle");
    expect(handle).toBeInTheDocument();
    expect(handle).toHaveAttribute("data-action", "idle");
    expect(handle).toHaveAttribute("title", "All clear · hover to open");
    expect(screen.getByTestId("command-rail")).not.toBeVisible();

    fireEvent.mouseEnter(handle);

    await waitFor(() => expect(screen.getByTestId("command-rail")).toBeVisible());
    expect(screen.getByTestId("folder-tree")).toBeInTheDocument();
    expect(screen.getByTestId("composer-context")).toHaveTextContent(/New codex chat/i);
  });

  it("hides on leave after focusing the composer without losing the draft", async () => {
    render(<App />);
    const edge = screen.getByTestId("edge-handle");
    fireEvent.mouseEnter(edge);
    await waitFor(() => expect(screen.getByTestId("command-rail")).toBeVisible());
    const input = await screen.findByLabelText("Message");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "keep me" } });
    fireEvent.mouseLeave(edge);
    await waitFor(() => expect(screen.getByTestId("command-rail")).not.toBeVisible());
    fireEvent.mouseEnter(edge);
    await waitFor(() => expect(input).toBeVisible());
    expect(input).toHaveValue("keep me");
  });

  it("keeps the draft, chat view and chat preferences across collapse", async () => {
    render(<App />);
    const toggle = screen.getByTestId("edge-handle");
    fireEvent.click(toggle);
    fireEvent.click(screen.getByText("New chat"));
    expect(await screen.findByTestId("chat-detail")).toBeVisible();
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "draft" } });
    fireEvent.click(screen.getByLabelText("Rail settings"));
    fireEvent.click(screen.getByTestId("toggle-large-text"));
    fireEvent.click(screen.getByText("← Back"));
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByTestId("command-rail")).not.toBeVisible());
    fireEvent.click(toggle);
    expect(await screen.findByLabelText("Message")).toHaveValue("draft");
    expect(screen.getByTestId("chat-detail")).toBeVisible();
    expect(localStorage.getItem("fd.largeChat")).toBe("true");
  });

  it("navigates folder tree, chat detail, and runtime & deploys drawer", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    expect(screen.getByTestId("folder-tree")).toBeVisible();
    const folder = screen.getByTestId("folder-__other__");
    expect(folder).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(folder);
    expect(folder).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(folder);
    expect(folder).toHaveAttribute("aria-expanded", "true");

    fireEvent.click(screen.getByTestId("view-runtime"));
    expect(await screen.findByTestId("runtime-panel")).toBeVisible();
    expect(screen.getByTestId("runtime-docker-idle")).toBeVisible();
    expect(screen.getByTestId("runtime-ci-empty")).toBeVisible();
    fireEvent.click(screen.getByTestId("view-projects"));

    fireEvent.click(screen.getByText("New chat"));
    expect(await screen.findByTestId("chat-detail")).toBeVisible();
    expect(await screen.findByText(/Send a message below/i)).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("view-projects"));
    expect(screen.getByTestId("folder-tree")).toBeVisible();
  });

  it("customizes trigger style, screen edge, and bottom chatbox in inline settings", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    fireEvent.click(screen.getByLabelText("Rail settings"));
    expect(await screen.findByText("Docking")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("trigger-click"));
    expect(screen.getByTestId("trigger-click")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("side-left"));
    expect(screen.getByTestId("side-left")).toHaveAttribute("aria-pressed", "true");

    fireEvent.change(screen.getByTestId("rail-height-slider"), { target: { value: "720" } });
    expect(screen.getByTestId("rail-height-slider")).toHaveValue("720");

    fireEvent.click(screen.getByTestId("toggle-chatbox"));
    fireEvent.click(screen.getByText("← Back"));

    expect(screen.queryByTestId("rail-chat-input")).not.toBeInTheDocument();
  });

  it("sends a message from the persistent bottom chatbox into Chat Detail", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    const input = screen.getByTestId("rail-chat-input");
    fireEvent.change(input, { target: { value: "git status" } });
    fireEvent.submit(input.closest("form")!);

    expect(await screen.findByTestId("chat-detail")).toBeVisible();
    expect(await screen.findByText("git status", { selector: "pre" })).toBeInTheDocument();
  });

  it("lets users add and remove custom tool/chat sources in Settings", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByLabelText("Rail settings"));
    fireEvent.click(screen.getByTestId("settings-tab-agents"));

    fireEvent.change(screen.getByLabelText("Source name"), { target: { value: "Aider" } });
    fireEvent.change(screen.getByLabelText("Source folder"), { target: { value: "C:\\dev\\aider-logs" } });
    fireEvent.change(screen.getByLabelText("Resume CLI"), { target: { value: "claude" } });
    fireEvent.click(screen.getByText("Add source"));

    expect(await screen.findByText("Aider")).toBeVisible();
    expect(localStorage.getItem("fd.customSources")).toContain("C:\\\\dev\\\\aider-logs");

    fireEvent.click(screen.getByLabelText("Remove source Aider"));
    await waitFor(() => expect(screen.queryByText("Aider")).toBeNull());
  });

  it("switches across Projects, Swarm (HITL/Autonomous), and Runtime views while hiding composer on Swarm/Runtime", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    expect(screen.getByTestId("view-projects")).toHaveAttribute("aria-current", "page");
    expect(screen.getByTestId("rail-chat-input")).toBeVisible();

    fireEvent.click(screen.getByTestId("view-swarm"));
    expect(await screen.findByTestId("swarm-panel")).toBeVisible();
    expect(screen.getByTestId("view-swarm")).toHaveAttribute("aria-current", "page");
    expect(screen.queryByTestId("rail-chat-input")).toBeNull();
    expect(screen.getByText(/Shared notes/i)).toBeVisible();
    expect(screen.getByTestId("swarm-locks-empty")).toBeVisible();
    expect(screen.getByTestId("swarm-handoffs-empty")).toBeVisible();
    expect(screen.getByTestId("swarm-mode-hitl")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("new-swarm-task-btn"));
    expect(screen.getByTestId("swarm-task-builder")).toBeVisible();
    fireEvent.change(screen.getByLabelText("Mission goal"), {
      target: { value: "Add OAuth login" },
    });
    fireEvent.click(screen.getByTestId("mission-preset-fullstack-split"));
    expect(screen.getByLabelText("Worker 1 role")).toHaveValue("Backend");
    expect(screen.getByLabelText("Worker 2 role")).toHaveValue("Frontend");
    fireEvent.click(screen.getByTestId("launch-swarm-btn"));
    expect(await screen.findByTestId("swarm-missions")).toBeVisible();
    expect(screen.getByText("Add OAuth login")).toBeVisible();

    fireEvent.click(screen.getByTestId("swarm-mode-autonomous"));
    await waitFor(() =>
      expect(screen.getByTestId("swarm-mode-autonomous")).toHaveAttribute("aria-pressed", "true"),
    );

    fireEvent.click(screen.getByTestId("view-runtime"));
    expect(await screen.findByTestId("runtime-panel")).toBeVisible();
    expect(screen.getByTestId("view-runtime")).toHaveAttribute("aria-current", "page");
    expect(screen.queryByTestId("rail-chat-input")).toBeNull();
    expect(screen.getByTestId("runtime-tab-live")).toHaveAttribute("aria-selected", "true");

    fireEvent.click(screen.getByTestId("runtime-tab-history"));
    expect(await screen.findByText(/Audit log/i)).toBeVisible();
  });

  it("shows Open-Core Plan & Billing and Remote Escalation controls in Settings Alerts & Plan tab", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByLabelText("Rail settings"));
    fireEvent.click(screen.getByTestId("settings-tab-alerts"));

    expect(await screen.findByTestId("billing-section")).toBeVisible();
    expect(screen.getByTestId("toggle-auto-expand")).toBeChecked();
    expect(screen.getByText("Upgrade Pro")).toBeVisible();
    expect(screen.getByText("Upgrade Team")).toBeVisible();
    expect(screen.getByTestId("escalation-section")).toBeVisible();
    expect(screen.getByLabelText("Webhook URL")).toBeVisible();
  });

  it("updates context, header, model and hides thinking for agents that ignore it", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByText("New chat"));
    expect(await screen.findByTestId("chat-detail")).toBeVisible();

    // Codex supports thinking level
    expect(screen.getByLabelText("Thinking level")).toBeVisible();
    fireEvent.change(screen.getByLabelText("Thinking level"), { target: { value: "high" } });
    expect(screen.getByLabelText("Thinking level")).toHaveValue("high");

    // Gemini ignores thinking level in backend — dropdown hides honestly
    fireEvent.change(screen.getByLabelText("Target agent"), { target: { value: "gemini" } });
    expect(screen.getByTestId("composer-context")).toHaveTextContent(/Replying to gemini/i);
    expect(screen.getByTestId("chat-detail")).toHaveTextContent(/gemini/i);
    expect(screen.queryByLabelText("Thinking level")).toBeNull();

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "gemini-2.5-pro" } });
    expect(screen.getByLabelText("Model")).toHaveValue("gemini-2.5-pro");

    // Antigravity supports thinking level
    fireEvent.change(screen.getByLabelText("Target agent"), { target: { value: "antigravity" } });
    expect(screen.getByLabelText("Thinking level")).toBeVisible();
  });

  it("shows image attachment chip and enables sending without text", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    const sendBtn = screen.getByLabelText("Send message");
    expect(sendBtn).toBeDisabled();

    const file = new File(["fake-png-bytes"], "diagram.png", { type: "image/png" });
    fireEvent.change(screen.getByTestId("image-file-input"), { target: { files: [file] } });

    expect(await screen.findByTestId("attachment-chip")).toHaveTextContent("diagram.png");
    expect(sendBtn).not.toBeDisabled();

    fireEvent.click(screen.getByLabelText("Remove diagram.png"));
    await waitFor(() => expect(screen.queryByTestId("attachment-chip")).toBeNull());
  });

  it("includes antigravity in target selector and shows Custom Agent CLIs in Settings", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    fireEvent.change(screen.getByLabelText("Target agent"), { target: { value: "antigravity" } });
    expect(screen.getByLabelText("Target agent")).toHaveValue("antigravity");

    fireEvent.click(screen.getByLabelText("Rail settings"));
    fireEvent.click(screen.getByTestId("settings-tab-agents"));
    expect(await screen.findByTestId("custom-agents-section")).toBeVisible();
    expect(screen.getByLabelText("Agent binary")).toBeVisible();
  });

  it("renders markdown code blocks with copy button in chat and requires confirmation to kill ports", async () => {
    const { MarkdownText } = await import("./components/rail/MarkdownText");
    const { RuntimePanel } = await import("./components/rail/RuntimePanel");
    const { vi } = await import("vitest");

    const onKillPort = vi.fn();
    render(
      <>
        <MarkdownText text={"Here is code:\n```ts\nconst x = 1;\n```"} />
        <RuntimePanel
          theme={{
            borderCls: "",
            divideCls: "",
            mutedCls: "",
            subtleBg: "",
            hoverBg: "",
            accentText: "",
            accentLine: "",
          }}
          activeRepoRoot="C:/dev/UIFlow"
          projectScripts={[{ name: "dev", command: "npm run dev", kind: "server" }]}
          scriptRunning={null}
          scriptResult={null}
          onRunProjectScript={vi.fn()}
          threads={[]}
          recentEvents={[]}
          auditEntries={[]}
          deployments={null}
          fallbackPorts={[{ port: 1420, pid: 999, processName: "node", url: "http://127.0.0.1:1420" }]}
          fallbackContainers={[]}
          onOpenThread={vi.fn()}
          onRefreshDeployments={vi.fn()}
          onOpenExternal={vi.fn()}
          onOpenLocal={vi.fn()}
          onKillPort={onKillPort}
          onDockerAction={vi.fn()}
          onExportAudit={vi.fn()}
        />
      </>,
    );

    expect(screen.getByText("ts")).toBeVisible();
    expect(screen.getByText("const x = 1;")).toBeVisible();
    expect(screen.getByText("Copy")).toBeVisible();

    expect(screen.getByTestId("runtime-quick-scripts")).toBeVisible();
    expect(screen.getByText("dev")).toBeVisible();
    fireEvent.click(screen.getByLabelText("Stop port 1420"));
    expect(onKillPort).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Kill?"));
    expect(onKillPort).toHaveBeenCalledWith(999, 1420);
  });

  it("renders clickable choice pills for external Antigravity questions in AttentionQueue", async () => {
    const { AttentionQueue } = await import("./components/rail/AttentionQueue");
    const { vi } = await import("vitest");
    const onCopyFocusExternal = vi.fn();

    render(
      <AttentionQueue
        theme={{
          borderCls: "",
          divideCls: "",
          mutedCls: "",
          subtleBg: "",
          hoverBg: "",
          accentText: "",
          accentLine: "",
        }}
        items={[
          {
            kind: "external-question",
            key: "ext:Antigravity:conv-1",
            session: {
              source: "Antigravity",
              sessionId: "conv-1",
              shortId: "conv-1",
              projectPath: "C:/dev/UIFlow",
              projectName: "UIFlow",
              status: "question",
              summary: "Pick one?",
              lastMessage: "Pick one?",
              needsReply: true,
              choices: ["Option A", "Option B"],
              resumableCli: null,
              updatedSecsAgo: 2,
              updatedAtMs: Date.now(),
              transcriptPath: null,
            },
            projectName: "UIFlow",
            chatTitle: "conv-1",
            agent: "Antigravity",
          },
        ]}
        focusedKey="ext:Antigravity:conv-1"
        onFocusKey={vi.fn()}
        draftsByKey={{}}
        onDraftChange={vi.fn()}
        busyKey={null}
        onResolvePermission={vi.fn()}
        onReplyThread={vi.fn()}
        onDismissThread={vi.fn()}
        onReplyExternal={vi.fn()}
        onCopyFocusExternal={onCopyFocusExternal}
        onDismissExternal={vi.fn()}
        onAnswerSwarmQuestion={vi.fn()}
        onDismissSwarmQuestion={vi.fn()}
        onChangeQueue={vi.fn()}
        onLaunchHandoff={vi.fn()}
        onOpenThread={vi.fn()}
        onOpenSession={vi.fn()}
      />,
    );

    expect(screen.getByTestId("external-question-choices")).toBeVisible();
    const optionA = screen.getByRole("button", { name: "Option A" });
    fireEvent.click(optionA);
    expect(optionA).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(screen.getByRole("button", { name: "Copy & focus Antigravity" }));
    expect(onCopyFocusExternal).toHaveBeenCalledWith(
      expect.objectContaining({ sessionId: "conv-1" }),
      "Pick one?: Option A",
    );
  });

  it("supports multi-select grill-me questions with optional note and replies in FormaDeck", async () => {
    const { AttentionQueue } = await import("./components/rail/AttentionQueue");
    const { vi } = await import("vitest");
    const onReplyExternalInFormadeck = vi.fn();
    render(
      <AttentionQueue
        theme={{
          borderCls: "border-white/10",
          divideCls: "divide-white/10",
          mutedCls: "text-white/60",
          subtleBg: "bg-white/5",
          hoverBg: "hover:bg-white/10",
          accentText: "text-white",
          accentLine: "bg-white",
        }}
        items={[
          {
            kind: "external-question",
            key: "ext:Antigravity:conv-2",
            session: {
              source: "Antigravity",
              sessionId: "conv-2",
              shortId: "conv-2",
              projectPath: "C:/dev/UIFlow",
              projectName: "UIFlow",
              status: "question",
              summary: "Which platforms?",
              lastMessage: "Which platforms?",
              needsReply: true,
              questions: [
                {
                  question: "Which platforms?",
                  options: ["Web", "Desktop", "Mobile"],
                  multiSelect: true,
                },
              ],
              resumableCli: null,
              updatedSecsAgo: 2,
              updatedAtMs: Date.now(),
              transcriptPath: null,
            },
            projectName: "UIFlow",
            chatTitle: "conv-2",
            agent: "Antigravity",
          },
        ]}
        focusedKey="ext:Antigravity:conv-2"
        onFocusKey={vi.fn()}
        draftsByKey={{ "ext:Antigravity:conv-2": "Prioritize Windows" }}
        onDraftChange={vi.fn()}
        busyKey={null}
        onResolvePermission={vi.fn()}
        onReplyThread={vi.fn()}
        onDismissThread={vi.fn()}
        onReplyExternal={vi.fn()}
        onReplyExternalInFormadeck={onReplyExternalInFormadeck}
        onCopyFocusExternal={vi.fn()}
        onDismissExternal={vi.fn()}
        onAnswerSwarmQuestion={vi.fn()}
        onDismissSwarmQuestion={vi.fn()}
        onChangeQueue={vi.fn()}
        onLaunchHandoff={vi.fn()}
        onOpenThread={vi.fn()}
        onOpenSession={vi.fn()}
      />,
    );

    expect(screen.getByText("Select all that apply")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Web" }));
    fireEvent.click(screen.getByRole("button", { name: "Desktop" }));
    fireEvent.click(screen.getByRole("button", { name: "Reply in FormaDeck ↑" }));
    expect(onReplyExternalInFormadeck).toHaveBeenCalledWith(
      expect.objectContaining({ sessionId: "conv-2" }),
      "Which platforms?: Web, Desktop\nNote: Prioritize Windows",
    );
  });

  it("groups tool entries into collapsible actions and formats user/assistant transcript messages", async () => {
    const { ChatDetailView } = await import("./components/rail/ChatDetailView");
    const { createRef } = await import("react");
    const { vi } = await import("vitest");

    render(
      <ChatDetailView
        theme={{
          borderCls: "",
          divideCls: "",
          mutedCls: "",
          subtleBg: "",
          hoverBg: "",
          accentText: "",
          accentLine: "",
        }}
        activeProjectName="UIFlow"
        chatTarget="antigravity"
        activeThread={undefined}
        selectedSession={{
          source: "Antigravity",
          sessionId: "cadb5b9",
          shortId: "cadb5b9",
          projectPath: "C:/dev/UIFlow",
          projectName: "UIFlow",
          status: "idle",
          summary: "Done",
          lastMessage: "Done",
          needsReply: false,
          resumableCli: null,
          updatedSecsAgo: 1,
          updatedAtMs: Date.now(),
          transcriptPath: null,
        }}
        transcript={[
          { role: "user", text: "Fix the reader", time: "21:52:00" },
          { role: "tool", text: "Applied 2 edits in adapters.rs", time: "21:52:08" },
          { role: "tool", text: "Applied 2 edits in daemon.ts", time: "21:52:19" },
          { role: "assistant", text: "All **fixed** now.", time: "21:52:48" },
        ]}
        transcriptLoading={false}
        onBack={vi.fn()}
        onNewThread={vi.fn()}
        onDeleteThread={vi.fn()}
        onStopRun={vi.fn()}
        onResumeExternal={vi.fn()}
        chatEndRef={createRef()}
      />,
    );

    expect(screen.getByText(/You · 21:52:00/)).toBeVisible();
    expect(screen.getByText(/Antigravity · 21:52:48/)).toBeVisible();
    expect(screen.getByText("2 actions")).toBeVisible();
    expect(screen.getByText("fixed")).toBeVisible();
    expect(screen.queryByText("GENERIC")).not.toBeInTheDocument();
  });

  it("supports bulk fan-out generating 12+ workers with multi-dependency synthesizer", async () => {
    const { buildShardedWorkers, buildClonedWorkers, getWorkerDeps } = await import(
      "./components/rail/missions"
    );

    const targets = Array.from({ length: 12 }, (_, i) => `src/mod-${i + 1}.ts`);
    const sharded = buildShardedWorkers({
      targets,
      template: "Audit {{target}}",
      rolePrefix: "Auditor",
      agentStrategy: "round-robin",
      available: ["codex", "gemini", "copilot"],
      addSynthesizer: true,
    });
    expect(sharded).toHaveLength(13);
    expect(sharded[0]!.task).toBe("Audit src/mod-1.ts");
    const synth = sharded[12]!;
    expect(synth.role).toBe("Synthesizer");
    expect(getWorkerDeps(synth)).toHaveLength(12);

    const cloned = buildClonedWorkers({
      count: 20,
      rolePrefix: "Worker",
      task: "Run check",
      agentStrategy: "codex",
      available: ["codex"],
      addSynthesizer: true,
    });
    expect(cloned).toHaveLength(21);
    expect(getWorkerDeps(cloned[20]!)).toHaveLength(20);
  });

  it("opens Bulk Fan-Out in Swarm UI and generates 13 workers (12 clones + synthesizer)", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByTestId("view-swarm"));
    fireEvent.click(await screen.findByTestId("new-swarm-task-btn"));
    fireEvent.click(screen.getByTestId("toggle-bulk-fanout"));
    fireEvent.click(screen.getByRole("button", { name: "Clone N copies" }));
    fireEvent.click(screen.getByRole("button", { name: "12" }));
    fireEvent.click(screen.getByTestId("generate-bulk-workers"));

    expect(await screen.findByText("Workers (13)")).toBeVisible();
    expect(screen.getByTestId("launch-swarm-btn")).toHaveTextContent("Launch Swarm (13)");
  });
});
