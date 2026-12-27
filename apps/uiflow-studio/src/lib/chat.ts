// SPDX-License-Identifier: MPL-2.0
import { Channel, invoke } from "@tauri-apps/api/core";
import { isTauriRuntime, type QuickCommandTarget } from "./daemon";

export type StreamEvent = { delta?: string; session?: string; status?: string; tokens?: number; cost?: number };

export async function installedAgents() {
  return isTauriRuntime() ? invoke<QuickCommandTarget[]>("installed_agents") : [];
}

export async function streamChat(
  agent: QuickCommandTarget,
  prompt: string,
  cwd: string | undefined,
  session: string | undefined,
  onEvent: (event: StreamEvent) => void,
  options: { id: string; timeout: number; writable: boolean; plan?: boolean; budget?: number },
) {
  if (!isTauriRuntime()) throw new Error("Open FormaDeck Desktop to connect a local agent.");
  const channel = new Channel<StreamEvent>();
  channel.onmessage = onEvent;
  await invoke("stream_chat", { agent, prompt, session, cwd, channel, options });
}
