import { cn } from "../lib/format";
import type { ThemePack } from "../lib/types";

const BACKDROP_MAP: Record<string, string> = {
  "cyberdeck-kuro":
    "radial-gradient(110% 90% at 80% 10%, rgba(124,140,255,0.48), transparent 55%), radial-gradient(90% 80% at 15% 95%, rgba(94,234,212,0.28), transparent 60%), #15192e",
  "cozy-matcha": "linear-gradient(145deg, #b5cca6 0%, #8ea87f 100%)",
  "cozy-matcha-lofi": "linear-gradient(145deg, #b5cca6 0%, #8ea87f 100%)",
  "minimal-ink": "linear-gradient(160deg, #ffffff 0%, #f1f2f4 100%)",
  "anime-sakura": "linear-gradient(145deg, #fbcfe0 0%, #f2b4ce 100%)",
  "retro-amber-crt":
    "radial-gradient(85% 75% at 50% 50%, rgba(245,185,85,0.34), rgba(16,11,4,0.96) 72%), #0e0903",
  "nord-frost": "linear-gradient(145deg, #91b5c9 0%, #6f95ad 100%)",
  "solar-paper": "linear-gradient(145deg, #fdf6e7 0%, #f2e5c6 100%)",
  "underground-8bit": "linear-gradient(180deg, #000000 0%, #141414 100%)",
  "phantom-thief":
    "linear-gradient(125deg, #d90429 0%, #d90429 58%, #0d0d0d 58%, #0d0d0d 66%, #b00320 66%, #d90429 100%)",
  "magi-command":
    "radial-gradient(90% 80% at 50% 50%, rgba(255,107,0,0.28), #080706 75%), #080706",
  "night-city-hud":
    "radial-gradient(90% 85% at 85% 15%, rgba(0,240,255,0.34), transparent 55%), radial-gradient(80% 75% at 15% 88%, rgba(255,0,60,0.32), transparent 55%), #0d0e15",
  "lumon-terminal":
    "radial-gradient(95% 85% at 50% 35%, rgba(124,232,232,0.28), #0b1e1e 72%), #071414",
  "sunlit-sketchbook":
    "radial-gradient(circle at 18% 18%, rgba(169,206,226,0.5), transparent 50%), radial-gradient(circle at 84% 82%, rgba(201,116,85,0.32), transparent 48%), #f7f2e7",
  "ancient-slate":
    "radial-gradient(90% 80% at 80% 15%, rgba(50,217,255,0.32), transparent 55%), radial-gradient(70% 70% at 20% 85%, rgba(212,175,55,0.22), transparent 55%), #14181e",
  "halftone-zine":
    "linear-gradient(135deg, #ffe600 0%, #f8f5ee 45%, #00e5ff 100%)",
  "pip-boy-3000":
    "radial-gradient(85% 75% at 50% 50%, rgba(20,254,23,0.28), #071107 74%), #040a04",
  "yorha-tactical": "linear-gradient(145deg, #e6e1cb 0%, #cbc3a4 100%)",
  "tactile-synth": "linear-gradient(145deg, #f2f2ee 0%, #d8d8d2 100%)",
  "grand-concierge": "linear-gradient(145deg, #f2c6c2 0%, #e7a9a3 100%)",
  "neo-brutalist-ink": "linear-gradient(135deg, #2563eb 0%, #2563eb 48%, #f4f1ea 48%, #f4f1ea 100%)",
  "aurora-spatial":
    "radial-gradient(80% 75% at 20% 15%, rgba(103,232,249,0.42), transparent 58%), radial-gradient(80% 75% at 85% 85%, rgba(167,139,250,0.42), transparent 58%), #090e1c",
};

function resolveBackdrop(pack: ThemePack): string {
  const mapped = BACKDROP_MAP[pack.id];
  if (mapped) return mapped;
  return `linear-gradient(140deg, ${pack.tokens.accent}44 0%, ${pack.tokens.secondary}33 100%), ${pack.tokens.surface}`;
}

/**
 * Clean atmospheric pack artwork showing two overlapping miniature windows
 * (IDE editor back-left + terminal front-right) using abstract syntax bars.
 */
export function PackArtwork({
  pack,
  className,
}: {
  pack: ThemePack;
  className?: string;
}) {
  const { tokens, skin } = pack;
  const isRetro = pack.id === "retro-amber-crt" || pack.effects.scanlines || skin?.texture === "scanlines";
  const isPixel = skin?.clipStyle === "pixel";
  const isChamfer = skin?.clipStyle === "chamfer-sm" || skin?.clipStyle === "chamfer-md";
  const isHalftone = skin?.texture === "halftone";
  const isHazard = Boolean(skin?.hazardBars);
  const isDots = skin?.texture === "dots";
  const isCmyk = skin?.shadowStyle === "cmyk-offset";
  const windowClip = isChamfer
    ? "polygon(0 0, calc(100% - 10px) 0, 100% 10px, 100% 100%, 0 100%)"
    : undefined;
  const windowRadius = isPixel || isChamfer ? "0px" : "8px";

  return (
    <div
      className={cn(
        "relative aspect-[16/10] w-full overflow-hidden border border-black/15",
        isPixel ? "rounded-none border-white/60" : "rounded-[10px]",
        className,
      )}
      style={{
        background: resolveBackdrop(pack),
        clipPath: isChamfer
          ? "polygon(0 0, calc(100% - 12px) 0, 100% 12px, 100% 100%, 12px 100%, 0 calc(100% - 12px))"
          : undefined,
      }}
      aria-hidden="true"
    >
      {isHazard ? (
        <div
          className="absolute inset-x-0 top-0 z-10 h-[5px]"
          style={{
            background: `repeating-linear-gradient(-45deg, ${tokens.accent} 0px, ${tokens.accent} 6px, #080706 6px, #080706 12px)`,
          }}
        />
      ) : null}

      {/* Back-left IDE window */}
      <div
        className="absolute left-[7%] top-[14%] h-[78%] w-[68%] overflow-hidden border"
        style={{
          background: tokens.bg,
          borderColor: isPixel ? tokens.text : `${tokens.muted}35`,
          borderWidth: isPixel || isCmyk ? "2px" : "1px",
          borderTopLeftRadius: windowRadius,
          borderTopRightRadius: windowRadius,
          clipPath: windowClip,
          boxShadow: isCmyk
            ? "-2px -2px 0 #00e5ff, 3px 3px 0 #ff007f"
            : "0 14px 30px -10px rgba(0,0,0,0.45)",
        }}
      >
        {/* Title bar */}
        <div
          className="flex h-[15%] items-center gap-[5px] border-b px-2.5"
          style={{
            background: tokens.surface,
            borderColor: `${tokens.muted}24`,
          }}
        >
          <span className="h-[6px] w-[6px] rounded-full bg-[#ff5f57]" />
          <span className="h-[6px] w-[6px] rounded-full bg-[#febc2e]" />
          <span className="h-[6px] w-[6px] rounded-full bg-[#28c840]" />
        </div>

        {/* Sidebar + abstract syntax bars */}
        <div className="flex h-[85%]">
          <div
            className="flex w-[24%] flex-col gap-[6px] border-r p-2"
            style={{
              background: `${tokens.surface}cc`,
              borderColor: `${tokens.muted}20`,
            }}
          >
            <div className="h-[3px] w-[72%] rounded-full" style={{ background: `${tokens.accent}aa` }} />
            <div className="h-[3px] w-[85%] rounded-full" style={{ background: `${tokens.muted}40` }} />
            <div className="h-[3px] w-[60%] rounded-full" style={{ background: `${tokens.muted}30` }} />
            <div className="h-[3px] w-[78%] rounded-full" style={{ background: `${tokens.muted}30` }} />
            <div className="h-[3px] w-[52%] rounded-full" style={{ background: `${tokens.muted}28` }} />
          </div>
          <div className="flex flex-1 flex-col justify-center gap-[6px] px-3 py-2">
            <div className="flex items-center gap-1.5">
              <span className="h-[3.5px] w-[20%] rounded-full" style={{ background: tokens.accent }} />
              <span className="h-[3.5px] w-[36%] rounded-full" style={{ background: `${tokens.text}aa` }} />
            </div>
            <div className="ml-2.5 flex items-center gap-1.5">
              <span className="h-[3.5px] w-[26%] rounded-full" style={{ background: tokens.secondary }} />
              <span className="h-[3.5px] w-[42%] rounded-full" style={{ background: `${tokens.muted}66` }} />
            </div>
            <div className="ml-2.5 flex items-center gap-1.5">
              <span className="h-[3.5px] w-[18%] rounded-full" style={{ background: `${tokens.accent}cc` }} />
              <span className="h-[3.5px] w-[30%] rounded-full" style={{ background: `${tokens.secondary}aa` }} />
            </div>
            <div className="flex items-center gap-1.5">
              <span className="h-[3.5px] w-[14%] rounded-full" style={{ background: `${tokens.muted}55` }} />
              <span className="h-[3.5px] w-[44%] rounded-full" style={{ background: `${tokens.text}55` }} />
            </div>
            <div className="ml-2.5 flex items-center gap-1.5">
              <span className="h-[3.5px] w-[34%] rounded-full" style={{ background: `${tokens.muted}48` }} />
            </div>
          </div>
        </div>
      </div>

      {/* Front-right overlapping terminal window */}
      <div
        className="absolute bottom-[0%] right-[6%] h-[54%] w-[46%] overflow-hidden rounded-t-[8px] border shadow-[0_16px_34px_-8px_rgba(0,0,0,0.65)]"
        style={{
          background: tokens.bg,
          borderColor: `${tokens.muted}45`,
        }}
      >
        <div
          className="flex h-[22%] items-center gap-[4px] border-b px-2"
          style={{
            background: tokens.surface,
            borderColor: `${tokens.muted}25`,
          }}
        >
          <span className="h-[5px] w-[5px] rounded-full bg-[#ff5f57]" />
          <span className="h-[5px] w-[5px] rounded-full bg-[#febc2e]" />
          <span className="h-[5px] w-[5px] rounded-full bg-[#28c840]" />
        </div>
        <div className="flex flex-col gap-[6px] px-2.5 pt-2.5">
          <div className="flex items-center gap-1.5">
            <span className="h-[3.5px] w-[12%] rounded-full" style={{ background: tokens.accent }} />
            <span className="h-[3.5px] w-[48%] rounded-full" style={{ background: `${tokens.text}bb` }} />
          </div>
          <div className="flex items-center gap-1.5">
            <span className="h-[3.5px] w-[62%] rounded-full" style={{ background: `${tokens.secondary}bb` }} />
          </div>
          <div className="flex items-center gap-1.5">
            <span className="h-[3.5px] w-[38%] rounded-full" style={{ background: `${tokens.muted}66` }} />
          </div>
          <div className="flex items-center gap-1.5">
            <span className="h-[3.5px] w-[14%] rounded-full" style={{ background: tokens.accent }} />
            <span className="h-[6px] w-[4px] rounded-[1px]" style={{ background: tokens.secondary }} />
          </div>
        </div>
      </div>

      {/* Subtle scanline sheen for retro CRT packs */}
      {isRetro ? (
        <div
          className="pointer-events-none absolute inset-0 opacity-25"
          style={{
            backgroundImage:
              "repeating-linear-gradient(0deg, rgba(0,0,0,0.6) 0px, rgba(0,0,0,0.6) 1px, transparent 1px, transparent 3px)",
          }}
        />
      ) : null}
      {isHalftone ? (
        <div
          className="pointer-events-none absolute inset-0 opacity-25"
          style={{
            backgroundImage: "radial-gradient(rgba(0,0,0,0.55) 1.2px, transparent 1.3px)",
            backgroundSize: "7px 7px",
          }}
        />
      ) : null}
      {isDots ? (
        <div
          className="pointer-events-none absolute inset-0 opacity-20"
          style={{
            backgroundImage: "radial-gradient(rgba(0,0,0,0.6) 0.9px, transparent 1px)",
            backgroundSize: "6px 6px",
          }}
        />
      ) : null}
    </div>
  );
}
