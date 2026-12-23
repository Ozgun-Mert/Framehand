// Projects and their videos, on every screen (plan M9 3.2).
import { ChevronDown, ChevronRight, CircleAlert, Ellipsis, Folder, FolderOpen, FolderPlus, LoaderCircle, PanelLeft, Pin, Plus, Search as SearchIcon, Settings, SquarePlus } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { KeyboardEvent, MouseEvent, useState } from "react";
import { attempt, projectMenu, videoMenu } from "./actions";
import { api, SidebarProject, SidebarVideo, videoKey } from "./api";
import type { Route } from "./App";
import { needsYou, refreshSidebar, useStore } from "./store";
import { At, Entry, under, useMenu } from "./ui/Menu";

/** Videos shown per project before "Show more". */
const FIRST = 5;

/** Pick a folder and put it in the sidebar, as a project. */
export async function addProject(go: (r: Route) => void) {
  const folder = await openDialog({ directory: true, title: "Choose a folder for the project" });
  if (typeof folder !== "string") return;
  if (await attempt(() => api.addFolder(folder))) { await refreshSidebar(); go({ page: "new", project: folder }); }
}

export function Mark({ project, video }: { project: string; video: SidebarVideo }) {
  const at = { project, video: video.id };
  const working = useStore((s) => s.running.has(videoKey(at)));
  const needs = useStore((s) => needsYou(s, at));
  const watching = useStore((s) => s.watching === videoKey(at));
  if (needs) return <span className="mark needs" title="Needs you"><CircleAlert size={14} aria-label="Needs you" /></span>;
  if (working) return <span className="mark" title="Working"><LoaderCircle size={14} className="spin" aria-label="Working" /></span>;
  if (video.unseen && !watching) return <span className="mark" title="Finished"><i className="dot" role="img" aria-label="Finished" /></span>;
  return null;
}

/** Enter and the menu key work on rows that aren't real buttons. */
const keys = (pick: () => void, menu: (at: At) => void) => (e: KeyboardEvent<HTMLElement>) => {
  if (e.target !== e.currentTarget) return;
  if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(); }
  if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) { e.preventDefault(); menu(under(e.currentTarget)); }
};

export default function Sidebar({ route, go, width, hide, search, settings }: {
  route: Route; go: (r: Route) => void; width: number; hide: () => void; search: () => void; settings: () => void;
}) {
  const projects = useStore((s) => s.projects);
  const running = useStore((s) => s.running);
  const [all, setAll] = useState<string[]>([]);
  const menu = useMenu();
  const here = "video" in route ? videoKey(route) : "";

  const videoRow = (p: SidebarProject, v: SidebarVideo, inPinned = false) => {
    const key = videoKey({ project: p.path, video: v.id });
    const pick = () => go({ page: "chat", project: p.path, video: v.id });
    const entries = (): Entry[] => videoMenu(p, v, running.has(key), go, () => { if (here === key) go({ page: "new", project: p.path }); });
    const at = (e: MouseEvent) => { e.preventDefault(); e.stopPropagation(); menu.open({ x: e.clientX, y: e.clientY }, entries()); };
    return (
      <div key={key} className={"row-item video" + (here === key ? " on" : "")} role="button" tabIndex={0} title={inPinned ? `${v.name} (${p.name})` : v.name}
        aria-current={here === key || undefined} onClick={pick} onKeyDown={keys(pick, (a) => menu.open(a, entries()))} onContextMenu={at}>
        <span className="name">{v.name}</span>
        <Mark project={p.path} video={v} />
        <button className="icon small hover" aria-label={`More for ${v.name}`} title="More" onClick={(e) => { e.stopPropagation(); menu.open(under(e.currentTarget), entries()); }}><Ellipsis size={15} /></button>
      </div>
    );
  };

  const projectRows = (p: SidebarProject) => {
    const toggle = async () => { if (!p.missing) { await api.openProject(p.path, !p.open); await refreshSidebar(); } };
    const entries = () => projectMenu(p, go, () => { if ("project" in route && route.project === p.path) go({ page: "new" }); });
    const shown = all.includes(p.path) ? p.videos : p.videos.slice(0, FIRST);
    // The open video is always in view.
    const mine = p.videos.find((v) => videoKey({ project: p.path, video: v.id }) === here);
    const list = mine && !shown.includes(mine) ? [...shown, mine] : shown;
    return (
      <div key={p.path} className="project">
        <div className={"row-item" + (p.missing ? " missing" : "")} role="button" tabIndex={0} aria-expanded={p.missing ? undefined : p.open}
          title={p.missing ? `${p.path} isn't there. It was moved, renamed or is on a drive that isn't connected.` : p.path}
          onClick={toggle} onKeyDown={keys(toggle, (a) => menu.open(a, entries()))}
          onContextMenu={(e) => { e.preventDefault(); menu.open({ x: e.clientX, y: e.clientY }, entries()); }}>
          <span className="lead">
            {p.open && !p.missing ? <FolderOpen size={15} /> : <Folder size={15} />}
            {p.open ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
          </span>
          <span className="name">{p.name}</span>
          {p.missing && <span className="muted small">not found</span>}
          <button className="icon small hover" aria-label={`More for ${p.name}`} title="More" onClick={(e) => { e.stopPropagation(); menu.open(under(e.currentTarget), entries()); }}><Ellipsis size={15} /></button>
          {!p.missing && <button className="icon small hover" aria-label={`New video in ${p.name}`} title="New video here" onClick={(e) => { e.stopPropagation(); go({ page: "new", project: p.path }); }}><Plus size={15} /></button>}
        </div>
        {p.open && !p.missing && (
          <div className="videos">
            {list.map((v) => videoRow(p, v))}
            {p.videos.length === 0 && <div className="none">No videos yet</div>}
            {p.videos.length > FIRST && (
              <button className="link" onClick={() => setAll(all.includes(p.path) ? all.filter((x) => x !== p.path) : [...all, p.path])}>
                {all.includes(p.path) ? "Show less" : "Show more"}
              </button>
            )}
          </div>
        )}
      </div>
    );
  };

  const pinned = (projects ?? []).flatMap((p) => p.videos.filter((v) => v.pinned).map((v) => ({ p, v })));
  return (
    <nav className="sidebar" style={{ width }} aria-label="Projects and videos">
      <header>
        <span className="brand"><i className="logo" /> Framehand</span>
        <button className="icon" title="Hide the sidebar (Ctrl+B)" aria-label="Hide the sidebar" onClick={hide}><PanelLeft size={17} /></button>
      </header>
      <button className={"side-button" + (route.page === "new" ? " on" : "")} title="Ctrl+N"
        onClick={() => go({ page: "new", project: "project" in route ? route.project : undefined })}><SquarePlus size={16} /> New video</button>
      <button className="side-button" onClick={search}><SearchIcon size={16} /> Search <kbd>Ctrl+K</kbd></button>
      <div className="scroll">
        {pinned.length > 0 && (
          <section>
            <h4><Pin size={12} /> Pinned</h4>
            {pinned.map(({ p, v }) => videoRow(p, v, true))}
          </section>
        )}
        <section>
          <h4>Projects <button className="icon small" title="Add a folder as a project" aria-label="Add a folder as a project" onClick={() => addProject(go)}><FolderPlus size={15} /></button></h4>
          {projects?.map(projectRows)}
          {projects?.length === 0 && <p className="none">Any folder on your PC can be a project. Pick one with the button above, or just start a new video.</p>}
        </section>
      </div>
      <button className="side-button" onClick={settings}><Settings size={16} /> Settings</button>
      {menu.node}
    </nav>
  );
}
