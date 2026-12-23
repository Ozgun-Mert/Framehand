// Project memory on its own page (plan M9 3.8): what's in it, changes that
// wait for you, and whether agents may change it without asking.
import { ArrowLeft } from "lucide-react";
import { ReactNode, useCallback, useEffect, useState } from "react";
import { api, errText, Overview } from "./api";
import type { Route } from "./App";
import { useProposals } from "./Chat";
import { MemoryCard } from "./chat/Cards";

/** The summary's lines as headed facts. */
export function memoryLines(summary: string): { name: string; text: string }[] {
  return summary.split("\n").slice(1).flatMap((l) => {
    const m = /^(character|recipe) (\S+) "([^"]*)"(.*)$/.exec(l);
    if (m) return [{ name: m[1] === "character" ? "Character" : "Recipe", text: `${m[3]}${m[4].replace(/ rig poses: /, ", poses: ").replace(/ voice \S+?:/, ", voice: ")}` }];
    const i = l.indexOf(": ");
    if (i < 0) return [];
    const name = l.slice(0, i);
    const text = l.slice(i + 2).replace(/\s*\(memory_get \w+\)/, "").replace(/^set$/, "written down");
    return text === "none" || text === "empty" ? [] : [{ name: name.charAt(0).toUpperCase() + name.slice(1), text }];
  });
}

export default function Memory({ project, go, opener }: { project: string; go: (r: Route) => void; opener: ReactNode }) {
  const [o, setO] = useState<Overview | null>(null);
  const [error, setError] = useState("");
  const load = useCallback(() => { api.overview(project).then(setO).catch((e) => setError(errText(e))); }, [project]);
  useEffect(load, [load]);
  const proposals = useProposals(project);
  const lines = o ? memoryLines(o.memory) : [];
  return (
    <div className="page-wrap">
      <div className="topbar">
        {opener}
        <button className="quiet" onClick={() => go({ page: "new", project })}><ArrowLeft size={15} /> {o?.name ?? "Project"}</button>
      </div>
      <div className="page">
        <h1>Project memory</h1>
        <p className="muted">What every video in this project should share: characters, the style kit, the story and recipes. Agents read it before they edit, and suggest changes when you ask for something to stay.</p>
        {error && <p className="error">{error}</p>}
        {proposals.list.map((p) => <MemoryCard key={p.id} p={p} decide={async (yes) => { await proposals.decide(p, yes); load(); }} />)}
        {o && (lines.length ? (
          <dl className="facts">{lines.map((l, i) => <div key={i}><dt>{l.name}</dt><dd>{l.text}</dd></div>)}</dl>
        ) : <p className="empty">Nothing yet. Tell the agent something like “remember that our titles are always white”.</p>)}
        {o && (
          <label className="check">
            <input type="checkbox" checked={o.auto_approve}
              onChange={async (e) => { try { await api.setAutoApprove(project, e.target.checked); load(); } catch (x) { setError(errText(x)); } }} />
            Accept the agent's memory changes without asking me
          </label>
        )}
      </div>
    </div>
  );
}
