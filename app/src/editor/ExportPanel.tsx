// Export presets and the export queue.
import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, errText, ExportPreset, Job, Timeline } from "../api";

export default function ExportPanel({ project, video, tl }: { project: string; video: string; tl: Timeline }) {
  const [presets, setPresets] = useState<ExportPreset[]>([]);
  const [pick, setPick] = useState("youtube_1080p");
  const [jobs, setJobs] = useState<Job[]>([]);
  const [error, setError] = useState("");
  const shape = tl.format.width > tl.format.height ? "landscape" : tl.format.width < tl.format.height ? "vertical" : "square";
  useEffect(() => {
    api.presets().then((p) => {
      setPresets(p);
      const fit = p.find((x) => x.shape === shape);
      if (fit) setPick(fit.id);
    });
  }, [shape]);
  useEffect(() => {
    const t = setInterval(() => api.jobs(project).then(setJobs).catch(() => {}), 1000);
    api.jobs(project).then(setJobs).catch(() => {});
    return () => clearInterval(t);
  }, [project]);

  const chosen = presets.find((p) => p.id === pick);
  const [otio, setOtio] = useState("");
  const start = async () => {
    setError("");
    try {
      const s = await api.settings();
      await api.tool(project, "render_export", { video, preset: pick, hardware: s.hardware });
      api.jobs(project).then(setJobs);
    } catch (e) { setError(errText(e)); }
  };
  const exportOtio = async () => {
    setError("");
    try {
      const t = await api.tool(project, "export_otio", { video });
      setOtio(t.split(/\s+/).find((w) => w.endsWith(".otio")) ?? "");
    } catch (e) { setError(errText(e)); }
  };
  const mine = jobs.filter((j) => j.label.includes(video)).reverse();
  return (
    <div className="export">
      <ul className="presets">
        {presets.map((p) => (
          <li key={p.id}>
            <label className="check">
              <input type="radio" name="preset" checked={pick === p.id} onChange={() => setPick(p.id)} /> {p.label}
            </label>
          </li>
        ))}
      </ul>
      {chosen?.shape && chosen.shape !== shape && (
        <p className="error small">This preset is for {chosen.shape} video, and this one is {shape}. It will keep its own shape; reframe it first for a {chosen.shape} file.</p>
      )}
      <div className="row">
        <button className="primary" disabled={tl.tracks.every((t) => t.items.length === 0)} onClick={start}>Export</button>
        <button onClick={exportOtio} title="An .otio timeline for DaVinci Resolve, Premiere and other editors">Export OTIO</button>
      </div>
      {otio && (
        <div className="row small">
          <span className="mono">{otio}</span>
          <button onClick={() => revealItemInDir(otio)}>Show in folder</button>
        </div>
      )}
      {error && <p className="error small">{error}</p>}
      <ul className="jobs">
        {mine.map((j) => (
          <li key={j.id}>
            <div className="row small">
              <span>{j.status.state}</span>
              {j.status.state === "running" && <progress value={j.status.progress ?? 0} max={1} />}
              {j.status.state === "running" && <button onClick={() => api.cancelJob(project, j.id)}>Cancel</button>}
              {j.status.state === "done" && j.status.result?.path && (
                <button onClick={() => revealItemInDir(j.status.result!.path!)}>Show in folder</button>
              )}
            </div>
            {j.status.state === "done" && <div className="mono small">{j.status.result?.path}</div>}
            {j.status.state === "failed" && <div className="error small">{j.status.error}</div>}
          </li>
        ))}
      </ul>
    </div>
  );
}
