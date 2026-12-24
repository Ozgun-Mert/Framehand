// A new video starts with a message, not a form (plan M9 3.3). Nothing is
// saved before it's sent.
import { ChevronDown, Folder, FolderPlus, RectangleHorizontal, RectangleVertical, Square } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { ReactNode, useEffect, useState } from "react";
import { api, Aspect, Choice, errText, FolderPick, Switches } from "./api";
import type { Route } from "./App";
import Composer from "./Composer";
import { sendMessage } from "./chat/send";
import { firstChoice, refreshSidebar, useStore } from "./store";
import { Entry, under, useMenu } from "./ui/Menu";
import { useKept } from "./ui/panes";

const SHAPES: { id: Aspect; label: string; note: string; icon: ReactNode }[] = [
  { id: "landscape", label: "Landscape", note: "1920 × 1080", icon: <RectangleHorizontal size={15} /> },
  { id: "vertical", label: "Vertical", note: "1080 × 1920", icon: <RectangleVertical size={15} /> },
  { id: "square", label: "Square", note: "1080 × 1080", icon: <Square size={15} /> },
];
const FPS = [24, 25, 30, 50, 60];

export default function NewVideo({ project, go, opener }: { project?: string; go: (r: Route) => void; opener: ReactNode }) {
  const projects = useStore((s) => s.projects);
  const models = useStore((s) => s.models);
  const [last, setLast] = useKept<string | null>("framehand.lastProject", null);
  const [folder, setFolder] = useState<FolderPick | null>(null);
  const [format, setFormat] = useState<{ aspect: Aspect; fps: number } | null>(null);
  const [choice, setChoice] = useState<Choice | null>(null);
  const [switches, setSwitches] = useState<Switches>({ plan: false, web: true });
  const [error, setError] = useState("");
  const menu = useMenu();

  useEffect(() => { api.choice("", "").then((c) => c && setChoice((now) => now ?? c)).catch(() => {}); }, []);

  const known = (projects ?? []).filter((p) => !p.missing);
  // The project you came from, else the one you used last, else the newest.
  const current = folder ? known.find((p) => p.path === folder.path)
    : known.find((p) => p.path === project) ?? known.find((p) => p.path === last) ?? known[0];
  const path = folder?.path ?? current?.path;
  const name = current?.name ?? folder?.name;
  const { aspect, fps } = format ?? { aspect: current?.aspect ?? "landscape", fps: current?.fps ?? 30 };
  const shape = SHAPES.find((s) => s.id === aspect)!;
  const model = choice ?? firstChoice(models);

  const choose = async () => {
    const got = await openDialog({ directory: true, title: "Choose a folder for the project" });
    if (typeof got !== "string") return;
    setError("");
    try { setFolder(await api.pickFolder(got)); setFormat(null); } catch (e) { setError(errText(e)); }
  };
  const recent: Entry[] = [...known]
    .sort((a, b) => (b.videos[0]?.touched ?? 0) - (a.videos[0]?.touched ?? 0)).slice(0, 8)
    .map((p) => ({
      label: p.name, note: p.path, icon: <Folder size={15} />, checked: p.path === path,
      onPick: () => { setFolder({ path: p.path, name: p.name, is_project: true }); setFormat(null); setError(""); },
    }));

  return (
    <div className="new-video">
      <div className="topbar bare">{opener}</div>
      <div className="middle">
        <h1>What should the video be?</h1>
        <Composer id="new" autoFocus choice={model} pick={(c) => { setChoice(c); api.setChoice(null, null, c).catch(() => {}); }} switches={switches} setSwitches={setSwitches}
          placeholder={path ? "Describe the video" : "Choose a folder below, then describe the video"}
          send={async (d) => {
            if (!path) throw new Error("Choose a folder for the project first.");
            const v = await api.newVideo(path, d.text, aspect, fps);
            setLast(v.project);
            await api.setSwitches(v.project, v.video, switches);
            await refreshSidebar();
            await sendMessage(v, d, model);
            go({ page: "chat", ...v });
          }}
          below={(
            <div className="under">
              <button className="quiet" title={path} onClick={(e) => menu.open(under(e.currentTarget), [
                ...(recent.length ? [...recent, "line" as const] : []),
                { label: "Choose folder…", icon: <FolderPlus size={15} />, onPick: choose },
              ], 340)}><Folder size={15} /> <span className="name">{name ?? "Choose a folder"}</span> <ChevronDown size={13} /></button>
              <button className="quiet" onClick={(e) => menu.open(under(e.currentTarget), [
                ...SHAPES.map((s): Entry => ({ label: s.label, hint: s.note, icon: s.icon, checked: s.id === aspect, onPick: () => setFormat({ aspect: s.id, fps }) })),
                "line",
                { label: "Frames per second", hint: String(fps), sub: FPS.map((f): Entry => ({ label: String(f), checked: f === fps, onPick: () => setFormat({ aspect, fps: f }) })) },
              ], 270)}>{shape.icon} {shape.label}, {fps} fps <ChevronDown size={13} /></button>
              {folder && !folder.is_project && <span className="muted small">Framehand keeps its files in a “.framehand” folder there. Yours stay where they are.</span>}
            </div>
          )} />
        {error && <p className="error small" role="alert">{error}</p>}
      </div>
      {menu.node}
    </div>
  );
}
