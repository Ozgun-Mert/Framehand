import { useEffect, useState } from "react";
import { api } from "./api";
import Home from "./Home";
import Project from "./Project";
import Chat from "./Chat";
import SettingsView from "./Settings";
import Editor from "./editor/Editor";

export type Route =
  | { page: "home" }
  | { page: "project"; project: string }
  | { page: "chat"; project: string; video: string }
  | { page: "editor"; project: string; video: string }
  | { page: "settings" };

export default function App() {
  // Reopen where you were (M6): the last screen is kept between runs.
  const [route, setRouteRaw] = useState<Route>(() => {
    try { return JSON.parse(localStorage.getItem("framehand.route") ?? "") as Route; } catch { return { page: "home" }; }
  });
  const setRoute = (r: Route) => { localStorage.setItem("framehand.route", JSON.stringify(r)); setRouteRaw(r); };
  const [crash, setCrash] = useState<string | null>(null);
  useEffect(() => {
    api.appStatus().then((s) => s.crashed_last_time && setCrash(s.logs)).catch(() => {});
  }, []);
  return (
    <div className="app">
      <header className="top">
        <button className="brand" onClick={() => setRoute({ page: "home" })}>
          <span className="logo" /> Framehand
        </button>
        <nav>
          <button className={route.page !== "settings" ? "on" : ""} onClick={() => setRoute({ page: "home" })}>
            Projects
          </button>
          <button className={route.page === "settings" ? "on" : ""} onClick={() => setRoute({ page: "settings" })}>
            Settings
          </button>
        </nav>
      </header>
      {crash && (
        <div className="banner">
          Framehand didn't close properly last time. Every edit up to the last one is saved. Crash notes, if any, are in {crash}.
          <button onClick={() => setCrash(null)}>OK</button>
        </div>
      )}
      <main>
        {route.page === "home" && <Home go={setRoute} />}
        {route.page === "project" && <Project project={route.project} go={setRoute} />}
        {route.page === "chat" && <Chat project={route.project} video={route.video} go={setRoute} />}
        {route.page === "editor" && <Editor project={route.project} video={route.video} go={setRoute} />}
        {route.page === "settings" && <SettingsView />}
      </main>
    </div>
  );
}
