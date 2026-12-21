// Media bin and source monitor: import files, look through one, mark in and
// out, and put it on the timeline at the playhead.
import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errText, MediaRecord } from "../api";

interface Props {
  project: string;
  video: string;
  media: MediaRecord[];
  reload: () => void;
  playhead: number;
  fps: number;
  track: string | null;
  trackKind: (id: string) => "video" | "audio" | undefined;
  onDone: (msg: string) => void;
}

const thumbs = new Map<string, string>();

function Thumb({ project, m }: { project: string; m: MediaRecord }) {
  const key = `${project}|${m.id}`;
  const [src, setSrc] = useState(thumbs.get(key) ?? "");
  useEffect(() => {
    if (src || !m.info.width) return;
    const at = m.kind === "video" ? Math.min(1, (m.info.duration_secs ?? 0) / 2) : 0;
    api.mediaFrame(project, m.id, at, 96).then((u) => { thumbs.set(key, u); setSrc(u); }).catch(() => {});
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  if (m.kind === "audio") return <div className="thumb audio">♪</div>;
  return src ? <img className="thumb" src={src} alt="" /> : <div className="thumb" />;
}

function secsLabel(s?: number) {
  if (s === undefined) return "";
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(1).padStart(4, "0")}`;
}

export default function MediaBin(p: Props) {
  const [sel, setSel] = useState<string | null>(null);
  const [license, setLicense] = useState("own");
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const m = p.media.find((x) => x.id === sel) ?? null;

  const importFiles = async () => {
    setError("");
    const picked = await open({ multiple: true, title: "Import media" });
    const paths = !picked ? [] : Array.isArray(picked) ? picked : [picked];
    for (const path of paths) {
      setBusy(`Importing ${path.split(/[\\/]/).pop()}…`);
      try { await api.tool(p.project, "media_import", { path, license: license.trim() || undefined }); }
      catch (e) { setError(errText(e)); }
    }
    setBusy("");
    p.reload();
  };

  return (
    <div className="bin">
      <div className="row">
        <button className="primary" onClick={importFiles}>Import</button>
        <input title="Recorded with each file you import (RULES 16)" placeholder="license" value={license}
          onChange={(e) => setLicense(e.target.value)} style={{ width: 90 }} />
      </div>
      {busy && <p className="muted small">{busy}</p>}
      {error && <p className="error small">{error}</p>}
      <ul className="bin-list">
        {p.media.map((x) => (
          <li key={x.id} className={x.id === sel ? "on" : ""} onClick={() => setSel(x.id)}
            draggable onDragStart={(e) => e.dataTransfer.setData("text/framehand-media", x.id)}>
            <Thumb project={p.project} m={x} />
            <div>
              <div className="name">{x.name}</div>
              <div className="muted small">{x.kind} {secsLabel(x.info.duration_secs)} {x.license ? `· ${x.license}` : "· no license"}{x.proxy ? " · proxy" : ""}</div>
            </div>
          </li>
        ))}
        {p.media.length === 0 && <li className="muted small">No media yet. Import video, audio, pictures or SVG.</li>}
      </ul>
      {m && m.kind === "video" && !m.proxy && (m.info.height ?? 0) > 720 && (
        <button title="A small copy for smooth playback; exports still use the original"
          onClick={async () => { try { setBusy("Making a proxy in the background…"); await api.tool(p.project, "media_proxy", { media: m.id }); } catch (e) { setError(errText(e)); } }}>
          Make proxy for smooth playback
        </button>
      )}
      {m && <Source {...p} m={m} />}
    </div>
  );
}

function Source(p: Props & { m: MediaRecord }) {
  const { m } = p;
  const len = m.info.duration_secs ?? 0;
  const [t, setT] = useState(0);
  const [inS, setIn] = useState(0);
  const [outS, setOut] = useState<number | null>(null);
  const [img, setImg] = useState("");
  const [error, setError] = useState("");
  useEffect(() => { setT(0); setIn(0); setOut(null); }, [m.id]);
  useEffect(() => {
    if (!m.info.width) { setImg(""); return; }
    const h = setTimeout(() => api.mediaFrame(p.project, m.id, t, 320).then(setImg).catch((e) => setError(errText(e))), 80);
    return () => clearTimeout(h);
  }, [m.id, t]); // eslint-disable-line react-hooks/exhaustive-deps

  const put = async (insert: boolean) => {
    setError("");
    const kind = m.kind === "audio" ? "audio" : "video";
    const track = p.track && p.trackKind(p.track) === kind ? p.track : undefined;
    const end = outS ?? (len || undefined);
    const args: Record<string, unknown> = { video: p.video, media: m.id, at: p.playhead, insert };
    if (track) args.track = track;
    if (len) { args.source_start = `${inS}s`; }
    if (end !== undefined && end > inS) args.duration = `${(end - inS).toFixed(3)}s`;
    else if (!len) args.duration = `${5}s`;
    try { p.onDone(await api.tool(p.project, "clip_add", args)); } catch (e) { setError(errText(e)); }
  };

  return (
    <div className="source">
      <h3>Source: {m.name}</h3>
      <div className="source-view">{img ? <img src={img} alt="" /> : <span className="muted small">{m.kind === "audio" ? "Audio" : "…"}</span>}</div>
      {len > 0 && (
        <>
          <input type="range" min={0} max={len} step={0.04} value={t} onChange={(e) => setT(Number(e.target.value))} />
          <div className="row small">
            <span className="mono">{secsLabel(t)}</span>
            <button onClick={() => setIn(t)}>Mark in</button>
            <button onClick={() => setOut(t)}>Mark out</button>
            <span className="muted">in {secsLabel(inS)} · out {secsLabel(outS ?? len)}</span>
          </div>
        </>
      )}
      <div className="row">
        <button onClick={() => put(false)} title="Replace what's under the playhead">Overwrite</button>
        <button onClick={() => put(true)} title="Push later items back">Insert</button>
      </div>
      {error && <p className="error small">{error}</p>}
    </div>
  );
}
