// What the agent needs from you before it can go on (plan M10): a folder, an
// address it made up, and its questions.
import { CircleHelp, Download as DownloadIcon, Film, FolderOpen, Globe, Play } from "lucide-react";
import { useState } from "react";
import { api, Ask, errText, Question } from "../api";
import { answerAsk } from "../store";
import { Card } from "./Cards";

type Of<K extends Ask["kind"]> = Extract<Ask, { kind: K }>;

function FolderCard({ ask, to }: { ask: Of<"folder">; to: string }) {
  return (
    <Card icon={<FolderOpen size={16} />} title="May the agent read everything in this folder?"
      actions={[
        { label: "Allow for this project", main: true, run: () => answerAsk(ask, { allow: true }) },
        { label: "No", run: () => answerAsk(ask, { allow: false }) },
      ]}>
      <p className="path">{ask.data.folder}</p>
      <p className="muted small">What it reads goes to {to}, like your messages. Passwords and keys are skipped, and it can't change anything there.</p>
    </Card>
  );
}

function AddressCard({ ask }: { ask: Of<"address"> }) {
  return (
    <Card icon={<Globe size={16} />} title="Open this address?"
      actions={[{ label: "Open", main: true, run: () => answerAsk(ask, { allow: true }) }, { label: "Don't open", run: () => answerAsk(ask, { allow: false }) }]}>
      <p className="path">{ask.data.address}</p>
      <p className="muted small">The agent put it together itself. Whatever is written in it goes to that site, so check that nothing private is in there.</p>
    </Card>
  );
}

const clock = (secs: number) => `${Math.floor(secs / 60)}:${String(Math.floor(secs % 60)).padStart(2, "0")}`;
const WHAT = { image: "picture", svg: "picture", audio: "sound", video: "video" };

function DownloadCard({ ask }: { ask: Of<"download"> }) {
  const d = ask.data;
  const about = [d.name, d.size && d.kind !== "audio" ? `${d.size[0]} × ${d.size[1]}` : "", d.seconds ? clock(d.seconds) : ""].filter(Boolean).join(" · ");
  return (
    <Card icon={<DownloadIcon size={16} />} title={`Add this ${WHAT[d.kind]} from the web?`}
      actions={[{ label: "Allow", main: true, run: () => answerAsk(ask, { allow: true }) }, { label: "No", run: () => answerAsk(ask, { allow: false }) }]}>
      {d.picture && <img className="offer" src={`data:image/jpeg;base64,${d.picture}`} alt={d.name} />}
      <p>{about}</p>
      <dl className="origin">
        <dt>From</dt><dd title={d.address}>{d.from}</dd>
        <dt>License</dt><dd className={d.license ? "" : "warn"}>{d.license ?? "Not found"}</dd>
      </dl>
      {!d.license && <p className="muted small">Without a license you may not be allowed to publish it. Say yes only if you know you can use it.</p>}
    </Card>
  );
}

function WatchCard({ ask, to }: { ask: Of<"watch">; to: string }) {
  const { link, from, watching } = ask.data;
  const secs = watching && !watching.problem ? watching.secs ?? 0 : null;
  const no = { label: "Don't watch it", run: () => answerAsk(ask, { allow: false }) };
  return (
    <Card icon={<Play size={16} />} title={secs === null ? `Play this video from ${from.replace(/^www\./, "")} for the agent?` : `Watching, ${clock(secs)}`}
      actions={secs === null
        ? [{ label: watching ? "Open it again" : "Open the player", main: true, run: () => api.watchOpen(ask.id) }, no]
        : [{ label: "Done", main: true, run: () => api.watchDone(ask.id) }, { label: "Bring it to the front", run: () => api.watchOpen(ask.id) }, no]}>
      <p className="path">{link}</p>
      {watching?.problem && <p className="error small">{watching.problem} If it doesn't work, add the video as a file with "+".</p>}
      <p className="muted small">{secs === null
        ? `It opens in a small window. You press play, and Framehand takes small pictures and the sound of that window on this PC. The agent (${to}) gets some stills, the words and the timing; the rest is deleted. It takes as long as the video.`
        : "Press play in the window and let it run. It ends by itself when the video stops, or press Done."}</p>
    </Card>
  );
}

function RightsCard({ ask }: { ask: Of<"rights"> }) {
  return (
    <Card icon={<Film size={16} />} title={`May pieces of “${ask.data.name}” be used in your video?`}
      actions={[{ label: "Yes, I have the rights", main: true, run: () => answerAsk(ask, { allow: true }) }, { label: "No", run: () => answerAsk(ask, { allow: false }) }]}>
      <p className="muted small">The agent watched it as an example. If someone else made it, you need their permission. Your answer stays with the file.</p>
    </Card>
  );
}

function QuestionsCard({ ask, answered }: { ask: Of<"questions">; answered: () => void }) {
  const list = ask.data.questions;
  const [picked, setPicked] = useState<string[][]>(() => list.map(() => []));
  const [own, setOwn] = useState<string[]>(() => list.map(() => ""));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const pick = (i: number, q: Question, label: string) => setPicked((all) => all.map((p, n) => (n !== i ? p
    : p.includes(label) ? p.filter((x) => x !== label) : q.multiSelect ? [...p, label] : [label])));
  const says = list.map((_, i) => [...picked[i], own[i].trim()].filter(Boolean).join(", "));
  const send = async (answers: Record<string, string>) => {
    setBusy(true);
    setError("");
    try { await answerAsk(ask, { answers }); answered(); } catch (e) { setError(errText(e)); setBusy(false); }
  };
  const ready = says.every(Boolean) && !busy;
  const go = () => { if (ready) send(Object.fromEntries(list.map((q, i) => [q.question, says[i]]))); };
  return (
    <section className="ask-card questions" aria-label="Questions from the agent">
      {list.map((q, i) => (
        <fieldset key={i}>
          <legend>{i === 0 && <CircleHelp size={16} />} {q.question}</legend>
          <div className="options">
            {(q.options ?? []).map((o) => (
              <button key={o.label} className={"option" + (picked[i].includes(o.label) ? " on" : "")} role={q.multiSelect ? "checkbox" : "radio"}
                aria-checked={picked[i].includes(o.label)} disabled={busy} onClick={() => { pick(i, q, o.label); if (!q.multiSelect) setOwn((x) => x.map((v, n) => (n === i ? "" : v))); }}>
                <span>{o.label}</span>{o.description && <small>{o.description}</small>}
              </button>
            ))}
            <input value={own[i]} disabled={busy} placeholder="Something else" aria-label={`Your own answer: ${q.question}`}
              onChange={(e) => { const v = e.target.value; setOwn((x) => x.map((o, n) => (n === i ? v : o))); if (!q.multiSelect && v) setPicked((all) => all.map((p, n) => (n === i ? [] : p))); }}
              onKeyDown={(e) => { if (e.key === "Enter") go(); }} />
          </div>
        </fieldset>
      ))}
      {error && <p className="error small">{error}</p>}
      <div className="row">
        <button className="primary" disabled={!ready} onClick={go}>{list.length > 1 ? "Send answers" : "Answer"}</button>
        <button disabled={busy} title="The agent decides itself" onClick={() => send({})}>Skip</button>
      </div>
    </section>
  );
}

export default function AskCard({ ask, cli, answered }: { ask: Ask; cli: "claude" | "codex"; answered: () => void }) {
  switch (ask.kind) {
    case "folder": return <FolderCard ask={ask} to={cli === "claude" ? "Anthropic" : "OpenAI"} />;
    case "address": return <AddressCard ask={ask} />;
    case "download": return <DownloadCard ask={ask} />;
    case "watch": return <WatchCard ask={ask} to={cli === "claude" ? "Anthropic" : "OpenAI"} />;
    case "rights": return <RightsCard ask={ask} />;
    case "questions": return <QuestionsCard ask={ask} answered={answered} />;
  }
}
