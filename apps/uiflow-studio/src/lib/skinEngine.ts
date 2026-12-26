import type { ThemePack } from "./types";

const SKIN_DATASET_KEYS = [
  "skin",
  "skinClip",
  "skinTexture",
  "skinShadow",
  "skinEasing",
  "skinHover",
  "skinHazard",
  "skinIndicator",
] as const;

const SKIN_CSS_VARS = [
  "--fd-bg",
  "--fd-inset",
  "--fd-sidebar",
  "--fd-surface",
  "--fd-surface-elevated",
  "--fd-surface-hover",
  "--fd-surface-active",
  "--fd-border",
  "--fd-border-soft",
  "--fd-fg",
  "--fd-muted",
  "--fd-faint",
  "--fd-accent",
  "--fd-accent-soft",
  "--fd-accent-fg",
  "--fd-secondary",
  "--fd-panel-bg",
  "--fd-shadow",
  "--fd-body-bg",
  "--fd-highlight",
  "--fd-radius-panel",
  "--fd-radius-btn",
  "--fd-border-width",
  "--fd-font-sans",
  "--fd-font-mono",
  "color-scheme",
] as const;

function parseHex(hex: string): [number, number, number] {
  const clean = hex.replace("#", "").trim();
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((ch) => ch + ch)
          .join("")
      : clean.slice(0, 6);
  const num = Number.parseInt(full, 16);
  if (Number.isNaN(num)) return [18, 21, 28];
  return [(num >> 16) & 255, (num >> 8) & 255, num & 255];
}

function mixHex(a: string, b: string, weightB: number): string {
  const [r1, g1, b1] = parseHex(a);
  const [r2, g2, b2] = parseHex(b);
  const w = Math.max(0, Math.min(1, weightB));
  const r = Math.round(r1 + (r2 - r1) * w);
  const g = Math.round(g1 + (g2 - g1) * w);
  const bl = Math.round(b1 + (b2 - b1) * w);
  return `#${r.toString(16).padStart(2, "0")}${g.toString(16).padStart(2, "0")}${bl.toString(16).padStart(2, "0")}`;
}

function luminance(hex: string): number {
  const [r, g, b] = parseHex(hex).map((v) => v / 255);
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

function rgba(hex: string, alpha: number): string {
  const [r, g, b] = parseHex(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export function clearStudioSkin(root: HTMLElement = document.documentElement): void {
  for (const key of SKIN_DATASET_KEYS) {
    delete root.dataset[key];
  }
  for (const cssVar of SKIN_CSS_VARS) {
    root.style.removeProperty(cssVar);
  }
}

export function applyStudioSkinToDocument(
  pack: ThemePack | null | undefined,
  root: HTMLElement = document.documentElement,
): void {
  if (!pack || !pack.skin) {
    clearStudioSkin(root);
    return;
  }

  const { skin, tokens } = pack;
  const isLight = skin.appearance ? skin.appearance === "light" : luminance(tokens.bg) > 0.55;
  const contrastTarget = isLight ? "#000000" : "#ffffff";
  const accentFg = luminance(tokens.accent) > 0.52 ? "#0d0d0d" : "#ffffff";

  root.dataset.skin = pack.id;
  root.dataset.skinClip = skin.clipStyle ?? "none";
  root.dataset.skinTexture = skin.texture ?? "none";
  root.dataset.skinShadow = skin.shadowStyle ?? "soft";
  root.dataset.skinEasing = skin.easing ?? "smooth";
  root.dataset.skinHover = skin.hoverFx ?? "none";
  root.dataset.skinHazard = skin.hazardBars ? "true" : "false";
  root.dataset.skinIndicator = skin.activeIndicator ?? "bar";

  const surfaceElevated = mixHex(tokens.surface, contrastTarget, isLight ? 0.03 : 0.07);
  const surfaceHover = mixHex(tokens.surface, contrastTarget, isLight ? 0.07 : 0.13);
  const surfaceActive = mixHex(tokens.surface, contrastTarget, isLight ? 0.11 : 0.18);
  const inset = mixHex(tokens.bg, isLight ? "#000000" : "#000000", isLight ? 0.04 : 0.18);
  const border =
    skin.clipStyle === "pixel"
      ? tokens.text
      : mixHex(tokens.surface, isLight ? "#1b1b1b" : tokens.accent, isLight ? 0.24 : 0.34);
  const borderSoft = mixHex(tokens.surface, contrastTarget, isLight ? 0.12 : 0.15);
  const accentSoft = mixHex(tokens.accent, contrastTarget, isLight ? 0.16 : 0.26);
  const faint = mixHex(tokens.muted, tokens.bg, 0.28);

  const shadowMap: Record<string, string> = {
    none: "none",
    soft: isLight
      ? "0 10px 26px -14px rgba(0, 0, 0, 0.18)"
      : "0 16px 38px -20px rgba(0, 0, 0, 0.72)",
    "hard-offset": `4px 4px 0 ${isLight ? "#111111" : "#000000"}`,
    "cmyk-offset": `-3px -2px 0 #00e5ff, 4px 4px 0 #ff007f, 6px 6px 0 #111827`,
    glow: `0 0 0 1px ${rgba(tokens.accent, 0.25)}, 0 0 22px -6px ${rgba(tokens.accent, 0.42)}`,
  };

  const radiusPanel =
    skin.radiusPanel ?? (skin.clipStyle === "pixel" ? "0px" : skin.clipStyle?.startsWith("chamfer") ? "0px" : "0.875rem");
  const radiusButton =
    skin.radiusButton ?? (skin.clipStyle === "pixel" ? "0px" : skin.clipStyle?.startsWith("chamfer") ? "0px" : "0.5rem");
  const borderWidth =
    skin.borderWidth ?? (skin.clipStyle === "pixel" || skin.shadowStyle === "hard-offset" || skin.shadowStyle === "cmyk-offset" ? "2px" : "1px");

  root.style.setProperty("color-scheme", isLight ? "light" : "dark");
  root.style.setProperty("--fd-bg", tokens.bg);
  root.style.setProperty("--fd-inset", inset);
  root.style.setProperty("--fd-sidebar", mixHex(tokens.bg, tokens.surface, 0.55));
  root.style.setProperty("--fd-surface", tokens.surface);
  root.style.setProperty("--fd-surface-elevated", surfaceElevated);
  root.style.setProperty("--fd-surface-hover", surfaceHover);
  root.style.setProperty("--fd-surface-active", surfaceActive);
  root.style.setProperty("--fd-border", border);
  root.style.setProperty("--fd-border-soft", borderSoft);
  root.style.setProperty("--fd-fg", tokens.text);
  root.style.setProperty("--fd-muted", tokens.muted);
  root.style.setProperty("--fd-faint", faint);
  root.style.setProperty("--fd-accent", tokens.accent);
  root.style.setProperty("--fd-accent-soft", accentSoft);
  root.style.setProperty("--fd-accent-fg", accentFg);
  root.style.setProperty("--fd-secondary", tokens.secondary);
  root.style.setProperty("--fd-panel-bg", rgba(tokens.surface, isLight ? 0.94 : 0.92));
  root.style.setProperty("--fd-shadow", shadowMap[skin.shadowStyle ?? "soft"] ?? shadowMap.soft!);
  root.style.setProperty(
    "--fd-body-bg",
    `radial-gradient(960px 520px at 14% -8%, ${rgba(tokens.accent, isLight ? 0.14 : 0.16)}, transparent 60%), radial-gradient(820px 460px at 95% 4%, ${rgba(tokens.secondary, isLight ? 0.12 : 0.12)}, transparent 58%)`,
  );
  root.style.setProperty("--fd-highlight", rgba(contrastTarget, isLight ? 0.45 : 0.045));
  root.style.setProperty("--fd-radius-panel", radiusPanel);
  root.style.setProperty("--fd-radius-btn", radiusButton);
  root.style.setProperty("--fd-border-width", borderWidth);

  if (skin.fontUi) {
    root.style.setProperty("--fd-font-sans", skin.fontUi);
  } else {
    root.style.removeProperty("--fd-font-sans");
  }

  if (skin.fontMono) {
    root.style.setProperty("--fd-font-mono", skin.fontMono);
  } else {
    root.style.removeProperty("--fd-font-mono");
  }
}
