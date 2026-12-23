// A video's chat: the log, requests that wait for you, and the message box.
// The video's screen and the editor's side panel both use it.
import { ArrowDown } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, ChatEntry, Choice, errText, onAgentDone, onAgentEvent, Proposal, videoKey } from "./api";
import { ApprovalCard, LicenseCard, MemoryCard } from "./chat/Cards";
import Log from "./chat/Log";
import { sendMessage } from "./chat/send";
import Composer from "./Composer";
import { firstChoice, useStore, watch } from "./store";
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

export default function Chat({ project, video, proposals }: { project: string; video: string; proposals: ReturnType<typeof useProposals> }) {
  const at = { project, video };
  const key = videoKey(at);
  const busy = useStore((s) => s.running.has(key));
  const models = useStore((s) => s.models);
  const approvals = useStore((s) => s.approvals);
  const licenses = useStore((s) => s.licenses);
  const [entries, setEntries] = useState<ChatEntry[] | null>(null);
  const [choice, setChoice] = useState<Choice | null>(null);
  const [error, setError] = useState("");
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
    return () => { offEvent.then((f) => f()); offDone.then((f) => f()); };
  }, [key, read, loadProposals, project, video]);

  useEffect(() => { watch({ project, video }); return () => watch(null); }, [project, video]);

  const asks = approvals.filter((a) => videoKey(a) === key);
  const sounds = licenses.filter((l) => l.project === project && l.video === video);
  // Stay at the end while you're there; leave you alone when you scrolled up.
  useLayoutEffect(() => {
    const el = scroll.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [entries, asks.length, sounds.length, proposals.list.length, busy]);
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
          {entries && <Log entries={entries} busy={busy} restore={restore} />}
          {asks.map((a) => <ApprovalCard key={a.id} ask={a} />)}
          {sounds.map((l) => <LicenseCard key={l.media} ask={l} />)}
          {proposals.list.map((p) => <MemoryCard key={p.id} p={p} decide={(yes) => proposals.decide(p, yes)} />)}
        </div>
      </div>
      <div className="column bottom">
        {below && <button className="to-end" title="To the newest message" aria-label="To the newest message" onClick={toEnd}><ArrowDown size={16} /></button>}
        {error && <p className="error small" role="alert">{error}</p>}
        <Composer id={key} autoFocus busy={busy} choice={model} placeholder="Message the agent"
          pick={(c) => { setChoice(c); api.setChoice(project, video, c).catch(() => {}); }}
          stop={() => api.chatStop(project, video)}
          send={async (d) => {
            setError("");
            stick.current = true;
            const files = await sendMessage(at, d, model);
            setEntries((x) => [...(x ?? []), { at: Date.now() / 1000, role: "user", text: d.text, cli: model.cli, deep_check: d.deep, files }]);
          }} />
      </div>
    </div>
  );
}
