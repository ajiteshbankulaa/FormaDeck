import { statusLabel } from "../../lib/control";
import type {
  AuditEntryInfo,
  DeploymentsSnapshot,
  DockerContainerInfo,
  ListeningPortInfo,
  LiveHookEvent,
  LiveTerminalTask,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import type { ChatThread, RailThemeClasses } from "./types";

interface RuntimePanelProps {
  theme: RailThemeClasses;
  threads: ChatThread[];
  recentEvents: LiveHookEvent[];
  terminalTasks: LiveTerminalTask[];
  auditEntries: AuditEntryInfo[];
  deployments: DeploymentsSnapshot | null;
  fallbackPorts: ListeningPortInfo[];
  fallbackContainers: DockerContainerInfo[];
  onBack: () => void;
  onOpenThread: (thread: ChatThread) => void;
  onRefreshDeployments: () => void;
  onOpenExternal: (url: string) => void;
  onOpenLocal: (url: string) => void;
  onKillPort: (pid: number, port: number) => void;
  onDockerAction: (name: string, action: "start" | "stop" | "restart") => void;
  onExportAudit: (format: "json" | "csv") => void;
}

export function RuntimePanel({
  theme,
  threads,
  recentEvents,
  terminalTasks,
  auditEntries,
  deployments,
  fallbackPorts,
  fallbackContainers,
  onBack,
  onOpenThread,
  onRefreshDeployments,
  onOpenExternal,
  onOpenLocal,
  onKillPort,
  onDockerAction,
  onExportAudit,
}: RuntimePanelProps) {
  const { divideCls, mutedCls, hoverBg } = theme;
  const ports = deployments?.localPorts ?? fallbackPorts;
  const containers = deployments?.dockerContainers ?? fallbackContainers;
  const allMessages = threads.flatMap((t) => t.messages);
  const totalTokens = allMessages.reduce((n, m) => n + (m.tokens ?? 0), 0);
  const hasCost = allMessages.some((m) => m.cost != null);
  const totalCost = allMessages.reduce((sum, m) => sum + (m.cost ?? 0), 0);

  return (
    <div data-testid="runtime-panel" className={cn("flex-1 divide-y overflow-y-auto", divideCls)}>
      <div className="flex items-center justify-between px-3.5 py-2.5">
        <span className="font-semibold tracking-tight">Runtime &amp; Deploys</span>
        <div className="flex items-center gap-2">
          <button
            type="button"
            aria-label="Refresh deployments"
            onClick={onRefreshDeployments}
            className={cn("rounded p-0.5", hoverBg, mutedCls)}
          >
            <Icon name="refresh" className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={onBack}
            className={cn("text-[12px] underline-offset-2 hover:underline", mutedCls)}
          >
            Back
          </button>
        </div>
      </div>

      <section className="px-3.5 py-2.5">
        <div className={cn("mb-1.5 text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Local Servers ({ports.length})
        </div>
        {ports.length === 0 ? (
          <p className={cn("text-[12.5px]", mutedCls)}>No listening dev ports.</p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {ports.map((port) => (
              <li key={`${port.port}-${port.pid}`} className="flex items-center justify-between gap-2 py-1">
                <button
                  type="button"
                  onClick={() => onOpenLocal(port.url)}
                  className="flex min-w-0 items-center gap-1.5 text-left hover:underline"
                >
                  <span className="font-mono text-[12px] font-semibold">{port.port}</span>
                  <span className={cn("truncate text-[12px]", mutedCls)}>{port.processName}</span>
                </button>
                <button
                  type="button"
                  aria-label={`Stop port ${port.port}`}
                  onClick={() => onKillPort(port.pid, port.port)}
                  className={cn("rounded p-0.5 hover:text-[#ff6b7a]", mutedCls)}
                >
                  <Icon name="x" className="h-3 w-3" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="px-3.5 py-2.5">
        <div className={cn("mb-1.5 text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Docker ({containers.length})
        </div>
        {containers.length === 0 ? (
          <p className={cn("text-[12.5px]", mutedCls)}>Docker engine idle.</p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {containers.map((c) => (
              <li key={c.name} className="flex items-center justify-between gap-2 py-1">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", c.running ? "bg-[#34d399]" : "bg-[#64748b]")} />
                  <span className="truncate font-mono text-[12px]">{c.name}</span>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  <button
                    type="button"
                    aria-label={c.running ? `Stop ${c.name}` : `Start ${c.name}`}
                    onClick={() => onDockerAction(c.name, c.running ? "stop" : "start")}
                    className={cn("rounded p-0.5", hoverBg, mutedCls)}
                  >
                    <Icon name={c.running ? "pause" : "play"} className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    aria-label={`Restart ${c.name}`}
                    onClick={() => onDockerAction(c.name, "restart")}
                    className={cn("rounded p-0.5", hoverBg, mutedCls)}
                  >
                    <Icon name="refresh" className="h-3 w-3" />
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="px-3.5 py-2.5">
        <div className={cn("mb-1.5 text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Cloud &amp; CI
        </div>
        {(deployments?.targets.length ?? 0) > 0 ? (
          <div className="mb-2 space-y-1">
            {deployments?.targets.map((t) => (
              <div key={`${t.provider}-${t.configFile}`} className="flex items-center justify-between text-[12.5px]">
                <span className="font-medium">{t.provider}</span>
                <span className={cn("font-mono text-[11.5px]", mutedCls)}>{t.configFile}</span>
              </div>
            ))}
          </div>
        ) : null}
        {(deployments?.ciRuns.length ?? 0) === 0 ? (
          <p className={cn("text-[12.5px]", mutedCls)}>No recent GitHub Actions runs found.</p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {deployments?.ciRuns.map((run) => {
              const dot =
                run.conclusion === "success"
                  ? "bg-[#34d399]"
                  : run.conclusion === "failure"
                    ? "bg-[#ff6b7a]"
                    : "bg-[#fbbf24]";
              return (
                <li key={run.id} className="py-1.5">
                  <button
                    type="button"
                    onClick={() => run.url && onOpenExternal(run.url)}
                    className="flex w-full items-center justify-between gap-2 text-left hover:opacity-85"
                  >
                    <div className="flex min-w-0 items-center gap-1.5">
                      <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", dot)} />
                      <span className="truncate font-medium">{run.title}</span>
                    </div>
                    <span className={cn("shrink-0 font-mono text-[11.5px]", mutedCls)}>{run.branch}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {terminalTasks.length > 0 ? (
        <section className="px-3.5 py-2.5">
          <div className={cn("mb-1.5 text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
            Terminal Processes ({terminalTasks.length})
          </div>
          <ul className="space-y-1 text-[11.5px]">
            {terminalTasks.slice(0, 8).map((task) => (
              <li key={task.pid} className="flex items-center justify-between gap-2">
                <span className="truncate font-mono">{task.name}</span>
                <span className={cn("truncate", mutedCls)}>{task.commandLine}</span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      <section className="px-3.5 py-2.5">
        <div className={cn("mb-1 text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Recent Runs
        </div>
        <p className="detail">
          {threads.filter((t) => t.state === "complete").length} completed ·{" "}
          {totalTokens.toLocaleString()} output tokens
        </p>
        {hasCost ? (
          <p className="detail">Reported cost: ${totalCost.toFixed(4)}</p>
        ) : null}
        {threads
          .filter((t) => t.updated)
          .sort((a, b) => b.updated! - a.updated!)
          .slice(0, 8)
          .map((t) => (
            <button key={t.id} className="run-row" onClick={() => onOpenThread(t)}>
              <span>
                <b>
                  {t.target} · {t.state && statusLabel[t.state]}
                </b>
                <small>{t.title}</small>
              </span>
              <small>{new Date(t.updated!).toLocaleTimeString()}</small>
            </button>
          ))}
        {recentEvents.slice(0, 6).map((e) => (
          <p key={e.id} className={cn("text-[12px]", mutedCls)}>
            {e.source} · {e.summary}
          </p>
        ))}
        {!threads.some((t) => t.updated) && !recentEvents.length ? (
          <p className={cn("text-[12.5px]", mutedCls)}>No activity recorded.</p>
        ) : null}
      </section>

      <section className="space-y-2 px-3.5 py-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
            Audit Ledger ({auditEntries.length})
          </span>
          <div className="flex items-center gap-2 text-[11px]">
            <button
              type="button"
              onClick={() => onExportAudit("json")}
              className={cn("hover:underline", theme.accentText)}
            >
              Export JSON
            </button>
            <button
              type="button"
              onClick={() => onExportAudit("csv")}
              className={cn("hover:underline", theme.accentText)}
            >
              CSV
            </button>
          </div>
        </div>
        {auditEntries.length === 0 ? (
          <p className={cn("text-[12px]", mutedCls)}>
            Hash-chained swarm decisions, locks, and verification receipts appear here.
          </p>
        ) : (
          <ul className={cn("divide-y text-[11.5px]", divideCls)}>
            {auditEntries.slice(0, 12).map((entry) => (
              <li key={entry.id} className="space-y-0.5 py-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-[11px] font-semibold">{entry.action}</span>
                  <span className={cn("font-mono text-[10.5px]", mutedCls)}>
                    #{entry.seq} · {entry.hash.slice(0, 8)}
                  </span>
                </div>
                <div className={cn("truncate", mutedCls)}>
                  {entry.actor}: {entry.summary}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
