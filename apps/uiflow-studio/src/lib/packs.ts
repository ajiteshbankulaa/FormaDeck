import { offlineSnapshot } from "./daemon";
import type {
  AestheticId,
  AvatarOption,
  CodeFormat,
  CompanionBehavior,
  CompanionNotification,
  Density,
  Escalation,
  NavLayout,
  SourceKey,
  StudioState,
  SyncedTool,
  ThemePack,
  ToolDiff,
} from "./types";

export const AESTHETIC_OPTIONS: Array<{
  id: AestheticId;
  name: string;
  subtitle: string;
  swatches: string[];
}> = [
  {
    id: "obsidian",
    name: "Obsidian Precision",
    subtitle: "Deep dark surfaces, hairline borders, indigo & mint",
    swatches: ["#0b0d11", "#12151c", "#222733", "#7c8cff", "#5eead4"],
  },
  {
    id: "paper",
    name: "Warm Studio Paper",
    subtitle: "Alabaster light canvas, sage matcha & terracotta",
    swatches: ["#f6f4ef", "#edeae2", "#ffffff", "#4e7c59", "#c86d51"],
  },
  {
    id: "glass",
    name: "Frosted Glass / Mica",
    subtitle: "Translucent dark glass, backdrop blur, ice & violet",
    swatches: ["#0c1020", "#161d34", "#3b4768", "#7dd3fc", "#a78bfa"],
  },
];

export const NAV_LAYOUT_OPTIONS: Array<{
  id: NavLayout;
  name: string;
  subtitle: string;
}> = [
  { id: "rail", name: "Icon Rail", subtitle: "Hybrid icon strip + quick controls (default)" },
  { id: "sidebar", name: "Left Sidebar", subtitle: "Full vertical navigation" },
  { id: "topbar", name: "Top 3-Tab Bar", subtitle: "Centered segmented header tabs" },
];

export const FONT_OPTIONS = [
  "JetBrains Mono",
  "Cascadia Code",
  "Geist Mono",
  "Fira Code",
  "SF Mono",
];

export const SOURCE_META: Array<{ id: SourceKey; label: string; kind: string }> = [
  { id: "terminals", label: "Terminals", kind: "Windows Terminal, Ghostty, Kitty" },
  { id: "ides", label: "IDEs & Editors", kind: "VS Code, Cursor, Zed, Neovim" },
  { id: "claude_code", label: "Claude Code", kind: "Hook & task lifecycle" },
  { id: "codex", label: "Codex CLI", kind: "Turn & approval events" },
  { id: "gemini", label: "Gemini CLI", kind: "Session & tool events" },
  { id: "opencode", label: "OpenCode", kind: "Plugin & build events" },
];

export const INITIAL_PACKS: ThemePack[] = [
  {
    id: "cyberdeck-kuro",
    name: "Cyberdeck Kuro",
    author: "FormaDeck",
    tagline: "Unified dark indigo-mint theme for terminals, editors, and coding agents.",
    categories: ["featured", "dark", "companion"],
    tokens: {
      bg: "#0b0d11",
      surface: "#12151c",
      accent: "#7c8cff",
      secondary: "#5eead4",
      text: "#e6edf3",
      muted: "#8b949e",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: false, intensity: 0.35 },
    avatarId: "kuro-bot",
  },
  {
    id: "cozy-matcha",
    name: "Cozy Matcha",
    author: "FormaDeck",
    tagline: "Calm warm cream and sage-green palette crafted for long focus sessions.",
    categories: ["featured", "light", "cozy", "companion"],
    tokens: {
      bg: "#f5f2e8",
      surface: "#ebe6d8",
      accent: "#4e7c59",
      secondary: "#c86d51",
      text: "#222922",
      muted: "#656d61",
    },
    typography: { fontFamily: "Cascadia Code", fontSize: 14, lineHeight: 1.6 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 16 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: false, intensity: 0.2 },
    avatarId: "matcha-fox",
  },
  {
    id: "minimal-ink",
    name: "Minimal Ink",
    author: "FormaDeck",
    tagline: "High-contrast monochrome studio theme with zero visual distractions.",
    categories: ["dark", "minimal"],
    tokens: {
      bg: "#0f1012",
      surface: "#17191d",
      accent: "#e5e7eb",
      secondary: "#9ca3af",
      text: "#f3f4f6",
      muted: "#80858f",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13, lineHeight: 1.45 },
    ergonomics: { density: "compact", tabWidth: 2, terminalPadding: 10 },
    effects: { scanlines: false, glow: false, wallpaperTint: false, blur: false, intensity: 0.1 },
  },
  {
    id: "anime-sakura",
    name: "Anime Sakura",
    author: "FormaDeck",
    tagline: "Soft twilight plum layered with sakura blossom highlights and airy spacing.",
    categories: ["dark", "cozy", "companion"],
    tokens: {
      bg: "#17131e",
      surface: "#211c2b",
      accent: "#f48fb1",
      secondary: "#b39ddb",
      text: "#f7eef5",
      muted: "#a99cb5",
    },
    typography: { fontFamily: "Fira Code", fontSize: 13.5, lineHeight: 1.55 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 14 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: true, intensity: 0.4 },
    avatarId: "sakura-crystal",
  },
  {
    id: "retro-amber-crt",
    name: "Retro Amber CRT",
    author: "FormaDeck",
    tagline: "Phosphor amber terminal glow with optional subtle scanline texture.",
    categories: ["dark", "retro"],
    tokens: {
      bg: "#120e08",
      surface: "#1b150c",
      accent: "#f5b955",
      secondary: "#e07a3f",
      text: "#f8e3b9",
      muted: "#a38c65",
    },
    typography: { fontFamily: "Cascadia Code", fontSize: 14, lineHeight: 1.45 },
    ergonomics: { density: "compact", tabWidth: 4, terminalPadding: 12 },
    effects: { scanlines: true, glow: true, wallpaperTint: false, blur: false, intensity: 0.45 },
    skin: {
      label: "Amber CRT",
      appearance: "dark",
      clipStyle: "pixel",
      texture: "scanlines",
      shadowStyle: "glow",
      easing: "stepped",
      hoverFx: "none",
      borderWidth: "1.5px",
      iconPack: "magi-tech",
      activeIndicator: "bar",
      fontMono: "Share Tech Mono, Cascadia Code, ui-monospace, monospace",
    },
  },
  {
    id: "nord-frost",
    name: "Nord Frost",
    author: "FormaDeck",
    tagline: "Crisp arctic slate blues balanced for daylight and late-night editing.",
    categories: ["dark", "minimal"],
    tokens: {
      bg: "#1f2430",
      surface: "#272e3d",
      accent: "#88c0d0",
      secondary: "#a3be8c",
      text: "#eceff4",
      muted: "#95a1b6",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: true, intensity: 0.25 },
    avatarId: "frost-orb",
  },
  {
    id: "solar-paper",
    name: "Solar Paper",
    author: "FormaDeck",
    tagline: "Sunlit warm editorial paper inspired by classic print typography.",
    categories: ["light", "minimal", "cozy"],
    tokens: {
      bg: "#fbf7ef",
      surface: "#f2ebdc",
      accent: "#268bd2",
      secondary: "#b58900",
      text: "#2c3639",
      muted: "#6d746e",
    },
    typography: { fontFamily: "SF Mono", fontSize: 13.5, lineHeight: 1.55 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 14 },
    effects: { scanlines: false, glow: false, wallpaperTint: false, blur: false, intensity: 0.15 },
  },
  // ---------------- Master Suite (14 Skin-Powered Packs) ----------------
  {
    id: "underground-8bit",
    name: "Underground 8-Bit",
    author: "FormaDeck Master Suite",
    tagline: "Undertale-inspired 0px pixel borders, determination heart cursor, and stepped motion.",
    categories: ["featured", "dark", "retro", "games", "companion"],
    tokens: {
      bg: "#000000",
      surface: "#0a0a0a",
      accent: "#ffff00",
      secondary: "#ff0000",
      text: "#ffffff",
      muted: "#b5b5b5",
    },
    typography: { fontFamily: "Courier New", fontSize: 14, lineHeight: 1.5 },
    ergonomics: { density: "compact", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: false, wallpaperTint: false, blur: false, intensity: 0.1 },
    avatarId: "kuro-bot",
    skin: {
      label: "8-Bit Pixel",
      appearance: "dark",
      clipStyle: "pixel",
      texture: "none",
      shadowStyle: "none",
      easing: "stepped",
      hoverFx: "none",
      borderWidth: "2px",
      radiusPanel: "0px",
      radiusButton: "0px",
      iconPack: "pixel-8bit",
      activeIndicator: "heart",
      fontUi: "ui-monospace, 'Courier New', monospace",
      fontMono: "ui-monospace, 'Courier New', monospace",
    },
  },
  {
    id: "phantom-thief",
    name: "Phantom Thief",
    author: "FormaDeck Master Suite",
    tagline: "Persona 5 high-contrast crimson, skewed tabs, comic halftone, and snappy pop motion.",
    categories: ["featured", "dark", "anime", "games"],
    tokens: {
      bg: "#120709",
      surface: "#1a0a0e",
      accent: "#d90429",
      secondary: "#ffe600",
      text: "#ffffff",
      muted: "#e2b6be",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.45 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: false, intensity: 0.4 },
    skin: {
      label: "Skewed Comic",
      appearance: "dark",
      clipStyle: "skew",
      texture: "halftone",
      shadowStyle: "hard-offset",
      easing: "snappy",
      hoverFx: "tilt",
      borderWidth: "2px",
      radiusPanel: "4px",
      radiusButton: "2px",
      iconPack: "comic-zine",
      activeIndicator: "bar",
      fontUi: "'Arial Black', 'Trebuchet MS', system-ui, sans-serif",
    },
  },
  {
    id: "magi-command",
    name: "MAGI Command",
    author: "FormaDeck Master Suite",
    tagline: "Evangelion NERV console with warning amber, hex telemetry grid, and hazard bars.",
    categories: ["featured", "dark", "anime", "retro"],
    tokens: {
      bg: "#080706",
      surface: "#120f0b",
      accent: "#ff6b00",
      secondary: "#e60012",
      text: "#ff9b42",
      muted: "#b87a4a",
    },
    typography: { fontFamily: "Cascadia Code", fontSize: 13.5, lineHeight: 1.4 },
    ergonomics: { density: "compact", tabWidth: 2, terminalPadding: 10 },
    effects: { scanlines: true, glow: true, wallpaperTint: true, blur: false, intensity: 0.5 },
    skin: {
      label: "MAGI Telemetry",
      appearance: "dark",
      clipStyle: "chamfer-sm",
      texture: "hex-grid",
      shadowStyle: "glow",
      easing: "stepped",
      hoverFx: "none",
      borderWidth: "1px",
      hazardBars: true,
      iconPack: "magi-tech",
      activeIndicator: "bracket",
      fontUi: "ui-monospace, Consolas, monospace",
    },
  },
  {
    id: "night-city-hud",
    name: "Night City HUD",
    author: "FormaDeck Master Suite",
    tagline: "Cyberpunk: Edgerunners acid yellow, chamfered 45° corners, and chromatic glitch hovers.",
    categories: ["featured", "dark", "anime", "games"],
    tokens: {
      bg: "#0d0e15",
      surface: "#141622",
      accent: "#fcee0a",
      secondary: "#00f0ff",
      text: "#f4f6ff",
      muted: "#9aa6c4",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.45 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: false, intensity: 0.45 },
    skin: {
      label: "Chamfer HUD",
      appearance: "dark",
      clipStyle: "chamfer-md",
      texture: "scanlines",
      shadowStyle: "glow",
      easing: "snappy",
      hoverFx: "glitch",
      borderWidth: "1.5px",
      iconPack: "cyber-hud",
      activeIndicator: "bracket",
      fontUi: "ui-monospace, 'Cascadia Code', monospace",
    },
  },
  {
    id: "lumon-terminal",
    name: "Lumon Terminal",
    author: "FormaDeck Master Suite",
    tagline: "Severance MDR phosphor teal CRT terminal with calm hairline data grids.",
    categories: ["dark", "film-tv", "retro", "minimal"],
    tokens: {
      bg: "#0b1e1e",
      surface: "#0f2929",
      accent: "#7ce8e8",
      secondary: "#e8dcc4",
      text: "#d4f7f7",
      muted: "#7db0b0",
    },
    typography: { fontFamily: "Cascadia Code", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 14 },
    effects: { scanlines: true, glow: true, wallpaperTint: false, blur: false, intensity: 0.35 },
    skin: {
      label: "CRT Terminal",
      appearance: "dark",
      clipStyle: "none",
      texture: "scanlines",
      shadowStyle: "glow",
      easing: "linear",
      hoverFx: "none",
      borderWidth: "1px",
      radiusPanel: "4px",
      radiusButton: "3px",
      iconPack: "magi-tech",
      activeIndicator: "dot",
      fontUi: "ui-monospace, 'SFMono-Regular', monospace",
    },
  },
  {
    id: "sunlit-sketchbook",
    name: "Sunlit Sketchbook",
    author: "FormaDeck Master Suite",
    tagline: "Studio Ghibli warm parchment, botanical sage ink, and gentle paper grain.",
    categories: ["light", "cozy", "anime", "art-style"],
    tokens: {
      bg: "#f7f2e7",
      surface: "#fffcf5",
      accent: "#6f8f69",
      secondary: "#c97455",
      text: "#3b3832",
      muted: "#746b5c",
    },
    typography: { fontFamily: "Cascadia Code", fontSize: 14, lineHeight: 1.65 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 16 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: false, intensity: 0.2 },
    avatarId: "matcha-fox",
    skin: {
      label: "Paper Grain",
      appearance: "light",
      clipStyle: "none",
      texture: "paper-grain",
      shadowStyle: "soft",
      easing: "smooth",
      hoverFx: "lift",
      borderWidth: "1.5px",
      radiusPanel: "18px",
      radiusButton: "999px",
      iconPack: "botanical",
      activeIndicator: "dot",
      fontUi: "Georgia, 'Times New Roman', serif",
    },
  },
  {
    id: "ancient-slate",
    name: "Ancient Slate",
    author: "FormaDeck Master Suite",
    tagline: "Breath of the Wild obsidian stone, Sheikah cyan glow, gold borders, and topo contours.",
    categories: ["dark", "games", "companion"],
    tokens: {
      bg: "#14181e",
      surface: "#1a212b",
      accent: "#32d9ff",
      secondary: "#d4af37",
      text: "#e9f6fa",
      muted: "#9ab5bf",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.55 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 14 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: true, intensity: 0.35 },
    avatarId: "frost-orb",
    skin: {
      label: "Rune Topo",
      appearance: "dark",
      clipStyle: "chamfer-sm",
      texture: "topo",
      shadowStyle: "glow",
      easing: "smooth",
      hoverFx: "lift",
      borderWidth: "1px",
      iconPack: "cyber-hud",
      activeIndicator: "diamond",
      fontUi: "Georgia, 'Times New Roman', serif",
    },
  },
  {
    id: "halftone-zine",
    name: "Halftone Zine",
    author: "FormaDeck Master Suite",
    tagline: "Spider-Verse newsprint, CMYK misregistration shadows, and Ben-Day halftone dots.",
    categories: ["light", "anime", "art-style", "film-tv"],
    tokens: {
      bg: "#f8f5ee",
      surface: "#ffffff",
      accent: "#ffe600",
      secondary: "#ff007f",
      text: "#111827",
      muted: "#4b5563",
    },
    typography: { fontFamily: "Fira Code", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: false, intensity: 0.3 },
    skin: {
      label: "Halftone Zine",
      appearance: "light",
      clipStyle: "none",
      texture: "halftone",
      shadowStyle: "cmyk-offset",
      easing: "stepped",
      hoverFx: "tilt",
      borderWidth: "2px",
      radiusPanel: "4px",
      radiusButton: "4px",
      iconPack: "comic-zine",
      activeIndicator: "bar",
      fontUi: "'Trebuchet MS', 'Arial Black', system-ui, sans-serif",
    },
  },
  {
    id: "pip-boy-3000",
    name: "Pip-Boy 3000",
    author: "FormaDeck Master Suite",
    tagline: "Fallout Vault-Tec phosphor green CRT with crisp pixel borders and retro scanlines.",
    categories: ["dark", "games", "retro"],
    tokens: {
      bg: "#071107",
      surface: "#0b1a0b",
      accent: "#14fe17",
      secondary: "#82ff84",
      text: "#c6ffc7",
      muted: "#4ea84f",
    },
    typography: { fontFamily: "Courier New", fontSize: 14, lineHeight: 1.45 },
    ergonomics: { density: "compact", tabWidth: 4, terminalPadding: 12 },
    effects: { scanlines: true, glow: true, wallpaperTint: false, blur: false, intensity: 0.5 },
    skin: {
      label: "Phosphor CRT",
      appearance: "dark",
      clipStyle: "pixel",
      texture: "scanlines",
      shadowStyle: "glow",
      easing: "stepped",
      hoverFx: "none",
      borderWidth: "1.5px",
      radiusPanel: "0px",
      radiusButton: "0px",
      iconPack: "pixel-8bit",
      activeIndicator: "bracket",
      fontUi: "ui-monospace, 'Courier New', monospace",
      fontMono: "ui-monospace, 'Courier New', monospace",
    },
  },
  {
    id: "yorha-tactical",
    name: "YoRHa Tactical OS",
    author: "FormaDeck Master Suite",
    tagline: "NieR: Automata warm tactical sand-beige light UI with olive ink and fine grain.",
    categories: ["light", "games", "minimal"],
    tokens: {
      bg: "#dad4bb",
      surface: "#e6e1cb",
      accent: "#454138",
      secondary: "#8c7f61",
      text: "#2c2923",
      muted: "#645e50",
    },
    typography: { fontFamily: "SF Mono", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: false, intensity: 0.25 },
    skin: {
      label: "Tactical Sand",
      appearance: "light",
      clipStyle: "chamfer-sm",
      texture: "paper-grain",
      shadowStyle: "hard-offset",
      easing: "linear",
      hoverFx: "none",
      borderWidth: "1px",
      iconPack: "magi-tech",
      activeIndicator: "diamond",
    },
  },
  {
    id: "tactile-synth",
    name: "Tactile Synth",
    author: "FormaDeck Master Suite",
    tagline: "Braun & Teenage Engineering matte off-white chassis, speaker dots, and signal orange.",
    categories: ["light", "art-style", "minimal", "retro"],
    tokens: {
      bg: "#eaeae6",
      surface: "#f5f5f2",
      accent: "#ff4d00",
      secondary: "#a8a8a0",
      text: "#1b1b1a",
      muted: "#5f5f59",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.5 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 14 },
    effects: { scanlines: false, glow: false, wallpaperTint: false, blur: false, intensity: 0.15 },
    skin: {
      label: "Hardware Deck",
      appearance: "light",
      clipStyle: "none",
      texture: "dots",
      shadowStyle: "hard-offset",
      easing: "snappy",
      hoverFx: "snap",
      borderWidth: "1.5px",
      radiusPanel: "12px",
      radiusButton: "8px",
      iconPack: "hardware-synth",
      activeIndicator: "dot",
    },
  },
  {
    id: "grand-concierge",
    name: "Grand Concierge",
    author: "FormaDeck Master Suite",
    tagline: "Wes Anderson symmetrical pastel rose, ivory stationery, mustard gold, and burgundy rules.",
    categories: ["light", "film-tv", "cozy", "art-style"],
    tokens: {
      bg: "#f2c6c2",
      surface: "#faf4ec",
      accent: "#6b2332",
      secondary: "#d9b45b",
      text: "#4c1b26",
      muted: "#7c4a52",
    },
    typography: { fontFamily: "SF Mono", fontSize: 13.5, lineHeight: 1.55 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 16 },
    effects: { scanlines: false, glow: false, wallpaperTint: true, blur: false, intensity: 0.2 },
    skin: {
      label: "Stationery",
      appearance: "light",
      clipStyle: "none",
      texture: "paper-grain",
      shadowStyle: "soft",
      easing: "linear",
      hoverFx: "lift",
      borderWidth: "1.5px",
      radiusPanel: "2px",
      radiusButton: "2px",
      iconPack: "botanical",
      activeIndicator: "diamond",
      fontUi: "'Trebuchet MS', Futura, system-ui, sans-serif",
    },
  },
  {
    id: "neo-brutalist-ink",
    name: "Neo-Brutalist Print",
    author: "FormaDeck Master Suite",
    tagline: "Thick ink borders, stark flat surfaces, electric cobalt, and hard offset print shadows.",
    categories: ["light", "art-style", "minimal"],
    tokens: {
      bg: "#f4f1ea",
      surface: "#ffffff",
      accent: "#2563eb",
      secondary: "#ff5c00",
      text: "#111111",
      muted: "#444444",
    },
    typography: { fontFamily: "JetBrains Mono", fontSize: 13.5, lineHeight: 1.45 },
    ergonomics: { density: "balanced", tabWidth: 2, terminalPadding: 12 },
    effects: { scanlines: false, glow: false, wallpaperTint: false, blur: false, intensity: 0.1 },
    skin: {
      label: "Neo-Brutal",
      appearance: "light",
      clipStyle: "none",
      texture: "dots",
      shadowStyle: "hard-offset",
      easing: "snappy",
      hoverFx: "snap",
      borderWidth: "2px",
      radiusPanel: "6px",
      radiusButton: "6px",
      iconPack: "comic-zine",
      activeIndicator: "bar",
    },
  },
  {
    id: "aurora-spatial",
    name: "Aurora Spatial",
    author: "FormaDeck Master Suite",
    tagline: "Luminous frosted spatial glass with aurora cyan, violet highlights, and soft lift.",
    categories: ["dark", "art-style", "companion"],
    tokens: {
      bg: "#090e1c",
      surface: "#121a30",
      accent: "#67e8f9",
      secondary: "#a78bfa",
      text: "#eef6ff",
      muted: "#9bb1d4",
    },
    typography: { fontFamily: "Fira Code", fontSize: 13.5, lineHeight: 1.55 },
    ergonomics: { density: "relaxed", tabWidth: 2, terminalPadding: 16 },
    effects: { scanlines: false, glow: true, wallpaperTint: true, blur: true, intensity: 0.45 },
    avatarId: "frost-orb",
    skin: {
      label: "Spatial Glass",
      appearance: "dark",
      clipStyle: "none",
      texture: "none",
      shadowStyle: "glow",
      easing: "smooth",
      hoverFx: "lift",
      borderWidth: "1px",
      radiusPanel: "18px",
      radiusButton: "999px",
      iconPack: "default",
      activeIndicator: "dot",
    },
  },
];

export const INITIAL_TOOLS: SyncedTool[] = [
  {
    id: "terminal.windows-terminal",
    name: "Windows Terminal",
    kind: "terminal",
    configPath: "%LOCALAPPDATA%/Packages/Microsoft.WindowsTerminal/settings.json",
    capabilities: "Live color scheme + font + padding",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "terminal.ghostty",
    name: "Ghostty",
    kind: "terminal",
    configPath: "~/.config/ghostty/config",
    capabilities: "Live terminal palette + font",
    detected: false,
    enabled: false,
    appliedPackId: null,
  },
  {
    id: "editor.vscode",
    name: "Visual Studio Code",
    kind: "editor",
    configPath: "%APPDATA%/Code/User/settings.json",
    capabilities: "Instant live colors + theme extension + layout",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "editor.antigravity",
    name: "Antigravity",
    kind: "editor",
    configPath: "%APPDATA%/Antigravity/User/settings.json",
    capabilities: "Instant live colors + theme extension + layout",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "editor.cursor",
    name: "Cursor",
    kind: "editor",
    configPath: "%APPDATA%/Cursor/User/settings.json",
    capabilities: "Instant live colors + theme extension + layout",
    detected: false,
    enabled: false,
    appliedPackId: null,
  },
  {
    id: "claude-code",
    name: "Claude Code",
    kind: "agent",
    configPath: "~/.claude/settings.json",
    capabilities: "TUI theme + themed statusline + live event hooks",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "codex-cli",
    name: "Codex CLI",
    kind: "agent",
    configPath: "~/.codex/config.toml",
    capabilities: "Live event hooks + Petdex sprite (TUI uses terminal colors)",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "gemini-cli",
    name: "Gemini CLI",
    kind: "agent",
    configPath: "~/.gemini/settings.json",
    capabilities: "Custom TUI theme + live event hooks",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "opencode",
    name: "OpenCode",
    kind: "agent",
    configPath: "~/.config/opencode/opencode.json",
    capabilities: "Custom TUI theme + event bridge plugin",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
  {
    id: "freebuff",
    name: "Freebuff",
    kind: "agent",
    configPath: "~/.uiflow/generated/freebuff-theme.json",
    capabilities: "Theme JSON export + desktop hooks",
    detected: true,
    enabled: true,
    appliedPackId: "cyberdeck-kuro",
  },
];

export const INITIAL_AVATARS: AvatarOption[] = [
  { id: "kuro-bot", name: "Kuro Bot", kind: "Sprite 8x9", accent: "#7c8cff", secondary: "#5eead4", style: "bot" },
  { id: "frost-orb", name: "Aether Orb", kind: "Vector Lottie", accent: "#7dd3fc", secondary: "#a78bfa", style: "orb" },
  { id: "matcha-fox", name: "Matcha Fox", kind: "Animated WebP", accent: "#4e7c59", secondary: "#c86d51", style: "fox" },
  { id: "sakura-crystal", name: "Prism", kind: "3D / Shader", accent: "#f48fb1", secondary: "#b39ddb", style: "crystal" },
];

export const INITIAL_BEHAVIORS: CompanionBehavior[] = [
  {
    id: "beh-tests-pass",
    enabled: true,
    source: "terminals",
    trigger: "Tests / build succeed",
    targetState: "success",
    bubbleText: "Build green! Ready to ship",
    chime: true,
    notifyDrawer: true,
  },
  {
    id: "beh-build-fail",
    enabled: true,
    source: "terminals",
    trigger: "Command exits non-zero",
    targetState: "error",
    bubbleText: "Build failed — check stderr",
    chime: true,
    notifyDrawer: true,
  },
  {
    id: "beh-claude-edit",
    enabled: true,
    source: "claude_code",
    trigger: "PreToolUse / editing file",
    targetState: "working",
    bubbleText: "Working · Editing auth.rs",
    chime: false,
    notifyDrawer: false,
  },
  {
    id: "beh-codex-ask",
    enabled: true,
    source: "codex",
    trigger: "Needs approval or answer",
    targetState: "waiting_approval",
    bubbleText: "Codex needs your input",
    chime: true,
    notifyDrawer: true,
  },
];

export const INITIAL_NOTIFICATIONS: CompanionNotification[] = [
  {
    id: "n-1",
    source: "Claude Code",
    message: "Tests passed (42/42)",
    tone: "ok",
    time: "Just now",
  },
  {
    id: "n-2",
    source: "Terminal",
    message: "cargo build finished in 4.1s",
    tone: "info",
    time: "2m ago",
  },
];

export const INITIAL_ESCALATIONS: Escalation[] = [
  {
    id: "esc-migration",
    agent: "Codex",
    question: "Run database migration script?",
    detail: "Will execute migrations/004_theme_prefs.sql on local dev DB.",
    createdAt: "Just now",
    source: "local",
  },
];

export function clonePack(pack: ThemePack): ThemePack {
  return {
    ...pack,
    categories: [...pack.categories],
    tokens: { ...pack.tokens },
    typography: { ...pack.typography },
    ergonomics: { ...pack.ergonomics },
    effects: { ...pack.effects },
    skin: pack.skin ? { ...pack.skin } : undefined,
  };
}

export function serializePack(pack: ThemePack, format: CodeFormat): string {
  if (format === "json") {
    return JSON.stringify(
      {
        schema_version: "1.0.0",
        id: pack.id,
        name: pack.name,
        tagline: pack.tagline,
        tokens: pack.tokens,
        typography: pack.typography,
        ergonomics: pack.ergonomics,
        effects: pack.effects,
      },
      null,
      2,
    );
  }
  return [
    `schema_version = "1.0.0"`,
    `id = "${pack.id}"`,
    `name = "${pack.name}"`,
    `tagline = "${pack.tagline}"`,
    ``,
    `[tokens]`,
    `bg = "${pack.tokens.bg}"`,
    `surface = "${pack.tokens.surface}"`,
    `accent = "${pack.tokens.accent}"`,
    `secondary = "${pack.tokens.secondary}"`,
    `text = "${pack.tokens.text}"`,
    `muted = "${pack.tokens.muted}"`,
    ``,
    `[typography]`,
    `font_family = "${pack.typography.fontFamily}"`,
    `font_size = ${pack.typography.fontSize}`,
    `line_height = ${pack.typography.lineHeight}`,
    ``,
    `[ergonomics]`,
    `density = "${pack.ergonomics.density}"`,
    `tab_width = ${pack.ergonomics.tabWidth}`,
    `terminal_padding = ${pack.ergonomics.terminalPadding}`,
    ``,
    `[effects]`,
    `scanlines = ${pack.effects.scanlines}`,
    `glow = ${pack.effects.glow}`,
    `wallpaper_tint = ${pack.effects.wallpaperTint}`,
    `blur = ${pack.effects.blur}`,
    `intensity = ${pack.effects.intensity}`,
  ].join("\n");
}

function asDensity(value: unknown, fallback: Density): Density {
  return value === "compact" || value === "balanced" || value === "relaxed" ? value : fallback;
}

function asColor(value: unknown, fallback: string): string {
  if (typeof value === "string" && /^#[0-9a-fA-F]{3,8}$/.test(value.trim())) {
    return value.trim();
  }
  return fallback;
}

export function parsePackCode(
  source: string,
  format: CodeFormat,
  base: ThemePack,
): { ok: true; pack: ThemePack } | { ok: false; error: string } {
  if (format === "json") {
    try {
      const parsed = JSON.parse(source) as Record<string, unknown>;
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        return { ok: false, error: "Manifest root must be a JSON object." };
      }
      const tokens = (parsed.tokens ?? {}) as Record<string, unknown>;
      const typo = (parsed.typography ?? {}) as Record<string, unknown>;
      const ergo = (parsed.ergonomics ?? {}) as Record<string, unknown>;
      const fx = (parsed.effects ?? {}) as Record<string, unknown>;
      return {
        ok: true,
        pack: {
          ...clonePack(base),
          id: typeof parsed.id === "string" && parsed.id.trim() ? parsed.id.trim() : base.id,
          name: typeof parsed.name === "string" && parsed.name.trim() ? parsed.name.trim() : base.name,
          tagline: typeof parsed.tagline === "string" ? parsed.tagline : base.tagline,
          tokens: {
            bg: asColor(tokens.bg, base.tokens.bg),
            surface: asColor(tokens.surface, base.tokens.surface),
            accent: asColor(tokens.accent, base.tokens.accent),
            secondary: asColor(tokens.secondary, base.tokens.secondary),
            text: asColor(tokens.text, base.tokens.text),
            muted: asColor(tokens.muted, base.tokens.muted),
          },
          typography: {
            fontFamily:
              typeof typo.fontFamily === "string" && typo.fontFamily.trim()
                ? typo.fontFamily.trim()
                : base.typography.fontFamily,
            fontSize:
              typeof typo.fontSize === "number" && typo.fontSize >= 9 && typo.fontSize <= 24
                ? typo.fontSize
                : base.typography.fontSize,
            lineHeight:
              typeof typo.lineHeight === "number" && typo.lineHeight >= 1 && typo.lineHeight <= 2.4
                ? typo.lineHeight
                : base.typography.lineHeight,
          },
          ergonomics: {
            density: asDensity(ergo.density, base.ergonomics.density),
            tabWidth:
              typeof ergo.tabWidth === "number" && ergo.tabWidth >= 1 && ergo.tabWidth <= 8
                ? Math.round(ergo.tabWidth)
                : base.ergonomics.tabWidth,
            terminalPadding:
              typeof ergo.terminalPadding === "number" &&
              ergo.terminalPadding >= 0 &&
              ergo.terminalPadding <= 40
                ? Math.round(ergo.terminalPadding)
                : base.ergonomics.terminalPadding,
          },
          effects: {
            scanlines: typeof fx.scanlines === "boolean" ? fx.scanlines : base.effects.scanlines,
            glow: typeof fx.glow === "boolean" ? fx.glow : base.effects.glow,
            wallpaperTint:
              typeof fx.wallpaperTint === "boolean" ? fx.wallpaperTint : base.effects.wallpaperTint,
            blur: typeof fx.blur === "boolean" ? fx.blur : base.effects.blur,
            intensity:
              typeof fx.intensity === "number" && fx.intensity >= 0 && fx.intensity <= 1
                ? Number(fx.intensity.toFixed(2))
                : base.effects.intensity,
          },
        },
      };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : "Invalid JSON syntax." };
    }
  }

  // Lightweight TOML section parser matching our serialized schema.
  const next = clonePack(base);
  let section = "";
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i]?.trim() ?? "";
    if (!raw || raw.startsWith("#")) continue;
    const secMatch = raw.match(/^\[([a-zA-Z0-9_]+)\]$/);
    if (secMatch) {
      section = secMatch[1] ?? "";
      continue;
    }
    const kv = raw.match(/^([a-zA-Z0-9_]+)\s*=\s*(.+)$/);
    if (!kv) {
      return { ok: false, error: `Line ${i + 1}: expected key = value or [section].` };
    }
    const key = kv[1] ?? "";
    const rawVal = (kv[2] ?? "").trim();
    const unquoted =
      rawVal.startsWith('"') && rawVal.endsWith('"') ? rawVal.slice(1, -1) : rawVal;
    if (section === "") {
      if (key === "id" && unquoted) next.id = unquoted;
      if (key === "name" && unquoted) next.name = unquoted;
      if (key === "tagline") next.tagline = unquoted;
    } else if (section === "tokens") {
      if (key === "bg") next.tokens.bg = asColor(unquoted, next.tokens.bg);
      if (key === "surface") next.tokens.surface = asColor(unquoted, next.tokens.surface);
      if (key === "accent") next.tokens.accent = asColor(unquoted, next.tokens.accent);
      if (key === "secondary") next.tokens.secondary = asColor(unquoted, next.tokens.secondary);
      if (key === "text") next.tokens.text = asColor(unquoted, next.tokens.text);
      if (key === "muted") next.tokens.muted = asColor(unquoted, next.tokens.muted);
    } else if (section === "typography") {
      if (key === "font_family" && unquoted) next.typography.fontFamily = unquoted;
      if (key === "font_size" && !Number.isNaN(Number(rawVal))) {
        next.typography.fontSize = Math.min(24, Math.max(9, Number(rawVal)));
      }
      if (key === "line_height" && !Number.isNaN(Number(rawVal))) {
        next.typography.lineHeight = Math.min(2.4, Math.max(1, Number(rawVal)));
      }
    } else if (section === "ergonomics") {
      if (key === "density") next.ergonomics.density = asDensity(unquoted, next.ergonomics.density);
      if (key === "tab_width" && !Number.isNaN(Number(rawVal))) {
        next.ergonomics.tabWidth = Math.min(8, Math.max(1, Math.round(Number(rawVal))));
      }
      if (key === "terminal_padding" && !Number.isNaN(Number(rawVal))) {
        next.ergonomics.terminalPadding = Math.min(40, Math.max(0, Math.round(Number(rawVal))));
      }
    } else if (section === "effects") {
      if (key === "scanlines") next.effects.scanlines = rawVal === "true";
      if (key === "glow") next.effects.glow = rawVal === "true";
      if (key === "wallpaper_tint") next.effects.wallpaperTint = rawVal === "true";
      if (key === "blur") next.effects.blur = rawVal === "true";
      if (key === "intensity" && !Number.isNaN(Number(rawVal))) {
        next.effects.intensity = Math.min(1, Math.max(0, Number(Number(rawVal).toFixed(2))));
      }
    }
  }
  return { ok: true, pack: next };
}

export function generateToolDiffs(
  pack: ThemePack,
  tools: SyncedTool[],
  currentPack: ThemePack | undefined,
): ToolDiff[] {
  const prev = currentPack ?? INITIAL_PACKS[0]!;
  return tools
    .filter((tool) => tool.enabled)
    .map((tool) => {
      if (tool.id === "codex-cli") {
        return {
          toolId: tool.id,
          toolName: tool.name,
          path: tool.configPath,
          before: [
            `# Managed by FormaDeck`,
            `[tui]`,
            `theme = "formadeck-${prev.id}"`,
            `font = "${prev.typography.fontFamily}"`,
            `density = "${prev.ergonomics.density}"`,
          ],
          after: [
            `# Managed by FormaDeck`,
            `[tui]`,
            `theme = "formadeck-${pack.id}"`,
            `font = "${pack.typography.fontFamily}"`,
            `density = "${pack.ergonomics.density}"`,
          ],
        };
      }
      if (tool.id === "ghostty") {
        return {
          toolId: tool.id,
          toolName: tool.name,
          path: tool.configPath,
          before: [
            `# formadeck:begin`,
            `background = ${prev.tokens.bg}`,
            `foreground = ${prev.tokens.text}`,
            `font-family = ${prev.typography.fontFamily}`,
            `font-size = ${prev.typography.fontSize}`,
            `window-padding-x = ${prev.ergonomics.terminalPadding}`,
            `# formadeck:end`,
          ],
          after: [
            `# formadeck:begin`,
            `background = ${pack.tokens.bg}`,
            `foreground = ${pack.tokens.text}`,
            `font-family = ${pack.typography.fontFamily}`,
            `font-size = ${pack.typography.fontSize}`,
            `window-padding-x = ${pack.ergonomics.terminalPadding}`,
            `# formadeck:end`,
          ],
        };
      }
      return {
        toolId: tool.id,
        toolName: tool.name,
        path: tool.configPath,
        before: [
          `{`,
          `  "formadeck.theme": "${prev.id}",`,
          `  "editor.fontFamily": "${prev.typography.fontFamily}",`,
          `  "editor.fontSize": ${prev.typography.fontSize},`,
          `  "editor.tabSize": ${prev.ergonomics.tabWidth},`,
          `  "workbench.colorCustomizations": {`,
          `    "editor.background": "${prev.tokens.bg}",`,
          `    "sideBar.background": "${prev.tokens.surface}",`,
          `    "focusBorder": "${prev.tokens.accent}"`,
          `  }`,
          `}`,
        ],
        after: [
          `{`,
          `  "formadeck.theme": "${pack.id}",`,
          `  "editor.fontFamily": "${pack.typography.fontFamily}",`,
          `  "editor.fontSize": ${pack.typography.fontSize},`,
          `  "editor.tabSize": ${pack.ergonomics.tabWidth},`,
          `  "workbench.colorCustomizations": {`,
          `    "editor.background": "${pack.tokens.bg}",`,
          `    "sideBar.background": "${pack.tokens.surface}",`,
          `    "focusBorder": "${pack.tokens.accent}"`,
          `  }`,
          `}`,
        ],
      };
    });
}

function readStored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  if (typeof window === "undefined") return fallback;
  try {
    const val = window.localStorage.getItem(key);
    if (val && (allowed as readonly string[]).includes(val)) return val as T;
  } catch {
    // ignore storage errors
  }
  return fallback;
}

export function createInitialState(): StudioState {
  const initialPack = INITIAL_PACKS[0]!;
  return {
    view: "marketplace",
    aesthetic: readStored<AestheticId>(
      "formadeck.aesthetic",
      ["obsidian", "paper", "glass"],
      "obsidian",
    ),
    linkStudioSkin: true,
    previewSkinPackId: null,
    navLayout: readStored<NavLayout>(
      "formadeck.navLayout",
      ["sidebar", "topbar", "rail"],
      "rail",
    ),
    settingsOpen: false,
    diffOpen: false,
    diffPackId: null,
    packs: INITIAL_PACKS.map(clonePack),
    selectedPackId: initialPack.id,
    activePackId: initialPack.id,
    draftPack: clonePack(initialPack),
    editorMode: "code",
    codeFormat: "json",
    tools: INITIAL_TOOLS.map((t) => ({ ...t })),
    extendedTools: [
      { id: "ext.docker", name: "Docker", kind: "container", installed: true, running: false, detail: "Installed · idle" },
      { id: "ext.git", name: "Git", kind: "vcs", installed: true, running: true, detail: "Active repository" },
      { id: "ext.gh", name: "GitHub CLI", kind: "vcs", installed: true, running: false, detail: "Installed (gh)" },
    ],
    electronApps: [],
    liveRunningApps: [],
    nativeHydrated: false,
    history: [],
    avatars: INITIAL_AVATARS.map((a) => ({ ...a })),
    companion: {
      characterEnabled: false,
      edgeDrawerEnabled: true,
      avatarId: "kuro-bot",
      state: "working",
      statusText: "Working · Editing auth.rs",
      corner: "bottom-right",
      size: 64,
      opacity: 96,
      clickThrough: false,
      sources: {
        terminals: true,
        ides: true,
        claude_code: true,
        codex: true,
        gemini: true,
        opencode: true,
      },
      behaviors: INITIAL_BEHAVIORS.map((b) => ({ ...b })),
      ...(() => {
        const defaults = {
          edgeStyle: "minimal" as "minimal" | "glass" | "strip",
          edgeWidth: 360,
          edgeExpandMode: "hover" as "hover" | "click",
          edgeModules: {
            approvals: true,
            antigravity: true,
            terminals: true,
            agents: true,
            docker: true,
            git: true,
            commandBar: true,
            notifications: true,
          },
        };
        try {
          const raw = window.localStorage.getItem("formadeck.edgePrefs");
          if (!raw) return defaults;
          const parsed = JSON.parse(raw) as Partial<typeof defaults>;
          return {
            edgeStyle:
              parsed.edgeStyle === "minimal" ||
              parsed.edgeStyle === "glass" ||
              parsed.edgeStyle === "strip"
                ? parsed.edgeStyle
                : defaults.edgeStyle,
            edgeWidth:
              typeof parsed.edgeWidth === "number"
                ? Math.max(280, Math.min(520, parsed.edgeWidth))
                : defaults.edgeWidth,
            edgeExpandMode:
              parsed.edgeExpandMode === "click" || parsed.edgeExpandMode === "hover"
                ? parsed.edgeExpandMode
                : defaults.edgeExpandMode,
            edgeModules: { ...defaults.edgeModules, ...(parsed.edgeModules ?? {}) },
          };
        } catch {
          return defaults;
        }
      })(),
    },
    notifications: INITIAL_NOTIFICATIONS.map((n) => ({ ...n })),
    escalations: INITIAL_ESCALATIONS.map((e) => ({ ...e })),
    drawerPinned: false,
    search: "",
    category: "all",
    daemon: offlineSnapshot("uiflowd not attached — local preview active"),
    toasts: [],
  };
}
