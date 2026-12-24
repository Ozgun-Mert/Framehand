// The folders an agent may read in a project (plan M10 4), each with Remove.
import { Folder } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, SidebarProject } from "./api";
import { tell } from "./ui/Dialog";

function Folders({ project }: { project: string }) {
  const [list, setList] = useState<string[] | null>(null);
  const [error, setError] = useState("");
  const load = () => api.allowedFolders(project).then(setList).catch((e) => setError(errText(e)));
  useEffect(() => { load(); }, [project]); // eslint-disable-line react-hooks/exhaustive-deps
  const run = async (f: () => Promise<void>) => { setError(""); try { await f(); } catch (e) { setError(errText(e)); } await load(); };
  const add = async () => {
    const got = await openDialog({ directory: true, title: "Choose a folder the agent may read" });
    if (typeof got === "string") await run(() => api.allowFolder(project, got));
  };
  return (
    <span className="folders">
      <span>The agent can always read this project's own folder. It can also read:</span>
      {list?.length === 0 && <span className="muted">No other folder.</span>}
      {list?.map((f) => (
        <span key={f} className="folder-row"><Folder size={15} /> <span className="path">{f}</span>
          <button className="quiet small" onClick={() => run(() => api.disallowFolder(project, f))}>Remove</button></span>
      ))}
      <button onClick={add}>Add a folder</button>
      {error && <span className="error small">{error}</span>}
      <span className="muted small">Passwords and keys are always skipped, and it can't change anything in these folders.</span>
    </span>
  );
}

export const showFolders = (p: SidebarProject) => tell({ title: `Folders for “${p.name}”`, text: <Folders project={p.path} /> });
