// SPDX-License-Identifier: MPL-2.0
import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { focusAppWindow, isTauriRuntime, type QuickCommandTarget } from "../lib/daemon";
import { installedAgents } from "../lib/chat";
import { Icon } from "./icons";

const managed = {
  Codex: "codex", Claude: "claude", "Gemini CLI": "gemini", OpenCode: "opencode",
  "GitHub Copilot": "copilot", Cursor: "cursor-agent", Antigravity: "antigravity"
} as const;
const builtins = ["Freebuff", ...Object.keys(managed), "VS Code", "GitHub CLI", "GitHub Desktop", "Antigravity", "Windsurf", "Zed"];
const key = "fd.processWatches";
const valid = (name:string) => /^[\p{L}\p{N} _.-]{1,80}$/u.test(name);
function watches(): string[] {
  try {
    const items: unknown = JSON.parse(localStorage.getItem(key) || "[]");
    return Array.isArray(items) ? items.filter(n => typeof n === "string" && valid(n)).slice(0,32) : [];
  } catch { return []; }
}

export type Inventory = { installed:string[]; running:string[]; extensions:string[] };
const empty:Inventory = {installed:[],running:[],extensions:[]};
export function useTools(enabled:boolean) {
  const [inventory,setInventory] = useState(empty);
  const [custom,setCustom] = useState(watches);
  const [agents,setAgents] = useState<QuickCommandTarget[]>([]);
  const [problem,setProblem] = useState("");
  const [busy,setBusy] = useState(false);
  const scan = useCallback(async () => {
    setBusy(true);
    try {
      const [tools,found] = await Promise.all([
        isTauriRuntime() ? invoke<Inventory>("scan_tools",{watches:custom}) : empty,
        installedAgents(),
      ]);
      setInventory(tools);
      setAgents(found);
      setProblem("");
    } catch {setProblem("Scan failed. Try again in FormaDeck Desktop.");}
    finally {setBusy(false);}
  },[custom]);
  useEffect(() => {
    if (!enabled) return;
    void scan();
    const timer = window.setInterval(scan,30000);
    return () => clearInterval(timer);
  },[enabled,scan]);
  function save(next:string[]) {
    localStorage.setItem(key,JSON.stringify(next));
    setCustom(next);
  }
  return {inventory, custom, agents, save, scan, busy, problem};
}
type Props = {
  tools: ReturnType<typeof useTools>;
  draft: string;
  select: (target:QuickCommandTarget) => void;
  back: () => void;
  github: () => void;
  onManageAgents?: () => void;
};
export function Connections({tools,draft,select,back,github,onManageAgents}:Props) {
  const {inventory,agents,custom,save,scan,busy,problem} = tools;
  const [name,setName] = useState("");
  const [feedback,setFeedback] = useState("");
  const names = [...new Set([...inventory.running,...custom,...builtins])];
  const focus = async (label:string,copy:boolean) => {
    if (copy) {
      try {await navigator.clipboard.writeText(draft);}
      catch { setFeedback("Could not copy. Select the draft manually."); return; }
    }
    const res = await focusAppWindow(label);
    setFeedback((copy ? "Draft copied. " : "") + (res.ok ? "Switched to " + label : res.error || "Window unavailable."));
  };
  return <div className="connections rail-body overflow-y-auto">
    <div className="between"><button className="fd-pill py-0.5" onClick={back}>← Back</button>
      <div className="flex items-center gap-1.5">
        {onManageAgents ? (
          <button className="fd-pill py-0.5" onClick={onManageAgents}>Custom agents</button>
        ) : null}
        <button className="fd-pill py-0.5" onClick={() => void scan()} disabled={busy}><Icon name="refresh" className="h-3 w-3"/>{busy ? "Scanning…" : "Rescan"}</button>
      </div>
    </div>
    <h2>Connections</h2>
    <p className="detail">Chat uses your signed-in CLI. For other apps, copy your draft and switch windows to paste it yourself.</p>
    <form className="watch-form" onSubmit={e => {
      e.preventDefault();
      const item = name.trim().replace(/\.exe$/i,"");
      if (!valid(item) || custom.length >= 32) return setFeedback("Use a process name only, up to 32 watches.");
      if (names.some(n => n.toLowerCase() === item.toLowerCase())) return setFeedback("Already listed.");
      save([...custom,item]); setName(""); setFeedback("Watching " + item);
    }}>
      <input aria-label="Process name" placeholder="Process name, e.g. MyEditor.exe" value={name} onChange={e=>setName(e.target.value)}/>
      <button className="primary" disabled={!name.trim()}>Add app</button>
    </form>
    <p role="status">{problem || feedback}</p>
    {names.map(label => {
      const target = Object.hasOwn(managed,label) ? managed[label as keyof typeof managed] : undefined;
      const cli = target && agents.includes(target);
      const open = inventory.running.includes(label);
      const found = inventory.installed.includes(label);
      const extension = inventory.extensions.includes(label);
      return <div key={label} className="tool-entry">
        <div className="between">
          <div><b>{label}</b><small>{[open && "Running",cli && "Chat CLI detected",!cli && found && "Command found",extension && "Extension found"].filter(Boolean).join(" · ") || "Not detected"}</small></div>
          {cli && <button className="link-action" onClick={() => select(target)}>Use in chat</button>}
          {open && <button onClick={() => void focus(label,Boolean(draft.trim()))}>{draft.trim() ? "Copy & focus" : "Focus"}</button>}
          {label === "GitHub CLI" && found && <button onClick={github}>CI runs</button>}
          {custom.includes(label) && <button onClick={()=>save(custom.filter(n=>n!==label))}>Remove</button>}
        </div>
        {label === "Freebuff" && <small>Open the Freebuff desktop app to focus it. CLI sessions remain interactive.</small>}
        {target && !cli && <small>For chat, install and sign in to the {target} CLI, then rescan.</small>}
      </div>;
    })}
  </div>;
}
