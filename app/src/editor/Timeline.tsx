// The multi-track timeline, drawn on a canvas (plan 8: DOM is too slow for
// thousands of clips). Drag to move, drag an edge to trim (Shift to ripple),
// click the ruler to move the playhead.
import { useEffect, useRef, useState } from "react";
import type { Command, MediaRecord, Timeline as TL, Track } from "../api";
import { cmd, fpsOf, itemLabel, keyframeTimes, placed, rulerLabel, snap, snapPoints, timecode } from "./model";

const ROW = 46;
const RULER = 24;
const HEAD = 168;
const EDGE = 6;

type Drag =
  | { kind: "scrub" }
  | { kind: "move"; id: string; from: number; grab: number; track: string; trackKind: string; dx: number; dy: number; start: number; dur: number }
  | { kind: "trim"; id: string; edge: "start" | "end"; start: number; end: number; x0: number; delta: number; ripple: boolean };

interface Props {
  tl: TL;
  media: Map<string, MediaRecord>;
  peaks: Map<string, number[]>;
  wantPeaks: (media: string) => void;
  playhead: number;
  setPlayhead: (f: number) => void;
  selected: string | null;
  select: (id: string | null, track?: string) => void;
  selectedTrack: string | null;
  zoom: number; // px per frame
  setZoom: (z: number) => void;
  edit: (cmds: Command[], label: string) => void;
}

/** Display order: top video track first, then audio tracks. */
export function rows(tl: TL): Track[] {
  const v = tl.tracks.filter((t) => t.kind === "video").reverse();
  const a = tl.tracks.filter((t) => t.kind === "audio");
  return [...v, ...a];
}

const COLORS: Record<string, string> = {
  clip: "#3b6ea5", text: "#8a5cc7", shape: "#c7883b", svg: "#3ba58a", character: "#c75c8a", adjustment: "#6b6f78",
};

export default function Timeline(p: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [scroll, setScroll] = useState(0);
  const [width, setWidth] = useState(800);
  const [drag, setDrag] = useState<Drag | null>(null);
  const fps = fpsOf(p.tl);
  const list = rows(p.tl);
  const height = RULER + list.length * ROW + 8;

  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth - HEAD));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const xOf = (f: number) => f * p.zoom - scroll;
  const fOf = (x: number) => (x + scroll) / p.zoom;

  // Draw.
  useEffect(() => {
    const c = canvas.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.max(1, width) * dpr;
    c.height = height * dpr;
    c.style.width = `${width}px`;
    c.style.height = `${height}px`;
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = "#191816";
    g.fillRect(0, 0, width, height);
    // Ruler.
    g.fillStyle = "#23221f";
    g.fillRect(0, 0, width, RULER);
    const secPx = fps * p.zoom;
    const step = [0.04, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300].find((s) => s * secPx >= 70) ?? 600;
    g.font = "11px system-ui, sans-serif";
    g.fillStyle = "#9c988f";
    g.strokeStyle = "#35332f";
    for (let s = Math.floor(fOf(0) / fps / step) * step; s * fps <= fOf(width); s += step) {
      const x = Math.round(xOf(s * fps)) + 0.5;
      g.beginPath(); g.moveTo(x, RULER - 8); g.lineTo(x, height); g.stroke();
      g.fillText(rulerLabel(s, fps, step < 1), x + 3, 12);
    }
    // Tracks.
    list.forEach((track, r) => {
      const y = RULER + r * ROW;
      g.fillStyle = r % 2 ? "#1f1e1c" : "#1d1c1a";
      if (track.id === p.selectedTrack) g.fillStyle = "#2a2926";
      g.fillRect(0, y, width, ROW);
      for (const pl of placed(track)) {
        const it = pl.item;
        if (it.type === "gap") continue;
        if (it.type === "transition") {
          const x = xOf(pl.start);
          g.fillStyle = "#e8743b";
          g.beginPath(); g.moveTo(x - 6, y + 4); g.lineTo(x + 6, y + 4); g.lineTo(x, y + 12); g.fill();
          continue;
        }
        let start = pl.start, end = pl.end, dy = 0;
        if (drag?.kind === "move" && drag.id === it.id) { start = drag.start + drag.dx; end = start + drag.dur; dy = drag.dy; }
        if (drag?.kind === "trim" && drag.id === it.id) {
          if (drag.edge === "start") start = Math.min(end - 1, pl.start + drag.delta);
          else end = Math.max(start + 1, pl.end + drag.delta);
        }
        const x0 = xOf(start), x1 = xOf(end);
        if (x1 < 0 || x0 > width) continue;
        const sel = it.id === p.selected;
        g.globalAlpha = track.hidden || track.muted ? 0.45 : 1;
        g.fillStyle = COLORS[it.type] ?? "#555";
        if (it.type === "clip" && track.kind === "audio") g.fillStyle = "#3b8a5c";
        g.fillRect(x0 + 1, y + 3 + dy, Math.max(2, x1 - x0 - 2), ROW - 6);
        // Waveform for clips with sound.
        if (it.type === "clip") {
          const m = p.media.get(it.media);
          if (m?.info.sample_rate) {
            const peaks = p.peaks.get(it.media);
            if (!peaks) p.wantPeaks(it.media);
            else if (m.info.duration_secs) {
              const [rn, rd] = it.source_in.rate.split("/").map(Number);
              const srcStart = it.source_in.frames / (rn / (rd || 1));
              g.fillStyle = "rgba(255,255,255,0.35)";
              const mid = y + ROW / 2 + dy;
              for (let x = Math.max(0, x0); x < Math.min(width, x1); x += 2) {
                const secs = srcStart + (fOf(x) - start) / fps;
                const i = Math.floor((secs / m.info.duration_secs) * peaks.length);
                const v = peaks[i] ?? 0;
                const h = v * (ROW / 2 - 6);
                g.fillRect(x, mid - h, 1.5, h * 2);
              }
            }
          }
        }
        g.globalAlpha = 1;
        if (sel) { g.strokeStyle = "#ffd29c"; g.lineWidth = 2; g.strokeRect(x0 + 1, y + 3 + dy, Math.max(2, x1 - x0 - 2), ROW - 6); g.lineWidth = 1; }
        // Label.
        g.save();
        g.beginPath(); g.rect(x0 + 2, y + 3, Math.max(0, x1 - x0 - 4), ROW - 6); g.clip();
        g.fillStyle = "#f4f2ee";
        g.font = "12px system-ui, sans-serif";
        const fx = it.effects?.length ? " (fx)" : "";
        g.fillText(itemLabel(it, (id) => p.media.get(id)?.name ?? id) + fx, x0 + 6, y + 18 + dy);
        // Keyframes.
        g.fillStyle = "#ffd29c";
        for (const k of keyframeTimes(it)) {
          const kx = xOf(start + k);
          g.beginPath(); g.moveTo(kx, y + ROW - 14 + dy); g.lineTo(kx + 4, y + ROW - 10 + dy); g.lineTo(kx, y + ROW - 6 + dy); g.lineTo(kx - 4, y + ROW - 10 + dy); g.fill();
        }
        g.restore();
      }
    });
    // Markers and playhead.
    for (const m of p.tl.markers ?? []) {
      const x = xOf(m.frame);
      g.fillStyle = "#57ab5a";
      g.fillRect(x - 1, 0, 2, RULER);
    }
    const ph = xOf(p.playhead);
    g.strokeStyle = "#e8743b";
    g.lineWidth = 1.5;
    g.beginPath(); g.moveTo(ph, 0); g.lineTo(ph, height); g.stroke();
    g.lineWidth = 1;
  });

  const hit = (x: number, y: number) => {
    const r = Math.floor((y - RULER) / ROW);
    const track = list[r];
    if (!track) return null;
    for (const pl of placed(track)) {
      const it = pl.item;
      if (it.type === "gap" || it.type === "transition" || !it.id) continue;
      const x0 = xOf(pl.start), x1 = xOf(pl.end);
      if (x >= x0 && x <= x1) {
        const edge = x - x0 < EDGE && x1 - x0 > 3 * EDGE ? "start" : x1 - x < EDGE && x1 - x0 > 3 * EDGE ? "end" : null;
        return { track, pl, edge: edge as "start" | "end" | null };
      }
    }
    return { track, pl: null, edge: null };
  };

  const onDown = (e: React.MouseEvent) => {
    const rect = canvas.current!.getBoundingClientRect();
    const x = e.clientX - rect.left, y = e.clientY - rect.top;
    if (y < RULER) {
      p.setPlayhead(Math.max(0, Math.round(fOf(x))));
      setDrag({ kind: "scrub" });
      return;
    }
    const h = hit(x, y);
    if (!h) { p.select(null); return; }
    if (!h.pl) { p.select(null, h.track.id); return; }
    const id = h.pl.item.id!;
    p.select(id, h.track.id);
    if (h.track.locked) return;
    if (h.edge) setDrag({ kind: "trim", id, edge: h.edge, start: h.pl.start, end: h.pl.end, x0: x, delta: 0, ripple: e.shiftKey });
    else setDrag({ kind: "move", id, from: x, grab: y, track: h.track.id, trackKind: h.track.kind, dx: 0, dy: 0, start: h.pl.start, dur: h.pl.end - h.pl.start });
  };

  const onMove = (e: React.MouseEvent) => {
    const rect = canvas.current!.getBoundingClientRect();
    const x = e.clientX - rect.left, y = e.clientY - rect.top;
    if (!drag) {
      const h = y >= RULER ? hit(x, y) : null;
      canvas.current!.style.cursor = h?.edge ? "ew-resize" : h?.pl ? "grab" : "default";
      return;
    }
    const pts = snapPoints(p.tl, p.playhead, drag.kind === "scrub" ? undefined : drag.id);
    const within = 8 / p.zoom;
    if (drag.kind === "scrub") p.setPlayhead(Math.max(0, Math.round(fOf(x))));
    else if (drag.kind === "move") {
      let start = drag.start + (x - drag.from) / p.zoom;
      const s1 = snap(start, pts, within), s2 = snap(start + drag.dur, pts, within) - drag.dur;
      start = Math.abs(s1 - start) <= Math.abs(s2 - start) ? s1 : s2;
      setDrag({ ...drag, dx: Math.max(0, Math.round(start)) - drag.start, dy: y - drag.grab });
    } else {
      const edgeAt = (drag.edge === "start" ? drag.start : drag.end) + (x - drag.x0) / p.zoom;
      const s = snap(edgeAt, pts, within);
      setDrag({ ...drag, delta: Math.round(s - (drag.edge === "start" ? drag.start : drag.end)) });
    }
  };

  const onUp = (e: React.MouseEvent) => {
    if (!drag) return;
    const rect = canvas.current!.getBoundingClientRect();
    const y = e.clientY - rect.top;
    if (drag.kind === "move") {
      const r = Math.floor((y - RULER) / ROW);
      const target = list[r];
      const track = target && target.kind === drag.trackKind && target.id !== drag.track && !target.locked ? target.id : undefined;
      if (drag.dx !== 0 || track) p.edit([cmd.move(drag.id, drag.start + drag.dx, track)], `move ${drag.id}`);
    } else if (drag.kind === "trim" && drag.delta !== 0) {
      p.edit([cmd.trim(drag.id, drag.edge, drag.delta, drag.ripple)], `trim ${drag.id}`);
    }
    setDrag(null);
  };

  const onWheel = (e: React.WheelEvent) => {
    if (e.ctrlKey || e.metaKey) {
      const rect = canvas.current!.getBoundingClientRect();
      const f = fOf(e.clientX - rect.left);
      const z = Math.min(40, Math.max(0.05, p.zoom * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
      p.setZoom(z);
      setScroll(Math.max(0, f * z - (e.clientX - rect.left)));
    } else {
      setScroll((s) => Math.max(0, s + (Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY)));
    }
  };

  // Keep the playhead in view while playing.
  useEffect(() => {
    const x = p.playhead * p.zoom - scroll;
    if (x > width - 40) setScroll(p.playhead * p.zoom - 80);
    else if (x < 0) setScroll(Math.max(0, p.playhead * p.zoom - 80));
  }, [p.playhead]); // eslint-disable-line react-hooks/exhaustive-deps

  const setTrack = (t: Track, v: Record<string, boolean>) => p.edit([cmd.setTrack(t.id, v)], `set track ${t.id}`);
  return (
    <div className="tl" ref={wrap}>
      <div className="tl-heads" style={{ height }}>
        <div className="tl-ruler-head mono">{timecode(p.playhead, fps)}</div>
        {list.map((t) => (
          <div key={t.id} className={"tl-head" + (t.id === p.selectedTrack ? " on" : "")} style={{ height: ROW }}
            onClick={() => p.select(null, t.id)}>
            <span className="tl-name" title={t.id}>{t.name}</span>
            <span className="tl-btns">
              {t.kind === "video"
                ? <button className={t.hidden ? "off" : ""} title="Show or hide" onClick={(e) => { e.stopPropagation(); setTrack(t, { hidden: !t.hidden }); }}>H</button>
                : <button className={t.muted ? "off" : ""} title="Mute" onClick={(e) => { e.stopPropagation(); setTrack(t, { muted: !t.muted }); }}>M</button>}
              <button className={t.locked ? "off" : ""} title="Lock" onClick={(e) => { e.stopPropagation(); setTrack(t, { locked: !t.locked }); }}>L</button>
            </span>
          </div>
        ))}
      </div>
      <canvas ref={canvas} onMouseDown={onDown} onMouseMove={onMove} onMouseUp={onUp} onMouseLeave={onUp} onWheel={onWheel} />
    </div>
  );
}
