import { describe, expect, it } from "vitest";
import {
  generateToolDiffs,
  INITIAL_PACKS,
  INITIAL_TOOLS,
  parsePackCode,
  serializePack,
} from "./packs";

describe("Theme pack serialization & diffs", () => {
  it("round-trips a pack through JSON", () => {
    const pack = INITIAL_PACKS[0]!;
    const json = serializePack(pack, "json");
    const parsed = parsePackCode(json, "json", pack);
    expect(parsed.ok).toBe(true);
    if (parsed.ok) {
      expect(parsed.pack.id).toBe(pack.id);
      expect(parsed.pack.tokens).toEqual(pack.tokens);
      expect(parsed.pack.typography).toEqual(pack.typography);
    }
  });

  it("round-trips a pack through TOML", () => {
    const pack = INITIAL_PACKS[1]!;
    const toml = serializePack(pack, "toml");
    const parsed = parsePackCode(toml, "toml", pack);
    expect(parsed.ok).toBe(true);
    if (parsed.ok) {
      expect(parsed.pack.id).toBe(pack.id);
      expect(parsed.pack.tokens.accent).toBe(pack.tokens.accent);
      expect(parsed.pack.ergonomics.density).toBe(pack.ergonomics.density);
    }
  });

  it("reports JSON syntax errors cleanly", () => {
    const pack = INITIAL_PACKS[0]!;
    const parsed = parsePackCode("{ broken json", "json", pack);
    expect(parsed.ok).toBe(false);
  });

  it("generates unified diffs only for enabled tools", () => {
    const diffs = generateToolDiffs(INITIAL_PACKS[1]!, INITIAL_TOOLS, INITIAL_PACKS[0]!);
    const enabledCount = INITIAL_TOOLS.filter((t) => t.enabled).length;
    expect(diffs.length).toBe(enabledCount);
    expect(diffs.some((d) => d.toolId === "editor.cursor")).toBe(false);
  });
});
