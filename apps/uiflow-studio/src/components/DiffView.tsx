import { cn } from "../lib/format";
import { diffLines, diffSummary } from "../lib/diff";
import { Icon } from "./icons";

export function UnifiedDiff({
  before,
  after,
  path,
  className,
  maxHeightClass = "max-h-72",
  showHeader = true,
}: {
  before: string[];
  after: string[];
  path: string;
  className?: string;
  maxHeightClass?: string;
  showHeader?: boolean;
}) {
  const lines = diffLines(before, after);
  const summary = diffSummary(before, after);
  return (
    <div
      className={cn("overflow-hidden rounded-lg border border-line bg-ink-950/90", className)}
      data-testid="unified-diff"
      aria-label={`Unified diff for ${path}`}
    >
      {showHeader ? (
        <div className="flex items-center justify-between gap-2 border-b border-line-soft bg-ink-900/80 px-3 py-1.5">
          <div className="flex min-w-0 items-center gap-2">
            <Icon name="file" className="h-3.5 w-3.5 shrink-0 text-faint" />
            <span className="truncate font-mono text-[11px] text-muted">{path}</span>
          </div>
          <div className="flex shrink-0 items-center gap-1.5 font-mono text-[10px]">
            <span className="text-ok">+{summary.additions}</span>
            <span className="text-danger">-{summary.deletions}</span>
          </div>
        </div>
      ) : null}
      <div className={cn("overflow-auto font-mono text-[11px] leading-5", maxHeightClass)}>
        {lines.map((line, index) => (
          <div
            key={`${index}-${line.kind}`}
            className={cn(
              "grid min-w-0 grid-cols-[2.2rem_2.2rem_1rem_minmax(0,1fr)] items-start gap-1 px-2",
              line.kind === "add" && "bg-ok/8 text-ok",
              line.kind === "del" && "bg-danger/8 text-danger",
              line.kind === "ctx" && "text-muted/80",
            )}
          >
            <span className="select-none text-right text-faint/70">{line.oldNo ?? ""}</span>
            <span className="select-none text-right text-faint/70">{line.newNo ?? ""}</span>
            <span className="select-none text-center opacity-80">
              {line.kind === "add" ? "+" : line.kind === "del" ? "−" : " "}
            </span>
            <span className="whitespace-pre-wrap break-words pr-2">{line.text || " "}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
