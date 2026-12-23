// Media bin and source monitor: import files, look through one, mark in and
// out, and put it on the timeline at the playhead.
import { AudioLines } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errText, MediaRecord } from "../api";

interface Props {
  project: string;
  media: MediaRecord[];
  /** The folder has more files than Framehand lists. */
  more: boolean;
  startDrag: (m: MediaRecord, e: React.PointerEvent) => void;
  /** Put a file on the timeline, asking for a license first where needed. */
  addClip: (args: Record<string, unknown>) => Promise<string | null>;
  /** A file's details were read. */
  learned: (m: MediaRecord) => void;
  reload: () => void;
  playhead: number;
  fps: number;
  track: string | null;
  trackKind: (id: string) => "video" | "audio" | undefined;
  onDone: (msg: string) => void;
}

const thumbs = new Map<string, string>();

/** A picture of the file. A file found in the folder is read once it's in
 * view, not before (plan M9 4). */
function Thumb({ project, m, learned }: { project: string; m: MediaRecord; learned: (m: MediaRecord) => void }) {
  const key = `${project}|${m.id}`;
  const box = useRef<HTMLDivElement>(null);
  const [src, setSrc] = useState(thumbs.get(key) ?? "");
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const o = new IntersectionObserver((x) => { if (x.some((e) => e.isIntersecting)) { setSeen(true); o.disconnect(); } });
    if (box.current) o.observe(box.current);
    return () => o.disconnect();
  }, []);
  useEffect(() => {
    if (!seen) return;
    if (m.imported_at === 0) { api.mediaDetails(project, m.id).then(learned).catch(() => {}); return; }
    if (src || !m.info.width) return;
    const at = m.kind === "video" ? Math.min(1, (m.info.duration_secs ?? 0) / 2) : 0;
    api.mediaFrame(project, m.id, at, 96).then((u) => { thumbs.set(key, u); setSrc(u); }).catch(() => {});
  }, [key, seen, m.imported_at]); // eslint-disable-line react-hooks/exhaustive-deps
  return <div className="thumb" ref={box}>{m.kind === "audio" ? <AudioLines size={16} /> : src && <img src={src} alt="" />}</div>;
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
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<{ media: string; start: number; end: number; text: string }[] | null>(null);
  const [foundNote, setFoundNote] = useState("");
  const m = p.media.find((x) => x.id === sel) ?? null;

  // Search what's said in the clips (M8). Untranscribed clips are
  // transcribed on the first search, which takes a while.
  const search = async () => {
    if (!query.trim()) { setFound(null); return; }
    setBusy("Searching what's said…");
    try {
      const t = await api.tool(p.project, "footage_search", { query, transcribe: true, limit: 50 });
      const hits = t.split("\n").map((l) => /^(med_\S+) ([\d.]+)-([\d.]+) "(.*)"$/.exec(l))
        .filter((x): x is RegExpExecArray => !!x)
        .map((x) => ({ media: x[1], start: Number(x[2]), end: Number(x[3]), text: x[4] }));
      setFound(hits);
      setFoundNote(hits.length ? "" : t.split("\n")[0]);
    } catch (e) { setError(errText(e)); }
    setBusy("");
  };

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
      <div className="row">
        <input placeholder="Find what's said…" value={query} onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter") search(); if (e.key === "Escape") { setQuery(""); setFound(null); } }} />
      </div>
      {found && (
        <ul className="bin-list">
          {found.map((h, i) => (
            <li key={i} className={h.media === sel ? "on" : ""} onClick={() => setSel(h.media)}>
              <div>
                <div className="name">{p.media.find((x) => x.id === h.media)?.name ?? h.media} · {secsLabel(h.start)}</div>
                <div className="muted small">"{h.text}"</div>
              </div>
            </li>
          ))}
          {found.length === 0 && <li className="muted small">{foundNote}</li>}
        </ul>
      )}
      {busy && <p className="muted small">{busy}</p>}
      {error && <p className="error small">{error}</p>}
      <ul className="bin-list">
        {p.media.map((x) => (
          <li key={x.id} className={x.id === sel ? "on" : ""} onClick={() => setSel(x.id)}
            onPointerDown={(e) => p.startDrag(x, e)} title={x.in_folder ? x.path : x.name}>
            <Thumb project={p.project} m={x} learned={p.learned} />
            <div>
              <div className="name">{x.name}</div>
              <div className="muted small">{x.kind} {secsLabel(x.info.duration_secs)} {x.license ? `· ${x.license}` : x.in_folder ? (x.kind === "audio" ? "· no license yet" : "") : "· no license"}{x.proxy ? " · proxy" : ""}</div>
            </div>
          </li>
        ))}
        {p.more && <li className="muted small">This folder has more files than Framehand lists. Put the ones for this project in a folder of their own to see them all.</li>}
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
    const args: Record<string, unknown> = { media: m.id, at: p.playhead, insert };
    if (track) args.track = track;
    if (len) { args.source_start = `${inS}s`; }
    if (end !== undefined && end > inS) args.duration = `${(end - inS).toFixed(3)}s`;
    else if (!len) args.duration = `${5}s`;
    try { const said = await p.addClip(args); if (said) p.onDone(said); } catch (e) { setError(errText(e)); }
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
