import { sha256Hex } from "./sha256";
import type { AuditDraft, AuditEntry } from "./types";

/** Genesis prev_hash for seq 0 (matches `uiflow_core::GENESIS_HASH`). */
export const GENESIS_HASH = "0".repeat(64);

type HashableEntry = Omit<AuditEntry, "entry_hash" | "signature_ed25519">;

function sortKeys(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sortKeys);
  if (value && typeof value === "object") {
    const record = value as Record<string, unknown>;
    const keys = Object.keys(record).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
    const out: Record<string, unknown> = {};
    for (const key of keys) {
      out[key] = sortKeys(record[key]);
    }
    return out;
  }
  return value;
}

/**
 * Deterministic JSON for hashing. Key order matches the Rust
 * `HashableAuditEntry` struct so client-side verification agrees with
 * `uiflow-control`'s `AuditEntry::compute_hash`.
 */
export function hashableEntryJson(entry: HashableEntry): string {
  return JSON.stringify({
    schema_version: entry.schema_version,
    seq: entry.seq,
    timestamp_rfc3339: entry.timestamp_rfc3339,
    actor: {
      kind: entry.actor.kind,
      id: entry.actor.id,
      session_id: entry.actor.session_id,
    },
    action: entry.action,
    target: entry.target,
    capability_tier: entry.capability_tier,
    decision: entry.decision,
    policy_id: entry.policy_id,
    reason: entry.reason,
    metadata: sortKeys(entry.metadata ?? {}),
    prev_hash: entry.prev_hash,
  });
}

export function computeEntryHash(entry: HashableEntry): string {
  return sha256Hex(hashableEntryJson(entry));
}

export function finalizeEntry(seq: number, prevHash: string, draft: AuditDraft): AuditEntry {
  const entry: AuditEntry = {
    schema_version: "1.0.0",
    seq,
    timestamp_rfc3339: draft.timestamp_rfc3339,
    actor: draft.actor,
    action: draft.action,
    target: draft.target,
    capability_tier: draft.capability_tier,
    decision: draft.decision,
    policy_id: draft.policy_id,
    reason: draft.reason,
    metadata: draft.metadata ?? {},
    prev_hash: prevHash,
    entry_hash: "",
    signature_ed25519: null,
  };
  entry.entry_hash = computeEntryHash(entry);
  return entry;
}

/** Append one finalized entry to a copy of the ledger. */
export function appendAudit(entries: AuditEntry[], draft: AuditDraft): AuditEntry[] {
  const last = entries.length > 0 ? entries[entries.length - 1] : null;
  const seq = last ? last.seq + 1 : 0;
  const prevHash = last ? last.entry_hash : GENESIS_HASH;
  return [...entries, finalizeEntry(seq, prevHash, draft)];
}

export interface ChainVerification {
  ok: boolean;
  entries: number;
  headHash: string | null;
  brokenAt: number | null;
  reason: string | null;
}

/** Recompute every hash and re-link prev_hash/seq to detect tampering. */
export function verifyLedger(entries: AuditEntry[]): ChainVerification {
  let expectedPrev = GENESIS_HASH;
  for (let index = 0; index < entries.length; index += 1) {
    const entry = entries[index];
    if (entry.seq !== index) {
      return {
        ok: false,
        entries: entries.length,
        headHash: entries.length ? entries[entries.length - 1].entry_hash : null,
        brokenAt: index,
        reason: `sequence mismatch at #${index}: found ${entry.seq}`,
      };
    }
    if (entry.prev_hash !== expectedPrev) {
      return {
        ok: false,
        entries: entries.length,
        headHash: entries.length ? entries[entries.length - 1].entry_hash : null,
        brokenAt: index,
        reason: `prev_hash mismatch at #${index}`,
      };
    }
    const recomputed = computeEntryHash(entry);
    if (recomputed !== entry.entry_hash) {
      return {
        ok: false,
        entries: entries.length,
        headHash: entries.length ? entries[entries.length - 1].entry_hash : null,
        brokenAt: index,
        reason: `entry_hash tamper detected at #${index}`,
      };
    }
    expectedPrev = entry.entry_hash;
  }
  return {
    ok: true,
    entries: entries.length,
    headHash: entries.length ? entries[entries.length - 1].entry_hash : null,
    brokenAt: null,
    reason: null,
  };
}
