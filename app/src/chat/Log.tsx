// The messages of a chat: yours, the agent's words, and one gray line per run
// of steps that opens on a click (plan M9 3.4).
import { Check, ChevronRight, CircleAlert, CircleX, ClipboardList, Copy, Ellipsis, LoaderCircle, ScanEye, Undo2 } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { memo, useEffect, useMemo, useState } from "react";
import Markdown from "react-markdown";
import type { ChatEntry, VideoPlan } from "../api";
import { FileIcon } from "../Composer";
import { PlanActions, PlanInChat, stage } from "./Plan";
import { Block, blocks, running, Step, stepLabel, summary, usageLine } from "./steps";
import { under, useMenu } from "../ui/Menu";

function CopyButton({ text }: { text: string }) {
  const [done, setDone] = useState(false);
  useEffect(() => { if (!done) return; const t = setTimeout(() => setDone(false), 1500); return () => clearTimeout(t); }, [done]);
  return (
    <button className="icon small" title="Copy" aria-label="Copy" onClick={() => navigator.clipboard.writeText(text).then(() => setDone(true)).catch(() => {})}>
      {done ? <Check size={14} /> : <Copy size={14} />}
    </button>
  );
}

const Words = memo(function Words({ text }: { text: string }) {
  return (
    <div className="words">
      <Markdown components={{
        // Links open in the browser, never in Framehand's own window, and
        // only web addresses do.
        a: ({ href, children }) => /^https?:\/\//.test(href ?? "")
          ? <a href={href} title={href} onClick={(e) => { e.preventDefault(); openUrl(href!).catch(() => {}); }}>{children}</a> : <span>{children}</span>,
        img: ({ alt }) => <span>{alt}</span>,
      }}>{text}</Markdown>
    </div>
  );
});

function pretty(v: unknown): string {
  return typeof v === "string" ? v : JSON.stringify(v, null, 2) ?? "";
}

function StepRow({ s }: { s: Step }) {
  const [open, setOpen] = useState(false);
  return (
    <li>
      <button className="fold" aria-expanded={open} onClick={() => setOpen(!open)}>
        {s.state === "running" ? <LoaderCircle size={13} className="spin" /> : s.state === "failed" ? <CircleX size={13} className="bad" /> : <Check size={13} />}
        <span>{stepLabel(s)}</span>
        {s.state === "failed" && <span className="muted">didn't work</span>}
      </button>
      {open && (
        <div className="raw">
          <h5>Asked for</h5><pre>{pretty(s.input ?? {})}</pre>
          {s.answer !== undefined && <><h5>Answer</h5><pre>{s.answer || "(nothing)"}</pre></>}
        </div>
      )}
    </li>
  );
}

function Steps({ steps, live, scene }: { steps: Step[]; live: boolean; scene?: string }) {
  const [open, setOpen] = useState(false);
  const now = live ? [...steps].reverse().find((s) => s.state === "running") : undefined;
  return (
    <div className="steps">
      <button className="fold" aria-expanded={open} onClick={() => setOpen(!open)}>
        {now && <LoaderCircle size={14} className="spin" />}
        <span>{now ? `${scene ? `${scene}: ` : ""}${running(now)}…` : summary(steps)}</span>
        <ChevronRight size={14} className={open ? "turned" : ""} />
      </button>
      {open && <ul>{steps.map((s, i) => <StepRow key={i} s={s} />)}</ul>}
    </div>
  );
}

function Mine({ e, busy, restore }: { e: ChatEntry; busy: boolean; restore: (e: ChatEntry) => void }) {
  return (
    <div className="mine">
      <div className="bubble">
        {e.files && e.files.length > 0 && <div className="chips">{e.files.map((f) => <span key={f.media} className="chip"><FileIcon name={f.name} /> <span className="name">{f.name}</span></span>)}</div>}
        {e.text}
      </div>
      <div className="mine-bar">
        {e.plan && <span className="muted small"><ClipboardList size={13} /> Plan</span>}
        {e.deep_check && <span className="muted small"><ScanEye size={13} /> Deep check</span>}
        {e.before && <button className="quiet small" disabled={busy} onClick={() => restore(e)}><Undo2 size={14} /> Restore video to before this</button>}
        <CopyButton text={e.text ?? ""} />
      </div>
    </div>
  );
}

function Said({ b }: { b: Block & { type: "text" } }) {
  const menu = useMenu();
  const usage = usageLine(b.usage);
  return (
    <div className="said">
      <Words text={b.text} />
      {b.last && (
        <div className={"said-bar" + (menu.shown ? " shown" : "")}>
          <CopyButton text={b.text} />
          <button className="icon small" title={usage ? `This turn: ${usage}` : "More"} aria-label="More" onClick={(e) => menu.open(under(e.currentTarget), [
            { label: "Copy", icon: <Copy size={15} />, onPick: () => navigator.clipboard.writeText(b.text).catch(() => {}) },
            ...(usage ? ["line" as const, { text: `This turn: ${usage}` }] : []),
          ])}><Ellipsis size={15} /></button>
        </div>
      )}
      {menu.node}
    </div>
  );
}

export default function Log({ entries, busy, restore, plans, planActions, waiting }: {
  entries: ChatEntry[]; busy: boolean; restore: (e: ChatEntry) => void; plans: VideoPlan[]; planActions: PlanActions;
  /** A card below waits for the user, so the agent isn't working. */
  waiting: boolean;
}) {
  const scene = busy ? stage(plans[plans.length - 1]) : undefined;
  const list = useMemo(() => blocks(entries), [entries]);
  const last = list[list.length - 1];
  const stepping = last?.type === "steps" && last.steps.some((s) => s.state === "running");
  return (
    <>
      {list.map((b, i) => {
        switch (b.type) {
          case "user": return <Mine key={i} e={b.entry} busy={busy} restore={restore} />;
          case "text": return <Said key={i} b={b} />;
          case "steps": return <Steps key={i} steps={b.steps} live={busy && !waiting && i === list.length - 1} scene={scene} />;
          case "plan": return <PlanInChat key={i} version={b.version} plans={plans} actions={planActions} />;
          case "answers": return <dl key={i} className="answers">{b.list.map(([q, a]) => <div key={q}><dt>{q}</dt><dd>{a}</dd></div>)}</dl>;
          case "quiet": return <p key={i} className="quiet-line">{b.text}</p>;
          case "error": return <p key={i} className="trouble" role="alert"><CircleAlert size={15} /> <span>{b.text}</span></p>;
        }
      })}
      {busy && waiting && <p className="quiet-line">Waiting for you</p>}
      {busy && !stepping && !waiting && <p className="quiet-line working"><LoaderCircle size={14} className="spin" /> {scene ? `${scene}: working…` : "Working…"}</p>}
    </>
  );
}
