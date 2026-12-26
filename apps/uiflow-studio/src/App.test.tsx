import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { App } from "./App";

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.dataset.aesthetic = "obsidian";
  document.documentElement.dataset.nav = "rail";
});

describe("FormaDeck Desktop Shell", () => {
  it("renders exactly 3 main pages in the default hybrid icon rail", () => {
    render(<App />);
    const tabs = screen.getAllByRole("tab");
    expect(tabs.map((t) => t.getAttribute("aria-label") || t.textContent)).toEqual([
      "Marketplace",
      "Editor",
      "Companion",
    ]);
    expect(screen.getAllByText("Curated Packs").length).toBeGreaterThanOrEqual(1);
  });

  it("switches aesthetics and navigation layouts via Settings", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Open settings" }));

    fireEvent.click(screen.getByTestId("aesthetic-paper"));
    expect(document.documentElement.dataset.aesthetic).toBe("paper");

    fireEvent.click(screen.getByTestId("aesthetic-glass"));
    expect(document.documentElement.dataset.aesthetic).toBe("glass");

    fireEvent.click(screen.getByTestId("navlayout-topbar"));
    expect(document.documentElement.dataset.nav).toBe("topbar");

    fireEvent.click(screen.getByTestId("navlayout-rail"));
    expect(document.documentElement.dataset.nav).toBe("rail");
  });
});

describe("Marketplace", () => {
  it("filters packs, previews diffs, applies a pack, and undoes", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Cozy" }));
    expect(screen.getByTestId("pack-card-cozy-matcha")).toBeInTheDocument();
    expect(screen.queryByTestId("pack-card-minimal-ink")).not.toBeInTheDocument();

    fireEvent.click(screen.getByTestId("pack-card-cozy-matcha"));
    fireEvent.click(screen.getByRole("button", { name: "Preview Diff" }));
    expect(screen.getByRole("dialog", { name: "Preview changes" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Apply to \d+ tools?/ }));
    expect(screen.getByRole("button", { name: /Undo last apply \(Cozy Matcha\)/ })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Undo last apply \(Cozy Matcha\)/ }));
    expect(screen.queryByRole("button", { name: /Undo last apply/ })).not.toBeInTheDocument();
  });

  it("shows Master Suite categories and applies/clears live Studio UI skins", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Games" }));
    expect(screen.getByTestId("pack-card-underground-8bit")).toBeInTheDocument();
    expect(screen.getByTestId("pack-card-ancient-slate")).toBeInTheDocument();
    expect(screen.queryByTestId("pack-card-minimal-ink")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Anime" }));
    expect(screen.getByTestId("pack-card-magi-command")).toBeInTheDocument();
    expect(screen.getByTestId("pack-card-phantom-thief")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Film & TV" }));
    expect(screen.getByTestId("pack-card-lumon-terminal")).toBeInTheDocument();
    expect(screen.getByTestId("pack-card-grand-concierge")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Art Styles" }));
    expect(screen.getByTestId("pack-card-tactile-synth")).toBeInTheDocument();
    expect(screen.getByTestId("pack-card-neo-brutalist-ink")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Games" }));
    fireEvent.click(screen.getByTestId("pack-card-underground-8bit"));
    fireEvent.click(screen.getByRole("button", { name: "Preview Skin Live" }));
    expect(document.documentElement.dataset.skin).toBe("underground-8bit");
    expect(document.documentElement.dataset.skinClip).toBe("pixel");

    fireEvent.click(screen.getByRole("button", { name: "Open settings" }));
    fireEvent.click(screen.getByTestId("aesthetic-paper"));
    expect(document.documentElement.dataset.aesthetic).toBe("paper");
    expect(document.documentElement.dataset.skin).toBeUndefined();
  });
});

describe("Editor", () => {
  it("defaults to Code mode and syncs changes with Visual mode", () => {
    render(<App />);
    fireEvent.click(screen.getByRole("tab", { name: "Editor" }));
    expect(screen.getByTestId("editor-code-pane")).toBeInTheDocument();

    const textarea = screen.getByLabelText("Theme manifest code editor") as HTMLTextAreaElement;
    const updated = textarea.value.replace('"#7c8cff"', '"#123456"');
    fireEvent.change(textarea, { target: { value: updated } });
    expect(screen.getByText("Valid")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Visual" }));
    expect(screen.getByTestId("editor-visual-pane")).toBeInTheDocument();
    const hexInput = screen.getByLabelText("Accent hex") as HTMLInputElement;
    expect(hexInput.value).toBe("#123456");
  });
});

describe("Companion & Edge Drawer", () => {
  it("supports character, edge drawer, and both modes with live approve/deny", () => {
    render(<App />);
    // In-window floating companion is intentionally omitted from the main Studio shell
    // to prevent duplicate companions alongside the native OS #overlay-pet window.
    // The Edge Orchestrator handle is enabled by default.
    expect(screen.queryByTestId("floating-companion")).not.toBeInTheDocument();
    expect(screen.getByTestId("edge-drawer-overlay")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "Companion" }));
    fireEvent.click(screen.getByRole("button", { name: "Both" }));
    expect(screen.queryByTestId("floating-companion")).not.toBeInTheDocument();
    expect(screen.getByTestId("edge-drawer-overlay")).toBeInTheDocument();
    expect(screen.getByTestId("avatar-card-kuro-bot")).toHaveAttribute("aria-pressed", "true");

    // Expand edge drawer and approve Codex question.
    fireEvent.click(screen.getByTestId("edge-drawer-handle"));
    expect(screen.getByText("Run database migration script?")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(screen.queryByText("Run database migration script?")).not.toBeInTheDocument();
  });
});
