// Properties of the selected item or track.
import { useEffect, useState } from "react";
import type { Command, Item, MediaRecord, Timeline, Track } from "../api";
import { Ctx, Num, Pos } from "./fields";
import { cmd, findItem, fpsOf, itemLabel, timecode } from "./model";

interface Props {
  tl: Timeline;
  selected: string | null;
  track: Track | null;
  playhead: number;
  media: Map<string, MediaRecord>;
  edit: (c: Command[], label: string) => void;
}

function TextBox({ ctx, item }: { ctx: Ctx; item: Item & { type: "text" } }) {
  const [t, setT] = useState(item.text);
  useEffect(() => setT(item.text), [item.text]);
  return (
    <label className="field col">
      <span>Text</span>
      <textarea value={t} onChange={(e) => setT(e.target.value)}
        onBlur={() => t !== item.text && ctx.edit([cmd.set(ctx.id, "/text", t)], "change text")} />
    </label>
  );
}

function Color({ ctx, label, path, value }: { ctx: Ctx; label: string; path: string; value?: string }) {
  const v = (value ?? "#ffffff").slice(0, 7);
  return (
    <label className="field">
      <span>{label}</span>
      <input type="color" value={v} onChange={(e) => ctx.edit([cmd.set(ctx.id, path, e.target.value)], `set ${path}`)} />
      <span className="mono small">{value ?? "none"}</span>
    </label>
  );
}

export default function Inspector(p: Props) {
  const fps = fpsOf(p.tl);
  const found = p.selected ? findItem(p.tl, p.selected) : null;
  if (!found) {
    const t = p.track;
    if (!t) return <div className="inspector muted small">Select an item on the timeline to change it.</div>;
    return (
      <div className="inspector">
        <h3>Track {t.name}</h3>
        <p className="muted small">{t.kind === "video" ? "Video" : "Audio"} track{t.locked ? ", locked" : ""}</p>
        <label className="field">
          <span>Name</span>
          <input defaultValue={t.name} key={t.id + t.name}
            onBlur={(e) => e.target.value !== t.name && p.edit([cmd.setTrack(t.id, { name: e.target.value })], "rename track")} />
        </label>
      </div>
    );
  }
  const { p: pl, track } = found;
  const item = pl.item;
  const id = item.id!;
  const local = Math.max(0, Math.min(pl.end - pl.start - 1, p.playhead - pl.start));
  const ctx: Ctx = { id, local, edit: p.edit };
  const tr = item.transform ?? {};
  const inside = p.playhead > pl.start && p.playhead < pl.end;
  return (
    <div className="inspector">
      <h3>{itemLabel(item, (m) => p.media.get(m)?.name ?? m)}</h3>
      <p className="muted small">{timecode(pl.start, fps)} to {timecode(pl.end, fps)} · {pl.end - pl.start} frames{track.locked ? " · track locked" : ""}</p>
      <div className="row">
        <button disabled={!inside} title="Cut at the playhead (S)" onClick={() => p.edit([cmd.split(id, p.playhead)], `split ${id}`)}>Split</button>
        <button title="Delete, leave a gap (Delete)" onClick={() => p.edit([cmd.del(id)], `delete ${id}`)}>Delete</button>
        <button title="Delete and close the gap (Shift+Delete)" onClick={() => p.edit([cmd.del(id, true)], `ripple delete ${id}`)}>Ripple delete</button>
        {track.kind === "video" && <button title="Dissolve into the next item" onClick={() => p.edit([cmd.transition(id, Math.round(fps / 2))], "add dissolve")}>Dissolve after</button>}
      </div>
      {item.type === "text" && (
        <>
          <TextBox ctx={ctx} item={item} />
          <Num ctx={ctx} label="Size" path="/style/size" prop={(item.style?.size as number) ?? 64} dflt={64} keyable={false} />
          <Color ctx={ctx} label="Colour" path="/style/color" value={item.style?.color as string} />
          <Color ctx={ctx} label="Box" path="/style/background" value={item.style?.background as string | undefined} />
        </>
      )}
      {item.type === "shape" && (
        <>
          <Color ctx={ctx} label="Fill" path="/fill" value={item.fill} />
          <Num ctx={ctx} label="Width" path="/shape/width" prop={item.shape.width} dflt={100} keyable={false} />
          <Num ctx={ctx} label="Height" path="/shape/height" prop={item.shape.height} dflt={100} keyable={false} />
        </>
      )}
      {item.type === "clip" && (
        <>
          <Num ctx={ctx} label="Volume" path="/volume" prop={item.volume} dflt={1} step={0.01} min={0} max={2} slider />
          {track.kind === "video" && (
            <label className="field">
              <span>Fit</span>
              <select value={item.fit ?? "contain"} onChange={(e) => p.edit([cmd.set(id, "/fit", e.target.value)], "change fit")}>
                {["contain", "cover", "stretch", "none"].map((f) => <option key={f}>{f}</option>)}
              </select>
            </label>
          )}
        </>
      )}
      {item.type !== "adjustment" && !(item.type === "clip" && track.kind === "audio") && (
        <>
          <h3>Transform</h3>
          <Pos ctx={ctx} prop={tr.position} />
          <Num ctx={ctx} label="Scale" path="/transform/scale" prop={tr.scale} dflt={1} step={0.01} />
          <Num ctx={ctx} label="Rotation" path="/transform/rotation" prop={tr.rotation} dflt={0} />
          <Num ctx={ctx} label="Opacity" path="/transform/opacity" prop={tr.opacity} dflt={1} step={0.01} min={0} max={1} slider />
        </>
      )}
      <p className="muted small">◆ sets a keyframe at the playhead ({timecode(local, fps)} into the item). Once a value has keyframes, changing it adds one.</p>
    </div>
  );
}
