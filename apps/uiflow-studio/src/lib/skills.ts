import { sha256Hex } from "./sha256";
import type { RiskLevel, ShimApproval, SkillSource, TargetAgent } from "./types";

export const TARGET_AGENTS: Array<{ id: TargetAgent; label: string; optIn?: boolean }> = [
  { id: "claude", label: "Claude Code" },
  { id: "opencode", label: "OpenCode" },
  { id: "codex", label: "Codex CLI" },
  { id: "gemini", label: "Gemini CLI" },
  { id: "freebuff", label: "Freebuff" },
  { id: "cursor", label: "Cursor", optIn: true },
];

const SLUG_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

export function validateSlug(slug: string): string | null {
  if (!slug.trim()) return "Slug is required.";
  if (slug.length > 64) return "Slug must be 64 characters or fewer.";
  if (!SLUG_PATTERN.test(slug)) return "Use lowercase letters, digits, and single hyphens (e.g. focus-build-loop).";
  return null;
}

export function compilePath(target: TargetAgent, kind: SkillSource["kind"], slug: string): string {
  const safeSlug = slug || "untitled";
  if (kind === "skill") {
    switch (target) {
      case "claude":
        return `~/.claude/skills/${safeSlug}/SKILL.md`;
      case "opencode":
        return `~/.config/opencode/skills/${safeSlug}/SKILL.md`;
      case "codex":
      case "freebuff":
        return `~/.agents/skills/${safeSlug}/SKILL.md`;
      case "gemini":
        return `~/.gemini/skills/${safeSlug}/SKILL.md`;
      case "cursor":
        return `~/.cursor/rules/${safeSlug}.mdc`;
    }
  }
  switch (target) {
    case "claude":
      return `~/.claude/commands/${safeSlug}.md`;
    case "opencode":
      return `~/.config/opencode/commands/${safeSlug}.md`;
    case "codex":
      return `~/.codex/prompts/${safeSlug}.md`;
    case "gemini":
      return `~/.gemini/commands/${safeSlug}.toml`;
    case "freebuff":
      return `~/.freebuff/commands/${safeSlug}.md`;
    case "cursor":
      return `~/.cursor/rules/${safeSlug}.command.mdc`;
  }
}

export interface CompiledOutput {
  target: TargetAgent;
  label: string;
  path: string;
  format: "markdown" | "toml";
  content: string;
}

export interface SkillCompilation {
  valid: boolean;
  error: string | null;
  slug: string;
  payloadSha: string;
  byteLength: number;
  outputs: CompiledOutput[];
}

function oneLine(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

function markdownPayload(slug: string, description: string, body: string): string {
  const lines = ["---", `name: ${slug}`, `description: ${oneLine(description) || "No description"}`, "---", body.trim(), ""];
  return lines.join("\n");
}

function tomlPayload(description: string, body: string): string {
  const safeDescription = oneLine(description).replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  const safeBody = body.trim().replace(/"""/g, '\\"\\"\\"');
  return ["description = \"" + safeDescription + "\"", "prompt = \"\"\"", safeBody, "\"\"\"", ""].join("\n");
}

/** Compile a canonical SKILL.md or slash-command source projected to each target. */
export function compileSkill(source: SkillSource): SkillCompilation {
  const error = validateSlug(source.slug);
  if (error) {
    return { valid: false, error, slug: source.slug, payloadSha: "", byteLength: 0, outputs: [] };
  }
  const slug = source.slug;
  const outputs: CompiledOutput[] = [];

  for (const target of source.targets) {
    const meta = TARGET_AGENTS.find((item) => item.id === target);
    if (!meta) continue;
    const path = compilePath(target, source.kind, slug);
    const isGeminiCommand = source.kind === "command" && target === "gemini";
    if (isGeminiCommand) {
      const payload = tomlPayload(source.description, source.body);
      const sha = sha256Hex(payload);
      const content = `# uiflow:managed sha256=${sha}\n${payload}`;
      outputs.push({ target, label: meta.label, path, format: "toml", content });
    } else {
      const payload = markdownPayload(slug, source.description, source.body);
      const sha = sha256Hex(payload);
      const header = `<!-- uiflow:managed sha256=${sha} -->`;
      const [first, second, ...rest] = payload.split("\n");
      const body = [first, second, header, ...rest].join("\n");
      outputs.push({ target, label: meta.label, path, format: "markdown", content: body });
    }
  }

  const first = outputs[0];
  return {
    valid: outputs.length > 0,
    error: outputs.length > 0 ? null : "Select at least one target agent.",
    slug,
    payloadSha: first ? (first.format === "toml" ? sha256Hex(first.content.replace(/^# uiflow:managed sha256=[0-9a-f]{64}\n/, "")) : sha256Hex(first.content.replace(/<!-- uiflow:managed sha256=[0-9a-f]{64} -->\n/, ""))) : "",
    byteLength: first ? new TextEncoder().encode(first.content).length : 0,
    outputs,
  };
}

export interface ShimDigestFields {
  command: string;
  args: string[];
  workingDir: string | null;
  envAllowlist: string[];
  timeoutMs: number;
  optInRequired: boolean;
  risk: RiskLevel;
  sandboxProfile: string;
}

/** SHA-256 over canonical command fields — changing any field breaks approval. */
export function shimDigest(shim: ShimDigestFields): string {
  const canonical = JSON.stringify({
    command: shim.command,
    args: shim.args,
    working_dir: shim.workingDir,
    env_allowlist: shim.envAllowlist,
    timeout_ms: shim.timeoutMs,
    opt_in_required: shim.optInRequired,
    risk_level: shim.risk,
    sandbox_profile: shim.sandboxProfile,
  });
  return sha256Hex(canonical);
}

export function shimDigestFor(shim: ShimApproval): string {
  return shimDigest(shim);
}
