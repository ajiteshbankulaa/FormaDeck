// SPDX-License-Identifier: MPL-2.0
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { App } from "./App";
import { Review } from "./components/Review";
import { streamChat } from "./lib/chat";
import { fetchGitFileDiff } from "./lib/daemon";

vi.mock("./lib/chat", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./lib/chat")>()),
  installedAgents: async () => ["codex", "claude"],
  saveAttachment: async () => null,
  streamChat: vi.fn(),
}));
vi.mock("./lib/daemon",async importOriginal => ({
  ...await importOriginal<typeof import("./lib/daemon")>(),
  fetchGitFileDiff:vi.fn()
}));
beforeEach(()=>{localStorage.clear();vi.clearAllMocks();});
function open(){
  render(<App/>);
  fireEvent.click(screen.getByTestId("edge-handle"));
}
it("shows interactive Freebuff separately and remembers a custom process", async()=>{
  open();
  fireEvent.click(screen.getByLabelText("Connections"));
  expect(screen.getByText("Freebuff")).toBeVisible();
  expect(screen.getByText("GitHub Copilot")).toBeVisible();
  expect(screen.getByText(/CLI sessions remain interactive/)).toBeVisible();
  fireEvent.change(screen.getByLabelText("Process name"),{target:{value:"Editor Pro.exe"}});
  fireEvent.click(screen.getByText("Add app"));
  expect(await screen.findByText("Editor Pro")).toBeVisible();
  expect(localStorage.getItem("fd.processWatches")).toEqual('["Editor Pro"]');
  fireEvent.click(screen.getByText("Remove"));
  await waitFor(()=>expect(screen.queryByText("Editor Pro")).toBeNull());
});
it("sends a parallel review to separate run IDs and marks the edge for replies", async()=>{
  vi.mocked(streamChat).mockImplementation(async (agent,_text,_root,_session,send)=>{
    send({session:agent,delta:agent==="codex"?"Confirm scope?":"Done"});
  });
  open();
  fireEvent.click(screen.getByText(/New task/));
  fireEvent.click(screen.getByText("Parallel review"));
  fireEvent.click(await screen.findByLabelText("codex"));
  fireEvent.click(screen.getByLabelText("claude"));
  fireEvent.change(screen.getByPlaceholderText("Describe the task…"),{target:{value:"Review tests"}});
  fireEvent.click(screen.getByText("Launch 2 agents"));
  await waitFor(()=>expect(screen.getByTestId("edge-handle")).toHaveAttribute("data-signal","decision"));
  expect(screen.getByTestId("edge-handle")).toHaveAttribute("data-action","question");
  expect(screen.getByTestId("edge-handle")).toHaveAttribute("title", expect.stringContaining("Reply to 1 question"));
  const calls=vi.mocked(streamChat).mock.calls;
  expect(calls).toHaveLength(2);
  expect(calls[0][5].id).not.toEqual(calls[1][5].id);
  expect(calls[0][5].writable).toBe(false);
  expect(screen.getByLabelText("Reply to codex")).toBeVisible();
});
it("only includes the displayed diff when opted in and never sends it automatically",async()=>{
  vi.mocked(fetchGitFileDiff).mockResolvedValue({ok:true,diff:"+private"});
  const draft=vi.fn();
  render(<Review git={{root:"repo",branch:"main",files:[{path:"a.ts",status:"M",added:1,removed:0}],recentCommits:[],worktrees:[]}} back={vi.fn()} refresh={vi.fn()} draft={draft}/>);
  fireEvent.click(screen.getByText("a.ts"));
  expect(await screen.findByText("+private")).toHaveClass("addition");
  fireEvent.click(screen.getByText(/Draft instruction/));
  expect(draft.mock.calls[0][0]).not.toContain("+private");
  fireEvent.click(screen.getByLabelText(/Attach displayed/));
  fireEvent.click(screen.getByText(/Draft instruction/));
  expect(draft.mock.calls[1][0]).toContain("+private");
  expect(streamChat).not.toHaveBeenCalled();
});
