import { useState, type FormEvent } from "react";
import type { SwarmSnapshot } from "../../lib/daemon";
import { cn } from "../../lib/format";
import { Icon } from "../icons";
import { folderName, formatAge, type RailThemeClasses } from "./types";

interface SwarmPanelProps {
  theme: RailThemeClasses;
  snapshot: SwarmSnapshot;
  activeRepoRoot: string | null;
  onSetMode: (mode: "hitl" | "autonomous") => void;
  onReleaseLock: (lockId: string) => void;
  onPostNote: (projectPath: string, kind: string, body: string) => void;
  onVerifyHandoff: (projectPath: string, command: string, handoffId?: string) => void;
  onFlash: (msg: string) => void;
}

const MCP_SNIPPET = JSON.stringify(
  { mcpServers: { formadeck: { url: "http://127.0.0.1:17779/mcp" } } },
  null,
  2,
);

export function SwarmPanel({
  theme,
  snapshot,
  activeRepoRoot,
  onSetMode,
  onReleaseLock,
  onPostNote,
  onVerifyHandoff,
  onFlash,
}: SwarmPanelProps) {
  const { borderCls, divideCls, mutedCls, subtleBg, hoverBg, accentText } = theme;
  const [showMcp, setShowMcp] = useState(false);
  const [noteKind, setNoteKind] = useState<"finding" | "decision" | "warning">("finding");
  const [noteBody, setNoteBody] = useState("");
  const [verifyCmd, setVerifyCmd] = useState("npm test");

  const handlePost = (e: FormEvent) => {
    e.preventDefault();
    if (!noteBody.trim()) return;
    onPostNote(activeRepoRoot ?? "", noteKind, noteBody.trim());
    setNoteBody("");
  };

  const copyConfig = () => {
    void navigator.clipboard
      ?.writeText(MCP_SNIPPET)
      .then(() => onFlash("Copied formadeck-mcp config"))
      .catch(() => onFlash("Clipboard blocked — copy manually"));
  };

  return (
    <div data-testid="swarm-panel" className={cn("divide-y", divideCls)}>
      {/* Operating Mode: In-the-Loop vs Autonomous / AFK */}
      <section className="space-y-2 px-3 py-2.5">
        <div className="flex items-center justify-between">
          <span className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
            Swarm Mode
          </span>
          <button
            type="button"
            onClick={() => setShowMcp((v) => !v)}
            className={cn("text-[11.5px] font-medium hover:underline", accentText)}
          >
            {showMcp ? "Hide MCP setup" : "Connect agents (MCP)"}
          </button>
        </div>

        <div className="switcher mb-0">
          <button
            type="button"
            data-testid="swarm-mode-hitl"
            aria-pressed={snapshot.mode === "hitl"}
            onClick={() => onSetMode("hitl")}
          >
            In-the-Loop
          </button>
          <button
            type="button"
            data-testid="swarm-mode-autonomous"
            aria-pressed={snapshot.mode === "autonomous"}
            onClick={() => onSetMode("autonomous")}
          >
            Autonomous (AFK)
          </button>
        </div>
        <p className={cn("text-[11.5px] leading-snug", mutedCls)}>
          {snapshot.mode === "autonomous"
            ? "Questions with fallback defaults auto-resolve and log to Audit."
            : "All agent questions wait for your reply in the Attention Queue."}
        </p>

        {showMcp ? (
          <div className={cn("space-y-1.5 rounded-md border p-2", borderCls, subtleBg)}>
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <code className="truncate font-mono">{snapshot.endpoint}</code>
              <button
                type="button"
                onClick={copyConfig}
                className={cn("shrink-0 font-medium hover:underline", accentText)}
              >
                Copy JSON
              </button>
            </div>
            <pre className="overflow-x-auto font-mono text-[10.5px] leading-snug opacity-85">
              {MCP_SNIPPET}
            </pre>
            <p className={cn("text-[11px]", mutedCls)}>
              Tools: claim_files, release_files, list_locks, post_note, read_blackboard, ask_human, delegate_handoff, verify_task
            </p>
          </div>
        ) : null}
      </section>

      {/* Active File-Claim Locks */}
      <section className="space-y-1.5 px-3 py-2.5">
        <div className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          File Locks ({snapshot.locks.length})
        </div>
        {snapshot.locks.length === 0 ? (
          <p className={cn("text-[12px]", mutedCls)}>
            No active file locks. Agents call <code>claim_files</code> to prevent overwrites.
          </p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {snapshot.locks.map((lock) => (
              <li key={lock.id} className="flex items-start justify-between gap-2 py-1.5">
                <div className="min-w-0">
                  <div className="truncate text-[12px] font-semibold">
                    {lock.ownerAgent}
                    <span className={cn("font-normal", mutedCls)}>
                      {" "}· {lock.projectPath ? folderName(lock.projectPath) : "workspace"}
                    </span>
                  </div>
                  <div className={cn("truncate font-mono text-[11px]", mutedCls)}>
                    {lock.files.join(", ")}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => onReleaseLock(lock.id)}
                  className={cn("shrink-0 text-[11px] hover:text-[#ff6b7a]", mutedCls)}
                >
                  Release
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* Shared Blackboard */}
      <section className="space-y-2 px-3 py-2.5">
        <div className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Shared Blackboard ({snapshot.notes.length})
        </div>
        <form onSubmit={handlePost} className="space-y-1.5">
          <div className="flex gap-1.5">
            <select
              aria-label="Note kind"
              value={noteKind}
              onChange={(e) => setNoteKind(e.target.value as "finding" | "decision" | "warning")}
              className={cn("rounded border px-1.5 py-1 text-[11.5px]", borderCls)}
            >
              <option value="finding">Finding</option>
              <option value="decision">Decision</option>
              <option value="warning">Warning</option>
            </select>
            <input
              aria-label="Blackboard note"
              placeholder="Share context with agents…"
              value={noteBody}
              onChange={(e) => setNoteBody(e.target.value)}
              className={cn("min-w-0 flex-1 rounded border px-2 py-1 text-[12px]", borderCls)}
            />
            <button type="submit" disabled={!noteBody.trim()} className="primary">
              Post
            </button>
          </div>
        </form>

        {snapshot.notes.length === 0 ? (
          <p className={cn("text-[12px]", mutedCls)}>
            No blackboard notes yet. Decisions and warnings posted here are visible to all agents.
          </p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {snapshot.notes.slice(0, 12).map((n) => (
              <li key={n.id} className="space-y-0.5 py-1.5 text-[12px]">
                <div className="flex items-center justify-between gap-2">
                  <span>
                    <strong className="font-semibold">{n.authorAgent}</strong>{" "}
                    <span className={cn("font-mono text-[10.5px] uppercase", accentText)}>
                      {n.kind}
                    </span>
                  </span>
                  <span className={cn("font-mono text-[10.5px]", mutedCls)}>
                    {formatAge(Math.max(0, Math.floor((Date.now() - n.createdAtMs) / 1000)))}
                  </span>
                </div>
                <p className="leading-snug">{n.body}</p>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* Handoffs & Verification Gate */}
      <section className="space-y-2 px-3 py-2.5">
        <div className={cn("text-[11px] font-semibold uppercase tracking-wider", mutedCls)}>
          Handoffs &amp; Verify ({snapshot.handoffs.length})
        </div>
        <div className="flex gap-1.5">
          <input
            aria-label="Verify command"
            value={verifyCmd}
            onChange={(e) => setVerifyCmd(e.target.value)}
            placeholder="npm test"
            className={cn("min-w-0 flex-1 rounded border px-2 py-1 font-mono text-[11.5px]", borderCls)}
          />
          <button
            type="button"
            disabled={!verifyCmd.trim()}
            onClick={() => onVerifyHandoff(activeRepoRoot ?? "", verifyCmd.trim())}
            className={cn("rounded border px-2.5 py-1 text-[12px] font-medium", borderCls, hoverBg)}
          >
            <span className="inline-flex items-center gap-1">
              <Icon name="check" className="h-3 w-3" />
              Verify
            </span>
          </button>
        </div>

        {snapshot.handoffs.length === 0 ? (
          <p className={cn("text-[12px]", mutedCls)}>
            No queued handoffs. Agents delegate work via <code>delegate_handoff</code>.
          </p>
        ) : (
          <ul className={cn("divide-y", divideCls)}>
            {snapshot.handoffs.slice(0, 10).map((h) => (
              <li key={h.id} className="space-y-1 py-1.5 text-[12px]">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold">
                    {h.fromAgent} → {h.toAgent}
                  </span>
                  <span
                    className={cn(
                      "font-mono text-[10.5px] uppercase",
                      h.status === "verified"
                        ? "text-[#34d399]"
                        : h.status === "failed"
                          ? "text-[#ff6b7a]"
                          : accentText,
                    )}
                  >
                    {h.status}
                  </span>
                </div>
                <p className="leading-snug">{h.spec}</p>
                {h.receipt ? (
                  <div className={cn("font-mono text-[10.5px]", mutedCls)}>
                    Receipt {h.receipt.hash.slice(0, 10)} · exit {h.receipt.exitCode}
                  </div>
                ) : h.verifyCmd ? (
                  <button
                    type="button"
                    onClick={() => onVerifyHandoff(h.projectPath, h.verifyCmd!, h.id)}
                    className={cn("text-[11.5px] hover:underline", accentText)}
                  >
                    Run `{h.verifyCmd}`
                  </button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
