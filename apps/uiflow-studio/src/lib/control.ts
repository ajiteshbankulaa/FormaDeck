// SPDX-License-Identifier: MPL-2.0
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./daemon";

export type Outcome = "question" | "failure" | "complete" | "approval";
export type Policy = { timeout: number; writable: boolean; plan?:boolean; budget?:number };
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

export function notify(kind: Outcome) {
  if (kind !== "complete" && isTauriRuntime()) void attentionSound(kind === "failure");
  if (!isTauriRuntime() || localStorage.getItem("fd.notify") === "off") return;
  void invoke("notify_inbox", {kind}).catch(() => console.warn("Native notification unavailable"));
}
export function stopManaged(id?: string) {
  return invoke<number>("stop_managed", {id: id ?? null});
}
export function outcome(ok: boolean, text: string, resumable: boolean): Outcome {
  if (!ok) return "failure";
  return resumable && /[?？]\s*$/.test(text) ? "question" : "complete";
}
export const statusLabel = {
  question: "Needs reply", failure: "Failed", complete: "Completed", approval: "Approval",
  running: "Running", stopped: "Stopped",
};
