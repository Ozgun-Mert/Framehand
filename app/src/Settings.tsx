import { useEffect, useState } from "react";
import { api, CliInfo, errText, Settings } from "./api";

export default function SettingsView() {
  const [s, setS] = useState<Settings | null>(null);
  const [dir, setDir] = useState("");
  const [clis, setClis] = useState<CliInfo[] | null>(null);
  const [msg, setMsg] = useState("");
  const [found, setFound] = useState<string[] | null>(null);

  useEffect(() => {
    api.settings().then((x) => { setS(x); setDir(x.projects_dir); });
    api.clis().then(setClis);
    api.hardwareFound().then(setFound).catch(() => setFound([]));
  }, []);
  const NAMES: Record<string, string> = { nvenc: "NVIDIA NVENC", amf: "AMD AMF", qsv: "Intel Quick Sync" };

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
      <h2>Exports and playback</h2>
      <section className="card">
        <label className="field">
          <span>Encoder</span>
          <select value={s?.hardware ?? "auto"} onChange={async (e) => setS(await api.setHardware(e.target.value))}>
            <option value="auto">Automatic{found && found.length ? ` (uses ${NAMES[found[0]]})` : found ? " (uses the CPU)" : ""}</option>
            <option value="cpu">CPU (x264 / x265)</option>
            <option value="nvenc">NVIDIA NVENC</option>
            <option value="amf">AMD AMF</option>
            <option value="qsv">Intel Quick Sync</option>
          </select>
        </label>
        <p className="muted small">
          {found === null ? "Testing this PC's graphics card…" : found.length ? `Works here: ${found.map((f) => NAMES[f]).join(", ")}.` : "No graphics card encoder works here, so exports use the CPU."}
          {" "}A choice that doesn't work on a PC falls back to the CPU.
        </p>
        <label className="check">
          <input type="checkbox" checked={s?.playback_proxies ?? true} onChange={async (e) => setS(await api.setPlaybackProxies(e.target.checked))} />
          Play videos from their proxies in the editor (exports always use the originals)
        </label>
      </section>
      <h2>Speech and voices</h2>
      <section className="card">
        <p className="muted">Captions use whisper. Its model downloads the first time you caption a video.
          Voices use Kokoro, which comes with Framehand.</p>
      </section>
      <h2>Generation (Higgsfield)</h2>
      <section className="card">
        <p className="muted">Agents can make clips and pictures with Higgsfield, using your own Higgsfield
          subscription. Framehand never sees your Higgsfield login: you sign in once inside Claude Code or Codex.
          See docs/TRY-IT.md, section 8.</p>
        <label className="field">
          <span>Mode</span>
          <select value={s?.higgsfield_mode || ""} onChange={async (e) => setS(await api.setHiggsfieldMode(e.target.value))}>
            {!s?.higgsfield_mode && <option value="">Not chosen (agents don't use Higgsfield)</option>}
            <option value="off">Off (agents make videos with Framehand's own tools)</option>
            <option value="ask">Ask me before each generation</option>
            <option value="auto">Generate without asking</option>
          </select>
        </label>
        <p className="muted small">
          {s?.higgsfield_mode === "auto" ? "Agents generate without asking, and each generation spends your Higgsfield credits."
            : s?.higgsfield_mode === "ask" ? "Each generation shows its prompt in the chat with Allow and Deny."
            : "Until you pick a mode, agents make every video with Framehand's own tools, without Higgsfield."}
        </p>
      </section>
    </div>
  );
}
