import { describe, expect, it } from "vitest";
import { fetchDaemonSnapshot, isTauriRuntime, offlineSnapshot, resolveEscalationViaDaemon } from "./daemon";
import { diffLines, diffSummary } from "./diff";
import { classifyDroppedFiles, parseBase16Yaml, SAMPLE_FILES } from "./importer";
import { appendAudit, computeEntryHash, GENESIS_HASH, verifyLedger } from "./ledger";
import { createInitialState, DEFAULT_SHADERS, SEED_AGENTS, SEED_MODELS, SEED_SHIMS } from "./seed";
import { sha256Hex } from "./sha256";
import { compileSkill, shimDigest, shimDigestFor, TARGET_AGENTS, validateSlug } from "./skills";
import type { AuditDraft, AuditEntry, SkillSource } from "./types";

function draft(overrides: Partial<AuditDraft> = {}): AuditDraft {
  return {
    timestamp_rfc3339: "2026-12-25T10:00:00Z",
    actor: { kind: "user", id: "studio@local", session_id: "sess-studio-01" },
    action: "theme.apply",
    target: "theme:obsidian-slate",
    capability_tier: "L1_THEME",
    decision: "allow",
    policy_id: "oss-default",
    reason: "test entry",
    metadata: { a: 1 },
    ...overrides,
  };
}

describe("sha256", () => {
  it("matches FIPS 180-4 test vectors", () => {
    expect(sha256Hex("")).toBe("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    expect(sha256Hex("abc")).toBe("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    expect(sha256Hex("The quick brown fox jumps over the lazy dog")).toBe(
      "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
    );
  });

  it("handles multi-block inputs and unicode", () => {
    const long = "a".repeat(1000);
    expect(sha256Hex(long)).toHaveLength(64);
    expect(sha256Hex(long)).not.toBe(sha256Hex(`${long}b`));
    expect(sha256Hex("café")).toBe(sha256Hex("caf\u00e9"));
  });
});

describe("audit ledger hash chain", () => {
  it("appends linked entries starting from genesis", () => {
    const entries = appendAudit(appendAudit([], draft()), draft({ action: "shim.approve", capability_tier: "L3_SHIM" }));
    expect(entries).toHaveLength(2);
    expect(entries[0].seq).toBe(0);
    expect(entries[0].prev_hash).toBe(GENESIS_HASH);
    expect(entries[1].seq).toBe(1);
    expect(entries[1].prev_hash).toBe(entries[0].entry_hash);
    expect(entries[0].actor).toEqual({ kind: "user", id: "studio@local", session_id: "sess-studio-01" });
    const verification = verifyLedger(entries);
    expect(verification).toMatchObject({ ok: true, entries: 2, brokenAt: null, reason: null });
    expect(verification.headHash).toBe(entries[1].entry_hash);
    expect(verification.headHash).toBe(computeEntryHash(entries[1]));
  });

  it("detects tampered metadata, re-hashed links, and dropped genesis", () => {
    const entries = appendAudit(appendAudit([], draft()), draft({ action: "theme.rollback" }));
    const tampered: AuditEntry[] = [
      { ...entries[0], metadata: { a: 2 } },
      entries[1],
    ];
    const bad = verifyLedger(tampered);
    expect(bad.ok).toBe(false);
    expect(bad.brokenAt).toBe(0);
    expect(bad.reason).toContain("tamper");

    const dropped = verifyLedger(entries.slice(1));
    expect(dropped.ok).toBe(false);
    expect(dropped.reason).toContain("sequence mismatch");

    const relinked: AuditEntry[] = [entries[0], { ...entries[1], prev_hash: "f".repeat(64) }];
    const broken = verifyLedger(relinked);
    expect(broken.ok).toBe(false);
    expect(broken.brokenAt).toBe(1);
    expect(broken.reason).toContain("prev_hash");
  });

  it("hashes metadata deterministically regardless of key insertion order", () => {
    const a = appendAudit([], draft({ metadata: { b: 2, a: { y: 1, x: 2 } } }))[0];
    const b = appendAudit([], draft({ metadata: { a: { x: 2, y: 1 }, b: 2 } }))[0];
    expect(a.entry_hash).toBe(b.entry_hash);
  });

  it("treats an empty ledger as verified with no head", () => {
    expect(verifyLedger([])).toEqual({ ok: true, entries: 0, headHash: null, brokenAt: null, reason: null });
  });
});

describe("line diff", () => {
  it("reports additions and deletions with line numbers", () => {
    const add = diffLines(["a", "b"], ["a", "c", "b"]);
    expect(add.map((line) => line.kind)).toEqual(["ctx", "add", "ctx"]);
    expect(add[1]).toMatchObject({ text: "c", oldNo: null, newNo: 2 });
    expect(diffSummary(["a", "b"], ["a", "c", "b"])).toEqual({ additions: 1, deletions: 0 });

    const del = diffLines(["x", "y", "z"], ["x", "z"]);
    expect(del.map((line) => line.kind)).toEqual(["ctx", "del", "ctx"]);
    expect(del[1]).toMatchObject({ text: "y", oldNo: 2, newNo: null });
    expect(diffSummary(["x", "y", "z"], ["x", "z"])).toEqual({ additions: 0, deletions: 1 });
  });

  it("handles fully replaced and identical inputs", () => {
    expect(diffSummary(["old"], ["new"])).toEqual({ additions: 1, deletions: 1 });
    expect(diffSummary(["same"], ["same"])).toEqual({ additions: 0, deletions: 0 });
  });
});

describe("local importer", () => {
  it("classifies the bundled Petdex, Clawd, and Base16 samples", () => {
    const result = classifyDroppedFiles(SAMPLE_FILES);
    expect(result.log.filter((entry) => !entry.ok)).toHaveLength(0);
    expect(result.models.map((model) => model.format)).toEqual(["sprite_8x9", "clawd"]);
    expect(result.models[0].name).toBe("Biscuit Pet");
    expect(result.models[0].imported).toBe(true);
    expect(result.models[0].sizeBytes).toBeGreaterThan(180000);
    expect(result.models[1].spec.paletteVariant).toBe("ember");
    expect(result.themes).toHaveLength(1);
    expect(result.themes[0]).toMatchObject({ id: "kanagawa-wave", name: "Kanagawa Wave", variant: "dark" });
    expect(result.themes[0].swatches).toHaveLength(16);
    expect(result.themes[0].swatches[0]).toBe("#1f1f28");
  });

  it("parses Base16 YAML and rejects incomplete palettes", () => {
    const yaml = ["system: base16", "name: Tiny", "palette:", "  base00: \"#000000\"", "  base07: \"#ffffff\""].join("\n");
    expect(parseBase16Yaml(yaml, "tiny.yaml")).toBeNull();
    const parsed = parseBase16Yaml("name: Mono\npalette:\n  base00: '#101010'\n  base01: '#202020'\n  base02: '#303030'\n  base03: '#404040'\n  base04: '#505050'\n  base05: '#606060'\n  base06: '#707070'\n  base07: '#808080'\n", "mono.yml");
    expect(parsed).toMatchObject({ id: "mono", name: "Mono", variant: "base16" });
    expect(parsed?.swatches[0]).toBe("#101010");
  });

  it("rejects malformed JSON, unsupported files, and orphan binaries with log entries", () => {
    const result = classifyDroppedFiles([
      { name: "broken.json", text: "{not json" },
      { name: "notes.txt", text: "hello" },
      { name: "orphan.png", size: 42 },
      { name: "random.json", text: JSON.stringify({ hello: "world" }) },
    ]);
    expect(result.models).toHaveLength(0);
    expect(result.themes).toHaveLength(0);
    expect(result.log).toHaveLength(4);
    expect(result.log.every((entry) => !entry.ok && entry.kind === "error")).toBe(true);
    expect(result.log.map((entry) => entry.file)).toEqual(["broken.json", "notes.txt", "orphan.png", "random.json"]);
  });
});

describe("skills and shim digests", () => {
  it("validates slugs", () => {
    expect(validateSlug("focus-build-loop")).toBeNull();
    expect(validateSlug("")).toContain("required");
    expect(validateSlug("Bad Slug")).toContain("lowercase");
    expect(validateSlug("-leading")).toContain("lowercase");
    expect(validateSlug("a".repeat(65))).toContain("64");
  });

  it("compiles a canonical skill to every selected target with managed hashes", () => {
    const source = createInitialState().skill;
    const compiled = compileSkill(source);
    expect(compiled.valid).toBe(true);
    expect(compiled.outputs).toHaveLength(5);
    expect(compiled.outputs.map((output) => output.target)).toEqual(["claude", "opencode", "codex", "gemini", "freebuff"]);
    const claude = compiled.outputs[0];
    expect(claude.path).toBe("~/.claude/skills/focus-build-loop/SKILL.md");
    expect(claude.content).toContain("<!-- uiflow:managed sha256=");
    expect(claude.content).toContain("name: focus-build-loop");
    expect(compiled.payloadSha).toMatch(/^[0-9a-f]{64}$/);
    expect(compiled.byteLength).toBeGreaterThan(100);
  });

  it("compiles a slash command for Gemini as TOML and rejects missing targets", () => {
    const base = createInitialState().skill;
    const command: SkillSource = { ...base, kind: "command", slug: "ship-it", targets: ["gemini"] };
    const compiled = compileSkill(command);
    expect(compiled.valid).toBe(true);
    expect(compiled.outputs[0]).toMatchObject({ target: "gemini", format: "toml", path: "~/.gemini/commands/ship-it.toml" });
    expect(compiled.outputs[0].content.startsWith("# uiflow:managed sha256=")).toBe(true);
    expect(compiled.outputs[0].content).toContain('description = "');

    const empty = compileSkill({ ...base, targets: [] });
    expect(empty.valid).toBe(false);
    expect(empty.error).toContain("at least one target");
    expect(TARGET_AGENTS.find((target) => target.id === "cursor")?.optIn).toBe(true);
  });

  it("binds shim approval digests to every command field", () => {
    const shim = SEED_SHIMS[0];
    expect(shim.digest).toBe(shimDigestFor(shim));
    const baseline = shimDigestFor(shim);
    expect(shimDigestFor({ ...shim, args: [...shim.args, "--all"] })).not.toBe(baseline);
    expect(shimDigestFor({ ...shim, command: "sh" })).not.toBe(baseline);
    expect(shimDigestFor({ ...shim, sandboxProfile: "workspace-write-net-on" })).not.toBe(baseline);
    expect(shimDigest({ ...shim, envAllowlist: [...shim.envAllowlist, "HOME"] })).not.toBe(baseline);
  });
});

describe("seeded studio state", () => {
  it("covers every avatar format, a live swarm, and a valid starting ledger", () => {
    const formats = new Set(SEED_MODELS.map((model) => model.format));
    for (const format of ["sprite_8x9", "webp", "apng", "lottie", "vrm_3d", "live2d"]) {
      expect(formats.has(format as never)).toBe(true);
    }
    expect(SEED_AGENTS.find((agent) => agent.parentId === null)?.id).toBe("neon-architect");
    expect(SEED_AGENTS.some((agent) => agent.id === "freebuff-worker" && agent.parentId === "claude-code")).toBe(true);

    const state = createInitialState();
    expect(state.ledger.entries).toHaveLength(4);
    expect(verifyLedger(state.ledger.entries).ok).toBe(true);
    expect(state.escalations).toHaveLength(3);
    expect(state.swarm.leases).toHaveLength(5);
    expect(state.patches.targets).toHaveLength(5);
    expect(state.patches.targets.every((target) => !target.reviewed && target.included)).toBe(true);
    expect(state.config.shaders).toEqual(DEFAULT_SHADERS);
    expect(state.config.shaders.some((shader) => shader.name === state.config.activeShader)).toBe(true);
  });
});

describe("daemon adapter in browser preview", () => {
  it("stays offline outside the Tauri runtime and reports a helpful snapshot", async () => {
    expect(isTauriRuntime()).toBe(false);
    const snapshot = await fetchDaemonSnapshot();
    expect(snapshot.connected).toBe(false);
    expect(snapshot.error).toContain("Browser preview");
    expect(snapshot.baseUrl).toBe("http://127.0.0.1:17777");
    const resolved = await resolveEscalationViaDaemon("esc-1", true, "note");
    expect(resolved.ok).toBe(false);
    expect(resolved.error).toContain("not attached");
    expect(offlineSnapshot("x")).toMatchObject({ connected: false, baseUrl: "http://127.0.0.1:17777", error: "x" });
  });
});
