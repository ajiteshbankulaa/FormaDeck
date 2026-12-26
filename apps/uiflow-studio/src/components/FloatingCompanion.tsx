import { cn } from "../lib/format";
import type { AvatarOption, AvatarState } from "../lib/types";
import { useStudio } from "../state/StudioContext";
import { Companion } from "./Companion";

const STATE_DOT: Record<AvatarState, string> = {
  idle: "#7c8cff",
  thinking: "#67b7ff",
  working: "#5eead4",
  success: "#4ade80",
  warning: "#f5b955",
  error: "#ff6b6b",
  waiting_approval: "#f5b955",
  sleeping: "#7b8494",
};

export function AvatarGlyph({
  avatar,
  state,
  size = 56,
}: {
  avatar: AvatarOption | undefined;
  state: AvatarState;
  size?: number;
}) {
  if (avatar?.previewDataUrl) {
    return (
      <img
        src={avatar.previewDataUrl}
        alt={avatar.name}
        style={{ width: size, height: size }}
        className="rounded-xl object-contain"
      />
    );
  }
  if (!avatar || avatar.style === "bot") {
    return <Companion state={state} size={size} />;
  }
  if (avatar.style === "orb") {
    return (
      <div
        className="anim-float relative flex items-center justify-center rounded-full"
        style={{
          width: size,
          height: size,
          background: `radial-gradient(circle at 35% 30%, #ffffffcc, ${avatar.accent} 42%, ${avatar.secondary} 100%)`,
          boxShadow: `0 0 ${Math.round(size * 0.45)}px -4px ${avatar.accent}aa`,
        }}
      >
        <div
          className="rounded-full bg-white/30 blur-[2px]"
          style={{ width: size * 0.36, height: size * 0.36 }}
        />
      </div>
    );
  }
  if (avatar.style === "crystal") {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 80 80"
        className="anim-float"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={`prism-${avatar.id}`} x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor={avatar.accent} />
            <stop offset="100%" stopColor={avatar.secondary} />
          </linearGradient>
        </defs>
        <polygon
          points="40,8 66,34 52,70 28,70 14,34"
          fill={`url(#prism-${avatar.id})`}
          stroke="rgba(255,255,255,0.45)"
          strokeWidth="1.5"
        />
        <polyline
          points="14,34 40,42 66,34"
          fill="none"
          stroke="rgba(255,255,255,0.45)"
          strokeWidth="1.2"
        />
        <line
          x1="40"
          y1="8"
          x2="40"
          y2="42"
          stroke="rgba(255,255,255,0.5)"
          strokeWidth="1.2"
        />
        <circle cx="32" cy="48" r="2.5" fill="#101218" />
        <circle cx="48" cy="48" r="2.5" fill="#101218" />
      </svg>
    );
  }
  // Fox mascot
  return (
    <svg width={size} height={size} viewBox="0 0 80 80" className="anim-float" aria-hidden="true">
      <polygon points="18,32 24,10 38,24" fill={avatar.secondary} />
      <polygon points="62,32 56,10 42,24" fill={avatar.secondary} />
      <ellipse cx="40" cy="46" rx="24" ry="20" fill={avatar.secondary} />
      <path d="M22,50 Q40,68 58,50 Q52,62 40,64 Q28,62 22,50 Z" fill="#f7f4ec" />
      <circle cx="31" cy="43" r="3.2" fill="#1d221c" />
      <circle cx="49" cy="43" r="3.2" fill="#1d221c" />
      <ellipse cx="40" cy="52" rx="3.4" ry="2.4" fill="#1d221c" />
      <circle cx="24" cy="50" r="3" fill={avatar.accent} opacity="0.45" />
      <circle cx="56" cy="50" r="3" fill={avatar.accent} opacity="0.45" />
    </svg>
  );
}

export function FloatingCompanion() {
  const { state, dispatch } = useStudio();
  const { companion } = state;

  if (!companion.characterEnabled) return null;

  const avatar = state.avatars.find((a) => a.id === companion.avatarId) ?? state.avatars[0];
  const cornerClass =
    companion.corner === "bottom-left"
      ? "bottom-4 left-4 md:left-[calc(var(--fd-left-offset,0px)+1rem)]"
      : companion.corner === "top-right"
        ? "right-5 top-16"
        : companion.corner === "top-left"
          ? "top-16 left-4 md:left-[calc(var(--fd-left-offset,0px)+1rem)]"
          : "bottom-4 right-5";

  const pillFirst = companion.corner.endsWith("right");

  return (
    <div
      className={cn(
        "pointer-events-none fixed z-30 flex items-center gap-2 transition-all duration-300",
        cornerClass,
        pillFirst ? "flex-row-reverse" : "flex-row",
      )}
      style={{ opacity: companion.opacity / 100 }}
      data-testid="floating-companion"
      data-corner={companion.corner}
    >
      <button
        type="button"
        onClick={() => dispatch({ type: "setView", view: "companion" })}
        title="Open Companion settings"
        className={cn(
          "rounded-full p-1 transition-transform hover:scale-105",
          companion.clickThrough ? "pointer-events-auto" : "pointer-events-auto ring-1 ring-accent/40",
        )}
      >
        <AvatarGlyph avatar={avatar} state={companion.state} size={companion.size} />
      </button>

      <div className="panel pointer-events-auto flex max-w-[230px] items-center gap-2 rounded-full px-3 py-1.5 text-[11px] shadow-lg">
        <span
          className="h-2 w-2 shrink-0 rounded-full"
          style={{ background: STATE_DOT[companion.state] }}
        />
        <span className="truncate font-medium text-fg">{companion.statusText}</span>
      </div>
    </div>
  );
}
