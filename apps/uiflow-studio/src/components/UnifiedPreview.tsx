import { cn } from "../lib/format";
import type { ThemePack } from "../lib/types";

export function UnifiedPreview({
  pack,
  compact = false,
  className,
  agentLabel = "Codex · Ready",
}: {
  pack: ThemePack;
  compact?: boolean;
  className?: string;
  agentLabel?: string;
}) {
  const pad =
    pack.ergonomics.density === "compact"
      ? compact
        ? "p-2"
        : "p-3"
      : pack.ergonomics.density === "relaxed"
        ? compact
          ? "p-3.5"
          : "p-5"
        : compact
          ? "p-2.5"
          : "p-4";

  const fontSize = compact ? Math.max(9.5, pack.typography.fontSize - 3.5) : pack.typography.fontSize;
  const glowStyle = pack.effects.glow
    ? {
        boxShadow: `0 0 ${Math.round(pack.effects.intensity * 48)}px -10px ${pack.tokens.accent}66`,
      }
    : undefined;

  return (
    <div
      className={cn("relative overflow-hidden rounded-xl border border-black/15", className)}
      style={{
        background: pack.effects.wallpaperTint
          ? `radial-gradient(120% 90% at 85% 0%, ${pack.tokens.accent}24, transparent 58%), ${pack.tokens.bg}`
          : pack.tokens.bg,
        color: pack.tokens.text,
        fontFamily: `"${pack.typography.fontFamily}", ui-monospace, monospace`,
        ...glowStyle,
      }}
      data-testid={compact ? "unified-preview-compact" : "unified-preview"}
    >
      {/* Window chrome */}
      <div
        className="flex items-center justify-between gap-2 border-b px-3 py-1.5"
        style={{
          background: pack.tokens.surface,
          borderColor: `${pack.tokens.muted}26`,
        }}
      >
        <div className="flex items-center gap-1.5">
          <span className="h-2 w-2 rounded-full" style={{ background: "#ff5f57" }} />
          <span className="h-2 w-2 rounded-full" style={{ background: "#febc2e" }} />
          <span className="h-2 w-2 rounded-full" style={{ background: "#28c840" }} />
          <span
            className="ml-2 text-[10px] font-medium opacity-75"
            style={{ color: pack.tokens.muted }}
          >
            {compact ? pack.name : `theme.config.ts — ${pack.name}`}
          </span>
        </div>
        <span
          className="rounded px-1.5 py-0.5 text-[9px] font-medium"
          style={{
            background: `${pack.tokens.accent}22`,
            color: pack.tokens.accent,
          }}
        >
          {pack.ergonomics.density}
        </span>
      </div>

      {/* Code editor pane */}
      <div
        className={cn("space-y-0.5", pad)}
        style={{ fontSize: `${fontSize}px`, lineHeight: pack.typography.lineHeight }}
      >
        <div className="flex gap-3">
          <span className="w-3 select-none text-right opacity-35">1</span>
          <span>
            <span style={{ color: pack.tokens.secondary }}>export const</span>{" "}
            <span>theme</span> = {"{"}
          </span>
        </div>
        <div className="flex gap-3">
          <span className="w-3 select-none text-right opacity-35">2</span>
          <span className="pl-3">
            <span style={{ color: pack.tokens.muted }}>id:</span>{" "}
            <span style={{ color: pack.tokens.accent }}>"{pack.id}"</span>,
          </span>
        </div>
        <div className="flex gap-3">
          <span className="w-3 select-none text-right opacity-35">3</span>
          <span className="pl-3">
            <span style={{ color: pack.tokens.muted }}>font:</span>{" "}
            <span style={{ color: pack.tokens.secondary }}>"{pack.typography.fontFamily}"</span>,
          </span>
        </div>
        {!compact ? (
          <div className="flex gap-3">
            <span className="w-3 select-none text-right opacity-35">4</span>
            <span className="pl-3">
              <span style={{ color: pack.tokens.muted }}>tabWidth:</span>{" "}
              <span style={{ color: pack.tokens.accent }}>{pack.ergonomics.tabWidth}</span>,
            </span>
          </div>
        ) : null}
        <div className="flex gap-3">
          <span className="w-3 select-none text-right opacity-35">{compact ? 4 : 5}</span>
          <span>{"}"};</span>
        </div>
      </div>

      {/* Integrated terminal pane */}
      <div
        className={cn("border-t", compact ? "px-2.5 py-1.5" : "px-4 py-2.5")}
        style={{
          background: `${pack.tokens.surface}dd`,
          borderColor: `${pack.tokens.muted}24`,
          fontSize: `${Math.max(9, fontSize - 1)}px`,
          paddingLeft: compact ? undefined : `${pack.ergonomics.terminalPadding}px`,
        }}
      >
        <div className="flex items-center gap-2 truncate">
          <span style={{ color: pack.tokens.accent }}>$</span>
          <span className="opacity-90">uiflow apply {pack.id}</span>
        </div>
        {!compact ? (
          <div className="mt-1 flex items-center gap-2 opacity-80" style={{ color: pack.tokens.secondary }}>
            <span>✓</span>
            <span>Synced terminals, editors, and coding agents</span>
          </div>
        ) : null}
      </div>

      {/* Agent status strip */}
      <div
        className="flex items-center justify-between gap-2 border-t px-3 py-1 text-[9.5px]"
        style={{
          background: pack.tokens.bg,
          borderColor: `${pack.tokens.muted}20`,
          color: pack.tokens.muted,
        }}
      >
        <span className="flex items-center gap-1.5 truncate">
          <span
            className="h-1.5 w-1.5 rounded-full"
            style={{ background: pack.tokens.secondary }}
          />
          <span>{agentLabel}</span>
        </span>
        <span className="shrink-0 opacity-70">{pack.typography.fontSize}px · UTF-8</span>
      </div>

      {/* Optional subtle scanline texture */}
      {pack.effects.scanlines ? (
        <div
          className="pointer-events-none absolute inset-0"
          style={{
            opacity: Math.max(0.08, pack.effects.intensity * 0.35),
            backgroundImage:
              "repeating-linear-gradient(0deg, rgba(0,0,0,0.45) 0px, rgba(0,0,0,0.45) 1px, transparent 1px, transparent 3px)",
          }}
        />
      ) : null}
    </div>
  );
}
