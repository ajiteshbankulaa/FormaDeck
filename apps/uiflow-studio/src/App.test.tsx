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
    fireEvent.click(screen.getByLabelText("Chat settings"));
    fireEvent.click(screen.getByLabelText("Large chat text"));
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

    fireEvent.click(screen.getByLabelText("Runtime & deploys"));
    expect(await screen.findByTestId("runtime-panel")).toBeVisible();
    expect(await screen.findByText(/No recent GitHub Actions runs found/i)).toBeInTheDocument();
    fireEvent.click(screen.getByText("Back"));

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
    expect(await screen.findByText("Trigger Style")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("trigger-click"));
    expect(screen.getByTestId("trigger-click")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("side-left"));
    expect(screen.getByTestId("side-left")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("toggle-chatbox"));
    fireEvent.click(screen.getByText("Back"));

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

    fireEvent.change(screen.getByLabelText("Source name"), { target: { value: "Aider" } });
    fireEvent.change(screen.getByLabelText("Source folder"), { target: { value: "C:\\dev\\aider-logs" } });
    fireEvent.change(screen.getByLabelText("Resume CLI"), { target: { value: "claude" } });
    fireEvent.click(screen.getByText("Add source"));

    expect(await screen.findByText("Aider")).toBeVisible();
    expect(localStorage.getItem("fd.customSources")).toContain("C:\\\\dev\\\\aider-logs");

    fireEvent.click(screen.getByLabelText("Remove source Aider"));
    await waitFor(() => expect(screen.queryByText("Aider")).toBeNull());
  });

  it("switches across Projects, Swarm (HITL/Autonomous), and Audit views", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    expect(screen.getByTestId("view-projects")).toHaveAttribute("aria-current", "page");
    fireEvent.click(screen.getByTestId("view-swarm"));
    expect(await screen.findByTestId("swarm-panel")).toBeVisible();
    expect(screen.getByTestId("swarm-mode-hitl")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("swarm-mode-autonomous"));
    await waitFor(() =>
      expect(screen.getByTestId("swarm-mode-autonomous")).toHaveAttribute("aria-pressed", "true"),
    );

    fireEvent.click(screen.getByTestId("view-audit"));
    expect(await screen.findByTestId("runtime-panel")).toBeVisible();
    expect(await screen.findByText(/Audit Ledger/i)).toBeVisible();
  });

  it("shows Open-Core Plan & Billing and Remote Escalation controls in Settings", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByLabelText("Rail settings"));

    expect(await screen.findByTestId("billing-section")).toBeVisible();
    expect(screen.getByText("Upgrade Pro")).toBeVisible();
    expect(screen.getByText("Upgrade Team")).toBeVisible();
    expect(screen.getByTestId("escalation-section")).toBeVisible();
    expect(screen.getByLabelText("Webhook URL")).toBeVisible();
  });

  it("updates context, header, model and thinking level when switching to gemini in a new chat", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));
    fireEvent.click(screen.getByText("New chat"));
    expect(await screen.findByTestId("chat-detail")).toBeVisible();

    fireEvent.change(screen.getByLabelText("Target agent"), { target: { value: "gemini" } });
    expect(screen.getByTestId("composer-context")).toHaveTextContent(/Replying to gemini/i);
    expect(screen.getByTestId("chat-detail")).toHaveTextContent(/gemini/i);

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "gemini-2.5-pro" } });
    expect(screen.getByLabelText("Model")).toHaveValue("gemini-2.5-pro");

    fireEvent.change(screen.getByLabelText("Thinking level"), { target: { value: "high" } });
    expect(screen.getByLabelText("Thinking level")).toHaveValue("high");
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
    expect(await screen.findByTestId("custom-agents-section")).toBeVisible();
    expect(screen.getByLabelText("Agent binary")).toBeVisible();
  });
});
