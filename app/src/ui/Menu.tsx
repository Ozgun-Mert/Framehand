// Menus: the "..." and right-click menus, the project and format pickers and
// the model menu. One component, so keys work the same everywhere.
import { Check, ChevronRight } from "lucide-react";
import { ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

export interface Item {
  label: string;
  icon?: ReactNode;
  /** A second, quieter line. */
  note?: string;
  /** Shown at the right: a key or a value. */
  hint?: string;
  checked?: boolean;
  danger?: boolean;
  disabled?: boolean;
  onPick?: () => void;
  sub?: Entry[];
}
export type Entry = Item | "line" | { title: string } | { text: string };
export interface At { x: number; y: number; /** Open upwards from y. */ up?: boolean; /** Line up the right edge with x. */ right?: boolean }

const isItem = (e: Entry): e is Item => typeof e === "object" && "label" in e;
const usable = (e: Entry): e is Item => isItem(e) && !e.disabled;

/** Where a menu opens for a button: under it, or above it near the bottom. */
export function under(el: Element, opts: { up?: boolean; right?: boolean } = {}): At {
  const r = el.getBoundingClientRect();
  return { x: opts.right ? r.right : r.left, y: opts.up ? r.top - 6 : r.bottom + 4, ...opts };
}

export function Menu({ at, entries, close, width }: { at: At; entries: Entry[]; close: () => void; width?: number }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const down = (e: PointerEvent) => { if (!(e.target as Element).closest?.(".menu")) close(); };
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
      before?.focus?.({ preventScroll: true });
    };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return createPortal(<div ref={box}><List at={at} entries={entries} close={close} back={close} width={width} /></div>, document.body);
}

function List({ at, entries, close, back, width }: { at: At; entries: Entry[]; close: () => void; back: () => void; width?: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const [on, setOn] = useState(-1);
  const [open, setOpen] = useState<{ i: number; at: At } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current!;
    const { width: w, height: h } = el.getBoundingClientRect();
    const left = at.right ? at.x - w : at.x;
    const top = at.up ? at.y - h : at.y;
    setPos({
      left: Math.max(6, Math.min(left, window.innerWidth - w - 6)),
      top: Math.max(6, Math.min(top, window.innerHeight - h - 6)),
    });
    el.focus({ preventScroll: true }); // it must not be `visibility: hidden` here, or this does nothing
  }, [at.x, at.y]); // eslint-disable-line react-hooks/exhaustive-deps

  const openSub = (i: number) => {
    const row = ref.current!.querySelector(`[data-i="${i}"]`)!.getBoundingClientRect();
    const roomRight = window.innerWidth - row.right > 250;
    setOn(i);
    setOpen({ i, at: roomRight ? { x: row.right + 2, y: row.top - 5 } : { x: row.left - 2, y: row.top - 5, right: true } });
  };
  const pick = (e: Item, i: number) => {
    if (e.disabled) return;
    if (e.sub) { openSub(i); return; }
    close();
    e.onPick?.();
  };
  const step = (d: 1 | -1) => {
    let i = on < 0 && d < 0 ? entries.length : on;
    for (let n = 0; n < entries.length; n++) {
      i = (i + d + entries.length) % entries.length;
      if (usable(entries[i])) { setOn(i); return; }
    }
  };
  const key = (e: React.KeyboardEvent) => {
    if (open) return; // the side menu has the keys
    const cur = on >= 0 ? entries[on] : null;
    const digit = /^[1-9]$/.test(e.key) ? entries.findIndex((x) => usable(x) && x.hint === e.key) : -1;
    if (e.key === "ArrowDown") step(1);
    else if (e.key === "ArrowUp") step(-1);
    else if ((e.key === "Enter" || e.key === " ") && cur && isItem(cur)) pick(cur, on);
    else if (e.key === "ArrowRight" && cur && isItem(cur) && cur.sub) openSub(on);
    else if (e.key === "ArrowLeft" || e.key === "Escape") back();
    else if (digit >= 0) pick(entries[digit] as Item, digit);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const sub = open ? (entries[open.i] as Item).sub : undefined;
  return (
    <>
      <div className="menu" role="menu" tabIndex={-1} ref={ref} onKeyDown={key} onContextMenu={(e) => e.preventDefault()}
        style={{ left: pos?.left ?? 0, top: pos?.top ?? 0, opacity: pos ? 1 : 0, width }}>
        {entries.map((e, i) => {
          if (e === "line") return <hr key={i} />;
          if ("title" in e) return <div key={i} className="menu-title">{e.title}</div>;
          if ("text" in e) return <div key={i} className="menu-text">{e.text}</div>;
          return (
            <button key={i} data-i={i} role="menuitem" tabIndex={-1} disabled={e.disabled} aria-haspopup={e.sub ? "menu" : undefined}
              className={(on === i ? "on " : "") + (e.danger ? "danger" : "")}
              onPointerEnter={() => { setOn(i); if (e.sub) openSub(i); else setOpen(null); }}
              onClick={() => pick(e, i)}>
              {e.icon && <span className="menu-icon">{e.icon}</span>}
              <span className="menu-label">{e.label}{e.note && <small>{e.note}</small>}</span>
              {e.checked && <Check size={14} className="menu-check" />}
              {e.hint && <kbd>{e.hint}</kbd>}
              {e.sub && <ChevronRight size={14} className="menu-more" />}
            </button>
          );
        })}
      </div>
      {open && sub && <List key={open.i} at={open.at} entries={sub} close={close} back={() => { setOpen(null); ref.current?.focus(); }} />}
    </>
  );
}

/** A menu's open state: `open(place, entries)`, and `node` to render. */
export function useMenu(): { open: (at: At, entries: Entry[], width?: number) => void; node: ReactNode; shown: boolean } {
  const [m, setM] = useState<{ at: At; entries: Entry[]; width?: number } | null>(null);
  return {
    open: (at, entries, width) => setM({ at, entries, width }),
    node: m && <Menu at={m.at} entries={m.entries} width={m.width} close={() => setM(null)} />,
    shown: !!m,
  };
}
