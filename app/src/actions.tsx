// What the "..." and right-click menus of videos and projects do. The sidebar,
// the search and the video's title share them.
import { Brain, Eye, FolderOpen, Pencil, Pin, PinOff, Plus, SquarePen, Trash2, X } from "lucide-react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, errText, SidebarProject, SidebarVideo, VideoRef } from "./api";
import type { Route } from "./App";
import { refreshSidebar } from "./store";
import { askText, confirm, tell } from "./ui/Dialog";
import type { Entry } from "./ui/Menu";
import { showFolders } from "./Folders";

const ICON = 15;

export interface Go { (r: Route): void }

/** Run something and show what went wrong, if anything. */
export async function attempt(f: () => Promise<unknown>): Promise<boolean> {
  try { await f(); return true; } catch (e) {
    await tell({ title: "That didn't work", text: errText(e) });
    return false;
  }
}

const show = (project: string, video?: string) => attempt(async () => revealItemInDir(await api.folderOf(project, video)));

export async function renameVideo(at: VideoRef, name: string) {
  const to = await askText({ title: "Rename video", value: name, ok: "Rename" });
  if (to && to !== name && (await attempt(() => api.renameVideo(at.project, at.video, to)))) await refreshSidebar();
}

export async function deleteVideo(at: VideoRef, name: string, working: boolean, gone: () => void) {
  const yes = await confirm({
    title: `Delete “${name}”?`,
    text: `The video, its chat and its exports move to the Recycle Bin.${working ? " The agent is working on it and will be stopped." : ""} Your own files stay where they are.`,
    ok: "Delete", danger: true,
  });
  if (yes && (await attempt(() => api.deleteVideo(at.project, at.video)))) { gone(); await refreshSidebar(); }
}

export function videoMenu(p: SidebarProject, v: SidebarVideo, working: boolean, go: Go, gone: () => void): Entry[] {
  const at = { project: p.path, video: v.id };
  return [
    { label: "Rename", icon: <Pencil size={ICON} />, onPick: () => renameVideo(at, v.name) },
    { label: v.pinned ? "Unpin" : "Pin", icon: v.pinned ? <PinOff size={ICON} /> : <Pin size={ICON} />, onPick: () => api.pinVideo(p.path, v.id, !v.pinned).then(refreshSidebar) },
    { label: "Open in editor", icon: <SquarePen size={ICON} />, onPick: () => go({ page: "editor", ...at }) },
    { label: "Show in folder", icon: <FolderOpen size={ICON} />, onPick: () => show(p.path, v.id) },
    "line",
    { label: "Delete", icon: <Trash2 size={ICON} />, danger: true, onPick: () => deleteVideo(at, v.name, working, gone) },
  ];
}

export function projectMenu(p: SidebarProject, go: Go, gone: () => void): Entry[] {
  const remove: Entry = {
    label: "Remove from sidebar", icon: <X size={ICON} />,
    onPick: async () => {
      const yes = await confirm({
        title: `Remove “${p.name}” from the sidebar?`,
        text: "No file is deleted. Add the folder again to bring the project back.", ok: "Remove",
      });
      if (yes && (await attempt(() => api.removeProject(p.path)))) { gone(); await refreshSidebar(); }
    },
  };
  if (p.missing) return [remove];
  return [
    { label: "New video", icon: <Plus size={ICON} />, onPick: () => go({ page: "new", project: p.path }) },
    {
      label: "Rename", icon: <Pencil size={ICON} />,
      onPick: async () => {
        const to = await askText({ title: "Rename project", text: "The folder on your PC keeps its name.", value: p.name, ok: "Rename" });
        if (to && to !== p.name && (await attempt(() => api.renameProject(p.path, to)))) await refreshSidebar();
      },
    },
    { label: p.pinned ? "Unpin" : "Pin", icon: p.pinned ? <PinOff size={ICON} /> : <Pin size={ICON} />, onPick: () => api.pinProject(p.path, !p.pinned).then(refreshSidebar) },
    { label: "Project memory", icon: <Brain size={ICON} />, onPick: () => go({ page: "memory", project: p.path }) },
    { label: "Folders the agent can read", icon: <Eye size={ICON} />, onPick: () => showFolders(p) },
    { label: "Show in folder", icon: <FolderOpen size={ICON} />, onPick: () => show(p.path) },
    "line",
    remove,
  ];
}
