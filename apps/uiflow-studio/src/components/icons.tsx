import { createContext, useContext, type ReactNode } from "react";
import type { IconPackId } from "../lib/types";

export const IconPackContext = createContext<IconPackId>("default");

export function IconPackProvider({
  value,
  children,
}: {
  value: IconPackId;
  children: ReactNode;
}) {
  return <IconPackContext.Provider value={value}>{children}</IconPackContext.Provider>;
}

const PATHS: Record<string, ReactNode> = {
  play: <path d="M7 5.5v13l11-6.5z" />,
  sparkles: (
    <>
      <path d="M12 3l1.6 4.4L18 9l-4.4 1.6L12 15l-1.6-4.4L6 9l4.4-1.6z" />
      <path d="M18.5 15l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z" />
    </>
  ),
  ghosts: (
    <>
      <path d="M5 19V9a7 7 0 0114 0v10l-2.3-1.6L14.4 19l-2.4-1.6L9.6 19 7.3 17.4z" />
      <path d="M9.5 10.5h.01M14.5 10.5h.01" />
    </>
  ),
  sliders: (
    <>
      <path d="M5 7h9M18 7h1M5 12h2M11 12h8M5 17h11M20 17h-1" />
      <circle cx="16" cy="7" r="2" />
      <circle cx="9" cy="12" r="2" />
      <circle cx="18" cy="17" r="2" />
    </>
  ),
  network: (
    <>
      <circle cx="12" cy="5" r="2.2" />
      <circle cx="5" cy="18" r="2.2" />
      <circle cx="12" cy="18" r="2.2" />
      <circle cx="19" cy="18" r="2.2" />
      <path d="M12 7.2V12M12 12l-6 4M12 12l6 4M12 12v3.8" />
    </>
  ),
  shield: (
    <>
      <path d="M12 3l7 3v5.5c0 4.2-2.8 7.6-7 9.5-4.2-1.9-7-5.3-7-9.5V6z" />
      <path d="M9.2 12.2l2 2 3.6-3.9" />
    </>
  ),
  terminal: (
    <>
      <path d="M5 7l5 5-5 5" />
      <path d="M12 17h7" />
    </>
  ),
  chat: (
    <>
      <path d="M5 6.5A2.5 2.5 0 017.5 4h9A2.5 2.5 0 0119 6.5v6A2.5 2.5 0 0116.5 15H11l-4.5 3.5V15A2.5 2.5 0 015 12.5z" />
      <path d="M9 9h6M9 11.5h4" />
    </>
  ),
  cube: (
    <>
      <path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z" />
      <path d="M4 7.5l8 4.5 8-4.5M12 12v9" />
    </>
  ),
  check: <path d="M5 12.5l4.2 4.2L19 7" />,
  x: <path d="M6 6l12 12M18 6L6 18" />,
  pause: <path d="M8 5v14M16 5v14" />,
  power: (
    <>
      <path d="M12 3v9" />
      <path d="M6.3 6.8a8 8 0 1011.4 0" />
    </>
  ),
  undo: (
    <>
      <path d="M8 7L4 11l4 4" />
      <path d="M4 11h9a6 6 0 010 12h-2" />
    </>
  ),
  branch: (
    <>
      <circle cx="6" cy="5" r="2" />
      <circle cx="6" cy="19" r="2" />
      <circle cx="18" cy="8" r="2" />
      <path d="M6 7v10M6 12c0-2.5 2-4 5-4h5" />
    </>
  ),
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="9.5" rx="2" />
      <path d="M8 10.5V8a4 4 0 018 0v2.5" />
    </>
  ),
  refresh: (
    <>
      <path d="M19.5 12a7.5 7.5 0 01-12.8 5.3M4.5 12a7.5 7.5 0 0112.8-5.3" />
      <path d="M17.3 3.2v3.5h-3.5M6.7 20.8v-3.5h3.5" />
    </>
  ),
  upload: (
    <>
      <path d="M12 16V4" />
      <path d="M7.5 8.5L12 4l4.5 4.5" />
      <path d="M4.5 15.5v3A1.5 1.5 0 006 20h12a1.5 1.5 0 001.5-1.5v-3" />
    </>
  ),
  search: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M15.5 15.5L20 20" />
    </>
  ),
  chevronDown: <path d="M6 9l6 6 6-6" />,
  chevronRight: <path d="M9 6l6 6-6 6" />,
  chevronLeft: <path d="M15 6l-6 6 6 6" />,
  code: (
    <>
      <path d="M16 18l6-6-6-6" />
      <path d="M8 6l-6 6 6 6" />
    </>
  ),
  folder: <path d="M4 7.5A1.5 1.5 0 015.5 6h3.7l2 2h7.3A1.5 1.5 0 0120 9.5v8a1.5 1.5 0 01-1.5 1.5h-13A1.5 1.5 0 014 17.5z" />,
  file: (
    <>
      <path d="M7 3.5h6.5L18 8v12.5H7z" />
      <path d="M13.5 3.5V8H18" />
    </>
  ),
  alert: (
    <>
      <path d="M12 4l9 15.5H3z" />
      <path d="M12 10v4.2M12 17h.01" />
    </>
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  eye: (
    <>
      <path d="M3 12s3.3-6 9-6 9 6 9 6-3.3 6-9 6-9-6-9-6z" />
      <circle cx="12" cy="12" r="2.5" />
    </>
  ),
  eyeOff: (
    <>
      <path d="M4 4l16 16" />
      <path d="M9.5 6.4A9.7 9.7 0 0112 6c5.7 0 9 6 9 6a15.6 15.6 0 01-2.5 3.3M14.3 14.3A3 3 0 019.7 9.7M6.6 8.1A15.4 15.4 0 003 12s3.3 6 9 6c1 0 2-.2 2.9-.5" />
    </>
  ),
  zap: <path d="M13 3L5 13.5h5.5L10.5 21 19 10.5h-5.5z" />,
  panels: (
    <>
      <rect x="4" y="4.5" width="16" height="15" rx="2" />
      <path d="M9 4.5v15M15.5 10V19.5" />
    </>
  ),
  activity: <path d="M3.5 12h4l2.3-6 4.2 12 2.2-6h4.3" />,
  move: (
    <>
      <path d="M12 3v18M3 12h18" />
      <path d="M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3" />
    </>
  ),
  monitor: (
    <>
      <rect x="3.5" y="4.5" width="17" height="11.5" rx="2" />
      <path d="M9 20h6M12 16v4" />
    </>
  ),
  user: (
    <>
      <circle cx="12" cy="8" r="3.4" />
      <path d="M5.5 20a6.5 6.5 0 0113 0" />
    </>
  ),
  bot: (
    <>
      <rect x="4.5" y="8" width="15" height="10.5" rx="3" />
      <path d="M12 8V4.5M9 13h.01M15 13h.01M9.5 16h5" />
    </>
  ),
  cpu: (
    <>
      <rect x="7" y="7" width="10" height="10" rx="2" />
      <path d="M10 3.5V7M14 3.5V7M10 17v3.5M14 17v3.5M3.5 10H7M3.5 14H7M17 10h3.5M17 14h3.5" />
    </>
  ),
  arrowRight: <path d="M4 12h15M13 6l6 6-6 6" />,
  externalLink: (
    <>
      <path d="M14 5h5v5" />
      <path d="M10 14L19 5" />
      <path d="M19 13v5a1.5 1.5 0 01-1.5 1.5h-11A1.5 1.5 0 015 18V6.5A1.5 1.5 0 016.5 5H11" />
    </>
  ),
  plus: <path d="M12 5v14M5 12h14" />,
  grip: (
    <>
      <path d="M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01" />
    </>
  ),
  info: (
    <>
      <circle cx="10.5" cy="10.5" r="6.5" />
      <path d="M10.5 9.5v4M10.5 7.4h.01M15.5 15.5L20 20" />
    </>
  ),
  layers: (
    <>
      <path d="M12 4l8 4-8 4-8-4z" />
      <path d="M4 12l8 4 8-4M4 16l8 4 8-4" />
    </>
  ),
  inbox: (
    <>
      <path d="M4 13l2.5-8h11L20 13v5.5H4z" />
      <path d="M4 13h4.5l1 2.5h5l1-2.5H20" />
    </>
  ),
  store: (
    <>
      <path d="M4 9l1.5-5h13L20 9" />
      <path d="M4 9a2.5 2.5 0 005 0 2.5 2.5 0 005 0 2.5 2.5 0 005 0" />
      <path d="M5.5 11.5V20h13v-8.5" />
    </>
  ),
  settings: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 11-2.83 2.83l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 11-4 0v-.09a1.65 1.65 0 00-1-1.51 1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 11-2.83-2.83l.06-.06a1.65 1.65 0 00.33-1.82 1.65 1.65 0 00-1.51-1H3a2 2 0 110-4h.09a1.65 1.65 0 001.51-1 1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 112.83-2.83l.06.06a1.65 1.65 0 001.82.33H9a1.65 1.65 0 001-1.51V3a2 2 0 114 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 112.83 2.83l-.06.06a1.65 1.65 0 00-.33 1.82V9c.26.6.77 1 1.51 1H21a2 2 0 110 4h-.09a1.65 1.65 0 00-1.51 1z" />
    </>
  ),
  palette: (
    <>
      <path d="M12 3a9 9 0 000 18h1.5a2.5 2.5 0 000-5H12a2 2 0 01-2-2v-.5" />
      <circle cx="8" cy="10" r="1" />
      <circle cx="11" cy="7" r="1" />
      <circle cx="15" cy="8" r="1" />
      <circle cx="17" cy="12" r="1" />
    </>
  ),
  bell: (
    <>
      <path d="M6 9a6 6 0 1112 0c0 5 2 6.5 2 6.5H4S6 14 6 9z" />
      <path d="M10 19a2 2 0 004 0" />
    </>
  ),
  trash: (
    <>
      <path d="M4 7h16" />
      <path d="M9 7V4h6v3" />
      <path d="M6 7l1 13h10l1-13" />
    </>
  ),
  pin: (
    <>
      <path d="M12 17v5" />
      <path d="M9 3h6l-1 6 3 3H7l3-3-1-6z" />
    </>
  ),
  layoutSidebar: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M9 4v16" />
    </>
  ),
  layoutTop: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M3 9h18" />
    </>
  ),
  layoutRail: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M7 4v16" />
    </>
  ),
};

export type IconName = keyof typeof PATHS;

const ICON_PACKS: Record<IconPackId, Partial<Record<IconName, ReactNode>>> = {
  default: {},
  "pixel-8bit": {
    sparkles: (
      <>
        <rect x="6" y="4" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="14" y="4" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="4" y="7" width="16" height="5" fill="currentColor" stroke="none" />
        <rect x="6" y="12" width="12" height="3" fill="currentColor" stroke="none" />
        <rect x="8" y="15" width="8" height="3" fill="currentColor" stroke="none" />
        <rect x="10" y="18" width="4" height="3" fill="currentColor" stroke="none" />
      </>
    ),
    check: (
      <>
        <rect x="10" y="2" width="4" height="20" fill="currentColor" stroke="none" />
        <rect x="2" y="10" width="20" height="4" fill="currentColor" stroke="none" />
        <rect x="7" y="7" width="10" height="10" fill="currentColor" stroke="none" />
      </>
    ),
    store: (
      <>
        <path d="M3 4h18v5H3zM5 9v11h14V9M10 14h4v6h-4z" />
      </>
    ),
    sliders: (
      <>
        <path d="M4 6h16M4 12h16M4 18h16" />
        <rect x="7" y="4" width="4" height="4" fill="currentColor" stroke="none" />
        <rect x="14" y="10" width="4" height="4" fill="currentColor" stroke="none" />
        <rect x="9" y="16" width="4" height="4" fill="currentColor" stroke="none" />
      </>
    ),
    terminal: (
      <>
        <path d="M4 6h3v3h3v3h3v3h-3v3H7v-3H4zM13 17h7" />
      </>
    ),
    settings: (
      <>
        <rect x="8" y="8" width="8" height="8" />
        <rect x="10" y="3" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="10" y="18" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="3" y="10" width="3" height="4" fill="currentColor" stroke="none" />
        <rect x="18" y="10" width="3" height="4" fill="currentColor" stroke="none" />
      </>
    ),
    ghosts: (
      <>
        <rect x="6" y="4" width="12" height="14" />
        <rect x="8" y="9" width="2" height="3" fill="currentColor" stroke="none" />
        <rect x="14" y="9" width="2" height="3" fill="currentColor" stroke="none" />
      </>
    ),
    alert: (
      <>
        <rect x="10" y="4" width="4" height="10" fill="currentColor" stroke="none" />
        <rect x="10" y="16" width="4" height="4" fill="currentColor" stroke="none" />
      </>
    ),
  },
  "cyber-hud": {
    store: <path d="M4 6l4-2h8l4 2v12l-4 2H8l-4-2zM4 10h16M9 14h6" />,
    sliders: <path d="M3 7h6l2-2h10M3 12h10l2 2h6M3 17h8l2-2h8" />,
    sparkles: <path d="M12 2l3 7 7 3-7 3-3 7-3-7-7-3 7-3z" />,
    terminal: <path d="M3 5l5 7-5 7M10 19h11" />,
    settings: <path d="M12 2l8 5v10l-8 5-8-5V7zM12 8a4 4 0 100 8 4 4 0 000-8z" />,
    alert: <path d="M12 3l10 17H2zM12 9v5M12 17h.01" />,
    check: <path d="M3 12l5 5 13-11" />,
  },
  "magi-tech": {
    store: <path d="M3 4h18v16H3zM3 9h18M9 9v11M15 9v11" />,
    sliders: <path d="M3 6h18M3 12h18M3 18h18M8 3v6M16 9v6M11 15v6" />,
    sparkles: (
      <>
        <circle cx="12" cy="12" r="8" />
        <path d="M12 2v4M12 18v4M2 12h4M18 12h4M9 12h6M12 9v6" />
      </>
    ),
    terminal: <path d="M3 4h18v16H3zM6 9l3 3-3 3M11 15h7" />,
    settings: <path d="M12 3l9 5.2v7.6L12 21l-9-5.2V8.2zM12 8.5v7M8.5 12h7" />,
    alert: <path d="M12 2l10 19H2zM12 9v5M12 17h.01M7 18h10" />,
    check: <path d="M4 12h4l3 4 5-9h4" />,
  },
  "comic-zine": {
    sparkles: <path d="M12 2l2.6 5.8L21 8.4l-4.5 4.4 1.2 6.4L12 16l-5.7 3.2 1.2-6.4L3 8.4l6.4-.6z" />,
    store: <path d="M3 9l2-5h14l2 5v2H3zM5 11v9h14v-9M9 15h6" />,
    alert: <path d="M12 2l3 6 6 2-4 5 1 6-6-3-6 3 1-6-4-5 6-2zM12 8v5M12 16h.01" />,
    check: <path d="M4 13l5 5L20 6" />,
    play: <path d="M6 4l14 8-14 8z" />,
  },
  botanical: {
    sparkles: <path d="M12 3c5 1 8 5 8 10-4 2-9 2-12-1-2-3-1-7 4-9zM12 13v8M9 18c2-1 4-1 6 0" />,
    store: <path d="M5 10c0-4 3-6 7-6s7 2 7 6v9H5zM9 19v-5a3 3 0 016 0v5" />,
    check: <path d="M5 12.5c2.2 1.5 3.6 3.5 4.4 4.5C12.5 12.5 15.5 9.2 19 7" />,
    settings: (
      <>
        <circle cx="12" cy="12" r="3.5" />
        <path d="M12 4v2.5M12 17.5V20M4 12h2.5M17.5 12H20M6.3 6.3l1.8 1.8M15.9 15.9l1.8 1.8M17.7 6.3l-1.8 1.8M8.1 15.9l-1.8 1.8" />
      </>
    ),
  },
  "hardware-synth": {
    store: <path d="M3 5h18v14H3zM7 9h4v4H7zM15 9h2M15 13h2" />,
    sliders: (
      <>
        <path d="M6 5v14M12 5v14M18 5v14" />
        <rect x="4" y="8" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="10" y="13" width="4" height="3" fill="currentColor" stroke="none" />
        <rect x="16" y="7" width="4" height="3" fill="currentColor" stroke="none" />
      </>
    ),
    sparkles: (
      <>
        <circle cx="12" cy="12" r="7" />
        <circle cx="12" cy="12" r="2.2" fill="currentColor" stroke="none" />
        <path d="M12 5v3" />
      </>
    ),
    settings: (
      <>
        <rect x="4" y="4" width="16" height="16" rx="2" />
        <circle cx="12" cy="12" r="3.5" />
        <path d="M12 8.5V6.5" />
      </>
    ),
    play: <path d="M7 6v12l10-6z" />,
  },
};

export function Icon({
  name,
  className = "h-4 w-4",
  strokeWidth = 1.6,
}: {
  name: IconName;
  className?: string;
  strokeWidth?: number;
}) {
  const iconPack = useContext(IconPackContext);
  const override = ICON_PACKS[iconPack]?.[name];
  const isPixel = iconPack === "pixel-8bit";
  const isComic = iconPack === "comic-zine";
  const effectiveStroke = isComic ? Math.max(strokeWidth, 2.2) : strokeWidth;

  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={effectiveStroke}
      strokeLinecap={isPixel ? "square" : "round"}
      strokeLinejoin={isPixel ? "miter" : "round"}
      shapeRendering={isPixel ? "crispEdges" : undefined}
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      {override ?? PATHS[name]}
    </svg>
  );
}
