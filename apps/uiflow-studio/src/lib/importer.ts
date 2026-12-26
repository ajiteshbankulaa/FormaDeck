import { sha256Hex } from "./sha256";
import { slugify } from "./format";
import type { AvatarModel, AvatarState, DroppedFile, ImportedTheme, ImportLogEntry } from "./types";

export interface ImportResult {
  models: AvatarModel[];
  themes: ImportedTheme[];
  log: ImportLogEntry[];
}

const DEFAULT_STATES: AvatarState[] = ["idle", "thinking", "working", "success", "error", "waiting_approval"];
const CLAWD_STATES: AvatarState[] = ["idle", "thinking", "working", "success", "error", "waiting_approval", "sleeping"];

export const SAMPLE_FILES: DroppedFile[] = [
  {
    name: "pet.json",
    text: JSON.stringify(
      {
        name: "Biscuit Pet",
        author: "Local Import",
        version: "v1",
        meta: { columns: 8, rows: 9, frameWidth: 192, frameHeight: 208 },
      },
      null,
      2,
    ),
  },
  { name: "pet-sheet.png", size: 184320 },
  {
    name: "theme.json",
    text: JSON.stringify(
      {
        name: "Ember Clawd",
        palette: "ember",
        states: { idle: "idle.png", thinking: "thinking.png", working: "working.png", error: "error.png" },
      },
      null,
      2,
    ),
  },
  {
    name: "kanagawa-wave.yaml",
    text: [
      "system: base16",
      "name: Kanagawa Wave",
      "variant: dark",
      "palette:",
      "  base00: \"#1f1f28\"",
      "  base01: \"#2a2a37\"",
      "  base02: \"#363646\"",
      "  base03: \"#54546d\"",
      "  base04: \"#727169\"",
      "  base05: \"#dcd7ba\"",
      "  base06: \"#e6e3c7\"",
      "  base07: \"#f2f0d8\"",
      "  base08: \"#c34043\"",
      "  base09: \"#ffa066\"",
      "  base0A: \"#c0a36e\"",
      "  base0B: \"#76946a\"",
      "  base0C: \"#6a9589\"",
      "  base0D: \"#7e9cd8\"",
      "  base0E: \"#957fb8\"",
      "  base0F: \"#d27e99\"",
    ].join("\n"),
  },
];

function stripExtension(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  return base.replace(/\.[^.]+$/, "");
}

function extensionOf(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  const index = base.lastIndexOf(".");
  return index >= 0 ? base.slice(index + 1).toLowerCase() : "";
}

function parseJson(text: string | undefined): Record<string, unknown> | null {
  if (!text) return null;
  try {
    const value: unknown = JSON.parse(text);
    if (value && typeof value === "object" && !Array.isArray(value)) {
      return value as Record<string, unknown>;
    }
  } catch {
    return null;
  }
  return null;
}

function isPetdexManifest(parsed: Record<string, unknown>, name: string): boolean {
  const keys = Object.keys(parsed);
  if (keys.some((key) => ["meta", "petdex", "frames", "spritesheet", "frame_width", "frameWidth"].includes(key))) {
    return true;
  }
  const lower = name.toLowerCase();
  return lower === "pet.json" || lower.startsWith("petdex") || lower.includes("pet-");
}

function isClawdManifest(parsed: Record<string, unknown>, name: string): boolean {
  const base = (name.split(/[\\/]/).pop() ?? name).toLowerCase();
  if (base === "theme.json") return true;
  const keys = Object.keys(parsed);
  if (keys.some((key) => ["states", "fallbackTo", "workingTiers", "jugglingTiers", "idleAnimations", "reactions"].includes(key))) {
    return true;
  }
  return typeof parsed.palette === "string" && typeof parsed.states === "object";
}

function importedModel(
  base: Omit<AvatarModel, "sha256" | "verified" | "source" | "imported">,
  seedText: string,
): AvatarModel {
  return {
    ...base,
    source: "local",
    verified: false,
    imported: true,
    sha256: sha256Hex(seedText),
  };
}

interface PaletteEntry {
  key: string;
  color: string;
}

/** Parse the strict flat/palette YAML subset used by tinted-theming Base16/Base24. */
export function parseBase16Yaml(text: string, fileName: string): ImportedTheme | null {
  if (!/palette\s*:/.test(text)) return null;
  const entries: PaletteEntry[] = [];
  for (const rawLine of text.split(/\r?\n/)) {
    const match = rawLine.match(/^\s*(base[0-9a-fA-F]{2})\s*:\s*["']?(#[0-9a-fA-F]{6})["']?\s*$/);
    if (match) {
      entries.push({ key: match[1].toLowerCase(), color: match[2].toLowerCase() });
    }
  }
  if (entries.length < 8) return null;
  entries.sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  const nameMatch = text.match(/^\s*name\s*:\s*["']?(.+?)["']?\s*$/m);
  const variantMatch =
    text.match(/^\s*variant\s*:\s*["']?(.+?)["']?\s*$/m) ??
    text.match(/^\s*system\s*:\s*["']?(.+?)["']?\s*$/m);
  const name = nameMatch ? nameMatch[1].trim() : stripExtension(fileName);
  return {
    id: slugify(name),
    name,
    variant: variantMatch ? variantMatch[1].trim() : "base16",
    swatches: entries.map((entry) => entry.color),
  };
}

/**
 * Classify dropped files as Petdex sprites, Clawd themes, or Base16 palettes.
 * Pure and synchronous so it can be reused by the UI and verified in tests.
 */
export function classifyDroppedFiles(files: DroppedFile[]): ImportResult {
  const result: ImportResult = { models: [], themes: [], log: [] };
  const consumed = new Set<number>();
  const sheetFiles = files.filter((file) => ["png", "webp"].includes(extensionOf(file.name)) && /sheet|sprite/i.test(file.name));

  let logIndex = 0;
  const pushLog = (file: string, kind: ImportLogEntry["kind"], ok: boolean, message: string) => {
    logIndex += 1;
    result.log.push({ id: `import-${logIndex}-${file}`, file, kind, ok, message });
  };

  files.forEach((file, index) => {
    const ext = extensionOf(file.name);

    if (ext === "json") {
      const parsed = parseJson(file.text);
      if (!parsed) {
        pushLog(file.name, "error", false, "Invalid JSON. Drop a valid Petdex pet.json or Clawd theme.json.");
        return;
      }
      if (isPetdexManifest(parsed, file.name)) {
        consumed.add(index);
        const meta = (parsed.meta as Record<string, unknown> | undefined) ?? {};
        const rawName =
          (typeof parsed.name === "string" && parsed.name) ||
          (typeof meta.name === "string" && meta.name) ||
          `${stripExtension(file.name)} Pet`;
        const sheet = sheetFiles.find((candidate) => !consumed.has(files.indexOf(candidate)));
        const sheetBytes = sheet?.size ?? 0;
        const model = importedModel(
          {
            id: `${slugify(rawName)}-petdex`,
            name: rawName,
            author: typeof parsed.author === "string" ? parsed.author : "Local import",
            version: typeof parsed.version === "string" ? parsed.version : "1.0.0",
            license: typeof parsed.license === "string" ? parsed.license : "Unspecified",
            format: "sprite_8x9",
            description: `Petdex 8×9 sprite sheet${sheet ? ` paired with ${sheet.name}` : " manifest"} imported locally.`,
            tags: ["petdex", "imported"],
            states: DEFAULT_STATES,
            sizeBytes: (file.size ?? (file.text?.length ?? 0)) + sheetBytes,
            hitBox: { width: 192, height: 208, anchorX: 0.5, anchorY: 1 },
            formatDetail: "8 × 9 sheet · 192×208 px",
            spec: {
              columns: 8,
              rows: 9,
              frameWidth: 192,
              frameHeight: 208,
              fps: 8,
              manifestVersion: typeof parsed.version === "string" ? parsed.version : "v1",
            },
          },
          `${file.text ?? ""}|${sheet?.name ?? ""}`,
        );
        result.models.push(model);
        pushLog(file.name, "petdex", true, `Petdex 8×9 manifest validated${sheet ? ` · paired with ${sheet.name}` : ""}.`);
        if (sheet) {
          const sheetIndex = files.indexOf(sheet);
          if (sheetIndex >= 0) consumed.add(sheetIndex);
        }
        return;
      }
      if (isClawdManifest(parsed, file.name)) {
        consumed.add(index);
        const rawName = typeof parsed.name === "string" && parsed.name ? parsed.name : `${stripExtension(file.name)} Clawd`;
        const palette = typeof parsed.palette === "string" ? parsed.palette : "custom";
        const stateCount = parsed.states && typeof parsed.states === "object" ? Object.keys(parsed.states as object).length : 7;
        const model = importedModel(
          {
            id: `${slugify(rawName)}-clawd`,
            name: rawName,
            author: typeof parsed.author === "string" ? parsed.author : "Local import",
            version: typeof parsed.version === "string" ? parsed.version : "1.0.0",
            license: typeof parsed.license === "string" ? parsed.license : "Unspecified",
            format: "clawd",
            description: `Clawd-on-Desk theme imported locally with palette “${palette}” and ${stateCount} mapped states.`,
            tags: ["clawd", "imported"],
            states: CLAWD_STATES,
            sizeBytes: file.size ?? file.text?.length ?? 0,
            hitBox: { width: 45, height: 45, anchorX: 0.5, anchorY: 1 },
            formatDetail: `Clawd theme · palette ${palette}`,
            spec: { paletteVariant: palette, mappedStates: stateCount },
          },
          file.text ?? file.name,
        );
        result.models.push(model);
        pushLog(file.name, "clawd", true, `Clawd theme validated · palette ${palette} · ${stateCount} states.`);
        return;
      }
      pushLog(file.name, "error", false, "JSON is not a Petdex or Clawd manifest.");
      return;
    }

    if (ext === "yaml" || ext === "yml") {
      const theme = file.text ? parseBase16Yaml(file.text, file.name) : null;
      if (!theme) {
        pushLog(file.name, "error", false, "YAML needs a Base16 palette with at least base00–base07.");
        return;
      }
      consumed.add(index);
      result.themes.push(theme);
      pushLog(file.name, "base16", true, `Base16 palette imported · ${theme.swatches.length} swatches · ${theme.variant}.`);
      return;
    }

    if (["png", "webp", "apng"].includes(ext)) {
      const consumedLater = sheetFiles.some((candidate) => files.indexOf(candidate) === index && result.models.length > 0);
      if (!consumedLater) {
        pushLog(file.name, "error", false, "Binary asset needs a manifest — drop it with pet.json or theme.json.");
      }
      return;
    }

    pushLog(file.name, "error", false, `Unsupported file type “.${ext || "?"}”. Drop Petdex, Clawd, or Base16 files.`);
  });

  return result;
}
