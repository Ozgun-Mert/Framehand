import { useEffect, useState } from "react";
import { api, errText, Overview, Proposal } from "./api";
import type { Route } from "./App";

export function fmtTime(frames: number, fps: number) {
  const s = fps > 0 ? frames / fps : 0;
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(1).padStart(4, "0")}`;
}

export function Proposals({ project, onChange }: { project: string; onChange?: () => void }) {
  const [list, setList] = useState<Proposal[]>([]);
  const [error, setError] = useState("");
  const load = () => { api.proposals(project).then(setList).catch((e) => setError(errText(e))); };
  useEffect(load, [project]);
  if (list.length === 0 && !error) return null;
  const decide = async (id: string, accept: boolean) => {
    try { await api.decideProposal(project, id, accept); load(); onChange?.(); } catch (e) { setError(errText(e)); }
  };
  return (
    <section className="card">
      <h3>Memory changes the agent proposed</h3>
      {error && <p className="error">{error}</p>}
      {list.map((p) => (
        <div key={p.id} className="proposal">
          <div>
            <strong>{p.id}</strong> {p.reason && <span>{String(p.reason)}</span>}
            <pre>{JSON.stringify(p.change ?? p, null, 1)}</pre>
          </div>
          <div className="row">
            <button className="primary" onClick={() => decide(p.id, true)}>Accept</button>
            <button onClick={() => decide(p.id, false)}>Reject</button>
          </div>
        </div>
      ))}
    </section>
  );
}

export default function Project({ project, go }: { project: string; go: (r: Route) => void }) {
  const [o, setO] = useState<Overview | null>(null);
  const [name, setName] = useState("");
  const [aspect, setAspect] = useState("");
  const [error, setError] = useState("");
  const load = () => { api.overview(project).then(setO).catch((e) => setError(errText(e))); };
  useEffect(load, [project]);

  const create = async () => {
    setError("");
    try {
      const id = await api.createVideo(project, name, aspect || undefined);
      go({ page: "chat", project, video: id });
    } catch (e) { setError(errText(e)); }
  };

  if (!o) return <div className="page">{error ? <p className="error">{error}</p> : <p className="muted">Loading…</p>}</div>;
  return (
    <div className="page">
      <h1>{o.name}</h1>
      <p className="muted">{o.format} · {o.media} media files · {o.path}</p>
      <section className="card row">
        <input placeholder="New video name" value={name} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && name.trim() && create()} />
        <select value={aspect} onChange={(e) => setAspect(e.target.value)}>
          <option value="">Project format</option>
          <option value="landscape">Landscape</option>
          <option value="vertical">Vertical</option>
          <option value="square">Square</option>
        </select>
        <button className="primary" disabled={!name.trim()} onClick={create}>New video</button>
      </section>
      {error && <p className="error">{error}</p>}
      <h2>Videos</h2>
      {o.videos.length === 0 ? <p className="muted">No videos yet.</p> : (
        <ul className="grid">
          {o.videos.map((v) => (
            <li key={v.id} className="card tile" onClick={() => go({ page: "chat", project, video: v.id })}>
              <strong>{v.name}</strong>
              <span className="muted">{v.id} · {v.duration} frames · edit {v.rev}</span>
            </li>
          ))}
        </ul>
      )}
      <h2>Project memory</h2>
      <section className="card">
        <pre className="memory">{o.memory || "Empty. Characters, style kits and recipes show up here."}</pre>
        <label className="check">
          <input type="checkbox" checked={o.auto_approve}
            onChange={async (e) => { await api.setAutoApprove(project, e.target.checked); load(); }} />
          Accept the agent's memory changes without asking me
        </label>
      </section>
      <Proposals project={project} onChange={load} />
    </div>
  );
}
