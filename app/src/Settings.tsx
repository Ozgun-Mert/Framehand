// Settings in the middle of the window, its sections at the left (plan M9 3.8).
import { AudioLines, Bot, Clapperboard, Folder, Sparkles, X } from "lucide-react";
import { ReactNode, useEffect, useRef, useState } from "react";
import { api, CliInfo, errText, Settings } from "./api";
import { refreshSidebar } from "./store";

type Section = "agents" | "projects" | "export" | "speech" | "generation";
const SECTIONS: { id: Section; label: string; icon: ReactNode }[] = [
  { id: "agents", label: "Agents", icon: <Bot size={16} /> },
  { id: "projects", label: "Projects folder", icon: <Folder size={16} /> },
  { id: "export", label: "Export and playback", icon: <Clapperboard size={16} /> },
  { id: "speech", label: "Speech and voices", icon: <AudioLines size={16} /> },
  { id: "generation", label: "Generation", icon: <Sparkles size={16} /> },
];

export default function SettingsView({ close }: { close: () => void }) {
  const [section, setSection] = useState<Section>("agents");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.focus(), []);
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
    try { setS(await api.setProjectsDir(dir)); setMsg("Saved."); refreshSidebar(); } catch (e) { setMsg(errText(e)); }
  };

  return (
    <div className="shade" onPointerDown={(e) => { if (e.target === e.currentTarget) close(); }}
      onKeyDown={(e) => { if (e.key === "Escape") close(); }}>
      <div className="settings" role="dialog" aria-modal="true" aria-label="Settings" tabIndex={-1} ref={box}>
        <nav>
          <h2>Settings</h2>
          {SECTIONS.map((x) => <button key={x.id} className={"side-button" + (section === x.id ? " on" : "")} aria-current={section === x.id || undefined} onClick={() => setSection(x.id)}>{x.icon} {x.label}</button>)}
        </nav>
        <div className="settings-body">
          <button className="icon close" title="Close (Esc)" aria-label="Close" onClick={close}><X size={17} /></button>
          <h1>{SECTIONS.find((x) => x.id === section)!.label}</h1>
          {section === "agents" && (
            <>
      <div className="block">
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
      </div>
            </>
          )}
          {section === "projects" && (
            <>
      <p className="muted">Projects in this folder show in the sidebar by themselves. Any other folder can be a project too: add it with the button next to “Projects”.</p>
      <div className="row">
        <input value={dir} onChange={(e) => setDir(e.target.value)} />
        <button className="primary" disabled={!s || dir === s.projects_dir} onClick={save}>Save</button>
      </div>
      {msg && <p className="muted">{msg}</p>}
            </>
          )}
          {section === "export" && (
            <>
      <div className="block">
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
      </div>
            </>
          )}
          {section === "speech" && (
            <>
      <div className="block">
        <p className="muted">Captions use whisper. Its model downloads the first time you caption a video.
          Voices use Kokoro, which comes with Framehand.</p>
      </div>
            </>
          )}
          {section === "generation" && (
            <>
      <div className="block">
        <p className="muted">Agents can make clips and pictures with Higgsfield, using your own Higgsfield
          subscription. Framehand never sees your Higgsfield login: you sign in once inside Claude Code or Codex.
          docs/TRY-IT.md, section 8, shows how.</p>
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
      </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
