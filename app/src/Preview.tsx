// The right pane: the video as it is now, with Undo and Redo (plan M9 3.1).
import { Brain, ClipboardList, PanelRight, Redo2, SquarePen, Undo2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, errText, VideoState } from "./api";
import { usePlan } from "./Chat";
import { PlanCard } from "./chat/Plan";
import Monitor from "./editor/Monitor";

/** The video's state, followed while it's on screen: agents edit it from
 * their own process. */
export function useVideoState(project: string, video: string): VideoState | null {
  const [state, setState] = useState<VideoState | null>(null);
  useEffect(() => {
    let alive = true;
    const tick = () => api.videoState(project, video).then((s) => {
      if (alive) setState((old) => (old && old.rev === s.rev && old.name === s.name ? old : s));
    }).catch(() => {});
    tick();
    const t = setInterval(tick, 1000);
    return () => { alive = false; clearInterval(t); };
  }, [project, video]);
  return state;
}

export default function Preview({ project, video, state, busy, waiting, edit, close }: {
  project: string; video: string; state: VideoState | null; busy: boolean;
  /** Memory changes that wait for you. */
  waiting: number; edit: () => void; close: () => void;
}) {
  const [frame, setFrame] = useState(0);
  const [playing, setPlaying] = useState<0 | 1 | -1>(0);
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const { plans, actions } = usePlan(project, video);
  const plan = plans[plans.length - 1];
  const [showPlan, setShowPlan] = useState(false);
  useEffect(() => setShowPlan(false), [project, video]);
  const reading = showPlan && !!plan;
  const frames = state?.frames ?? 0;
  const seek = useCallback((f: number) => setFrame(Math.max(0, Math.round(f))), []);
  useEffect(() => { if (!note) return; const t = setTimeout(() => setNote(""), 2500); return () => clearTimeout(t); }, [note]);

  const act = async (action: "undo" | "redo") => {
    setError("");
    try {
      const said = await api.history(project, video, action);
      setNote(said.startsWith("nothing to") ? `Nothing to ${action}` : action === "undo" ? "Undone" : "Redone");
    } catch (e) { setError(errText(e)); }
  };
  const wait = busy ? "The agent is working" : undefined;
  return (
    <aside className="preview" aria-label="Preview">
      <div className="topbar">
        <button className="quiet" onClick={edit}><SquarePen size={15} /> Open in editor</button>
        {plan && <button className={"quiet" + (reading ? " on" : "")} aria-pressed={reading} onClick={() => setShowPlan(!reading)}><ClipboardList size={15} /> Plan</button>}
        <span className="spacer" />
        <button className="icon" title="Hide the preview" aria-label="Hide the preview" onClick={close}><PanelRight size={17} /></button>
      </div>
      {reading && <div className="preview-body"><PlanCard p={plan} actions={actions} /></div>}
      <div className="preview-body" hidden={reading}>
        {state && (
          <Monitor simple project={project} video={video} rev={state.rev} frames={frames} fps={state.fps} aspect={state.width / state.height}
            playhead={Math.min(frame, Math.max(0, frames - 1))} setPlayhead={seek} playing={playing} setPlaying={setPlaying} />
        )}
        <div className="row">
          <button className="quiet" disabled={busy} title={wait ?? "Undo the last change"} onClick={() => act("undo")}><Undo2 size={15} /> Undo</button>
          <button className="quiet" disabled={busy} title={wait ?? "Redo"} onClick={() => act("redo")}><Redo2 size={15} /> Redo</button>
          <span className="muted small" role="status">{note}</span>
        </div>
        {error && <p className="error small">{error}</p>}
        {waiting > 0 && <p className="waiting"><Brain size={15} /> {waiting === 1 ? "A memory change is" : `${waiting} memory changes are`} waiting in the chat</p>}
      </div>
    </aside>
  );
}
