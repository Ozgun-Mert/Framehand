import { useEffect, useState } from "react";
import { api, CliInfo, errText, Settings } from "./api";

export default function SettingsView() {
  const [s, setS] = useState<Settings | null>(null);
  const [dir, setDir] = useState("");
  const [clis, setClis] = useState<CliInfo[] | null>(null);
  const [msg, setMsg] = useState("");

  useEffect(() => {
    api.settings().then((x) => { setS(x); setDir(x.projects_dir); });
    api.clis().then(setClis);
  }, []);

  const save = async () => {
    try { setS(await api.setProjectsDir(dir)); setMsg("Saved."); } catch (e) { setMsg(errText(e)); }
  };

  return (
    <div className="page">
      <h1>Settings</h1>
      <h2>Agents</h2>
      <section className="card">
        <p className="muted">Framehand drives the official Claude Code and Codex programs you signed in to. It never sees your login.</p>
        {clis === null ? <p className="muted">Looking…</p> : (
          <ul className="clis">
            {clis.map((c) => (
              <li key={c.cli}>
                <strong>{c.label}</strong>{" "}
                {c.path ? <span>{c.version ?? "found"} <span className="muted">({c.path})</span></span>
                  : <span className="error">not found. Install it, sign in to it in a terminal, then reopen Framehand.</span>}
              </li>
            ))}
          </ul>
        )}
      </section>
      <h2>Projects folder</h2>
      <section className="card row">
        <input value={dir} onChange={(e) => setDir(e.target.value)} />
        <button className="primary" disabled={!s || dir === s.projects_dir} onClick={save}>Save</button>
      </section>
      {msg && <p className="muted">{msg}</p>}
      <h2>Speech and voices</h2>
      <section className="card">
        <p className="muted">Captions use whisper. Its model downloads the first time you caption a video.
          Voices use Kokoro, a separate program; see docs/TRY-IT.md for setting it up.</p>
      </section>
    </div>
  );
}
