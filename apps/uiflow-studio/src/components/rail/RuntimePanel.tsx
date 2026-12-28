import { useState } from "react";
import { statusLabel } from "../../lib/control";
import type {
  AuditEntryInfo,
  DeploymentsSnapshot,
  DockerContainerInfo,
  ListeningPortInfo,
  LiveHookEvent,
  ProjectScriptInfo,
} from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { folderName, type ChatThread, type RailThemeClasses } from "./types";

interface RuntimePanelProps {
  theme: RailThemeClasses;
  activeRepoRoot: string | null;
  projectScripts: ProjectScriptInfo[];
  scriptRunning: string | null;
  scriptResult: { name: string; ok: boolean; output: string } | null;
  onRunProjectScript: (script: ProjectScriptInfo) => void;
  threads: ChatThread[];
  recentEvents: LiveHookEvent[];
  auditEntries: AuditEntryInfo[];
  deployments: DeploymentsSnapshot | null;
  fallbackPorts: ListeningPortInfo[];
  fallbackContainers: DockerContainerInfo[];
  onOpenThread: (thread: ChatThread) => void;
  onRefreshDeployments: () => void;
  onOpenExternal: (url: string) => void;
  onOpenLocal: (url: string) => void;
  onKillPort: (pid: number, port: number) => void;
  onDockerAction: (name: string, action: "start" | "stop" | "restart") => void;
  onExportAudit: (format: "json" | "csv", download?: boolean) => void;
}

export function RuntimePanel({
  theme,
  activeRepoRoot,
  projectScripts,
  scriptRunning,
  scriptResult,
  onRunProjectScript,
  threads,
  recentEvents,
  auditEntries,
  deployments,
  fallbackPorts,
  fallbackContainers,
  onOpenThread,
  onRefreshDeployments,
  onOpenExternal,
  onOpenLocal,
  onKillPort,
  onDockerAction,
  onExportAudit,
}: RuntimePanelProps) {
  const { mutedCls } = theme;
  const [subTab, setSubTab] = useState<"live" | "history">("live");
  const [confirmKillKey, setConfirmKillKey] = useState<string | null>(null);

  const activeRepoLabel = activeRepoRoot ? folderName(activeRepoRoot) : "Workspace";
  const ports = deployments?.localPorts ?? fallbackPorts;
  const containers = deployments?.dockerContainers ?? fallbackContainers;
  const targets = deployments?.targets ?? [];
  const ciRuns = deployments?.ciRuns ?? [];

  const allMessages = threads.flatMap((t) => t.messages);
  const totalTokens = allMessages.reduce((n, m) => n + (m.tokens ?? 0), 0);
  const hasCost = allMessages.some((m) => m.cost != null);
  const totalCost = allMessages.reduce((sum, m) => sum + (m.cost ?? 0), 0);

  return (
    <div data-testid="runtime-panel" className="space-y-4 px-3.5 py-3">
      {/* 2-pill Runtime sub-tabs: Live | History & Audit */}
      <div className="fd-seg-track" role="tablist" aria-label="Runtime sections">
        <button
          type="button"
          role="tab"
          data-testid="runtime-tab-live"
          aria-selected={subTab === "live"}
          onClick={() => setSubTab("live")}
          className="fd-seg-item"
        >
          Live
        </button>
        <button
          type="button"
          role="tab"
          data-testid="runtime-tab-history"
          aria-selected={subTab === "history"}
          onClick={() => setSubTab("history")}
          className="fd-seg-item"
        >
          History &amp; Audit
        </button>
      </div>

      {subTab === "live" ? (
        <div className="space-y-4">
          {/* Active repo header */}
          <div className="flex items-center justify-between gap-2">
            <span className="truncate text-[12.5px] font-medium">
              {activeRepoLabel}
            </span>
            <button
              type="button"
              aria-label="Refresh deployments"
              onClick={onRefreshDeployments}
              className="fd-pill shrink-0 py-0.5 text-[11px]"
            >
              <Icon name="refresh" className="h-3 w-3" />
              <span>Refresh</span>
            </button>
          </div>

          {/* 1-Click Project Scripts */}
          {projectScripts.length > 0 ? (
            <section className="space-y-2" data-testid="runtime-quick-scripts">
              <div className={cn("text-[11.5px] font-medium", mutedCls)}>Quick scripts</div>
              <div className="flex flex-wrap gap-1.5">
                {projectScripts.map((script) => {
                  const busy = scriptRunning === script.name;
                  return (
                    <button
                      key={script.name}
                      type="button"
                      disabled={busy}
                      onClick={() => onRunProjectScript(script)}
                      className="fd-pill py-1 text-[11.5px]"
                      title={
                        script.kind === "server"
                          ? `Start \`${script.command}\` in terminal`
                          : `Run \`${script.command}\` inline`
                      }
                    >
                      <Icon
                        name={script.kind === "server" ? "play" : "check"}
                        className="h-3 w-3 opacity-80"
                      />
                      <span className="font-mono">{busy ? `${script.name}…` : script.name}</span>
                    </button>
                  );
                })}
              </div>
              {scriptResult ? (
                <div
                  className="space-y-1 rounded-xl border p-2.5 text-[11.5px]"
                  style={{ background: "var(--fd-surface)", borderColor: "var(--fd-border)" }}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-mono font-medium">{scriptResult.name}</span>
                    <span
                      className="fd-tag-pill"
                      style={{ color: scriptResult.ok ? "var(--fd-ok)" : "var(--fd-err)" }}
                    >
                      {scriptResult.ok ? "passed" : "failed"}
                    </span>
                  </div>
                  {scriptResult.output ? (
                    <pre className="max-h-24 overflow-auto font-mono text-[10.5px] opacity-85 whitespace-pre-wrap">
                      {scriptResult.output}
                    </pre>
                  ) : null}
                </div>
              ) : null}
            </section>
          ) : null}

          {/* Dev Servers */}
          <section className="space-y-2 border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
            <div className={cn("text-[11.5px] font-medium", mutedCls)}>
              Dev servers · <span className="font-mono">{ports.length}</span>
            </div>
            {ports.length === 0 ? (
              <p className={cn("text-[12px]", mutedCls)}>
                No local dev servers running. Start one above or run a server in your terminal.
              </p>
            ) : (
              <ul className="space-y-1">
                {ports.map((port) => {
                  const rowKey = `${port.port}-${port.pid}`;
                  const confirming = confirmKillKey === rowKey;
                  return (
                    <li
                      key={rowKey}
                      className="flex items-center justify-between gap-2 rounded-lg px-1.5 py-1 hover:bg-white/[0.03]"
                    >
                      <button
                        type="button"
                        onClick={() => onOpenLocal(port.url)}
                        className="flex min-w-0 items-center gap-2 text-left"
                      >
                        <span className="font-mono text-[12px] font-semibold">{port.port}</span>
                        <span className={cn("truncate text-[12px]", mutedCls)}>{port.processName}</span>
                      </button>
                      <div className="flex shrink-0 items-center gap-1">
                        {confirming ? (
                          <>
                            <button
                              type="button"
                              onClick={() => {
                                setConfirmKillKey(null);
                                onKillPort(port.pid, port.port);
                              }}
                              className="danger px-2 py-0.5 text-[11px]"
                            >
                              Kill?
                            </button>
                            <button
                              type="button"
                              onClick={() => setConfirmKillKey(null)}
                              className={cn("px-1.5 py-0.5 text-[11px] hover:underline", mutedCls)}
                            >
                              Cancel
                            </button>
                          </>
                        ) : (
                          <>
                            <button
                              type="button"
                              onClick={() => onOpenLocal(port.url)}
                              className="fd-pill py-0.5 text-[10.5px]"
                            >
                              Open
                            </button>
                            <button
                              type="button"
                              aria-label={`Stop port ${port.port}`}
                              onClick={() => setConfirmKillKey(rowKey)}
                              className="fd-icon-btn h-6 w-6 hover:text-[#ff6b7a]"
                            >
                              <Icon name="x" className="h-3 w-3" />
                            </button>
                          </>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>

          {/* Docker (collapses to 1-line row when idle) */}
          <section className="border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
            {containers.length === 0 ? (
              <div
                data-testid="runtime-docker-idle"
                className={cn("flex items-center justify-between text-[11.5px]", mutedCls)}
              >
                <span>Docker</span>
                <span>Idle</span>
              </div>
            ) : (
              <div className="space-y-2">
                <div className={cn("text-[11.5px] font-medium", mutedCls)}>
                  Docker · <span className="font-mono">{containers.length}</span>
                </div>
                <ul className="space-y-1">
                  {containers.map((c) => (
                    <li key={c.name} className="flex items-center justify-between gap-2 px-1 py-1">
                      <div className="flex min-w-0 items-center gap-2">
                        <span
                          className="h-1.5 w-1.5 shrink-0 rounded-full"
                          style={{ background: c.running ? "var(--fd-ok)" : "var(--fd-muted)" }}
                        />
                        <span className="truncate font-mono text-[12px]">{c.name}</span>
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        <button
                          type="button"
                          aria-label={c.running ? `Stop ${c.name}` : `Start ${c.name}`}
                          onClick={() => onDockerAction(c.name, c.running ? "stop" : "start")}
                          className="fd-icon-btn h-6 w-6 border"
                          style={{ borderColor: "var(--fd-border)" }}
                        >
                          <Icon name={c.running ? "pause" : "play"} className="h-3 w-3" />
                        </button>
                        <button
                          type="button"
                          aria-label={`Restart ${c.name}`}
                          onClick={() => onDockerAction(c.name, "restart")}
                          className="fd-icon-btn h-6 w-6 border"
                          style={{ borderColor: "var(--fd-border)" }}
                        >
                          <Icon name="refresh" className="h-3 w-3" />
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </section>

          {/* CI & deploys (collapses to 1-line row when empty) */}
          <section className="border-t pt-3" style={{ borderColor: "var(--fd-border)" }}>
            {targets.length === 0 && ciRuns.length === 0 ? (
              <div
                data-testid="runtime-ci-empty"
                className={cn("flex items-center justify-between text-[11.5px]", mutedCls)}
              >
                <span>CI &amp; deploys</span>
                <span>No recent runs</span>
              </div>
            ) : (
              <div className="space-y-2">
                <div className={cn("text-[11.5px] font-medium", mutedCls)}>CI &amp; deploys</div>
                {targets.length > 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {targets.map((t) => (
                      <span key={`${t.provider}-${t.configFile}`} className="fd-branch-pill">
                        {t.provider} · {t.configFile}
                      </span>
                    ))}
                  </div>
                ) : null}
                {ciRuns.length > 0 ? (
                  <ul className="space-y-1">
                    {ciRuns.map((run) => {
                      const dot =
                        run.conclusion === "success"
                          ? "var(--fd-ok)"
                          : run.conclusion === "failure"
                            ? "var(--fd-err)"
                            : "var(--fd-warn)";
                      return (
                        <li key={run.id}>
                          <button
                            type="button"
                            onClick={() => run.url && onOpenExternal(run.url)}
                            className="flex w-full items-center justify-between gap-2 rounded-lg px-1 py-1 text-left hover:bg-white/[0.03]"
                          >
                            <div className="flex min-w-0 items-center gap-2">
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full" style={{ background: dot }} />
                              <span className="truncate text-[12px] font-medium">{run.title}</span>
                            </div>
                            <span className={cn("shrink-0 font-mono text-[11px]", mutedCls)}>{run.branch}</span>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                ) : (
                  <p className={cn("text-[11.5px]", mutedCls)}>No recent GitHub Actions runs found.</p>
                )}
              </div>
            )}
          </section>
        </div>
      ) : (
        <div className="space-y-4">
          {/* Usage summary & Recent runs */}
          <section className="space-y-1.5">
            <div className={cn("text-[11.5px] font-medium", mutedCls)}>Recent runs</div>
            <p className="detail">
              {threads.filter((t) => t.state === "complete").length} completed ·{" "}
              {totalTokens.toLocaleString()} output tokens
              {hasCost ? ` · $${totalCost.toFixed(4)}` : ""}
            </p>
            {threads
              .filter((t) => t.updated)
              .sort((a, b) => b.updated! - a.updated!)
              .slice(0, 6)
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
            {recentEvents.slice(0, 4).map((e) => (
              <p key={e.id} className={cn("px-1 text-[11.5px]", mutedCls)}>
                {e.source} · {e.summary}
              </p>
            ))}
            {!threads.some((t) => t.updated) && !recentEvents.length ? (
              <p className={cn("text-[12px]", mutedCls)}>No activity recorded yet.</p>
            ) : null}
          </section>

          {/* Audit Log */}
          <section className="space-y-2 border-t pt-3.5" style={{ borderColor: "var(--fd-border)" }}>
            <div className="flex items-center justify-between gap-2">
              <span className={cn("text-[11.5px] font-medium", mutedCls)}>
                Audit log · <span className="font-mono">{auditEntries.length}</span>
              </span>
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() => onExportAudit("json", false)}
                  className="fd-pill py-0.5 text-[10.5px]"
                  title="Copy JSON audit log"
                >
                  JSON
                </button>
                <button
                  type="button"
                  onClick={() => onExportAudit("csv", false)}
                  className="fd-pill py-0.5 text-[10.5px]"
                  title="Copy CSV audit log (Team plan)"
                >
                  CSV
                </button>
                <button
                  type="button"
                  aria-label="Download JSON audit"
                  onClick={() => onExportAudit("json", true)}
                  className="fd-icon-btn h-6 w-6"
                  title="Download JSON file"
                >
                  <Icon name="download" className="h-3 w-3" />
                </button>
              </div>
            </div>
            <p className={cn("text-[11.5px]", mutedCls)}>
              Tamper-evident SHA-256 log of locks, handoffs, and checks.
            </p>
            {auditEntries.length === 0 ? (
              <p className={cn("text-[12px]", mutedCls)}>No audit entries recorded yet.</p>
            ) : (
              <ul className="space-y-1.5 text-[11.5px]">
                {auditEntries.slice(0, 12).map((entry) => (
                  <li key={entry.id} className="space-y-0.5 px-1 py-0.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-mono text-[11px] font-medium">{entry.action}</span>
                      <span className={cn("font-mono text-[10.5px]", mutedCls)}>
                        #{entry.seq} · {entry.hash.slice(0, 8)}
                      </span>
                    </div>
                    <div className={cn("truncate text-[11px]", mutedCls)}>
                      {entry.actor}: {entry.summary}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
