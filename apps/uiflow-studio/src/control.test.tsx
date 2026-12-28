// SPDX-License-Identifier: MPL-2.0
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { App } from "./App";
import { streamChat } from "./lib/chat";
import { outcome } from "./lib/control";
import { ReviewHandoff } from "./components/Handoff";

vi.mock("./lib/chat", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./lib/chat")>()),
  installedAgents: async () => ["codex", "claude"],
  saveAttachment: async () => null,
  streamChat: vi.fn(),
}));
beforeEach(() => { localStorage.clear(); vi.clearAllMocks(); });

it("routes replies to the originating session even with another thread selected", async () => {
  const chat = vi.mocked(streamChat);
  chat.mockImplementationOnce(async (_, __, ___, ____, send) =>
    send({ session: "original", delta: "Which branch?" }),
  );
  render(<App />);
  fireEvent.click(screen.getByTestId("edge-handle"));
  fireEvent.click(screen.getByText(/New task/));
  fireEvent.change(screen.getByLabelText("Runtime limit"), { target: { value: "600" } });
  fireEvent.change(screen.getByPlaceholderText("Describe the task…"), {
    target: { value: "Review changes" },
  });
  fireEvent.click(screen.getByText("Run Task"));
  await screen.findByText("Which branch?");
  // Open a fresh chat thread while the question stays pinned in the attention queue.
  fireEvent.click(screen.getByText("New chat"));
  expect(await screen.findByTestId("chat-detail")).toBeVisible();
  expect(screen.getByTestId("attention-queue")).toBeVisible();
  fireEvent.change(await screen.findByLabelText("Reply to codex"), { target: { value: "current" } });
  fireEvent.click(screen.getByText(/Send reply/));
  await waitFor(() => expect(chat).toHaveBeenCalledTimes(2));
  expect(chat.mock.calls[1][3]).toBe("original");
  expect(chat.mock.calls[1][5]).toEqual(chat.mock.calls[0][5]);
  expect(chat.mock.calls[1][5].timeout).toBe(600);
});

it("keeps per-chat drafts isolated and focus-locked across simultaneous questions", async () => {
  const chat = vi.mocked(streamChat);
  chat
    .mockImplementationOnce(async (agent, _text, _root, _session, send) => {
      send({ session: `sess-${agent}`, delta: agent === "codex" ? "Use option A?" : "Deploy staging?" });
    })
    .mockImplementationOnce(async (agent, _text, _root, _session, send) => {
      send({ session: `sess-${agent}`, delta: agent === "codex" ? "Use option A?" : "Deploy staging?" });
    })
    .mockImplementationOnce(async (agent, _text, _root, _session, send) => {
      send({ session: `sess-${agent}`, delta: "Done." });
    });
  render(<App />);
  fireEvent.click(screen.getByTestId("edge-handle"));
  fireEvent.click(screen.getByText(/New task/));
  fireEvent.click(screen.getByText("Parallel review"));
  fireEvent.click(await screen.findByLabelText("codex"));
  fireEvent.click(screen.getByLabelText("claude"));
  fireEvent.change(screen.getByPlaceholderText("Describe the task…"), {
    target: { value: "Check PR" },
  });
  fireEvent.click(screen.getByText("Launch 2 agents"));

  expect(await screen.findByText("1 of 2 waiting")).toBeVisible();
  const firstContext = screen.getByTestId("attention-context").textContent ?? "";
  const firstAgent = /codex/i.test(firstContext) ? "codex" : "claude";
  const secondAgent = firstAgent === "codex" ? "claude" : "codex";

  const firstInput = await screen.findByLabelText(`Reply to ${firstAgent}`);
  fireEvent.change(firstInput, { target: { value: `draft for ${firstAgent}` } });

  fireEvent.click(screen.getByLabelText("Next waiting item"));
  expect(await screen.findByText("2 of 2 waiting")).toBeVisible();
  const secondInput = await screen.findByLabelText(`Reply to ${secondAgent}`);
  expect(screen.getByTestId("attention-context")).toHaveTextContent(new RegExp(secondAgent, "i"));
  expect(secondInput).toHaveValue("");
  fireEvent.change(secondInput, { target: { value: `draft for ${secondAgent}` } });

  // Step back and verify the first draft is preserved verbatim.
  fireEvent.click(screen.getByLabelText("Previous waiting item"));
  expect(await screen.findByLabelText(`Reply to ${firstAgent}`)).toHaveValue(
    `draft for ${firstAgent}`,
  );

  // Send reply to the first agent and confirm the second stays waiting with its own draft intact.
  fireEvent.click(screen.getByText(/Send reply/));
  await waitFor(() => expect(chat).toHaveBeenCalledTimes(3));
  expect(chat.mock.calls[2][0]).toBe(firstAgent);
  expect(chat.mock.calls[2][3]).toBe(`sess-${firstAgent}`);
  expect(await screen.findByText("1 of 1 waiting")).toBeVisible();
  expect(await screen.findByLabelText(`Reply to ${secondAgent}`)).toHaveValue(
    `draft for ${secondAgent}`,
  );
});

it("requires successful dependency and explicit context sharing", () => {
  const launch = vi.fn();
  const props = {
    item: { parent: "1", target: "gemini" as const, prompt: "Review", paused: false },
    launch,
    change: vi.fn(),
  };
  const parent = { id: "1", title: "test", target: "codex" as const, messages: [{ text: "private" }] };
  const view = render(<ReviewHandoff {...props} parent={{ ...parent, state: "failure" }} />);
  expect(screen.queryByText(/Launch gemini/)).toBeNull();
  view.rerender(<ReviewHandoff {...props} parent={{ ...parent, state: "complete" }} />);
  fireEvent.click(screen.getByText(/Launch gemini/));
  expect(launch).toHaveBeenCalledWith("Review");
  fireEvent.click(screen.getByLabelText(/Include previous/));
  fireEvent.click(screen.getByText(/Launch gemini/));
  expect(launch).toHaveBeenLastCalledWith(expect.stringContaining("private"));
});

it("never routes an error or non-resumable answer as a question", () => {
  expect(outcome(false, "Retry?", true)).toBe("failure");
  expect(outcome(true, "Retry?", false)).toBe("complete");
  expect(outcome(true, "Next? ", true)).toBe("question");
  expect(outcome(true, "Which option?\n1. Keep\n2. Split", true)).toBe("question");
  expect(outcome(true, "Done.\n```ts\nconst x = a ? b : c;\n```\nAll tests passed.", true)).toBe("complete");
  expect(outcome(true, "I'm online and ready! How can I help you with **UIFlow**?", true)).toBe("complete");
  expect(outcome(true, "Done! Let me know if you need anything else?", true)).toBe("complete");
  expect(outcome(true, "Updated config. Does that make sense?", true)).toBe("complete");
  expect(outcome(true, "See https://example.com/search?q=test for details.", true)).toBe("complete");
  expect(outcome(true, "Check `const ok = flag ? true : false` in App.tsx.", true)).toBe("complete");
  expect(outcome(true, "Should I drop the legacy table?", true)).toBe("question");
});
