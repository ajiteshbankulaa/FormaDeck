import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cn } from "../lib/format";
import { Icon, type IconName } from "./icons";

export type Tone = "neutral" | "accent" | "ok" | "warn" | "danger" | "info" | "mint" | "muted";

const BADGE_TONES: Record<Tone, string> = {
  neutral: "border-line bg-ink-800/80 text-muted",
  accent: "border-accent/35 bg-accent/12 text-accent-soft",
  ok: "border-ok/35 bg-ok/10 text-ok",
  warn: "border-warn/35 bg-warn/10 text-warn",
  danger: "border-danger/35 bg-danger/10 text-danger",
  info: "border-info/35 bg-info/10 text-info",
  mint: "border-mint/35 bg-mint/10 text-mint",
  muted: "border-line-soft bg-ink-900 text-faint",
};

export function Badge({
  tone = "neutral",
  children,
  className,
  mono,
}: {
  tone?: Tone;
  children: ReactNode;
  className?: string;
  mono?: boolean;
}) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium leading-4",
        mono && "font-mono tracking-tight",
        BADGE_TONES[tone],
        className,
      )}
    >
      {children}
    </span>
  );
}

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "ok";

const BUTTON_VARIANTS: Record<ButtonVariant, string> = {
  primary: "btn-primary",
  secondary: "btn-secondary",
  ghost: "btn-ghost",
  danger: "btn-danger",
  ok: "btn-ok",
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: "xs" | "sm" | "md";
  icon?: IconName;
  children?: ReactNode;
}

export function Button({
  variant = "secondary",
  size = "sm",
  icon,
  children,
  className,
  type = "button",
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cn("btn", BUTTON_VARIANTS[variant], size === "xs" && "btn-xs", size === "md" && "px-3.5 py-2 text-sm", className)}
      {...rest}
    >
      {icon ? <Icon name={icon} className={size === "xs" ? "h-3 w-3" : "h-3.5 w-3.5"} /> : null}
      {children}
    </button>
  );
}

export function IconButton({
  icon,
  label,
  variant = "ghost",
  className,
  ...rest
}: Omit<ButtonProps, "children" | "icon"> & { icon: IconName; label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={cn("btn px-2 py-1.5", BUTTON_VARIANTS[variant], className)}
      {...rest}
    >
      <Icon name={icon} className="h-3.5 w-3.5" />
    </button>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: IconName;
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
  size = "sm",
  className,
}: {
  options: Array<SegmentOption<T>>;
  value: T;
  onChange: (value: T) => void;
  ariaLabel: string;
  size?: "xs" | "sm";
  className?: string;
}) {
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={cn("inline-flex items-center gap-0.5 rounded-lg border border-line bg-ink-900/80 p-0.5", className)}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(option.value)}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-md font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent",
              size === "xs" ? "px-2 py-1 text-[10px]" : "px-2.5 py-1 text-[11px]",
              active ? "bg-ink-700 text-fg shadow-sm" : "text-muted hover:text-fg",
            )}
          >
            {option.icon ? <Icon name={option.icon} className="h-3 w-3" /> : null}
            {option.label}
          </button>
        );
      })}
    </div>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
}) {
  return (
    <div className="flex items-start justify-between gap-3 py-1.5">
      <div className="min-w-0">
        <div className="text-xs font-medium text-fg">{label}</div>
        {description ? <div className="mt-0.5 text-[11px] leading-relaxed text-faint">{description}</div> : null}
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={cn(
          "relative mt-0.5 h-4.5 w-8 shrink-0 rounded-full border transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-40",
          checked ? "border-accent/70 bg-accent/80" : "border-line bg-ink-700",
        )}
      >
        <span
          className={cn(
            "absolute top-0.5 h-3 w-3 rounded-full bg-ink-950 shadow transition-all",
            checked ? "left-4" : "left-0.5",
          )}
        />
      </button>
    </div>
  );
}

export function Slider({
  label,
  value,
  min,
  max,
  step = 1,
  onChange,
  display,
  hint,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (value: number) => void;
  display?: string;
  hint?: string;
}) {
  return (
    <label className="block py-1.5">
      <span className="flex items-baseline justify-between gap-2">
        <span className="text-xs font-medium text-fg">{label}</span>
        <span className="font-mono text-[11px] tabular-nums text-muted">{display ?? value}</span>
      </span>
      <input
        type="range"
        aria-label={label}
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
        className="mt-1.5 h-1 w-full cursor-pointer appearance-none rounded-full bg-ink-700"
      />
      {hint ? <span className="mt-1 block text-[10px] text-faint">{hint}</span> : null}
    </label>
  );
}

export function Panel({
  children,
  className,
  as: Tag = "section",
}: {
  children: ReactNode;
  className?: string;
  as?: "section" | "div" | "aside" | "article";
}) {
  return <Tag className={cn("panel", className)}>{children}</Tag>;
}

export function Eyebrow({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("eyebrow", className)}>{children}</div>;
}

export function ViewHeader({
  eyebrow,
  title,
  description,
  actions,
}: {
  eyebrow: string;
  title: string;
  description: string;
  actions?: ReactNode;
}) {
  return (
    <header className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
      <div className="min-w-0 space-y-1.5">
        <Eyebrow>{eyebrow}</Eyebrow>
        <h1 className="text-xl font-semibold tracking-tight text-fg md:text-2xl">{title}</h1>
        <p className="max-w-2xl text-xs leading-relaxed text-muted md:text-[13px]">{description}</p>
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
    </header>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: IconName;
  title: string;
  description: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-line px-6 py-10 text-center">
      <div className="flex h-9 w-9 items-center justify-center rounded-full border border-line bg-ink-800 text-muted">
        <Icon name={icon} className="h-4 w-4" />
      </div>
      <div className="text-sm font-medium text-fg">{title}</div>
      <p className="max-w-sm text-xs leading-relaxed text-muted">{description}</p>
      {action}
    </div>
  );
}

export function KeyHint({ children }: { children: ReactNode }) {
  return (
    <kbd className="rounded border border-line bg-ink-800 px-1.5 py-0.5 font-mono text-[10px] text-muted">{children}</kbd>
  );
}

export function Divider({ className }: { className?: string }) {
  return <div className={cn("h-px w-full bg-line-soft", className)} />;
}

export function Stat({ label, value, hint, tone }: { label: string; value: ReactNode; hint?: string; tone?: Tone }) {
  return (
    <div className="panel-inset px-3 py-2.5">
      <div className="eyebrow">{label}</div>
      <div className={cn("mt-1 text-lg font-semibold tabular-nums tracking-tight", tone === "ok" && "text-ok", tone === "danger" && "text-danger", tone === "warn" && "text-warn", tone === "accent" && "text-accent-soft")}>
        {value}
      </div>
      {hint ? <div className="mt-0.5 truncate text-[10px] text-faint">{hint}</div> : null}
    </div>
  );
}
