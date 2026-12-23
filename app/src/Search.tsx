// Ctrl+K: find a video or project by name.
import { Clapperboard, Folder, Search as SearchIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Route } from "./App";
import { Mark } from "./Sidebar";
import { useStore } from "./store";

export default function Search({ go, close }: { go: (r: Route) => void; close: () => void }) {
  const projects = useStore((s) => s.projects) ?? [];
  const [q, setQ] = useState("");
  const [on, setOn] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  const hits = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const fits = (s: string) => words.every((w) => s.toLowerCase().includes(w));
    const videos = projects.flatMap((p) => p.videos.map((v) => ({ p, v })))
      .filter(({ p, v }) => fits(`${v.name} ${p.name}`))
      .sort((a, b) => b.v.touched - a.v.touched);
    // Without words: the newest videos. A project matches by its own name.
    const folders = words.length ? projects.filter((p) => !p.missing && fits(p.name)) : [];
    return [...videos.slice(0, 40).map((x) => ({ ...x, key: `${x.p.path}|${x.v.id}` })), ...folders.map((p) => ({ p, v: null, key: p.path }))];
  }, [projects, q]);
  useEffect(() => setOn(0), [q]);
  useEffect(() => { list.current?.children[on]?.scrollIntoView({ block: "nearest" }); }, [on]);

  const pick = (i: number) => {
    const h = hits[i];
    if (h) go(h.v ? { page: "chat", project: h.p.path, video: h.v.id } : { page: "new", project: h.p.path });
  };
  const key = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") setOn((i) => Math.min(hits.length - 1, i + 1));
    else if (e.key === "ArrowUp") setOn((i) => Math.max(0, i - 1));
    else if (e.key === "Enter") pick(on);
    else if (e.key === "Escape") close();
    else return;
    e.preventDefault();
  };
  return (
    <div className="shade top" onPointerDown={(e) => { if (e.target === e.currentTarget) close(); }}>
      <div className="palette" role="dialog" aria-label="Search" onKeyDown={key}>
        <label><SearchIcon size={16} /><input autoFocus placeholder="Search videos and projects" value={q} onChange={(e) => setQ(e.target.value)} /></label>
        <ul ref={list} role="listbox">
          {hits.map((h, i) => (
            <li key={h.key} role="option" aria-selected={i === on} className={i === on ? "on" : ""} onPointerMove={() => setOn(i)} onClick={() => pick(i)}>
              {h.v ? <Clapperboard size={15} /> : <Folder size={15} />}
              <span className="name">{h.v ? h.v.name : h.p.name}</span>
              <span className="muted small">{h.v ? h.p.name : "Project"}</span>
              {h.v && <Mark project={h.p.path} video={h.v} />}
            </li>
          ))}
          {hits.length === 0 && <li className="muted">{q ? "Nothing has that name." : "No videos yet."}</li>}
        </ul>
      </div>
    </div>
  );
}
