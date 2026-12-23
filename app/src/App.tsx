// The window: the sidebar, the screen, and what floats over them (plan M9 3.1).
import { PanelLeft } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import Editor from "./editor/Editor";
import Memory from "./Memory";
import NewVideo from "./NewVideo";
import Search from "./Search";
import SettingsView from "./Settings";
import Sidebar from "./Sidebar";
import { connect, useStore } from "./store";
import { DialogHost } from "./ui/Dialog";
import { Resizer, useKept } from "./ui/panes";
import VideoPage from "./VideoPage";

export type Route =
  | { page: "new"; project?: string }
  | { page: "chat"; project: string; video: string }
  | { page: "editor"; project: string; video: string }
  | { page: "memory"; project: string };

const PAGES = ["new", "chat", "editor", "memory"];

export default function App() {
  // Reopen where you were (M6). Screens from before M9 start at New video.
  const [kept, setKept] = useKept<Route>("framehand.route", { page: "new" });
  const route: Route = kept && PAGES.includes(kept.page) ? kept : { page: "new" };
  const [side, setSide] = useKept("framehand.sidebar", { width: 260, shown: true });
  // The editor needs the width, so the sidebar starts hidden there each time.
  const [sideInEditor, setSideInEditor] = useState(false);
  const [settings, setSettings] = useState(false);
  const [search, setSearch] = useState(false);
  const [crash, setCrash] = useState<string | null>(null);
  const projects = useStore((s) => s.projects);

  const go = (r: Route) => { setKept(r); setSettings(false); setSearch(false); };
  const inEditor = route.page === "editor";
  const shown = inEditor ? sideInEditor : side.shown;
  const toggleSide = () => (inEditor ? setSideInEditor(!sideInEditor) : setSide({ ...side, shown: !side.shown }));

  useEffect(connect, []);
  useEffect(() => {
    api.appStatus().then((s) => s.crashed_last_time && setCrash(s.logs)).catch(() => {});
  }, []);
  useEffect(() => { if (!inEditor) setSideInEditor(false); }, [inEditor]);

  // A video or project that's gone (deleted, or its folder moved) has no screen.
  const at = "project" in route ? route.project : undefined;
  const video = "video" in route ? route.video : undefined;
  useEffect(() => {
    if (!projects || !at) return;
    const p = projects.find((x) => x.path === at);
    if (!p || p.missing || (video && !p.videos.some((v) => v.id === video))) setKept({ page: "new", project: p && !p.missing ? at : undefined });
  }, [projects, at, video, setKept]);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      const k = e.key.toLowerCase();
      if (k === "b") toggleSide();
      else if (k === "n") go({ page: "new", project: at });
      else if (k === "k") setSearch((s) => !s);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });

  const opener = !shown && (
    <button className="icon" title="Show the sidebar (Ctrl+B)" aria-label="Show the sidebar" onClick={toggleSide}><PanelLeft size={17} /></button>
  );
  return (
    <div className="app">
      {shown && (
        <>
          <Sidebar route={route} go={go} width={side.width} hide={toggleSide} search={() => setSearch(true)} settings={() => setSettings(true)} />
          <Resizer label="Sidebar width" side="left" size={side.width} min={200} max={420} set={(width) => setSide({ ...side, width })} />
        </>
      )}
      <main>
        {crash && (
          <div className="banner">
            <span>Framehand didn't close properly last time. Every edit up to the last one is saved. Crash notes, if any, are in {crash}.</span>
            <button onClick={() => setCrash(null)}>OK</button>
          </div>
        )}
        {route.page === "new" && <NewVideo key={route.project ?? ""} project={route.project} go={go} opener={opener} />}
        {route.page === "chat" && <VideoPage key={`${route.project}|${route.video}`} project={route.project} video={route.video} go={go} opener={opener} />}
        {route.page === "editor" && <Editor key={`${route.project}|${route.video}`} project={route.project} video={route.video} go={go} opener={opener} />}
        {route.page === "memory" && <Memory key={route.project} project={route.project} go={go} opener={opener} />}
      </main>
      {settings && <SettingsView close={() => setSettings(false)} />}
      {search && <Search go={go} close={() => setSearch(false)} />}
      <DialogHost />
    </div>
  );
}
