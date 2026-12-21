import { useEffect, useState } from "react";
import { api, errText, ProjectEntry } from "./api";
import type { Route } from "./App";

export default function Home({ go }: { go: (r: Route) => void }) {
  const [list, setList] = useState<ProjectEntry[] | null>(null);
  const [dir, setDir] = useState("");
  const [name, setName] = useState("");
  const [aspect, setAspect] = useState("landscape");
  const [fps, setFps] = useState(30);
  const [error, setError] = useState("");

  const load = () => {
    api.projects().then(setList).catch((e) => setError(errText(e)));
    api.settings().then((s) => setDir(s.projects_dir));
  };
  useEffect(load, []);

  const create = async () => {
    setError("");
    try {
      const path = await api.createProject(name, aspect, fps);
      go({ page: "project", project: path });
    } catch (e) {
      setError(errText(e));
    }
  };

  return (
    <div className="page">
      <h1>Projects</h1>
      <p className="muted">In {dir}</p>
      <section className="card row">
        <input placeholder="New project name" value={name} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && name.trim() && create()} />
        <select value={aspect} onChange={(e) => setAspect(e.target.value)}>
          <option value="landscape">Landscape 1920×1080</option>
          <option value="vertical">Vertical 1080×1920</option>
          <option value="square">Square 1080×1080</option>
        </select>
        <select value={fps} onChange={(e) => setFps(Number(e.target.value))}>
          {[24, 25, 30, 50, 60].map((f) => <option key={f} value={f}>{f} fps</option>)}
        </select>
        <button className="primary" disabled={!name.trim()} onClick={create}>Create</button>
      </section>
      {error && <p className="error">{error}</p>}
      {list === null ? <p className="muted">Loading…</p> : list.length === 0 ? (
        <p className="muted">No projects yet. Make one above.</p>
      ) : (
        <ul className="grid">
          {list.map((p) => (
            <li key={p.path} className="card tile" onClick={() => go({ page: "project", project: p.path })}>
              <strong>{p.name}</strong>
              <span className="muted">{p.videos} video{p.videos === 1 ? "" : "s"} · {p.format}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
