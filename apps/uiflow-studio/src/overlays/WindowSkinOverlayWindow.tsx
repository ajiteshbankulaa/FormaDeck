import { useEffect, useState } from "react";
import { getWindowSkinState, type WindowSkinState } from "../lib/daemon";

const DEFAULT_SKIN: WindowSkinState = {
  enabled: false,
  borderEnabled: true,
  tintOpacity: 0.0,
  scanlines: false,
  accent: "#7c8cff",
  bg: "#0b0d11",
  surface: "#141824",
  packName: "Cyberdeck Kuro",
  targetApps: ["Freebuff", "DeepAI Code", "Docker Desktop", "Codex", "Antigravity", "OpenCode"],
  activeApp: null,
};

function hexToRgba(hex: string, alpha: number): string {
  const clean = hex.trim().replace(/^#/, "");
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean.slice(0, 6);
  if (full.length !== 6) return `rgba(124, 140, 255, ${alpha})`;
  const r = parseInt(full.slice(0, 2), 16);
  const g = parseInt(full.slice(2, 4), 16);
  const b = parseInt(full.slice(4, 6), 16);
  if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b)) {
    return `rgba(124, 140, 255, ${alpha})`;
  }
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export function WindowSkinOverlayWindow() {
  const [skin, setSkin] = useState<WindowSkinState>(DEFAULT_SKIN);

  useEffect(() => {
    document.documentElement.classList.add("overlay-transparent");
    return () => {
      document.documentElement.classList.remove("overlay-transparent");
    };
  }, []);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlisten = await listen<WindowSkinState>("formadeck:window-skin-state", (ev) => {
          if (active && ev.payload) setSkin(ev.payload);
        });
        const initial = await getWindowSkinState();
        if (active && initial) setSkin(initial);
      } catch {
        // browser preview fallback
      }
    })();

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const tintAlpha = Math.max(0, Math.min(0.35, skin.tintOpacity));
  const accentWash = hexToRgba(skin.accent, tintAlpha * 0.9);
  const surfaceWash = hexToRgba(skin.surface, tintAlpha * 0.55);

  return (
    <div
      data-testid="window-skin-overlay"
      className="pointer-events-none fixed inset-0 select-none overflow-hidden rounded-[8px]"
      style={{
        background:
          tintAlpha > 0
            ? `linear-gradient(145deg, ${accentWash}, ${surfaceWash})`
            : undefined,
        boxShadow: skin.borderEnabled
          ? `inset 0 0 0 1.5px ${hexToRgba(skin.accent, 0.85)}`
          : undefined,
      }}
    >
      {/* Top 2px hairline accent bar */}
      {skin.borderEnabled ? (
        <div
          className="absolute inset-x-0 top-0 h-[2px]"
          style={{
            background: `linear-gradient(90deg, transparent, ${skin.accent}, transparent)`,
          }}
        />
      ) : null}

      {/* Optional subtle CRT scanline texture */}
      {skin.scanlines ? (
        <div
          className="absolute inset-0 opacity-[0.06]"
          style={{
            backgroundImage:
              "repeating-linear-gradient(0deg, rgba(255,255,255,0.6) 0px, rgba(255,255,255,0.6) 1px, transparent 1px, transparent 3px)",
          }}
        />
      ) : null}
    </div>
  );
}
