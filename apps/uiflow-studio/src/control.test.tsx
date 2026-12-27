// SPDX-License-Identifier: MPL-2.0
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { App } from "./App";
import { streamChat } from "./lib/chat";
import { outcome } from "./lib/control";
import { ReviewHandoff } from "./components/Handoff";

vi.mock("./lib/chat", () => ({ installedAgents: async () => ["codex"], streamChat: vi.fn() }));
beforeEach(() => { localStorage.clear(); vi.clearAllMocks(); });

it("routes replies to the originating session even with another thread selected", async () => {
  const chat = vi.mocked(streamChat);
  chat.mockImplementationOnce(async (_,__,___,____,send) => send({session:"original",delta:"Which branch?"}));
  render(<App/>);
  fireEvent.click(screen.getByTestId("edge-handle"));
  const inbox = screen.getByTestId("rail-tab-tasks");
  expect(inbox).toHaveAttribute("aria-selected","true");
  fireEvent.click(screen.getByText(/New task/));
  fireEvent.change(screen.getByLabelText("Runtime limit"),{target:{value:"600"}});
  fireEvent.change(screen.getByPlaceholderText("Describe the task…"),{target:{value:"Review changes"}});
  fireEvent.click(screen.getByText("Run Task"));
  await screen.findByText("Which branch?");
  fireEvent.click(screen.getByText("New"));
  fireEvent.click(inbox);
  fireEvent.change(await screen.findByLabelText("Reply to codex"),{target:{value:"current"}});
  fireEvent.click(screen.getByText(/Send reply/));
  await waitFor(() => expect(chat).toHaveBeenCalledTimes(2));
  expect(chat.mock.calls[1][3]).toBe("original");
  expect(chat.mock.calls[1][5]).toEqual(chat.mock.calls[0][5]);
  expect(chat.mock.calls[1][5].timeout).toBe(600);
});

it("requires successful dependency and explicit context sharing", () => {
  const launch = vi.fn();
  const props = {item:{parent:"1",target:"gemini" as const,prompt:"Review",paused:false},launch,change:vi.fn()};
  const parent = {id:"1",title:"test",target:"codex" as const,messages:[{text:"private"}]};
  const view = render(<ReviewHandoff {...props} parent={{...parent,state:"failure"}}/>);
  expect(screen.queryByText(/Launch gemini/)).toBeNull();
  view.rerender(<ReviewHandoff {...props} parent={{...parent,state:"complete"}}/>);
  fireEvent.click(screen.getByText(/Launch gemini/));
  expect(launch).toHaveBeenCalledWith("Review");
  fireEvent.click(screen.getByLabelText(/Include previous/));
  fireEvent.click(screen.getByText(/Launch gemini/));
  expect(launch).toHaveBeenLastCalledWith(expect.stringContaining("private"));
});

it("never routes an error or non-resumable answer as a question",()=>{
  expect(outcome(false,"Retry?",true)).toBe("failure");
  expect(outcome(true,"Retry?",false)).toBe("complete");
  expect(outcome(true,"Next? ",true)).toBe("question");
  expect(outcome(true,"Which option?\n1. Keep\n2. Split",true)).toBe("question");
  expect(outcome(true,"Done.\n```ts\nconst x = a ? b : c;\n```\nAll tests passed.",true)).toBe("complete");
});
