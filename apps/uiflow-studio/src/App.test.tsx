import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { App } from "./App";

describe("FormaDeck Edge Command Rail", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("renders collapsed edge handle by default and expands directly on hover", async () => {
    render(<App />);
    const handle = screen.getByTestId("edge-handle");
    expect(handle).toBeInTheDocument();
    expect(handle).toHaveAttribute("data-action", "idle");
    expect(handle).toHaveAttribute("title", "All clear · hover to open");
    expect(screen.getByTestId("command-rail")).not.toBeVisible();

    fireEvent.mouseEnter(handle);

    await waitFor(() => expect(screen.getByTestId("command-rail")).toBeVisible());
    expect(screen.getByTestId("rail-tab-projects")).toBeInTheDocument();
    expect(screen.getByTestId("rail-tab-chats")).toBeInTheDocument();
    expect(screen.getByTestId("rail-tab-tasks")).toBeInTheDocument();
    expect(screen.getByTestId("rail-tab-deploy")).toBeInTheDocument();
  });

  it("hides on leave after focusing the composer without losing the draft", async () => {
    render(<App />);
    const edge = screen.getByTestId("edge-handle");
    fireEvent.mouseEnter(edge);
    await waitFor(() => expect(screen.getByTestId("command-rail")).toBeVisible());
    const input = await screen.findByLabelText("Message");
    fireEvent.focus(input);
    fireEvent.change(input, {target:{value:"keep me"}});
    fireEvent.mouseLeave(edge);
    await waitFor(() => expect(screen.getByTestId("command-rail")).not.toBeVisible());
    fireEvent.mouseEnter(edge);
    await waitFor(() => expect(input).toBeVisible());
    expect(input).toHaveValue("keep me");
  });

  it("keeps the draft, tab and chat preferences across collapse", async () => {
    render(<App />);
    const toggle = screen.getByTestId("edge-handle");
    fireEvent.click(toggle);
    fireEvent.click(screen.getByTestId("rail-tab-chats"));
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "draft" } });
    fireEvent.click(screen.getByLabelText("Chat settings"));
    fireEvent.click(screen.getByLabelText("Large chat text"));
    fireEvent.click(toggle);
    await waitFor(() => expect(screen.getByTestId("command-rail")).not.toBeVisible());
    fireEvent.click(toggle);
    expect(await screen.findByLabelText("Message")).toHaveValue("draft");
    expect(screen.getByTestId("rail-tab-chats")).toHaveAttribute("aria-selected", "true");
    expect(localStorage.getItem("fd.largeChat")).toBe("true");
  });

  it("switches across Projects, Chats, Tasks, and Deploy tabs", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    fireEvent.click(screen.getByTestId("rail-tab-chats"));
    expect(await screen.findByText(/Send a message below/i)).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("rail-tab-tasks"));
    expect(await screen.findByText(/No pending approvals/i)).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("rail-tab-deploy"));
    expect(await screen.findByText(/No recent GitHub Actions runs found/i)).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("rail-tab-projects"));
    expect(await screen.findByText(/Git status unavailable/i)).toBeInTheDocument();
  });

  it("customizes trigger style, screen edge, and visible tabs in inline settings", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    fireEvent.click(screen.getByLabelText("Rail settings"));
    expect(await screen.findByText("Trigger Style")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("trigger-click"));
    expect(screen.getByTestId("trigger-click")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("side-left"));
    expect(screen.getByTestId("side-left")).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByTestId("toggle-tab-deploy"));
    fireEvent.click(screen.getByText("Back"));

    expect(screen.queryByTestId("rail-tab-deploy")).not.toBeInTheDocument();
    expect(screen.getByTestId("rail-tab-projects")).toBeInTheDocument();
  });

  it("sends a message from the persistent bottom chatbox into Chats", async () => {
    render(<App />);
    fireEvent.click(screen.getByTestId("edge-handle"));

    const input = screen.getByTestId("rail-chat-input");
    fireEvent.change(input, { target: { value: "git status" } });
    fireEvent.submit(input.closest("form")!);

    await waitFor(() => {
      expect(screen.getByTestId("rail-tab-chats")).toHaveAttribute("aria-selected", "true");
    });
    expect(await screen.findByText("git status", {selector: "pre"})).toBeInTheDocument();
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
});
