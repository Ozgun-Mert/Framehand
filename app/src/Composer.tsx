// The message box (plan M9 3.5): text, files, voice, deep check, the model
// button and Send, the same for a new video and a running chat.
import { ArrowUp, AudioLines, Film, FolderOpen, Globe, GlobeOff, Image, Mic, Paperclip, Plus, ScanEye, Square, X } from "lucide-react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, Choice, errText, Switches } from "./api";
import ModeButton from "./ModeButton";
import ModelMenu from "./ModelMenu";
import { under, useMenu } from "./ui/Menu";

const VIDEO = ["mp4", "mov", "mkv", "webm", "avi", "m4v", "mts", "m2ts", "ts", "mxf", "mpg", "mpeg", "3gp", "wmv", "flv"];
const SOUND = ["wav", "mp3", "aac", "m4a", "flac", "ogg", "opus", "aif", "aiff", "wma"];
const PICTURE = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "svg"];
const MEDIA = [...VIDEO, ...SOUND, ...PICTURE];

const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
const ext = (path: string) => fileName(path).split(".").pop()?.toLowerCase() ?? "";

export function FileIcon({ name, size = 14 }: { name: string; size?: number }) {
  const e = ext(name);
  return SOUND.includes(e) ? <AudioLines size={size} /> : PICTURE.includes(e) ? <Image size={size} /> : <Film size={size} />;
}

export interface Draft { text: string; files: string[]; deep: boolean }
const EMPTY: Draft = { text: "", files: [], deep: false };
/** What was typed and not sent, per video, while you look at another one. */
const drafts = new Map<string, Draft>();

export default function Composer({ id, choice, pick, switches, setSwitches, addFolder, send, stop, busy, placeholder, below, autoFocus }: {
  /** Which draft this box keeps. */
  id: string;
  choice: Choice; pick: (c: Choice) => void;
  /** Plan or Make, and the internet. */
  switches: Switches; setSwitches: (s: Switches) => void;
  /** Lets the agent read another folder; not before there is a project. */
  addFolder?: () => void;
  /** Sends the message; the box empties when it resolves. */
  send: (d: Draft) => Promise<void>;
  stop?: () => void; busy?: boolean; placeholder: string; below?: ReactNode; autoFocus?: boolean;
}) {
  const [draft, setDraftRaw] = useState<Draft>(() => drafts.get(id) ?? EMPTY);
  const setDraft = (f: (d: Draft) => Draft) => setDraftRaw((d) => { const n = f(d); drafts.set(id, n); return n; });
  const [error, setError] = useState("");
  const [sending, setSending] = useState(false);
  const [over, setOver] = useState(false);
  const [voice, setVoice] = useState<"" | "listening" | "writing">("");
  const recorder = useRef<MediaRecorder | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const menu = useMenu();

  // The box grows with its text.
  useLayoutEffect(() => {
    const el = area.current!;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 260)}px`;
  }, [draft.text]);

  const add = (paths: string[]) => {
    const good = paths.filter((p) => MEDIA.includes(ext(p)));
    const bad = paths.filter((p) => !good.includes(p));
    setError(bad.length ? `${bad.map(fileName).join(", ")}: only video, sound and picture files can be added.` : "");
    setDraft((d) => ({ ...d, files: [...d.files, ...good.filter((p) => !d.files.includes(p))] }));
  };

  // Files dropped anywhere on the window go into the box.
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    try {
      getCurrentWebview().onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "enter") setOver(p.paths.length > 0);
        else if (p.type === "leave") setOver(false);
        else if (p.type === "drop") { setOver(false); if (p.paths.length) add(p.paths); }
      }).then((f) => { if (gone) f(); else off = f; }).catch(() => {});
    } catch { /* not in the app's window (tests) */ }
    return () => { gone = true; off?.(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => () => { if (recorder.current?.state === "recording") recorder.current.stop(); }, []);

  const pickFiles = async () => {
    const got = await openDialog({ multiple: true, title: "Add files", filters: [{ name: "Video, sound and pictures", extensions: MEDIA }] });
    if (got) add(Array.isArray(got) ? got : [got]);
  };

  const paste = async (e: React.ClipboardEvent) => {
    const files = [...e.clipboardData.files];
    if (!files.length) return;
    e.preventDefault();
    for (const f of files) {
      if (f.size > 200 * 1024 * 1024) { setError(`${f.name} is too big to paste. Add it with "+" instead.`); continue; }
      try { add([await api.keepPasted(f.name || "picture.png", base64(await f.arrayBuffer()))]); } catch (x) { setError(errText(x)); }
    }
  };

  // Voice prompts (M8): record, turn into text with whisper, and put the
  // words in the box to check before sending.
  const toggleVoice = async () => {
    if (voice === "listening") { recorder.current?.stop(); return; }
    if (voice) return;
    setError("");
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
          const kind = rec.mimeType.includes("ogg") ? "ogg" : rec.mimeType.includes("mp4") ? "m4a" : "webm";
          const words = await api.voiceToText(base64(await new Blob(chunks).arrayBuffer()), kind);
          setDraft((d) => ({ ...d, text: (d.text.trim() ? d.text.trimEnd() + " " : "") + words }));
          area.current?.focus();
        } catch (e) { setError(errText(e)); }
        setVoice("");
      };
      recorder.current = rec;
      rec.start();
      setVoice("listening");
    } catch (e) { setError(`The microphone isn't available: ${errText(e)}`); }
  };

  const ready = !busy && !sending && !voice && (draft.text.trim() !== "");
  const go = async () => {
    if (!ready) return;
    const d = { ...draft, text: draft.text.trim() };
    setSending(true);
    setError("");
    try {
      await send(d);
      drafts.delete(id);
      setDraftRaw({ ...EMPTY, deep: d.deep });
    } catch (e) { setError(errText(e)); }
    setSending(false);
  };

  return (
    <div className="composer-wrap">
      {error && <p className="error small" role="alert">{error}</p>}
      <div className={"composer" + (over ? " over" : "")}>
        {draft.files.length > 0 && (
          <div className="chips">
            {draft.files.map((f) => (
              <span key={f} className="chip" title={f}><FileIcon name={f} /> <span className="name">{fileName(f)}</span>
                <button className="icon small" aria-label={`Take out ${fileName(f)}`} onClick={() => setDraft((d) => ({ ...d, files: d.files.filter((x) => x !== f) }))}><X size={13} /></button>
              </span>
            ))}
          </div>
        )}
        <textarea ref={area} rows={1} autoFocus={autoFocus} placeholder={over ? "Drop the files to add them" : placeholder} value={draft.text}
          aria-label="Message" onPaste={paste} onChange={(e) => { const text = e.target.value; setDraft((d) => ({ ...d, text })); }}
          onKeyDown={(e) => {
            if (e.key === "Tab" && e.shiftKey) { e.preventDefault(); setSwitches({ ...switches, plan: !switches.plan }); }
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); go(); }
          }} />
        <div className="composer-bar">
          <ModeButton plan={switches.plan} set={(plan) => setSwitches({ ...switches, plan })} />
          <button className="icon" title="Add files, deep check, web" aria-label="Add" aria-haspopup="menu"
            onClick={(e) => menu.open(under(e.currentTarget, { up: true }), [
              { label: "Add files", icon: <Paperclip size={15} />, onPick: pickFiles },
              ...(addFolder ? [{ label: "Add a folder", icon: <FolderOpen size={15} />, note: "The agent may read everything in it", onPick: addFolder }] : []),
              "line",
              { label: "Deep check", icon: <ScanEye size={15} />, note: "The agent looks over the finished video before it says it's done", checked: draft.deep, onPick: () => setDraft((d) => ({ ...d, deep: !d.deep })) },
              { label: "Web", icon: <Globe size={15} />, note: busy ? "You can change this when the agent is done" : "The agent may search and open pages", checked: switches.web, disabled: busy, onPick: () => setSwitches({ ...switches, web: !switches.web }) },
            ], 290)}><Plus size={18} /></button>
          <button className={"icon" + (voice === "listening" ? " live" : "")} disabled={voice === "writing"} onClick={toggleVoice}
            aria-label={voice === "listening" ? "Stop talking" : "Speak"}
            title={voice === "listening" ? "Stop talking" : "Speak your message. The words go in the box for you to check. The first time downloads the speech model."}><Mic size={17} /></button>
          {voice && <span className="muted small">{voice === "listening" ? "Listening…" : "Writing it down…"}</span>}
          {draft.deep && (
            <span className="chip accent"><ScanEye size={13} /> Deep check
              <button className="icon small" aria-label="Turn off deep check" onClick={() => setDraft((d) => ({ ...d, deep: false }))}><X size={13} /></button>
            </span>
          )}
          {!switches.web && (
            <span className="chip"><GlobeOff size={13} /> Web is off
              <button className="icon small" aria-label="Turn the web on" disabled={busy} onClick={() => setSwitches({ ...switches, web: true })}><X size={13} /></button>
            </span>
          )}
          <span className="spacer" />
          <ModelMenu choice={choice} pick={pick} disabled={busy} />
          {busy && stop
            ? <button className="send stop" title="Stop" aria-label="Stop" onClick={stop}><Square size={12} fill="currentColor" /></button>
            : <button className="send" title="Send (Enter)" aria-label="Send" disabled={!ready} onClick={go}><ArrowUp size={17} /></button>}
        </div>
      </div>
      {below}
      {menu.node}
    </div>
  );
}

function base64(b: ArrayBuffer): string {
  const bytes = new Uint8Array(b);
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}
