// SPDX-License-Identifier: MPL-2.0
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "./App";
import { streamChat } from "./lib/chat";

vi.mock("./lib/chat", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./lib/chat")>()),
  installedAgents: async () => ["codex", "gemini"],
  saveAttachment: async () => null,
  streamChat: vi.fn(),
}));

it("renders partial output, resumes after remount and isolates other agents", async () => {
  localStorage.clear();
  const stream = vi.mocked(streamChat);
  let finish!: () => void;
  stream.mockImplementationOnce(async (_, __, ___, ____, emit) => {
    emit({ session: "thread-A" });
    emit({ delta: "partial" });
    await new Promise<void>(resolve => { finish = resolve; });
    emit({ delta: " response" });
  });
  function send(text: string) {
    const input = screen.getByLabelText("Message");
    fireEvent.change(input, {target:{value:text}});
    fireEvent.submit(input.closest("form")!);
  }
  const first = render(<App />);
  fireEvent.click(screen.getByTestId("edge-handle"));
  send("first");
  expect(await screen.findByText("partial")).toBeVisible();
  await act(async () => finish());
  expect(await screen.findByText("partial response")).toBeVisible();
  first.unmount();
  render(<App />);
  fireEvent.click(screen.getByTestId("edge-handle"));
  fireEvent.click(await screen.findByText("first"));
  send("second");
  await waitFor(() => expect(stream.mock.calls[1]?.[3]).toBe("thread-A"));
  fireEvent.click(screen.getByLabelText("Chat settings"));
  fireEvent.click(await screen.findByText("Connect"));
  send("third");
  await waitFor(() => expect(stream.mock.calls[2]?.[0]).toBe("gemini"));
  expect(stream.mock.calls[2][3]).toBeUndefined();
});
