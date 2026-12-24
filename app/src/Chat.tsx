// A video's chat: the log, requests that wait for you, and the message box.
// The video's screen and the editor's side panel both use it.
import { ArrowDown } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, ChatEntry, Choice, errText, onAgentDone, onAgentEvent, Proposal, Switches, videoKey, VideoPlan } from "./api";
import AskCard from "./chat/Asks";
import { ApprovalCard, LicenseCard, MemoryCard } from "./chat/Cards";
import Log from "./chat/Log";
import type { PlanActions } from "./chat/Plan";
import { sendMessage } from "./chat/send";
import Composer from "./Composer";
import { firstChoice, loadPlans, useStore, watch } from "./store";
import { confirm } from "./ui/Dialog";

/** Memory changes that wait for a yes or no, kept fresh while the chat is open. */
export function useProposals(project: string): { list: Proposal[]; load: () => void; decide: (p: Proposal, accept: boolean) => Promise<void> } {
  const [list, setList] = useState<Proposal[]>([]);
  const load = useCallback(() => {
    api.proposals(project).then((all) => setList(all.filter((p) => p.status === undefined || p.status === "pending"))).catch(() => {});
  }, [project]);
  useEffect(load, [load]);
  return { list, load, decide: async (p, accept) => { await api.decideProposal(project, p.id, accept); load(); } };
}

const NO_PLANS: VideoPlan[] = [];

/** What a storyboard's buttons do, in the chat and in the preview pane. */
export function usePlan(project: string, video: string): { plans: VideoPlan[]; actions: PlanActions } {
  const key = videoKey({ project, video });
  const plans = useStore((s) => s.plans[key]) ?? NO_PLANS;
  const busy = useStore((s) => s.running.has(key));
  const models = useStore((s) => s.models);
  const tell = (what: "made" | "keep") => window.dispatchEvent(new CustomEvent("framehand-plan", { detail: { key, what } }));
  return {
    plans,
    actions: {
      busy,
      make: async (p) => {
        await api.acceptPlan(project, video, p.version);
        await loadPlans({ project, video });
        const choice = (await api.choice(project, video)) ?? firstChoice(models);
        await sendMessage({ project, video }, { text: "Make the video from this plan.", files: [], deep: false }, choice);
        tell("made");
      },
      keep: () => tell("keep"),
    },
  };
}

export default function Chat({ project, video, proposals }: { project: string; video: string; proposals: ReturnType<typeof useProposals> }) {
  const at = { project, video };
  const key = videoKey(at);
  const busy = useStore((s) => s.running.has(key));
  const models = useStore((s) => s.models);
  const approvals = useStore((s) => s.approvals);
  const licenses = useStore((s) => s.licenses);
  const [entries, setEntries] = useState<ChatEntry[] | null>(null);
  const [choice, setChoice] = useState<Choice | null>(null);
  const allAsks = useStore((s) => s.asks);
  const { plans, actions } = usePlan(project, video);
  const [switches, setSwitches] = useState<Switches>({ plan: false, web: true });
  const box = useRef<HTMLDivElement>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  useEffect(() => { if (!note) return; const t = setTimeout(() => setNote(""), 6000); return () => clearTimeout(t); }, [note]);
  const [below, setBelow] = useState(false);
  const scroll = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const { load: loadProposals } = proposals;

  // The log on disk has everything; events that arrive while it's being read
  // may or may not be in it, so then it's read again.
  const reading = useRef(0);
  const missed = useRef(false);
  const read = useCallback(async () => {
    const mine = ++reading.current;
    try {
      let log: ChatEntry[];
      do { missed.current = false; log = await api.chatHistory(project, video); } while (missed.current && mine === reading.current);
      if (mine === reading.current) { reading.current = 0; setEntries(log); }
    } catch (e) { if (mine === reading.current) { reading.current = 0; setError(errText(e)); setEntries((x) => x ?? []); } }
  }, [project, video]);

  useEffect(() => {
    const offEvent = onAgentEvent((v, event) => {
      if (videoKey(v) !== key) return;
      if (event.kind === "tool_result" && event.name === "memory_propose_update") loadProposals();
      if (reading.current) { missed.current = true; return; }
      setEntries((x) => [...(x ?? []), { at: Date.now() / 1000, role: "agent", event }]);
    });
    // The written log is the truth at the end of a turn: it has the way back
    // to before your message, and which agent spoke.
    const offDone = onAgentDone((v, err) => {
      if (videoKey(v) !== key) return;
      read();
      loadProposals();
      if (err && /is busy$|not installed or not on PATH/.test(err)) setError(err);
    });
    read();
    api.choice(project, video).then((c) => c && setChoice(c)).catch(() => {});
    api.switches(project, video).then(setSwitches).catch(() => {});
    return () => { offEvent.then((f) => f()); offDone.then((f) => f()); };
  }, [key, read, loadProposals, project, video]);

  useEffect(() => { watch({ project, video }); return () => watch(null); }, [project, video]);

  const change = (s: Switches) => { setSwitches(s); api.setSwitches(project, video, s).catch((e) => setError(errText(e))); };
  // The storyboard's buttons, which are also in the preview pane.
  const changeRef = useRef(change);
  changeRef.current = change;
  const web = switches.web;
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent<{ key: string; what: "made" | "keep" }>).detail;
      if (d.key !== key) return;
      stick.current = true;
      if (d.what === "made") { setSwitches({ plan: false, web }); read(); return; }
      changeRef.current({ plan: true, web });
      box.current?.querySelector("textarea")?.focus();
    };
    window.addEventListener("framehand-plan", on);
    return () => window.removeEventListener("framehand-plan", on);
  }, [key, read, web]);
  const addFolder = async () => {
    const got = await openDialog({ directory: true, title: "Choose a folder the agent may read" });
    if (typeof got !== "string") return;
    setError("");
    try {
      await api.allowFolder(project, got);
      setNote(`The agent can read ${got} now.`);
    } catch (e) { setError(errText(e)); }
  };

  const cards = allAsks.filter((a) => videoKey(a) === key);
  const asks = approvals.filter((a) => videoKey(a) === key);
  const sounds = licenses.filter((l) => l.project === project && l.video === video);
  // Stay at the end while you're there; leave you alone when you scrolled up.
  useLayoutEffect(() => {
    const el = scroll.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [entries, asks.length, cards.length, plans, sounds.length, proposals.list.length, busy]);
  // The same when the window, the message box or the text above grows.
  useEffect(() => {
    const el = scroll.current!;
    const ro = new ResizeObserver(() => { if (stick.current) el.scrollTop = el.scrollHeight; });
    ro.observe(el);
    ro.observe(el.firstElementChild!);
    return () => ro.disconnect();
  }, []);
  const onScroll = () => {
    const el = scroll.current!;
    const end = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
    stick.current = end;
    setBelow(!end);
  };
  const toEnd = () => { stick.current = true; scroll.current!.scrollTo({ top: scroll.current!.scrollHeight, behavior: "smooth" }); };

  const model = choice ?? firstChoice(models);
  const restore = async (e: ChatEntry) => {
    const yes = await confirm({
      title: "Restore the video to before this message?",
      text: "The chat stays. The video as it is now is saved too, so Undo under the preview can bring it back.", ok: "Restore",
    });
    if (!yes) return;
    setError("");
    try { await api.restoreBefore(project, video, e.before!, e.text ?? ""); await read(); } catch (x) { setError(errText(x)); }
  };

  return (
    <div className="chat">
      <div className="chat-scroll" ref={scroll} onScroll={onScroll}>
        <div className="column" role="log" aria-live="polite">
          {entries?.length === 0 && !busy && <p className="empty">Tell the agent what to make. It edits this video, and you see the result on the right.</p>}
          {entries && <Log entries={entries} busy={busy} restore={restore} plans={plans} planActions={actions} waiting={cards.length > 0} />}
          {cards.map((a) => <AskCard key={a.id} ask={a} cli={model.cli} answered={read} />)}
          {asks.map((a) => <ApprovalCard key={a.id} ask={a} />)}
          {sounds.map((l) => <LicenseCard key={l.media} ask={l} />)}
          {proposals.list.map((p) => <MemoryCard key={p.id} p={p} decide={(yes) => proposals.decide(p, yes)} />)}
        </div>
      </div>
      <div className="column bottom" ref={box}>
        {below && <button className="to-end" title="To the newest message" aria-label="To the newest message" onClick={toEnd}><ArrowDown size={16} /></button>}
        {error && <p className="error small" role="alert">{error}</p>}
        {note && <p className="muted small path" role="status">{note}</p>}
        <Composer id={key} autoFocus busy={busy} choice={model} switches={switches} setSwitches={change} addFolder={addFolder}
          placeholder={switches.plan ? "Tell the agent what to plan" : "Message the agent"}
          pick={(c) => { setChoice(c); api.setChoice(project, video, c).catch(() => {}); }}
          stop={() => api.chatStop(project, video)}
          send={async (d) => {
            setError("");
            stick.current = true;
            const files = await sendMessage(at, d, model);
            setEntries((x) => [...(x ?? []), { at: Date.now() / 1000, role: "user", text: d.text, cli: model.cli, deep_check: d.deep, plan: switches.plan, files }]);
          }} />
      </div>
    </div>
  );
}
