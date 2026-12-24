// Requests that wait for you, as cards in the chat (plan M9 3.4): a
// Higgsfield call, a memory change, and sound with no license on record.
import { Brain, ChevronRight, Clapperboard, Music } from "lucide-react";
import { ReactNode, useState } from "react";
import { ApprovalAsk, errText, Proposal } from "../api";
import { answerApproval, answerLicense, LicenseWait } from "../store";
import { askText } from "../ui/Dialog";

export function Card({ icon, title, children, actions, details }: { icon: ReactNode; title: string; children?: ReactNode; actions: { label: string; main?: boolean; run: () => Promise<unknown> }[]; details?: unknown }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [open, setOpen] = useState(false);
  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try { await f(); } catch (e) { setError(errText(e)); }
    setBusy(false);
  };
  return (
    <section className="ask-card">
      <h3>{icon} {title}</h3>
      {children}
      {details !== undefined && (
        <button className="fold" aria-expanded={open} onClick={() => setOpen(!open)}><ChevronRight size={14} className={open ? "turned" : ""} /> Details</button>
      )}
      {open && <pre>{JSON.stringify(details, null, 2)}</pre>}
      {error && <p className="error small">{error}</p>}
      <div className="row">
        {actions.map((a) => <button key={a.label} className={a.main ? "primary" : ""} disabled={busy} onClick={() => run(a.run)}>{a.label}</button>)}
      </div>
    </section>
  );
}

export function ApprovalCard({ ask }: { ask: ApprovalAsk }) {
  const name = ask.server.charAt(0).toUpperCase() + ask.server.slice(1);
  const prompt = (ask.input as { prompt?: unknown } | null)?.prompt;
  const what = /video/i.test(ask.tool) ? "make a video clip" : /image|picture/i.test(ask.tool) ? "make a picture" : /audio|speech|voice|music/i.test(ask.tool) ? "make sound" : "do something";
  return (
    <Card icon={<Clapperboard size={16} />} title={`Let ${name} ${what}?`} details={{ request: ask.tool, ...(ask.input as object) }}
      actions={[{ label: "Allow", main: true, run: () => answerApproval(ask, true) }, { label: "Don't allow", run: () => answerApproval(ask, false) }]}>
      {typeof prompt === "string" && <blockquote>{prompt}</blockquote>}
      <p className="muted small">This uses credits of your {name} subscription.</p>
    </Card>
  );
}

const MEMORY: Record<string, string> = {
  character: "a character", style_kit: "the style kit", editing_style: "the editing style", story: "the story", facts: "the facts", recipe: "a recipe",
};

export function MemoryCard({ p, decide }: { p: Proposal; decide: (accept: boolean) => Promise<unknown> }) {
  const kind = MEMORY[p.change?.kind ?? ""] ?? "something";
  return (
    <Card icon={<Brain size={16} />} title={`Change ${kind} in project memory?`} details={p.change?.value}
      actions={[{ label: "Accept", main: true, run: () => decide(true) }, { label: "Reject", run: () => decide(false) }]}>
      {p.reason && <p>{p.reason}</p>}
      <p className="muted small">New videos in this project will use it. Finished ones keep what they were made with.</p>
    </Card>
  );
}

/** Ask what a sound file is; null when cancelled. */
export function askLicense(name: string): Promise<string | null> {
  return askText({
    title: `What license does “${name}” have?`, text: "Framehand keeps it on record with the file.",
    value: "", placeholder: "For example: CC0, or the name of the pack you bought", picks: ["CC0", "CC BY 4.0", "Royalty-free, bought"], ok: "Save",
  });
}

export function LicenseCard({ ask }: { ask: LicenseWait }) {
  return (
    <Card icon={<Music size={16} />} title={`May the agent use “${ask.name}”?`}
      actions={[
        { label: "It's my own", main: true, run: () => answerLicense(ask, "own") },
        { label: "It has a license…", run: async () => { const l = await askLicense(ask.name); if (l) await answerLicense(ask, l); } },
        { label: "Don't use it", run: () => answerLicense(ask, null) },
      ]}>
      <p className="muted small">Framehand only uses sound with a license on record, and asks once for each file.</p>
    </Card>
  );
}
