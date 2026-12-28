// SPDX-License-Identifier: MPL-2.0
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./daemon";

export type Outcome = "question" | "failure" | "complete" | "approval";
export type Policy = { timeout: number; writable: boolean; plan?: boolean; budget?: number };
export const defaultPolicy: Policy = { timeout: 180, writable: false };

let audio: AudioContext | undefined;
let lastSound = -Infinity;

// One brief UI signal per burst. Never change the operating system volume.
export async function attentionSound(failure = false, preview = false) {
  if (typeof AudioContext === "undefined" || (!preview && localStorage.getItem("fd.sound") === "off")) return;
  const now = performance.now();
  if (!preview && now - lastSound < 2500) return;
  lastSound = now;
  try {
    audio ??= new AudioContext();
    if (audio.state === "suspended") await audio.resume();
    const tone = audio.createOscillator();
    const gain = audio.createGain();
    const t = audio.currentTime;
    tone.frequency.setValueAtTime(failure ? 480 : 760, t);
    tone.frequency.exponentialRampToValueAtTime(failure ? 285 : 925, t + 0.1);
    gain.gain.setValueAtTime(0, t);
    gain.gain.linearRampToValueAtTime(0.075, t + 0.009);
    gain.gain.exponentialRampToValueAtTime(0.0001, t + 0.21);
    tone.connect(gain).connect(audio.destination);
    tone.start(t);
    tone.stop(t + 0.22);
  } catch { /* A blocked audio device must not interrupt approval delivery. */ }
}

export function notify(kind: Outcome | "handoff") {
  if (kind !== "complete" && isTauriRuntime()) void attentionSound(kind === "failure");
  if (!isTauriRuntime() || localStorage.getItem("fd.notify") === "off") return;
  void invoke("notify_inbox", { kind }).catch(() => console.warn("Native notification unavailable"));
}

export function stopManaged(id?: string) {
  return invoke<number>("stop_managed", { id: id ?? null });
}

const NON_BLOCKING_GREETINGS = [
  "how can i help",
  "what can i help",
  "how may i help",
  "what can i do for you",
  "anything else",
  "what would you like to work on",
  "what should we work on",
  "let me know if",
  "feel free to",
  "ready to help",
  "happy to help",
  "hope that helps",
  "does that make sense",
  "sound good",
  "looks good",
  "what's next",
  "what would you like to do",
  "would you like me to explain",
];

const QUESTION_PHRASES = [
  "which option",
  "choose one",
  "select one",
  "please confirm",
  "before i proceed",
  "waiting for your",
  "do you want me to",
  "need your input",
  "should i ",
];

function stripCodeFences(text: string): string {
  let out = "";
  let inFence = false;
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trimStart();
    if (trimmed.startsWith("```")) {
      inFence = !inFence;
      continue;
    }
    if (inFence || trimmed.startsWith(">")) continue;
    const noInline = trimmed.replace(/`[^`]*`/g, "");
    const noUrls = noInline
      .split(/\s+/)
      .filter((tok) => !/^(?:https?:\/\/|\S+:\/\/)/i.test(tok))
      .join(" ");
    if (noUrls) out += noUrls + "\n";
  }
  return out;
}

/** Smart question detection shared across managed and external agent chats. */
export function looksLikeQuestion(text: string): boolean {
  const cleaned = stripCodeFences(text);
  const tail = cleaned
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(-5);
  for (const line of tail) {
    const lower = line.toLowerCase();
    if (NON_BLOCKING_GREETINGS.some((phrase) => lower.includes(phrase))) continue;
    const endTrimmed = line.replace(/[*_"')\]\s]+$/, "");
    if (endTrimmed.endsWith("?") || endTrimmed.endsWith("？")) return true;
    if (QUESTION_PHRASES.some((phrase) => lower.includes(phrase))) return true;
  }
  return false;
}

export function outcome(ok: boolean, text: string, resumable: boolean): Outcome {
  if (!ok) return "failure";
  return resumable && looksLikeQuestion(text) ? "question" : "complete";
}

export const statusLabel = {
  question: "Needs reply", failure: "Failed", complete: "Completed", approval: "Approval",
  running: "Running", stopped: "Stopped",
};
