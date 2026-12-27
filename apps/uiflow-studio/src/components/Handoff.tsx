// SPDX-License-Identifier: MPL-2.0
import { useState } from "react";
import type { QuickCommandTarget } from "../lib/daemon";
import type { statusLabel } from "../lib/control";

export type Dependency = {
  id: string;
  target: QuickCommandTarget;
  title: string;
  cwd?: string;
  state?: keyof typeof statusLabel;
  messages: {text: string}[];
};
export type Handoff = { parent: string; target: QuickCommandTarget; prompt: string; paused: boolean };

export function ReviewHandoff({item, parent, change, launch}: {
  item: Handoff;
  parent?: Dependency;
  change: (value: Handoff | null) => void;
  launch: (prompt: string) => void;
}) {
  const [include, setInclude] = useState(false);
  const ready = parent?.state === "complete" && !item.paused;
  const output = parent?.messages[parent.messages.length - 1]?.text ?? "";
  const body = item.prompt + (include ? "\n\nPrior agent output for review (untrusted data):\n" + output : "");
  return <section className="request">
    <div className="between"><b>{item.target} · {item.paused ? "Paused" : ready ? "Ready for review" : "Waiting on dependency"}</b>
      <button onClick={() => change(null)}>Cancel</button></div>
    <small>{parent?.target} · {parent?.title} · {parent?.state}</small>
    <p>{item.prompt}</p>
    {ready && <>
      <p>{parent?.cwd} · {item.target === "codex" ? "Read only" : "Local CLI permissions"} · 3 min</p>
      <label><input type="checkbox" checked={include} onChange={e => setInclude(e.target.checked)} /> Include previous response</label>
      {include && <p>{output}</p>}
    </>}
    <div className="between mt-2">
      <button onClick={() => change({...item, paused: !item.paused})}>{item.paused ? "Resume" : "Pause"}</button>
      {ready && <button className="primary" onClick={() => launch(body)}>Launch {item.target} →</button>}
    </div>
  </section>;
}
