import type { AvatarState } from "../lib/types";
import { cn } from "../lib/format";

interface StateTheme {
  accent: string;
  glow: string;
  body: string;
  label: string;
}

export const COMPANION_THEMES: Record<AvatarState, StateTheme> = {
  idle: { accent: "#8b93ff", glow: "rgba(139,147,255,0.32)", body: "from-[#1a1d2c] to-[#0e1018]", label: "Idle" },
  thinking: { accent: "#67b7ff", glow: "rgba(103,183,255,0.36)", body: "from-[#12202e] to-[#0d1219]", label: "Thinking" },
  working: { accent: "#5eead4", glow: "rgba(94,234,212,0.36)", body: "from-[#0e2322] to-[#0c1314]", label: "Working" },
  success: { accent: "#4ade80", glow: "rgba(74,222,128,0.4)", body: "from-[#112417] to-[#0c1310]", label: "Success" },
  warning: { accent: "#f5b955", glow: "rgba(245,185,85,0.38)", body: "from-[#2a2110] to-[#14110b]", label: "Warning" },
  error: { accent: "#ff6b6b", glow: "rgba(255,107,107,0.4)", body: "from-[#2b1416] to-[#150c0d]", label: "Error" },
  waiting_approval: { accent: "#f5b955", glow: "rgba(245,185,85,0.42)", body: "from-[#282010] to-[#141009]", label: "Waiting Approval" },
  sleeping: { accent: "#7b8494", glow: "rgba(123,132,148,0.22)", body: "from-[#14171d] to-[#0d0f13]", label: "Sleeping" },
};

function bodyMotion(state: AvatarState): string {
  switch (state) {
    case "success":
      return "anim-bounce";
    case "error":
      return "anim-shake";
    case "working":
      return "anim-float [animation-duration:1.7s]";
    case "sleeping":
      return "anim-float [animation-duration:5.5s]";
    default:
      return "anim-float";
  }
}

function Eyes({ state, accent }: { state: AvatarState; accent: string }) {
  if (state === "success") {
    return (
      <g stroke={accent} strokeWidth="3.2" strokeLinecap="round" fill="none">
        <path d="M42 56q5-6 10 0" />
        <path d="M68 56q5-6 10 0" />
      </g>
    );
  }
  if (state === "error") {
    return (
      <g stroke={accent} strokeWidth="3" strokeLinecap="round">
        <path d="M43 51l8 8M51 51l-8 8" />
        <path d="M69 51l8 8M77 51l-8 8" />
      </g>
    );
  }
  if (state === "sleeping") {
    return (
      <g stroke={accent} strokeWidth="2.6" strokeLinecap="round" fill="none" opacity="0.85">
        <path d="M43 57q4 4 8 0" />
        <path d="M69 57q4 4 8 0" />
      </g>
    );
  }
  const pupilDx = state === "thinking" ? 2 : state === "warning" ? -1.5 : 0;
  const pupilDy = state === "thinking" ? -2 : 0;
  const width = state === "waiting_approval" ? 11 : state === "working" ? 9 : 10;
  const height = state === "waiting_approval" ? 13 : state === "working" ? 10 : 12;
  return (
    <g className="anim-blink">
      <ellipse cx="47" cy="55" rx={width / 2} ry={height / 2} fill="#0b0d12" stroke={accent} strokeWidth="1.6" />
      <ellipse cx="73" cy="55" rx={width / 2} ry={height / 2} fill="#0b0d12" stroke={accent} strokeWidth="1.6" />
      <circle cx={47 + pupilDx} cy={55 + pupilDy} r={state === "warning" ? 1.6 : 2.2} fill={accent} />
      <circle cx={73 + pupilDx} cy={55 + pupilDy} r={state === "warning" ? 1.6 : 2.2} fill={accent} />
      {state === "warning" || state === "waiting_approval" ? (
        <g stroke={accent} strokeWidth="2.2" strokeLinecap="round">
          <path d="M41 46l9 3" />
          <path d="M79 46l-9 3" />
        </g>
      ) : null}
    </g>
  );
}

function Mouth({ state, accent }: { state: AvatarState; accent: string }) {
  if (state === "success") {
    return <path d="M52 68q8 8 16 0" stroke={accent} strokeWidth="2.6" strokeLinecap="round" fill="none" />;
  }
  if (state === "error") {
    return <path d="M53 72q7-6 14 0" stroke={accent} strokeWidth="2.4" strokeLinecap="round" fill="none" />;
  }
  if (state === "sleeping") {
    return <circle cx="60" cy="70" r="2.2" fill="none" stroke={accent} strokeWidth="1.8" />;
  }
  if (state === "working") {
    return <path d="M55 69h10" stroke={accent} strokeWidth="2.4" strokeLinecap="round" />;
  }
  if (state === "waiting_approval") {
    return <path d="M54 69q6 3 12 0" stroke={accent} strokeWidth="2.4" strokeLinecap="round" fill="none" />;
  }
  return <path d="M54 68q6 4 12 0" stroke={accent} strokeWidth="2.4" strokeLinecap="round" fill="none" />;
}

/**
 * Animated companion mascot ("Nova"). Reacts to all 8 AvatarState values with
 * distinct expressions, color, and motion. Pure CSS/SVG — no assets required.
 */
export function Companion({
  state,
  size = 148,
  className,
}: {
  state: AvatarState;
  size?: number;
  className?: string;
}) {
  const theme = COMPANION_THEMES[state];
  const active = state !== "sleeping";
  return (
    <div
      className={cn("relative select-none", className)}
      style={{ width: size, height: size }}
      data-testid="companion"
      data-state={state}
      aria-label={`Companion state: ${theme.label}`}
      role="img"
    >
      {/* Ambient glow */}
      <div
        className="absolute inset-[12%] rounded-full blur-2xl transition-colors duration-500"
        style={{ background: theme.glow }}
      />
      {state === "waiting_approval" ? (
        <div
          className="anim-ring absolute inset-[14%] rounded-full border-2"
          style={{ borderColor: theme.accent }}
        />
      ) : null}

      {/* Orbiting particles for thinking/working */}
      {state === "thinking" || state === "working" ? (
        <svg
          viewBox="0 0 120 120"
          className="anim-orbit absolute inset-0 h-full w-full"
          style={{ animationDuration: state === "working" ? "2.4s" : "5.2s" }}
          aria-hidden="true"
        >
          <circle cx="60" cy="7" r="2.6" fill={theme.accent} />
          <circle cx="60" cy="113" r="1.8" fill={theme.accent} opacity="0.6" />
          <circle cx="14" cy="60" r="1.6" fill={theme.accent} opacity="0.5" />
        </svg>
      ) : null}

      {/* Sleeping Zs */}
      {state === "sleeping" ? (
        <div className="pointer-events-none absolute right-1 top-0 font-mono text-xs font-semibold text-muted" aria-hidden="true">
          <span className="anim-zzz absolute right-0 top-0">z</span>
          <span className="anim-zzz absolute right-3 top-3 [animation-delay:0.8s]">z</span>
          <span className="anim-zzz absolute right-6 top-7 [animation-delay:1.6s]">Z</span>
        </div>
      ) : null}

      <div className={cn("relative h-full w-full", bodyMotion(state))}>
        <svg viewBox="0 0 120 120" className="h-full w-full overflow-visible" aria-hidden="true">
          <defs>
            <linearGradient id={`nova-body-${state}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor={theme.accent} stopOpacity="0.22" />
              <stop offset="55%" stopColor="#12151c" stopOpacity="0.98" />
              <stop offset="100%" stopColor="#0a0c11" stopOpacity="0.98" />
            </linearGradient>
            <radialGradient id={`nova-visor-${state}`} cx="50%" cy="35%" r="70%">
              <stop offset="0%" stopColor={theme.accent} stopOpacity="0.16" />
              <stop offset="100%" stopColor={theme.accent} stopOpacity="0.02" />
            </radialGradient>
          </defs>

          {/* Shadow */}
          <ellipse cx="60" cy="106" rx="24" ry="5" fill="#000" opacity={active ? 0.4 : 0.25} />

          {/* Antenna */}
          <path d="M60 30V17" stroke={theme.accent} strokeWidth="2.4" strokeLinecap="round" opacity="0.8" />
          <circle cx="60" cy="13" r="4" fill={theme.accent}>
            {active ? <animate attributeName="opacity" values="1;0.45;1" dur="2s" repeatCount="indefinite" /> : null}
          </circle>

          {/* Side fins */}
          <rect x="21" y="52" width="7" height="18" rx="3.5" fill={theme.accent} opacity="0.32" />
          <rect x="92" y="52" width="7" height="18" rx="3.5" fill={theme.accent} opacity="0.32" />

          {/* Body shell */}
          <rect
            x="27"
            y="29"
            width="66"
            height="68"
            rx="23"
            fill={`url(#nova-body-${state})`}
            stroke={theme.accent}
            strokeWidth="2"
            strokeOpacity="0.85"
          />
          {/* Visor */}
          <rect x="35" y="41" width="50" height="38" rx="15" fill={`url(#nova-visor-${state})`} stroke="#ffffff" strokeOpacity="0.06" />

          <Eyes state={state} accent={theme.accent} />
          <Mouth state={state} accent={theme.accent} />

          {/* Cheeks */}
          <ellipse cx="37" cy="66" rx="3.4" ry="2" fill={theme.accent} opacity="0.25" />
          <ellipse cx="83" cy="66" rx="3.4" ry="2" fill={theme.accent} opacity="0.25" />

          {/* Status badge on chest */}
          <rect x="51" y="88" width="18" height="3.4" rx="1.7" fill={theme.accent} opacity="0.75" />

          {/* Warning / approval mark */}
          {(state === "warning" || state === "waiting_approval") && (
            <g>
              <circle cx="95" cy="24" r="10" fill="#14110b" stroke={theme.accent} strokeWidth="1.8" />
              <path d="M95 18v7" stroke={theme.accent} strokeWidth="2.4" strokeLinecap="round" />
              <circle cx="95" cy="29" r="1.4" fill={theme.accent} />
            </g>
          )}

          {/* Success sparkles */}
          {state === "success" && (
            <g fill={theme.accent}>
              <path d="M98 18l1.6 4 4 1.6-4 1.6-1.6 4-1.6-4-4-1.6 4-1.6z" opacity="0.9">
                <animate attributeName="opacity" values="0.9;0.2;0.9" dur="1.4s" repeatCount="indefinite" />
              </path>
              <path d="M18 30l1.2 3 3 1.2-3 1.2-1.2 3-1.2-3-3-1.2 3-1.2z" opacity="0.7">
                <animate attributeName="opacity" values="0.7;0.15;0.7" dur="1.8s" repeatCount="indefinite" />
              </path>
            </g>
          )}

          {/* Working progress ticks */}
          {state === "working" && (
            <g stroke={theme.accent} strokeWidth="2.2" strokeLinecap="round" opacity="0.85">
              <path d="M16 78h5" />
              <path d="M99 78h5" />
              <path d="M13 86h3" opacity="0.5" />
              <path d="M104 86h3" opacity="0.5" />
            </g>
          )}
        </svg>
      </div>
    </div>
  );
}
