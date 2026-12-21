import { useState } from "react";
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
  const [route, setRoute] = useState<Route>({ page: "home" });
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
