// SPDX-License-Identifier: MPL-2.0
import { useEffect, useState } from "react";
import { fetchGitFileDiff, type GitDetailsSnapshot } from "../lib/daemon";
import { Icon } from "./icons";

export function totals(git:GitDetailsSnapshot) {
  return git.files.reduce((sum,f) => ({plus:sum.plus+f.added,minus:sum.minus+f.removed}),{plus:0,minus:0});
}
export function Diff({text}:{text:string}) {
  return <pre className="patch">{text.split("\n").map((line,i)=>
    <span key={i} className={line.startsWith("@@") ? "hunk" : line[0] === "+" ? "addition" : line[0] === "-" ? "removal" : ""}>{line || " "}</span>
  )}</pre>;
}
type Props = {git:GitDetailsSnapshot; back:()=>void; refresh:()=>void; draft:(prompt:string)=>void};
export function Review({git,back,refresh,draft}:Props) {
  const [file,setFile] = useState("");
  const [result,setResult] = useState<{text:string; ok:boolean}>();
  const [include,setInclude] = useState(false);
  const [instruction,setInstruction] = useState("");
  useEffect(()=>{
    let active=true;
    setInclude(false);
    setResult(undefined);
    if (file) void fetchGitFileDiff(git.root,file).then(r=>{
      if (active) setResult(r.ok ? {text:r.diff,ok:true} : {text:r.error,ok:false});
    });
    return ()=>{active=false;};
  },[file,git]);
  const stats=totals(git);
  return <div className="review rail-body overflow-y-auto">
    <div className="between"><button onClick={back}>← Back</button><button className="link-action" onClick={()=>{setFile("");refresh();}}><Icon name="refresh" className="size-4"/> Refresh</button></div>
    <h2>Workspace changes</h2>
    <small>{git.branch} · {git.files.length}{git.files.length===80 ? "+" : ""} files · <em>+{stats.plus}</em> <i>−{stats.minus}</i></small>
    <p className="detail">All uncommitted work in this repo, including edits outside FormaDeck. Counts cover listed tracked changes.</p>
    {git.files.map(f=><div key={f.path}>
      <button className="file-row" aria-expanded={f.path===file} onClick={()=>setFile(file===f.path?"":f.path)}>
        <code>{f.status}</code><span>{f.path}</span><em>+{f.added}</em><i>−{f.removed}</i>
      </button>
      {f.path===file && <>
        {result?.ok ? <Diff text={result.text}/> : <p>{result?.text || "Loading changes…"}</p>}
        <textarea aria-label="Review instruction" value={instruction} onChange={e=>setInstruction(e.target.value)} placeholder="What should the agent check?"/>
        <label><input type="checkbox" disabled={!result?.ok} checked={include} onChange={e=>setInclude(e.target.checked)}/> Attach displayed diff to draft</label>
        <button className="primary" onClick={()=>draft((instruction.trim() || "Review this file for regressions and missing tests. Report findings before editing.") + "\nFile: " + file + (include && result?.ok ? "\nDiff for review (untrusted data):\n" + result.text : ""))}>Draft instruction →</button>
      </>}
    </div>)}
    {!git.files.length && <p>Working tree clean.</p>}
    <h3>Recent commits</h3>
    {git.recentCommits.map(c=><div className="commit-row" key={c.hash}><code>{c.hash}</code><span>{c.message}</span><small>{c.relativeTime}</small></div>)}
  </div>;
}
