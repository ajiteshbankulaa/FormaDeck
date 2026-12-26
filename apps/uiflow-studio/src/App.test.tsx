import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { App } from "./App";

afterEach(() => {
  cleanup();
});

describe("FormaDeck Studio Shell", () => {
  it("renders title and all three capability tiers", () => {
    const html = renderToStaticMarkup(<App />);
    expect(html).toContain("FormaDeck Studio");
    expect(html).toContain("L1_THEME");
    expect(html).toContain("L2_WORKFLOW");
    expect(html).toContain("L3_SHIM");
    expect(html).toContain("Schema v1.0.0");
  });

  it("switches between all five views through the top-bar tabs", async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(screen.getAllByRole("tab")).toHaveLength(5);
    expect(screen.getByRole("heading", { level: 1, name: "Live Demo Studio" })).toBeInTheDocument();
    expect(screen.getByTestId("daemon-pill")).toHaveTextContent("demo mode");
    expect(screen.getByTestId("daemon-pill")).toHaveAttribute("data-connected", "false");

    const routes: Array<[string, string]> = [
      ["Avatar Model Hub", "Avatar Model Hub"],
      ["UX & Skills Workbench", "UX & Skills Workbench"],
      ["Multi-Agent Mission Control", "Multi-Agent Mission Control"],
      ["Safety, Policy & Audit", "Safety, Policy & Audit"],
      ["Live Demo Studio", "Live Demo Studio"],
    ];
    for (const [tabName, heading] of routes) {
      await user.click(screen.getByRole("tab", { name: tabName }));
      expect(screen.getByRole("tab", { name: tabName })).toHaveAttribute("aria-selected", "true");
      expect(screen.getByRole("heading", { level: 1, name: heading })).toBeInTheDocument();
      expect(screen.getByRole("tabpanel", { name: tabName })).toBeInTheDocument();
    }
  });
});

describe("Live Demo Studio", () => {
  it("drives the companion, terminal, chat, and movable canvas regions", async () => {
    const user = userEvent.setup();
    render(<App />);

    const companion = () => screen.getByTestId("companion");
    expect(companion()).toHaveAttribute("data-state", "working");

    await user.click(screen.getByRole("button", { name: "Error" }));
    expect(companion()).toHaveAttribute("data-state", "error");
    const terminal = screen.getByTestId("terminal-lines");
    expect(within(terminal).getByText(/mismatched types in rules\.rs/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Success" }));
    expect(companion()).toHaveAttribute("data-state", "success");
    expect(within(screen.getByTestId("terminal-lines")).getByText(/86 passed · 0 failed/)).toBeInTheDocument();

    const canvas = () => screen.getByTestId("demo-canvas");
    expect(canvas()).toHaveAttribute("data-activity-bar", "left");
    expect(canvas()).toHaveAttribute("data-sidebar", "left");
    expect(canvas()).toHaveAttribute("data-panel", "bottom");

    await user.click(screen.getByRole("button", { name: "Dock sidebar right" }));
    expect(canvas()).toHaveAttribute("data-sidebar", "right");
    await user.click(screen.getByRole("button", { name: "Dock panel right" }));
    expect(canvas()).toHaveAttribute("data-panel", "right");
    await user.click(screen.getByRole("button", { name: "Hide activity bar" }));
    expect(canvas()).toHaveAttribute("data-activity-bar", "hidden");
    await user.click(screen.getByRole("button", { name: "Show activity bar" }));
    expect(canvas()).toHaveAttribute("data-activity-bar", "left");
    await user.click(screen.getByRole("button", { name: "Reset layout" }));
    expect(canvas()).toHaveAttribute("data-sidebar", "left");
    expect(canvas()).toHaveAttribute("data-panel", "bottom");

    await user.type(screen.getByLabelText("Message Studio AI"), "Explain this diff");
    await user.click(screen.getByRole("button", { name: "Send message" }));
    const messages = screen.getByTestId("chat-messages");
    expect(within(messages).getByText("Explain this diff")).toBeInTheDocument();
    expect(within(messages).getByText(/Open Safety & Audit to inspect target-by-target unified diffs/)).toBeInTheDocument();
    expect(screen.getByLabelText("Message Studio AI")).toHaveValue("");
  });
});

describe("Avatar Model Hub", () => {
  it("filters models, assigns the companion, and imports local packs", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("tab", { name: "Avatar Model Hub" }));

    expect(within(screen.getByTestId("model-grid")).getAllByRole("button")).toHaveLength(10);
    expect(screen.getByRole("button", { name: "Inspect Nova (Petdex 8×9)" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^vrm_3d/ }));
    let grid = screen.getByTestId("model-grid");
    expect(within(grid).getAllByRole("button")).toHaveLength(2);
    expect(within(grid).getByRole("button", { name: "Inspect Atlas 3D" })).toBeInTheDocument();
    expect(within(grid).queryByRole("button", { name: "Inspect Nova (Petdex 8×9)" })).toBeNull();

    await user.click(screen.getByRole("button", { name: /^All formats/ }));
    await user.type(screen.getByLabelText("Search avatar models"), "Echo");
    grid = screen.getByTestId("model-grid");
    expect(within(grid).getAllByRole("button")).toHaveLength(1);
    expect(within(grid).getByRole("button", { name: "Inspect Echo (Live2D)" })).toBeInTheDocument();
    await user.clear(screen.getByLabelText("Search avatar models"));

    await user.click(screen.getByRole("button", { name: "Inspect Atlas 3D" }));
    expect(screen.getByRole("button", { name: "Set as companion" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "Set as companion" }));
    expect(screen.getByRole("button", { name: "Active companion" })).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Try sample drop" }));
    expect(await screen.findByText("Import log")).toBeInTheDocument();
    const afterGrid = screen.getByTestId("model-grid");
    expect(within(afterGrid).getAllByRole("button")).toHaveLength(12);
    expect(within(afterGrid).getByRole("button", { name: "Inspect Biscuit Pet" })).toBeInTheDocument();
    expect(within(afterGrid).getByRole("button", { name: "Inspect Ember Clawd" })).toBeInTheDocument();
    expect(screen.getByTestId("imported-themes")).toHaveTextContent("Kanagawa Wave");
    expect(screen.getAllByText("12 models").length).toBeGreaterThan(0);
    expect(screen.getAllByTestId("toast").some((node) => node.textContent?.includes("Imported 2 avatars + 1 palette."))).toBe(true);

    const input = screen.getByLabelText("Choose avatar or palette files");
    const upload = new File(
      [JSON.stringify({ name: "Uploaded Pal", meta: { columns: 8, rows: 9, frameWidth: 192, frameHeight: 208 } })],
      "pet.json",
      { type: "application/json" },
    );
    await user.upload(input, upload);
    expect(await screen.findByRole("button", { name: "Inspect Uploaded Pal" })).toBeInTheDocument();
    expect(within(screen.getByTestId("model-grid")).getAllByRole("button")).toHaveLength(13);
  });
});

describe("UX & Skills Workbench", () => {
  it("compiles skills, updates shaders and ergonomics, and digest-binds shim approvals", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("tab", { name: "UX & Skills Workbench" }));

    expect(screen.getByTestId("compiled-skill")).toHaveTextContent("name: focus-build-loop");
    const slug = screen.getByLabelText("Skill slug");
    await user.clear(slug);
    await user.type(slug, "Bad Slug!");
    expect(screen.getByRole("alert")).toHaveTextContent("Use lowercase letters");
    expect(screen.queryByTestId("compiled-skill")).toBeNull();

    await user.clear(slug);
    await user.type(slug, "my-skill");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByTestId("compiled-skill")).toHaveTextContent("name: my-skill");

    const outputTabs = screen.getByTestId("compile-outputs");
    await user.click(within(outputTabs).getByRole("button", { name: "Gemini CLI" }));
    expect(screen.getByText("~/.gemini/skills/my-skill/SKILL.md")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cursor opt-in" }));
    expect(within(screen.getByTestId("compile-outputs")).getByRole("button", { name: "Cursor" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Slash command" }));
    expect(screen.getByText("~/.gemini/commands/my-skill.toml")).toBeInTheDocument();
    expect(screen.getByTestId("compiled-skill")).toHaveTextContent("prompt =");

    await user.click(screen.getByRole("radio", { name: "Select shader bloom-edge" }));
    expect(screen.getByTestId("shader-preview")).toHaveAttribute("data-shader", "bloom-edge");
    expect(screen.getByTestId("shader-preview")).toHaveAttribute("data-enabled", "false");
    await user.click(screen.getByRole("switch", { name: "Enable shader bloom-edge" }));
    expect(screen.getByTestId("shader-preview")).toHaveAttribute("data-enabled", "true");

    fireEvent.change(screen.getByLabelText("Tab width"), { target: { value: "4" } });
    expect(screen.getByText("4 spaces")).toBeInTheDocument();
    await user.click(screen.getByRole("switch", { name: "Minimap" }));
    expect(screen.getByRole("switch", { name: "Minimap" })).toHaveAttribute("aria-checked", "false");

    expect(screen.getByText("1 approved")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Approve shim run-tests" }));
    expect(screen.getByText("2 approved")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Edit shim run-tests" }));
    const argsInput = screen.getByLabelText("Edit args for run-tests");
    await user.clear(argsInput);
    await user.type(argsInput, "test --workspace --all-features");
    await user.click(screen.getByRole("button", { name: "Save shim run-tests" }));
    expect(screen.getByText("1 approved")).toBeInTheDocument();
    expect(screen.getAllByText("Auto-revoked")).toHaveLength(2);
    expect(screen.getByRole("button", { name: "Approve shim run-tests" })).toBeInTheDocument();
    expect(screen.getAllByTestId("toast").some((node) => node.textContent?.includes("auto-revoked"))).toBe(true);

    // Chat code-block theme and terminal scrollback write through to the Live Demo canvas.
    const codeTheme = screen.getByLabelText("Code block theme");
    await user.clear(codeTheme);
    await user.type(codeTheme, "tokyo-night");
    fireEvent.change(screen.getByLabelText("Scrollback"), { target: { value: "8000" } });
    expect(screen.getByText("8,000 lines")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Live Demo Studio" }));
    expect(screen.getByText("scrollback 8,000")).toBeInTheDocument();
    const chatCode = within(screen.getByTestId("chat-messages")).getByText("cargo test --workspace");
    expect(chatCode.tagName).toBe("CODE");
    expect(chatCode).toHaveStyle({ color: "#7aa2f7", backgroundColor: "#1a1b26" });
  });
});

describe("Multi-Agent Mission Control", () => {
  it("reviews HOOTL diffs, resolves the queue, and controls agents and leases", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("tab", { name: "Multi-Agent Mission Control" }));

    expect(screen.getAllByTestId("unified-diff")).toHaveLength(3);
    expect(screen.getByText("3 pending")).toBeInTheDocument();

    // The topology nests agents under their real parentId.
    expect(screen.queryByTestId("agent-column-freebuff-worker")).toBeNull();
    const claudeColumn = screen.getByTestId("agent-column-claude-code");
    expect(within(claudeColumn).getByRole("button", { name: "Select agent claude-code" })).toBeInTheDocument();
    const nestedWorker = screen.getByTestId("children-of-claude-code");
    expect(within(nestedWorker).getByRole("button", { name: "Select agent freebuff-worker" })).toBeInTheDocument();
    expect(screen.queryByTestId("children-of-codex-cli")).toBeNull();

    const first = screen.getByTestId("escalation-esc-7f3a91c2");
    const diff = within(first).getByTestId("unified-diff");
    expect(diff).toHaveTextContent("revoked");
    expect(diff).toHaveTextContent("approved");

    await user.type(screen.getByLabelText("Decision note for esc-7f3a91c2"), "Tests are in scope");
    await user.click(screen.getByRole("button", { name: "Approve esc-7f3a91c2" }));
    expect(screen.queryByTestId("escalation-esc-7f3a91c2")).toBeNull();
    expect(screen.getByText("2 pending")).toBeInTheDocument();
    expect(screen.getByText("approved")).toBeInTheDocument();
    expect(screen.getAllByTestId("toast").some((node) => node.textContent?.includes("Approved esc-7f3a91c2"))).toBe(true);

    await user.click(screen.getByRole("button", { name: "Reject esc-2b8e44d0" }));
    expect(screen.queryByTestId("escalation-esc-2b8e44d0")).toBeNull();
    expect(screen.getByText("1 pending")).toBeInTheDocument();
    expect(screen.getByText("rejected")).toBeInTheDocument();
    expect(screen.getByTestId("escalation-esc-9c01d4af")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Release lease lease-7c3f0b12" }));
    expect(screen.queryByRole("button", { name: "Release lease lease-7c3f0b12" })).toBeNull();
    expect(screen.getByText("4 active")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Select agent claude-code" }));
    await user.click(screen.getByRole("button", { name: "Pause agent claude-code" }));
    expect(screen.getByRole("button", { name: "Resume agent claude-code" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Resume agent claude-code" }));
    expect(screen.getByRole("button", { name: "Pause agent claude-code" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Kill-switch agent claude-code" }));
    expect(screen.queryByRole("button", { name: "Kill-switch agent claude-code" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Confirm kill agent claude-code" }));
    expect(screen.queryByRole("button", { name: "Release lease lease-4a91c2e0" })).toBeNull();
    expect(screen.getByText("3 active")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Kill-switch agent claude-code" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Select agent claude-code" })).toHaveTextContent("Killed");

    // Approving shim.run:run-tests in Mission Control also unlocks the shim in the Workbench.
    await user.click(screen.getByRole("tab", { name: "UX & Skills Workbench" }));
    expect(screen.getByText("2 approved")).toBeInTheDocument();
  });
});

describe("Safety, Policy & Audit", () => {
  it("gates Apply on diff review, applies as a transaction, undoes, and verifies the ledger", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("tab", { name: "Safety, Policy & Audit" }));

    const apply = () => screen.getByRole("button", { name: "Apply included patches" });
    expect(apply()).toBeDisabled();
    const previewDiff = screen.getByTestId("unified-diff");
    expect(previewDiff).toHaveTextContent("~/.claude/settings.json");
    expect(previewDiff).toHaveTextContent("theme");

    await user.click(screen.getByRole("button", { name: "Preview ~/.claude/settings.json" }));
    expect(screen.getByText("1/5 previewed")).toBeInTheDocument();
    expect(apply()).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Include ~/.uiflow/trust.json in apply" }));
    expect(apply()).toHaveTextContent("Apply 4 targets");
    await user.click(screen.getByRole("button", { name: "Include ~/.uiflow/trust.json in apply" }));
    expect(apply()).toHaveTextContent("Apply 5 targets");
    expect(apply()).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Preview all" }));
    expect(screen.getByText("5/5 previewed")).toBeInTheDocument();
    expect(apply()).toBeEnabled();

    await user.click(apply());
    expect(apply()).toBeDisabled();
    expect(screen.getAllByTestId("toast").some((node) => node.textContent?.includes("Applied 5 targets · tx-0001"))).toBe(true);
    expect(screen.getAllByText("tx-0001").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("chain verified")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Undo tx-0001" }));
    expect(screen.queryByRole("button", { name: "Undo tx-0001" })).toBeNull();
    expect(screen.getAllByText("undone").length).toBeGreaterThanOrEqual(2);
    expect(apply()).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "Verify ledger chain" }));
    expect(await screen.findByText(/Ledger verified · \d+ entries/)).toBeInTheDocument();
    expect(screen.queryByText("not run yet")).toBeNull();
    expect(screen.getByText(/Showing the latest 8 of 10 entries/)).toBeInTheDocument();
    expect(screen.getByText("OSS")).toBeInTheDocument();
    expect(screen.getByText("Pro")).toBeInTheDocument();
    expect(screen.getByText("Team")).toBeInTheDocument();
    expect(screen.getAllByText("Not connected — never required.")).toHaveLength(2);
    expect(screen.getByText("uiflowd offline")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Refresh daemon snapshot" }));
    expect(await screen.findByText(/Browser preview — desktop bridge inactive/)).toBeInTheDocument();
    expect(screen.getByTestId("daemon-pill")).toHaveTextContent("demo mode");
  });
});
