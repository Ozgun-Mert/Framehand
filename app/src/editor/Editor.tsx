// The manual editor (plan 7.3, M5): media bin, source and program monitors,
// timeline, inspector, colour, mixer and export, with the agent chat docked
// on the side so you can watch it edit live.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, Command, errText, MediaRecord, Timeline as TL } from "../api";
import type { Route } from "../App";
import Chat from "../Chat";
import ColorPanel from "./ColorPanel";
import ExportPanel from "./ExportPanel";
import Inspector from "./Inspector";
import MediaBin from "./MediaBin";
import Mixer from "./Mixer";
import Monitor from "./Monitor";
import Timeline, { rows } from "./Timeline";
import { cmd, duration, findItem, fpsOf } from "./model";

type Tab = "media" | "color" | "mixer" | "export";

export default function Editor({ project, video, go }: { project: string; video: string; go: (r: Route) => void }) {
  const [tl, setTl] = useState<TL | null>(null);
  const [media, setMedia] = useState<MediaRecord[]>([]);
  const [peaks, setPeaks] = useState<Map<string, number[]>>(new Map());
  const asked = useRef(new Set<string>());
  const [playhead, setPlayheadRaw] = useState(0);
  const [playing, setPlaying] = useState<0 | 1 | -1>(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [selTrack, setSelTrack] = useState<string | null>(null);
  const [zoom, setZoom] = useState(4);
  const [tab, setTab] = useState<Tab>("media");
  const [chat, setChat] = useState(false);
  const [note, setNote] = useState("");
  const [templates, setTemplates] = useState<{ id: string; desc: string }[]>([]);
  const [saveAs, setSaveAs] = useState<string | null>(null);
  const loadTemplates = useCallback(() => api.tool(project, "template_list", {}).then((t) =>
    setTemplates(t.split("\n").slice(1).map((l) => { const i = l.indexOf(": "); return { id: l.slice(0, i), desc: l.slice(i + 2) }; }))).catch(() => {}), [project]);
  useEffect(() => { loadTemplates(); }, [loadTemplates]);
  const [error, setError] = useState("");
  const setPlayhead = useCallback((f: number) => setPlayheadRaw(Math.max(0, Math.round(f))), []);

  const load = useCallback(() => api.timeline(project, video).then(setTl).catch((e) => setError(errText(e))), [project, video]);
  const loadMedia = useCallback(() => api.media(project).then(setMedia).catch(() => {}), [project]);
  useEffect(() => { load(); loadMedia(); }, [load, loadMedia]);

  // Agents edit from their own process: follow the revision.
  const rev = tl?.rev;
  useEffect(() => {
    const t = setInterval(() => {
      api.videoState(project, video).then((s) => { if (s.rev !== rev) { load(); loadMedia(); } }).catch(() => {});
    }, 1000);
    return () => clearInterval(t);
  }, [project, video, rev, load, loadMedia]);

  const mediaMap = useMemo(() => new Map(media.map((m) => [m.id, m])), [media]);
  const wantPeaks = useCallback((id: string) => {
    if (asked.current.has(id)) return;
    asked.current.add(id);
    api.mediaPeaks(project, id, 2000).then((p) => setPeaks((old) => new Map(old).set(id, p))).catch(() => {});
  }, [project]);

  const edit = useCallback(async (commands: Command[], label: string) => {
    if (!tl) return;
    setError("");
    // Tell the engine which revisions we saw, so an agent's edit in between
    // is reported instead of overwritten.
    const expect: Record<string, number> = {};
    for (const c of commands) {
      const id = (c.id ?? c.left) as string | undefined;
      const f = id ? findItem(tl, id) : null;
      if (f?.p.item.rev !== undefined && f.p.item.id) expect[f.p.item.id] = f.p.item.rev;
    }
    try {
      setNote(await api.edit(project, video, commands, label, expect));
    } catch (e) {
      const m = errText(e);
      setError(m.includes("changed") ? `${m}. The timeline was reloaded; try again.` : m);
    }
    load();
  }, [tl, project, video, load]);

  const tool = useCallback(async (name: string, args: Record<string, unknown>) => {
    setError("");
    try { setNote(await api.tool(project, name, { video, ...args })); } catch (e) { setError(errText(e)); }
    load();
  }, [project, video, load]);

  const frames = tl ? duration(tl) : 0;
  const fps = tl ? fpsOf(tl) : 30;

  // Keyboard: Space/K play-pause, J/L back/forward, arrows step, S split,
  // Delete (Shift: ripple), Ctrl+Z / Ctrl+Shift+Z undo/redo, +/- zoom.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      if (el.closest("input, textarea, select, [contenteditable]")) return;
      const k = e.key;
      if (k === " " || k === "k" || k === "K") { e.preventDefault(); setPlaying((p) => (k === " " ? (p ? 0 : 1) : 0)); }
      else if (k === "l" || k === "L") setPlaying(1);
      else if (k === "j" || k === "J") setPlaying(-1);
      else if (k === "ArrowLeft") setPlayheadRaw((f) => Math.max(0, f - (e.shiftKey ? Math.round(fps) : 1)));
      else if (k === "ArrowRight") setPlayheadRaw((f) => f + (e.shiftKey ? Math.round(fps) : 1));
      else if (k === "Home") setPlayheadRaw(0);
      else if (k === "End") setPlayheadRaw(Math.max(0, frames - 1));
      else if ((k === "s" || k === "S") && !e.ctrlKey && selected) edit([cmd.split(selected, playhead)], `split ${selected}`);
      else if ((k === "Delete" || k === "Backspace") && selected) { edit([cmd.del(selected, e.shiftKey)], `delete ${selected}`); setSelected(null); }
      else if ((e.ctrlKey || e.metaKey) && (k === "z" || k === "Z")) { e.preventDefault(); tool(e.shiftKey ? "redo" : "undo", {}); }
      else if ((e.ctrlKey || e.metaKey) && (k === "y" || k === "Y")) { e.preventDefault(); tool("redo", {}); }
      else if (k === "+" || k === "=") setZoom((z) => Math.min(40, z * 1.25));
      else if (k === "-") setZoom((z) => Math.max(0.05, z / 1.25));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, playhead, edit, tool, fps, frames]);

  if (!tl) return <div className="page">{error ? <p className="error">{error}</p> : <p className="muted">Loading…</p>}</div>;
  const trackOf = (id: string | null) => (id ? tl.tracks.find((t) => t.id === id) ?? null : null);
  const selTrackObj = trackOf(selTrack) ?? (selected ? findItem(tl, selected)?.track ?? null : null);

  return (
    <div className={"editor" + (chat ? " with-chat" : "")}>
      <div className="ed-bar row">
        <button onClick={() => go({ page: "chat", project, video })}>← Chat view</button>
        <strong>{tl.name}</strong>
        <span className="muted small">{tl.format.width}×{tl.format.height} · {tl.format.fps} fps · edit {tl.rev}</span>
        <span className="spacer" />
        <button onClick={() => tool("undo", {})} title="Ctrl+Z">Undo</button>
        <button onClick={() => tool("redo", {})} title="Ctrl+Shift+Z">Redo</button>
        <button onClick={() => tool("text_add", { text: "Title", at: playhead, duration: Math.round(fps * 3) })}>Add title</button>
        <button onClick={() => tool("shape_add", { kind: "rect", width: 400, height: 120, radius: 12, fill: "#e8743bcc", at: playhead, duration: Math.round(fps * 3) })}>Add box</button>
        <button title="Speech to text with whisper. The model downloads the first time." onClick={() => { setNote("Making captions…"); tool("captions_generate", {}); }}>Captions</button>
        <select value="" title="Put a template at the playhead" onChange={(e) => e.target.value && tool("template_apply", { template: e.target.value, at: playhead })}>
          <option value="">Templates…</option>
          {templates.map((t) => <option key={t.id} value={t.id}>{t.desc}</option>)}
        </select>
        {saveAs === null
          ? <button onClick={() => setSaveAs("")} title="Save this video's titles and graphics as a template">Save as template</button>
          : <input autoFocus placeholder="Template name, Enter to save" value={saveAs} onChange={(e) => setSaveAs(e.target.value)}
              onKeyDown={async (e) => {
                if (e.key === "Escape") setSaveAs(null);
                if (e.key === "Enter" && saveAs.trim()) { await tool("template_save", { name: saveAs.trim() }); setSaveAs(null); loadTemplates(); }
              }} />}
        {tl.format.width > tl.format.height && (
          <button title="A 9:16 copy for Shorts, Reels and TikTok whose footage follows the person on screen"
            onClick={async () => {
              setError(""); setNote("Following the person in each clip…");
              try {
                const t = await api.tool(project, "reframe_vertical", { video });
                const id = t.split(/\s+/).find((w) => w.startsWith("vid_") && w !== video);
                setNote(t);
                if (id) go({ page: "editor", project, video: id });
              } catch (e) { setError(errText(e)); setNote(""); }
            }}>Vertical copy</button>
        )}
        <button className={chat ? "on" : ""} onClick={() => setChat(!chat)}>Agent</button>
      </div>
      <div className="ed-main">
        <section className="ed-left">
          <div className="tabs">
            {(["media", "color", "mixer", "export"] as Tab[]).map((t) => (
              <button key={t} className={tab === t ? "on" : ""} onClick={() => setTab(t)}>
                {{ media: "Media", color: "Colour", mixer: "Mixer", export: "Export" }[t]}
              </button>
            ))}
          </div>
          <div className="tab-body">
            {tab === "media" && <MediaBin project={project} video={video} media={media} reload={() => { loadMedia(); load(); }} playhead={playhead} fps={fps}
              track={selTrackObj?.id ?? null} trackKind={(id) => trackOf(id)?.kind} onDone={(m) => { setNote(m); load(); }} />}
            {tab === "color" && <ColorPanel project={project} video={video} tl={tl} selected={selected} playhead={playhead} edit={edit} onDone={(m) => { setNote(m); load(); }} />}
            {tab === "mixer" && <Mixer tl={tl} edit={edit} />}
            {tab === "export" && <ExportPanel project={project} video={video} tl={tl} />}
          </div>
        </section>
        <section className="ed-center">
          <Monitor project={project} video={video} rev={tl.rev} frames={frames} fps={fps} aspect={tl.format.width / tl.format.height}
            playhead={playhead} setPlayhead={setPlayhead} playing={playing} setPlaying={setPlaying} />
        </section>
        <section className="ed-right">
          {chat ? <Chat project={project} video={video} go={go} docked />
            : <Inspector tl={tl} selected={selected} track={selTrackObj} playhead={playhead} media={mediaMap} edit={edit} />}
        </section>
      </div>
      <div className="ed-status small">
        {error ? <span className="error">{error}</span> : <span className="muted">{note}</span>}
        <span className="spacer" />
        <span className="muted">Zoom</span>
        <input type="range" min={-3} max={3.6} step={0.05} value={Math.log(zoom)} onChange={(e) => setZoom(Math.exp(Number(e.target.value)))} />
        <button onClick={() => edit([cmd.track("video", `V${tl.tracks.filter((t) => t.kind === "video").length + 1}`)], "add video track")}>+ Video track</button>
        <button onClick={() => edit([cmd.track("audio", `A${tl.tracks.filter((t) => t.kind === "audio").length + 1}`)], "add audio track")}>+ Audio track</button>
      </div>
      <div className="ed-timeline"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          const id = e.dataTransfer.getData("text/framehand-media");
          if (!id) return;
          const m = mediaMap.get(id);
          const kind = m?.kind === "audio" ? "audio" : "video";
          const target = rows(tl).find((t) => t.kind === kind && t.id === selTrackObj?.id) ?? undefined;
          tool("clip_add", { media: id, at: playhead, ...(target ? { track: target.id } : {}) });
        }}>
        <Timeline tl={tl} media={mediaMap} peaks={peaks} wantPeaks={wantPeaks} playhead={playhead} setPlayhead={setPlayhead}
          selected={selected} select={(id, t) => { setSelected(id); setSelTrack(t ?? null); }} selectedTrack={selTrackObj?.id ?? null}
          zoom={zoom} setZoom={setZoom} edit={edit} />
      </div>
    </div>
  );
}
