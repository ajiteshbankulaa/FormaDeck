import type {
  DeploymentsSnapshot,
  DockerContainerInfo,
  ListeningPortInfo,
  LiveHookEvent,
} from "../../lib/daemon";
import { statusLabel } from "../../lib/control";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import type { ChatThread, RailThemeClasses } from "./types";

interface ActivityTabProps {
  theme: RailThemeClasses;
  threads: ChatThread[];
  recentEvents: LiveHookEvent[];
  deployments: DeploymentsSnapshot | null;
  fallbackPorts: ListeningPortInfo[];
  fallbackContainers: DockerContainerInfo[];
  onOpenThread: (thread: ChatThread) => void;
  onRefreshDeployments: () => void;
  onOpenExternal: (url: string) => void;
  onOpenLocal: (url: string) => void;
  onKillPort: (pid: number, port: number) => void;
  onDockerAction: (name: string, action: "start" | "stop" | "restart") => void;
}

export function ActivityTab({
  theme,
  threads,
  recentEvents,
  deployments,
  fallbackPorts,
  fallbackContainers,
  onOpenThread,
  onRefreshDeployments,
  onOpenExternal,
  onOpenLocal,
  onKillPort,
  onDockerAction,
}: ActivityTabProps) {
  const { divideCls, mutedCls, hoverBg } = theme;
  const ports = deployments?.localPorts ?? fallbackPorts;
  const containers = deployments?.dockerContainers ?? fallbackContainers;
  const allMessages = threads.flatMap((t) => t.messages);
  const totalTokens = allMessages.reduce((n, m) => n + (m.tokens ?? 0), 0);
  const hasCost = allMessages.some((m) => m.cost != null);
  const totalCost = allMessages.reduce((sum, m) => sum + (m.cost ?? 0), 0);

  return (
    <div className={cn("divide-y", divideCls)}>
      <section className="px-3 py-2">
        <h3>Recent runs</h3>
        <p className="detail">
          {threads.filter((t) => t.state === "complete").length} completed threads ·{" "}
          {totalTokens.toLocaleString()} reported output tokens
        </p>
        {hasCost ? (
          <p className="detail">
            Reported cost: ${totalCost.toFixed(4)} · reporting agents only
          </p>
        ) : null}
        {threads
          .filter((t) => t.updated)
          .sort((a, b) => b.updated! - a.updated!)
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
        {recentEvents.map((e) => (
          <p key={e.id} className={cn("text-[12px]", mutedCls)}>
            {e.source} · {e.summary}
          </p>
        ))}
        {!threads.some((t) => t.updated) && !recentEvents.length ? (
          <p className={cn("text-[13px]", mutedCls)}>No activity recorded.</p>
        ) : null}
      </section>

      <section className="px-3 py-2">
        <div className="mb-1.5 flex items-center justify-between">
          <span className={cn("text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
            Cloud &amp; CI
          </span>
          <button
            type="button"
            aria-label="Refresh deployments"
            onClick={onRefreshDeployments}
            className={cn("rounded p-0.5", hoverBg, mutedCls)}
          >
            <Icon name="refresh" className="h-3 w-3" />
          </button>
        </div>
        {(deployments?.targets.length ?? 0) > 0 ? (
          <div className="mb-2 space-y-1">
            {deployments?.targets.map((t) => (
              <div key={`${t.provider}-${t.configFile}`} className="flex items-center justify-between text-[13px]">
                <span className="font-medium">{t.provider}</span>
                <span className={cn("font-mono text-[12px]", mutedCls)}>{t.configFile}</span>
              </div>
            ))}
          </div>
        ) : null}
        {(deployments?.ciRuns.length ?? 0) === 0 ? (
          <p className={cn("text-[13px]", mutedCls)}>No recent GitHub Actions runs found.</p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {deployments?.ciRuns.map((run) => {
              const dot =
                run.conclusion === "success"
                  ? "bg-[#4ade80]"
                  : run.conclusion === "failure"
                    ? "bg-[#ff6b6b]"
                    : "bg-[#f5b955]";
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
                    <span className={cn("shrink-0 font-mono text-[12px]", mutedCls)}>{run.branch}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="px-3 py-2">
        <div className={cn("mb-1.5 text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Local Servers ({ports.length})
        </div>
        {ports.length === 0 ? (
          <p className={cn("text-[13px]", mutedCls)}>No listening dev ports.</p>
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
                  className={cn("rounded p-0.5 hover:text-[#ff6b6b]", mutedCls)}
                >
                  <Icon name="x" className="h-3 w-3" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="px-3 py-2">
        <div className={cn("mb-1.5 text-[12px] font-medium uppercase tracking-wider", mutedCls)}>
          Docker ({containers.length})
        </div>
        {containers.length === 0 ? (
          <p className={cn("text-[13px]", mutedCls)}>Docker engine idle.</p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {containers.map((c) => (
              <li key={c.name} className="flex items-center justify-between gap-2 py-1">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", c.running ? "bg-[#4ade80]" : "bg-[#64748b]")} />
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
    </div>
  );
}
