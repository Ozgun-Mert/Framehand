// The audio mixer: a fader and mute per track.
import type { Command, Timeline } from "../api";
import { cmd } from "./model";
import { rows } from "./Timeline";

function db(v: number) {
  return v <= 0.0001 ? "-inf dB" : `${(20 * Math.log10(v)).toFixed(1)} dB`;
}

export default function Mixer({ tl, edit }: { tl: Timeline; edit: (c: Command[], label: string) => void }) {
  return (
    <div className="mixer">
      {rows(tl).map((t) => {
        const v = t.volume ?? 1;
        return (
          <div key={t.id} className="strip">
            <div className="name" title={t.id}>{t.name}</div>
            <input type="range" min={0} max={2} step={0.01} defaultValue={v} key={`${t.id}-${v}`}
              onMouseUp={(e) => edit([cmd.setTrack(t.id, { volume: Number((e.target as HTMLInputElement).value) })], `fader ${t.id}`)}
              onKeyUp={(e) => edit([cmd.setTrack(t.id, { volume: Number((e.target as HTMLInputElement).value) })], `fader ${t.id}`)} />
            <span className="mono small">{db(v)}</span>
            <button className={t.muted ? "on-bad" : ""} onClick={() => edit([cmd.setTrack(t.id, { muted: !t.muted })], "mute")}>{t.muted ? "Muted" : "Mute"}</button>
            <button onClick={() => edit([cmd.setTrack(t.id, { volume: 1 })], "reset fader")}>0 dB</button>
          </div>
        );
      })}
      <p className="muted small">Video tracks carry their clips' own sound. Clip volume and its keyframes are in the inspector.</p>
    </div>
  );
}
