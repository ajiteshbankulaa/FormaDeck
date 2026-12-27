// SPDX-License-Identifier: MPL-2.0
import { Channel, invoke } from "@tauri-apps/api/core";
import { isTauriRuntime, type QuickCommandTarget } from "./daemon";

export type ThinkingLevel = "auto" | "low" | "medium" | "high" | "xhigh";

export type ChatAttachment = {
  id: string;
  name: string;
  dataBase64: string;
  previewUrl: string;
};

export type StreamEvent = {
  delta?: string;
  session?: string;
  status?: string;
  tokens?: number;
  cost?: number;
};

export const MODEL_OPTIONS: Partial<Record<QuickCommandTarget, Array<{ value: string; label: string }>>> = {
  codex: [
    { value: "auto", label: "Auto" },
    { value: "gpt-5", label: "gpt-5" },
    { value: "gpt-5-codex", label: "gpt-5-codex" },
    { value: "o3", label: "o3" },
    { value: "o4-mini", label: "o4-mini" },
  ],
  gemini: [
    { value: "auto", label: "Auto" },
    { value: "gemini-2.5-pro", label: "2.5 Pro" },
    { value: "gemini-2.5-flash", label: "2.5 Flash" },
  ],
  antigravity: [
    { value: "auto", label: "Auto" },
    { value: "Gemini Helium", label: "Gemini Helium" },
    { value: "Gemini Neon", label: "Gemini Neon" },
    { value: "Gemini Carbon", label: "Gemini Carbon" },
    { value: "Gemini Hydrogen", label: "Gemini Hydrogen" },
    { value: "Claude Opus 5.5", label: "Claude Opus 5.5" },
    { value: "Claude Sonnet 5.5", label: "Claude Sonnet 5.5" },
    { value: "Gemini 3.8 Flash", label: "Gemini 3.8 Flash" },
    { value: "Gemini 3.5 Flash Lite", label: "Gemini 3.5 Flash Lite" },
  ],
  claude: [
    { value: "auto", label: "Auto" },
    { value: "claude-sonnet-4-5", label: "Sonnet 4.5" },
    { value: "claude-opus-4-1", label: "Opus 4.1" },
  ],
  opencode: [{ value: "auto", label: "Auto" }],
  copilot: [{ value: "auto", label: "Auto" }],
  "cursor-agent": [{ value: "auto", label: "Auto" }],
};

export async function installedAgents() {
  return isTauriRuntime() ? invoke<QuickCommandTarget[]>("installed_agents") : [];
}

export async function saveAttachment(name: string, dataBase64: string): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return invoke<string>("save_attachment", { name, dataBase64 });
}

export async function streamChat(
  agent: QuickCommandTarget,
  prompt: string,
  cwd: string | undefined,
  session: string | undefined,
  onEvent: (event: StreamEvent) => void,
  options: {
    id: string;
    timeout: number;
    writable: boolean;
    plan?: boolean;
    budget?: number;
    model?: string;
    thinking?: Exclude<ThinkingLevel, "auto">;
    images?: string[];
  },
) {
  if (!isTauriRuntime()) throw new Error("Open FormaDeck Desktop to connect a local agent.");
  const channel = new Channel<StreamEvent>();
  channel.onmessage = onEvent;
  await invoke("stream_chat", { agent, prompt, session, cwd, channel, options });
}
