// Colour and effects for the selected clip or adjustment item, plus scopes.
import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, Command, Effect, errText, Scopes, Timeline } from "../api";
import { Ctx, Num } from "./fields";
import { cmd, findItem, fpsOf } from "./model";

interface Props {
  project: string;
  video: string;
  tl: Timeline;
  selected: string | null;
  playhead: number;
  edit: (c: Command[], label: string) => void;
  onDone: (msg: string) => void;
}

const NEW: Record<string, Effect> = {
  color: { type: "color", exposure: 0, contrast: 0, saturation: 1, temperature: 0, tint: 0 },
  blur: { type: "blur", radius: 4 },
  vignette: { type: "vignette", amount: 0.4 },
};

function Histogram({ h }: { h: Scopes["histogram"] }) {
  const c = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const g = c.current?.getContext("2d");
    if (!g) return;
    g.clearRect(0, 0, 256, 80);
    const max = Math.max(1, ...h.r, ...h.g, ...h.b);
    g.globalCompositeOperation = "lighter";
    for (const [arr, col] of [[h.r, "#e5534b"], [h.g, "#57ab5a"], [h.b, "#539bf5"]] as const) {
      g.fillStyle = col;
      arr.forEach((v, i) => { const y = Math.sqrt(v / max) * 80; g.fillRect(i, 80 - y, 1, y); });
    }
    g.globalCompositeOperation = "source-over";
  }, [h]);
  return <canvas ref={c} width={256} height={80} className="scope" />;
}

export default function ColorPanel(p: Props) {
  const [luts, setLuts] = useState<string[]>([]);
  const [scopes, setScopes] = useState<Scopes | null>(null);
  const [error, setError] = useState("");
  const fps = fpsOf(p.tl);
  useEffect(() => { api.luts(p.project).then(setLuts).catch(() => {}); }, [p.project]);
  useEffect(() => {
    const t = setTimeout(() => api.scopes(p.project, p.video, p.playhead).then(setScopes).catch(() => setScopes(null)), 250);
    return () => clearTimeout(t);
  }, [p.project, p.video, p.playhead, p.tl.rev]);

  const run = async (name: string, args: Record<string, unknown>) => {
    setError("");
    try { p.onDone(await api.tool(p.project, name, { video: p.video, ...args })); } catch (e) { setError(errText(e)); }
  };
  const importLut = async () => {
    const path = await open({ multiple: false, title: "Import a LUT", filters: [{ name: "3D LUT", extensions: ["cube"] }] });
    if (!path || Array.isArray(path)) return;
    try { p.onDone(await api.tool(p.project, "lut_import", { path })); setLuts(await api.luts(p.project)); } catch (e) { setError(errText(e)); }
  };

  const found = p.selected ? findItem(p.tl, p.selected) : null;
  const item = found?.p.item;
  const can = item && (item.type === "clip" || item.type === "adjustment") && found!.track.kind === "video";
  const local = found ? Math.max(0, p.playhead - found.p.start) : 0;
  const ctx: Ctx | null = can ? { id: item!.id!, local, edit: p.edit } : null;

  return (
    <div className="color">
      {scopes && (
        <div className="scopes">
          <Histogram h={scopes.histogram} />
          <img className="scope" src={scopes.waveform} alt="waveform" title="Luma waveform" />
          <img className="scope square" src={scopes.vectorscope} alt="vectorscope" title="Vectorscope" />
        </div>
      )}
      <div className="row">
        <button onClick={() => run("adjustment_add", { at: found ? found.p.start : p.playhead, duration: found ? found.p.end - found.p.start : Math.round(fps * 5) })}
          title="Effects on an adjustment item apply to every track below it">Add adjustment item</button>
        <button onClick={importLut}>Import LUT</button>
      </div>
      {error && <p className="error small">{error}</p>}
      {!ctx ? <p className="muted small">Select a video clip, picture or adjustment item to grade it.</p> : (
        <>
          <h3>Effects</h3>
          {(item!.effects ?? []).map((e, i) => {
            const base = `/effects/${i}`;
            return (
              <div key={i} className="effect card">
                <div className="row">
                  <strong>{e.type === "lut" ? `LUT ${e.file}` : { color: "Colour", blur: "Blur", vignette: "Vignette" }[e.type]}</strong>
                  <span className="spacer" />
                  <label className="check"><input type="checkbox" checked={e.on !== false}
                    onChange={(ev) => p.edit([cmd.set(ctx.id, `${base}/on`, ev.target.checked)], "switch effect")} /> on</label>
                  <button onClick={() => run("effect_remove", { id: ctx.id, index: i })}>Remove</button>
                </div>
                {e.type === "color" && (
                  <>
                    <Num ctx={ctx} label="Exposure" path={`${base}/exposure`} prop={e.exposure} dflt={0} min={-3} max={3} step={0.05} slider />
                    <Num ctx={ctx} label="Contrast" path={`${base}/contrast`} prop={e.contrast} dflt={0} min={-1} max={1} slider />
                    <Num ctx={ctx} label="Saturation" path={`${base}/saturation`} prop={e.saturation} dflt={1} min={0} max={2} slider />
                    <Num ctx={ctx} label="Temperature" path={`${base}/temperature`} prop={e.temperature} dflt={0} min={-1} max={1} slider />
                    <Num ctx={ctx} label="Tint" path={`${base}/tint`} prop={e.tint} dflt={0} min={-1} max={1} slider />
                  </>
                )}
                {e.type === "lut" && <Num ctx={ctx} label="Strength" path={`${base}/strength`} prop={e.strength} dflt={1} min={0} max={1} slider />}
                {e.type === "blur" && <Num ctx={ctx} label="Radius" path={`${base}/radius`} prop={e.radius} dflt={4} min={0} max={60} step={0.5} slider />}
                {e.type === "vignette" && <Num ctx={ctx} label="Amount" path={`${base}/amount`} prop={e.amount} dflt={0.4} min={0} max={1} slider />}
              </div>
            );
          })}
          <div className="row">
            <button onClick={() => run("effect_add", { id: ctx.id, effect: NEW.color })}>+ Colour</button>
            <button onClick={() => run("effect_add", { id: ctx.id, effect: NEW.blur })}>+ Blur</button>
            <button onClick={() => run("effect_add", { id: ctx.id, effect: NEW.vignette })}>+ Vignette</button>
            <select value="" onChange={(e) => e.target.value && run("effect_add", { id: ctx.id, effect: { type: "lut", file: e.target.value } })}>
              <option value="">+ LUT…</option>
              {luts.map((l) => <option key={l} value={l}>{l}</option>)}
            </select>
          </div>
        </>
      )}
    </div>
  );
}
