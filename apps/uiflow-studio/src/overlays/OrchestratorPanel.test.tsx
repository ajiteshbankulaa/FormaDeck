import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { createInitialState } from "../lib/packs";
import { OrchestratorPanel } from "./OrchestratorPanel";

describe("Orchestrator defaults and 4-tab UI", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("enables the Edge Orchestrator and keeps the floating companion opt-in by default", () => {
    const initial = createInitialState();
    expect(initial.companion.edgeDrawerEnabled).toBe(true);
    expect(initial.companion.characterEnabled).toBe(false);
  });

  it("renders all 4 orchestrator tabs and switches between them", () => {
    render(<OrchestratorPanel mode="popout" aesthetic="obsidian" />);

    expect(screen.getByRole("tab", { name: /Agents/i })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("Sessions")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Chat/i }));
    expect(screen.getByRole("tab", { name: /Chat/i })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("Chat thread")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Diff/i }));
    expect(screen.getByRole("tab", { name: /Diff/i })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByPlaceholderText(/Commit message/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Runtime/i }));
    expect(screen.getByRole("tab", { name: /Runtime/i })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText(/Listening Ports/i)).toBeInTheDocument();
    expect(screen.getByText(/Docker/i)).toBeInTheDocument();
  });

  it("supports creating additional Mini-Chat threads", () => {
    render(<OrchestratorPanel mode="popout" aesthetic="obsidian" initialTab="chat" />);
    const threadSelect = screen.getByLabelText("Chat thread") as HTMLSelectElement;
    expect(threadSelect.options).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: /\+ New/i }));
    expect(threadSelect.options).toHaveLength(2);
  });

  it("toggles the inline New Task spawn form with worktree option", () => {
    render(<OrchestratorPanel mode="popout" aesthetic="obsidian" initialTab="agents" />);
    fireEvent.click(screen.getByRole("button", { name: /New Task/i }));
    expect(screen.getByLabelText("Task agent")).toBeInTheDocument();
    fireEvent.click(screen.getByText(/Isolated worktree/i));
    expect(screen.getByPlaceholderText(/Branch name/i)).toBeInTheDocument();
  });
});
