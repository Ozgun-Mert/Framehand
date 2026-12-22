// Small inputs for keyframeable numbers.
import { useEffect, useState } from "react";
import type { Command, Prop } from "../api";
import { cmd, isAnimated, propAt } from "./model";

export interface Ctx {
  id: string;
  local: number; // playhead frames from the item start
  edit: (c: Command[], label: string) => void;
}

/** A number that commits on Enter or blur. Keyframed props get a keyframe at the playhead. */
export function Num(p: {
  ctx: Ctx; label: string; path: string; prop: Prop<number> | undefined; dflt: number;
  step?: number; min?: number; max?: number; slider?: boolean; keyable?: boolean;
}) {
  const v = propAt(p.prop, p.ctx.local, p.dflt);
  const [text, setText] = useState(String(round(v)));
  useEffect(() => setText(String(round(v))), [v]);
  const anim = isAnimated(p.prop);
  const commit = (n: number) => {
    if (!Number.isFinite(n) || n === v) return;
    p.ctx.edit([anim ? cmd.key(p.ctx.id, p.path, p.ctx.local, n) : cmd.set(p.ctx.id, p.path, n)], `set ${p.path}`);
  };
  return (
    <label className="field">
      <span>{p.label}</span>
      {p.slider ? (
        <input type="range" min={p.min} max={p.max} step={p.step ?? 0.01} value={Number(text) || 0}
          onChange={(e) => setText(e.target.value)} onMouseUp={() => commit(Number(text))} onKeyUp={() => commit(Number(text))} />
      ) : null}
      <input className="num" value={text} onChange={(e) => setText(e.target.value)}
        onBlur={() => commit(Number(text))} onKeyDown={(e) => e.key === "Enter" && commit(Number(text))} />
      {p.keyable !== false && (
        <button className={"key" + (anim ? " on" : "")} title={anim ? "Add a keyframe here" : "Animate: keyframe here"}
          onClick={() => p.ctx.edit([cmd.key(p.ctx.id, p.path, p.ctx.local, Number(text) || 0)], `keyframe ${p.path}`)}>◆</button>
      )}
    </label>
  );
}

export function Pos(p: { ctx: Ctx; prop: Prop<[number, number]> | undefined }) {
  const v = propAt(p.prop, p.ctx.local, [0, 0] as [number, number]);
  const [x, setX] = useState(String(round(v[0])));
  const [y, setY] = useState(String(round(v[1])));
  useEffect(() => { setX(String(round(v[0]))); setY(String(round(v[1]))); }, [v[0], v[1]]); // eslint-disable-line react-hooks/exhaustive-deps
  const anim = isAnimated(p.prop);
  const commit = () => {
    const n: [number, number] = [Number(x), Number(y)];
    if (!n.every(Number.isFinite) || (n[0] === v[0] && n[1] === v[1])) return;
    p.ctx.edit([anim ? cmd.key(p.ctx.id, "/transform/position", p.ctx.local, n) : cmd.set(p.ctx.id, "/transform/position", n)], "move on screen");
  };
  return (
    <label className="field">
      <span>Position</span>
      <input className="num" value={x} onChange={(e) => setX(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />
      <input className="num" value={y} onChange={(e) => setY(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />
      <button className={"key" + (anim ? " on" : "")} title="Keyframe here"
        onClick={() => p.ctx.edit([cmd.key(p.ctx.id, "/transform/position", p.ctx.local, [Number(x), Number(y)])], "keyframe position")}>◆</button>
    </label>
  );
}

export function round(v: number) {
  return Math.round(v * 1000) / 1000;
}
