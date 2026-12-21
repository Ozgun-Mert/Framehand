// Helpers over the stored timeline: where items sit, and the edit commands
// the editor sends (the same commands agents use, RULES 9).
import type { Command, Item, Prop, Timeline, Track } from "../api";

export function fpsOf(tl: Timeline): number {
  const [n, d] = tl.format.fps.split("/").map(Number);
  return d ? n / d : n;
}

export interface Placed { item: Item; start: number; end: number; index: number }

/** Items with their absolute frames (transitions take no time). */
export function placed(track: Track): Placed[] {
  let t = 0;
  return track.items.map((item, index) => {
    const d = item.type === "transition" ? 0 : item.duration ?? 0;
    const p = { item, start: t, end: t + d, index };
    t += d;
    return p;
  });
}

export function duration(tl: Timeline): number {
  return Math.max(0, ...tl.tracks.map((t) => {
    const p = placed(t);
    return p.length ? p[p.length - 1].end : 0;
  }));
}

export function findItem(tl: Timeline, id: string): { track: Track; p: Placed } | null {
  for (const track of tl.tracks) {
    for (const p of placed(track)) if (p.item.id === id) return { track, p };
  }
  return null;
}

/** A property's value at `t` frames from the item start (linear between keys). */
export function propAt<T>(p: Prop<T> | undefined, t: number, fallback: T): T {
  if (p === undefined || p === null) return fallback;
  if (typeof p === "object" && !Array.isArray(p) && "keyframes" in (p as object)) {
    const ks = (p as { keyframes: { t: number; v: T }[] }).keyframes;
    if (!ks.length) return fallback;
    if (t <= ks[0].t) return ks[0].v;
    for (let i = 0; i < ks.length - 1; i++) {
      const a = ks[i], b = ks[i + 1];
      if (t <= b.t) {
        const k = (t - a.t) / Math.max(1, b.t - a.t);
        if (typeof a.v === "number") return ((a.v as number) + ((b.v as number) - (a.v as number)) * k) as T;
        if (Array.isArray(a.v)) return (a.v as number[]).map((x, j) => x + ((b.v as number[])[j] - x) * k) as T;
        return a.v;
      }
    }
    return ks[ks.length - 1].v;
  }
  return p as T;
}

export function isAnimated(p: unknown): boolean {
  return !!p && typeof p === "object" && !Array.isArray(p) && "keyframes" in (p as object);
}

export function keyframeTimes(item: Item): number[] {
  const out = new Set<number>();
  const visit = (v: unknown) => {
    if (isAnimated(v)) (v as { keyframes: { t: number }[] }).keyframes.forEach((k) => out.add(k.t));
    else if (v && typeof v === "object") Object.values(v as object).forEach(visit);
  };
  visit(item.transform);
  visit(item.effects);
  if (item.type === "clip") visit(item.volume);
  return [...out].sort((a, b) => a - b);
}

export function timecode(frame: number, fps: number): string {
  const f = Math.max(0, Math.round(frame));
  const r = Math.round(fps);
  const s = Math.floor(f / r);
  const ff = f % r;
  const hh = Math.floor(s / 3600), mm = Math.floor((s % 3600) / 60), ss = s % 60;
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(hh)}:${p(mm)}:${p(ss)}:${p(ff)}`;
}

/** Short ruler label: m:ss, with frames when the ticks are closer than a second. */
export function rulerLabel(secs: number, fps: number, fine: boolean): string {
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  const base = `${m}:${String(s).padStart(2, "0")}`;
  return fine ? `${base}.${String(Math.round((secs % 1) * fps)).padStart(2, "0")}` : base;
}

/** Ends of every item and the playhead, for snapping. */
export function snapPoints(tl: Timeline, playhead: number, skip?: string): number[] {
  const pts = new Set<number>([0, playhead]);
  for (const t of tl.tracks) for (const p of placed(t)) {
    if (p.item.type === "gap" || p.item.type === "transition" || p.item.id === skip) continue;
    pts.add(p.start);
    pts.add(p.end);
  }
  return [...pts];
}

export function snap(v: number, points: number[], within: number): number {
  let best = v, d = within + 1;
  for (const p of points) {
    const e = Math.abs(p - v);
    if (e < d) { d = e; best = p; }
  }
  return d <= within ? best : v;
}

export const cmd = {
  move: (id: string, at: number, track?: string): Command => ({ op: "move", id, at: Math.max(0, Math.round(at)), track }),
  trim: (id: string, edge: "start" | "end", delta: number, ripple = false): Command => ({ op: "trim", id, edge, delta: Math.round(delta), ripple }),
  split: (id: string, at: number): Command => ({ op: "split", id, at: Math.round(at) }),
  del: (id: string, ripple = false): Command => ({ op: "delete", id, ripple }),
  set: (id: string, path: string, value: unknown): Command => ({ op: "set_prop", id, path, value }),
  key: (id: string, path: string, t: number, value: unknown, easing = "linear"): Command => ({ op: "set_keyframe", id, path, t: Math.round(t), value, easing }),
  place: (track: string, at: number, item: Item, mode: "overwrite" | "insert" = "overwrite"): Command => ({ op: "place", track, at: Math.max(0, Math.round(at)), item, mode }),
  track: (kind: "video" | "audio", name: string): Command => ({ op: "add_track", kind, name }),
  setTrack: (track: string, v: { muted?: boolean; hidden?: boolean; locked?: boolean; volume?: number; name?: string }): Command => ({ op: "set_track", track, ...v }),
  transition: (left: string, duration: number, kind = "dissolve"): Command => ({ op: "add_transition", left, kind, duration: Math.round(duration) }),
};

export function itemLabel(item: Item, mediaName?: (id: string) => string): string {
  switch (item.type) {
    case "clip": return item.name ?? mediaName?.(item.media) ?? item.media;
    case "text": return item.text;
    case "shape": return item.shape.kind;
    case "svg": return "svg";
    case "character": return `${item.character} ${item.pose ?? ""}`;
    case "adjustment": return "adjustment";
    default: return item.type;
  }
}
