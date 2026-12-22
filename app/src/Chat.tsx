import { useEffect, useRef, useState } from "react";
import {
  AgentEvent, api, ApprovalAsk, ChatEntry, Checkpoint, CliInfo, CliName, errText, onAgentDone, onAgentEvent,
  onApprovalAsk, VideoState,
} from "./api";
import type { Route } from "./App";
import { fmtTime, Proposals } from "./Project";

function usageLine(u: unknown): string | null {
  if (!u || typeof u !== "object") return null;
  const o = u as Record<string, unknown>;
  const parts: string[] = [];
  const cost = o.total_cost_usd ?? o.cost_usd;
  if (typeof cost === "number") parts.push(`$${cost.toFixed(3)}`);
  const usage = (o.usage ?? o) as Record<string, unknown>;
  const inTok = usage.input_tokens ?? usage.inputTokens;
  const outTok = usage.output_tokens ?? usage.outputTokens;
  if (typeof inTok === "number") parts.push(`${inTok} in`);
  if (typeof outTok === "number") parts.push(`${outTok} out`);
  return parts.length ? parts.join(" · ") : null;
}

function short(v: unknown, n = 90): string {
  const s = typeof v === "string" ? v : JSON.stringify(v);
  return s.length > n ? s.slice(0, n) + "…" : s;
}

function Event({ e }: { e: AgentEvent }) {
  switch (e.kind) {
    case "text":
      return <div className="bubble agent">{e.text}</div>;
    case "tool_call":
      return <div className={"log " + (e.framehand ? "tool" : "other")}>→ {e.name} {short(e.input)}</div>;
    case "tool_result":
      return e.ok ? <div className="log result">  {short(e.text ?? "done", 140)}</div>
        : <div className="log bad">  failed: {short(e.text ?? "", 140)}</div>;
    case "approval_requested":
      return <div className="log bad">{e.approved ? "allowed" : "declined"}: {short(e.what)}</div>;
    case "generated":
      return <div className="log tool">imported {e.media} (made by the agent)</div>;
    case "checkpoint":
      return <div className="log muted">checkpoint {e.id}</div>;
    case "turn_done": {
      const u = usageLine(e.usage);
      return u ? <div className="log muted">turn used {u}</div> : null;
    }
    case "error":
      return <div className="log bad">{e.message}</div>;
    case "started":
      return <div className="log muted">started {e.model ?? ""}</div>;
  }
}

export default function Chat({ project, video, go, docked }: { project: string; video: string; go: (r: Route) => void; docked?: boolean }) {
  const [entries, setEntries] = useState<ChatEntry[]>([]);
  const [clis, setClis] = useState<CliInfo[]>([]);
  const [cli, setCli] = useState<CliName>("claude");
  const [models, setModels] = useState<string[]>([]);
  const [model, setModel] = useState("");
  const [deep, setDeep] = useState(false);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [state, setState] = useState<VideoState | null>(null);
  const [frame, setFrame] = useState(0);
  const [img, setImg] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState("");
  const [cps, setCps] = useState<Checkpoint[]>([]);
  const [showSummary, setShowSummary] = useState(false);
  const logRef = useRef<HTMLDivElement>(null);
  const [asks, setAsks] = useState<ApprovalAsk[]>([]);
  const [voice, setVoice] = useState<"" | "listening" | "writing">("");
  const recorder = useRef<MediaRecorder | null>(null);

  // Voice prompts (M8): record, turn into text with whisper, and put the
  // words in the message box to check before sending.
  const toggleVoice = async () => {
    if (voice === "listening") { recorder.current?.stop(); return; }
    if (voice) return;
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const type = ["audio/webm", "audio/ogg", "audio/mp4"].find((t) => MediaRecorder.isTypeSupported(t)) ?? "";
      const rec = new MediaRecorder(stream, type ? { mimeType: type } : undefined);
      const chunks: Blob[] = [];
      rec.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
      rec.onstop = async () => {
        stream.getTracks().forEach((t) => t.stop());
        setVoice("writing");
        try {
          const blob = new Blob(chunks, { type: rec.mimeType });
          const bytes = new Uint8Array(await blob.arrayBuffer());
          let bin = "";
          for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
          const ext = rec.mimeType.includes("ogg") ? "ogg" : rec.mimeType.includes("mp4") ? "m4a" : "webm";
          const words = await api.voiceToText(project, btoa(bin), ext);
          setText((t) => (t.trim() ? t.trimEnd() + " " : "") + words);
        } catch (e) { setError(errText(e)); }
        setVoice("");
      };
      recorder.current = rec;
      rec.start();
      setVoice("listening");
    } catch (e) {
      setError("The microphone isn't available: " + errText(e));
    }
  };

  useEffect(() => {
    api.chatHistory(project, video).then((h) => {
      setEntries(h);
      const last = [...h].reverse().find((x) => x.role === "user");
      if (last?.cli) setCli(last.cli);
      if (last?.model) setModel(last.model);
    }).catch((e) => setError(errText(e)));
    api.clis().then(setClis);
  }, [project, video]);

  useEffect(() => {
    setModels([]);
    api.models(cli).then(setModels).catch(() => setModels([]));
  }, [cli]);

  useEffect(() => {
    const a = onAgentEvent((v, e) => { if (v === video) setEntries((x) => [...x, { at: Date.now() / 1000, role: "agent", event: e }]); });
    const b = onAgentDone((v, err) => {
      if (v !== video) return;
      setBusy(false);
      if (err) setError(err);
      api.checkpoints(project, video).then(setCps);
    });
    const c = onApprovalAsk((ask) => { if (ask.video === video) setAsks((x) => [...x, ask]); });
    return () => { a.then((f) => f()); b.then((f) => f()); c.then((f) => f()); };
  }, [project, video]);

  const answer = async (ask: ApprovalAsk, allow: boolean) => {
    setAsks((x) => x.filter((y) => y.id !== ask.id));
    try { await api.answerApproval(ask.id, allow); } catch (e) { setError(errText(e)); }
  };

  useEffect(() => { logRef.current?.scrollTo(0, logRef.current.scrollHeight); }, [entries]);

  // Watch the timeline: agents edit it from their own process.
  useEffect(() => {
    let alive = true;
    const tick = () => api.videoState(project, video).then((s) => { if (alive) setState((old) => (old && old.rev === s.rev ? old : s)); }).catch(() => {});
    tick();
    const t = setInterval(tick, 1000);
    api.checkpoints(project, video).then(setCps);
    return () => { alive = false; clearInterval(t); };
  }, [project, video]);

  const rev = state?.rev;
  const frames = state?.frames ?? 0;
  useEffect(() => {
    if (rev === undefined || docked) return;
    if (frames === 0) { setImg(null); return; }
    const f = Math.min(frame, Math.max(0, frames - 1));
    const t = setTimeout(() => {
      api.preview(project, video, f, 640).then((u) => { setImg(u); setPreviewError(""); })
        .catch((e) => setPreviewError(errText(e)));
    }, 120);
    return () => clearTimeout(t);
  }, [project, video, rev, frame, frames, docked]);

  const send = async () => {
    const m = text.trim();
    if (!m || busy) return;
    setError("");
    setBusy(true);
    setText("");
    setEntries((x) => [...x, { at: Date.now() / 1000, role: "user", text: m, cli, deep_check: deep }]);
    try {
      await api.chatSend(project, video, cli, model.trim() || null, m, deep);
    } catch (e) {
      setBusy(false);
      setError(errText(e));
    }
  };

  const act = async (action: "undo" | "redo" | "restore", id?: string) => {
    try { await api.history(project, video, action, id); } catch (e) { setError(errText(e)); }
  };

  const installed = clis.find((c) => c.cli === cli);
  return (
    <div className={"chat" + (docked ? " docked" : "")}>
      <section className="left">
        {!docked && (
          <div className="bar">
            <button onClick={() => go({ page: "project", project })}>← {state?.name ?? video}</button>
            <span className="spacer" />
            <button className="primary" onClick={() => go({ page: "editor", project, video })}>Open in editor</button>
          </div>
        )}
        <div className="log-area" ref={logRef}>
          {entries.length === 0 && <p className="muted">Tell the agent what to make. It edits this video with Framehand's tools; you see each step here and the result on the right.</p>}
          {entries.map((x, i) => x.role === "user"
            ? <div key={i} className="bubble user">{x.text}{x.deep_check && <span className="tag">deep check</span>}</div>
            : x.event ? <Event key={i} e={x.event} /> : null)}
          {asks.map((ask) => (
            <div key={ask.id} className="approval">
              <strong>Allow {ask.server} to run {ask.tool}?</strong>
              <span className="muted small">This uses your {ask.server} subscription.</span>
              <pre>{JSON.stringify(ask.input, null, 2)}</pre>
              <div className="row">
                <button className="primary" onClick={() => answer(ask, true)}>Allow</button>
                <button onClick={() => answer(ask, false)}>Deny</button>
              </div>
            </div>
          ))}
          {busy && <div className="log muted">working…</div>}
        </div>
        {error && <p className="error">{error}</p>}
        <div className="composer">
          <textarea placeholder="Message the agent" value={text} onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); } }} />
          <div className="row">
            <select value={cli} onChange={(e) => setCli(e.target.value as CliName)} disabled={busy}>
              {(clis.length ? clis : [{ cli: "claude", label: "Claude Code" }, { cli: "codex", label: "Codex" }] as CliInfo[])
                .map((c) => <option key={c.cli} value={c.cli}>{c.label}{c.path ? "" : " (not found)"}</option>)}
            </select>
            <input list="models" placeholder="model (default)" value={model} onChange={(e) => setModel(e.target.value)} disabled={busy} />
            <datalist id="models">{models.map((m) => <option key={m} value={m} />)}</datalist>
            <label className="check" title="Ask the agent to look over the finished video before it says it's done">
              <input type="checkbox" checked={deep} onChange={(e) => setDeep(e.target.checked)} /> Deep check
            </label>
            <span className="spacer" />
            <button onClick={toggleVoice} disabled={voice === "writing"}
              title="Speak your message. The words go in the box for you to check. The first time downloads the speech model.">
              {voice === "listening" ? "Stop talking" : voice === "writing" ? "Writing…" : "Speak"}
            </button>
            {busy ? <button className="danger" onClick={() => api.chatStop(project, video)}>Stop</button>
              : <button className="primary" disabled={!text.trim()} onClick={send}>Send</button>}
          </div>
          {installed && !installed.path && (
            <p className="muted small">{installed.label} wasn't found. Install it, sign in to it in a terminal, then reopen Framehand.</p>
          )}
        </div>
      </section>
      {!docked && <aside className="right">
        <div className="preview" style={{ aspectRatio: state ? `${state.width} / ${state.height}` : "16 / 9" }}>
          {img ? <img src={img} alt="preview" /> : <span className="muted">{frames === 0 ? "Empty timeline" : previewError || "Rendering…"}</span>}
        </div>
        <div className="row">
          <input type="range" min={0} max={Math.max(0, frames - 1)} value={Math.min(frame, Math.max(0, frames - 1))}
            onChange={(e) => setFrame(Number(e.target.value))} disabled={frames === 0} />
          <span className="mono">{fmtTime(Math.min(frame, frames), state?.fps ?? 30)} / {fmtTime(frames, state?.fps ?? 30)}</span>
        </div>
        <div className="row">
          <button onClick={() => act("undo")} disabled={busy}>Undo</button>
          <button onClick={() => act("redo")} disabled={busy}>Redo</button>
          <span className="spacer" />
          <button onClick={() => setShowSummary(!showSummary)}>{showSummary ? "Hide" : "Show"} timeline</button>
        </div>
        {showSummary && <pre className="summary">{state?.summary}</pre>}
        <h3>Checkpoints</h3>
        <ul className="cps">
          {[...cps].reverse().map((c) => (
            <li key={c.id}>
              <span title={c.id}>{c.label}</span>
              <button disabled={busy} onClick={() => act("restore", c.id)}>Restore</button>
            </li>
          ))}
          {cps.length === 0 && <li className="muted">None yet. One is saved after every agent turn.</li>}
        </ul>
        <Proposals project={project} />
      </aside>}
    </div>
  );
}
