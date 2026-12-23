// Panes you can resize and that remember their size, and window width.
import { useCallback, useEffect, useState } from "react";

/** State kept between starts, in the webview's own storage. */
export function useKept<T>(key: string, first: T): [T, (v: T) => void] {
  const [v, setV] = useState<T>(() => {
    try { const s = localStorage.getItem(key); return s === null ? first : (JSON.parse(s) as T); } catch { return first; }
  });
  const put = useCallback((x: T) => {
    try { localStorage.setItem(key, JSON.stringify(x)); } catch { /* full or blocked: keep it for this run */ }
    setV(x);
  }, [key]);
  return [v, put];
}

export function useNarrow(px: number): boolean {
  const q = `(max-width: ${px}px)`;
  const [narrow, setNarrow] = useState(() => window.matchMedia(q).matches);
  useEffect(() => {
    const m = window.matchMedia(q);
    const f = () => setNarrow(m.matches);
    f();
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, [q]);
  return narrow;
}

/** The line between two panes. `side` is the pane it sizes. */
export function Resizer({ size, set, min, max, side, label }: {
  size: number; set: (n: number) => void; min: number; max: number; side: "left" | "right"; label: string;
}) {
  const clamp = (n: number) => Math.round(Math.max(min, Math.min(max, n)));
  const start = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const x0 = e.clientX;
    const move = (m: PointerEvent) => set(clamp(size + (side === "left" ? 1 : -1) * (m.clientX - x0)));
    const end = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", end); el.removeEventListener("pointercancel", end); };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
  };
  const key = (e: React.KeyboardEvent) => {
    const d = e.key === "ArrowLeft" ? -16 : e.key === "ArrowRight" ? 16 : 0;
    if (!d) return;
    e.preventDefault();
    set(clamp(size + (side === "left" ? d : -d)));
  };
  return <div className="resizer" role="separator" aria-orientation="vertical" aria-label={label} aria-valuenow={size}
    aria-valuemin={min} aria-valuemax={max} tabIndex={0} onPointerDown={start} onKeyDown={key} />;
}
