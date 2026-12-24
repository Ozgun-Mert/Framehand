// The storyboard (plan M10 3): scene cards in the chat and in the preview
// pane, with "Make the video" and "Keep planning".
import { Check, ChevronRight, ClipboardList } from "lucide-react";
import { useState } from "react";
import { errText, Scene, VideoPlan } from "../api";

/** What the buttons do; without them the plan is only to read. */
export interface PlanActions { busy: boolean; make: (p: VideoPlan) => Promise<void>; keep: () => void }

function clock(frames: number, fps: string): string {
  const [n, d] = fps.split("/").map(Number);
  const secs = frames / (n / (d || 1));
  const tenth = Math.floor((secs % 1) * 10 + 1e-6);
  return `${Math.floor(secs / 60)}:${String(Math.floor(secs) % 60).padStart(2, "0")}${tenth ? `.${tenth}` : ""}`;
}

export function planLength(p: VideoPlan): string {
  const last = p.scenes[p.scenes.length - 1];
  return clock(last.start + last.duration, p.fps);
}

/** "Scene 2 of 3" while a plan is being made. */
export function stage(p: VideoPlan | undefined): string | undefined {
  if (!p?.accepted) return undefined;
  const i = p.scenes.findIndex((s) => !s.done);
  return i < 0 ? undefined : `Scene ${i + 1} of ${p.scenes.length}`;
}

const PARTS: [keyof Scene, string][] = [["text", "Text"], ["voice", "Voice"], ["sound", "Sound"]];

export function PlanCard({ p, actions }: { p: VideoPlan; actions?: PlanActions }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const make = async () => {
    setBusy(true);
    setError("");
    try { await actions!.make(p); } catch (e) { setError(errText(e)); }
    setBusy(false);
  };
  return (
    <section className="plan-card" aria-label="Plan">
      <h3><ClipboardList size={16} /> <span>{p.title || "Plan"}</span> <span className="muted">{planLength(p)}</span></h3>
      <ol>
        {p.scenes.map((s, i) => (
          <li key={i} className={s.done ? "done" : ""}>
            <span className="num" aria-label={s.done ? `Scene ${i + 1}, made` : `Scene ${i + 1}`}>{s.done ? <Check size={14} /> : i + 1}</span>
            <div>
              <p className="scene-head"><b>{s.title}</b> <span className="time">{clock(s.start, p.fps)} – {clock(s.start + s.duration, p.fps)}</span></p>
              {s.see && <p>{s.see}</p>}
              {PARTS.map(([key, label]) => s[key] && <p key={key} className="part"><span className="muted">{label}</span> {String(s[key])}</p>)}
            </div>
          </li>
        ))}
      </ol>
      {p.style && <p className="part"><span className="muted">Style</span> {p.style}</p>}
      {p.music && <p className="part"><span className="muted">Music</span> {p.music}</p>}
      {p.missing.length > 0 && <div className="missing"><b>Still needed from you</b><ul>{p.missing.map((m, i) => <li key={i}>{m}</li>)}</ul></div>}
      {error && <p className="error small">{error}</p>}
      {actions && !p.accepted && (
        <div className="row">
          <button className="primary" disabled={busy || actions.busy} title={actions.busy ? "The agent is still working" : undefined} onClick={make}>Make the video</button>
          <button onClick={actions.keep}>Keep planning</button>
        </div>
      )}
    </section>
  );
}

/** A plan in the chat: the newest one open, older ones as one line. */
export function PlanInChat({ version, plans, actions }: { version: number; plans: VideoPlan[]; actions: PlanActions }) {
  const [open, setOpen] = useState(false);
  const p = plans.find((x) => x.version === version);
  if (!p) return null;
  if (p === plans[plans.length - 1]) return <PlanCard p={p} actions={actions} />;
  return (
    <div className="steps">
      <button className="fold" aria-expanded={open} onClick={() => setOpen(!open)}><ClipboardList size={14} /> <span>An earlier plan, {planLength(p)}</span> <ChevronRight size={14} className={open ? "turned" : ""} /></button>
      {open && <PlanCard p={p} />}
    </div>
  );
}
