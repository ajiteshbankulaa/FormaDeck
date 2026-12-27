// SPDX-License-Identifier: MPL-2.0
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./daemon";

export type Outcome = "question" | "failure" | "complete" | "approval";
export type Policy = { timeout: number; writable: boolean };
export const defaultPolicy: Policy = { timeout: 180, writable: false };

export function notify(kind: Outcome) {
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
