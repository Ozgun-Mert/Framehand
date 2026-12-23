// Small questions in the middle of the window: "Delete this video?" and
// "Rename". One host in App; anything can ask and wait for the answer.
import { ReactNode, useEffect, useRef, useState } from "react";

interface Ask {
  title: string; text?: ReactNode; ok: string; danger?: boolean;
  /** Ask for words, starting with these. */
  value?: string; placeholder?: string;
  /** Words to start with, one press each. */
  picks?: string[];
  /** Only something to read, with nothing to choose. */
  notice?: boolean;
  done: (answer: string | null) => void;
}

let show: ((a: Ask) => void) | null = null;

/** True when the user presses the button. */
export function confirm(q: { title: string; text?: ReactNode; ok: string; danger?: boolean }): Promise<boolean> {
  return new Promise((r) => show!({ ...q, done: (a) => r(a !== null) }));
}

/** Say something and wait until it's read. */
export function tell(q: { title: string; text: ReactNode }): Promise<void> {
  return new Promise((r) => show!({ ...q, ok: "OK", notice: true, done: () => r() }));
}

/** The words typed, or null when cancelled. */
export function askText(q: { title: string; text?: ReactNode; ok: string; value: string; placeholder?: string; picks?: string[] }): Promise<string | null> {
  return new Promise((r) => show!({ ...q, done: r }));
}

export function DialogHost() {
  const [ask, setAsk] = useState<Ask | null>(null);
  const [value, setValue] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const ok = useRef<HTMLButtonElement>(null);
  useEffect(() => { show = (a) => { setValue(a.value ?? ""); setAsk(a); }; return () => { show = null; }; }, []);
  useEffect(() => {
    if (!ask) return;
    if (input.current) { input.current.focus(); input.current.select(); } else ok.current?.focus();
  }, [ask]);
  if (!ask) return null;
  const typed = ask.value !== undefined;
  const end = (answer: string | null) => { setAsk(null); ask.done(answer); };
  const accept = () => { if (!typed) end(""); else if (value.trim()) end(value.trim()); };
  return (
    <div className="shade" onPointerDown={(e) => { if (e.target === e.currentTarget) end(null); }}
      onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); end(null); } }}>
      <div className="dialog" role="dialog" aria-modal="true" aria-label={ask.title}>
        <h2>{ask.title}</h2>
        {ask.text && <p>{ask.text}</p>}
        {ask.picks && <div className="row">{ask.picks.map((p) => <button key={p} className={value === p ? "on" : ""} onClick={() => { setValue(p); input.current?.focus(); }}>{p}</button>)}</div>}
        {typed && (
          <input ref={input} value={value} placeholder={ask.placeholder} onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter") accept(); }} />
        )}
        <div className="row end">
          {!ask.notice && <button onClick={() => end(null)}>Cancel</button>}
          <button ref={ok} className={ask.danger ? "danger" : "primary"} disabled={typed && !value.trim()} onClick={accept}>{ask.ok}</button>
        </div>
      </div>
    </div>
  );
}
