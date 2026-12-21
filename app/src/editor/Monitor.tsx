// The program monitor: renders frames through the one compositor (P10) and
// plays them in time with the mixed sound.
import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { timecode } from "./model";

interface Props {
  project: string;
  video: string;
  rev: number;
  frames: number;
  fps: number;
  aspect: number; // width / height
  playhead: number;
  setPlayhead: (f: number) => void;
  playing: 0 | 1 | -1;
  setPlaying: (p: 0 | 1 | -1) => void;
}

export default function Monitor(p: Props) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement | null>(null);
  const mix = useRef<{ rev: number; url: string } | null>(null);
  const [error, setError] = useState("");
  const [width, setWidth] = useState(640);
  const busy = useRef(false);
  const want = useRef<number | null>(null);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const w = Math.min(el.clientWidth, el.clientHeight * p.aspect);
      setWidth(Math.max(160, Math.min(1280, Math.round(w))));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [p.aspect]);

  const draw = async (frame: number) => {
    if (busy.current) { want.current = frame; return; }
    busy.current = true;
    try {
      const buf = await api.frameRaw(p.project, p.video, frame, width);
      const dv = new DataView(buf);
      const w = dv.getUint32(0, true), h = dv.getUint32(4, true);
      const c = canvas.current;
      if (c) {
        c.width = w; c.height = h;
        c.getContext("2d")!.putImageData(new ImageData(new Uint8ClampedArray(buf, 8, w * h * 4), w, h), 0, 0);
      }
      setError("");
    } catch (e) {
      setError(String(e));
    } finally {
      busy.current = false;
      if (want.current !== null) { const f = want.current; want.current = null; draw(f); }
    }
  };

  // Show the frame under the playhead when paused.
  useEffect(() => {
    if (p.playing) return;
    if (p.frames === 0) { const c = canvas.current; if (c) c.getContext("2d")!.clearRect(0, 0, c.width, c.height); return; }
    draw(Math.min(p.playhead, p.frames - 1));
  }, [p.playhead, p.rev, width, p.playing, p.frames]); // eslint-disable-line react-hooks/exhaustive-deps

  // Playback.
  useEffect(() => {
    if (!p.playing) { audio.current?.pause(); return; }
    let alive = true;
    const start = performance.now();
    const from = p.playhead >= p.frames - 1 && p.playing === 1 ? 0 : p.playhead;
    let a: HTMLAudioElement | null = null;
    (async () => {
      if (p.playing !== 1) return;
      try {
        if (!mix.current || mix.current.rev !== p.rev) {
          const wav = await api.previewMix(p.project, p.video);
          if (mix.current) URL.revokeObjectURL(mix.current.url);
          mix.current = { rev: p.rev, url: URL.createObjectURL(new Blob([wav], { type: "audio/wav" })) };
        }
        if (!alive) return;
        a = audio.current ?? new Audio();
        audio.current = a;
        if (a.src !== mix.current.url) a.src = mix.current.url;
        a.currentTime = from / p.fps;
        await a.play();
      } catch { a = null; }
    })();
    const tick = async () => {
      while (alive) {
        const clock = a && !a.paused ? a.currentTime * p.fps : from + (p.playing * (performance.now() - start) / 1000) * p.fps;
        const f = Math.round(clock);
        if (f >= p.frames || f < 0) { p.setPlaying(0); p.setPlayhead(Math.max(0, Math.min(p.frames - 1, f))); return; }
        p.setPlayhead(f);
        await draw(f);
        await new Promise((r) => setTimeout(r, 1));
      }
    };
    tick();
    return () => { alive = false; audio.current?.pause(); };
  }, [p.playing]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="monitor">
      <div className="monitor-box" ref={box}>
        {p.frames === 0 ? <span className="muted">Empty timeline</span> : <canvas ref={canvas} style={{ width, aspectRatio: String(p.aspect) }} />}
      </div>
      {error && <p className="error small">{error}</p>}
      <div className="transport row">
        <button title="Back one frame (Left)" onClick={() => p.setPlayhead(Math.max(0, p.playhead - 1))}>|◀</button>
        <button title="Play backwards (J)" onClick={() => p.setPlaying(p.playing === -1 ? 0 : -1)}>◀</button>
        <button className="primary" title="Play or pause (Space, K)" onClick={() => p.setPlaying(p.playing ? 0 : 1)}>{p.playing ? "Pause" : "Play"}</button>
        <button title="Forward one frame (Right)" onClick={() => p.setPlayhead(Math.min(Math.max(0, p.frames - 1), p.playhead + 1))}>▶|</button>
        <span className="mono">{timecode(p.playhead, p.fps)} / {timecode(p.frames, p.fps)}</span>
      </div>
    </div>
  );
}
