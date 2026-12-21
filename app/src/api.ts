// The app's backend commands (app/src-tauri/src/main.rs), typed.
import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

export type CliName = "claude" | "codex";

export interface Settings { projects_dir: string }
export interface CliInfo { cli: CliName; label: string; path: string | null; version: string | null }
export interface ProjectEntry { path: string; name: string; videos: number; format: string }
export interface VideoEntry { id: string; name: string; duration: number; rev: number }
export interface Overview {
  name: string; path: string; format: string; videos: VideoEntry[];
  memory: string; auto_approve: boolean; media: number;
}
export interface VideoState {
  id: string; name: string; rev: number; frames: number; fps: number;
  width: number; height: number; summary: string;
}
export interface Checkpoint { id: string; label: string; rev: number; created_at: number }
export interface Proposal { id: string; reason?: string; by?: string; change?: unknown; [k: string]: unknown }

export type AgentEvent =
  | { kind: "started"; session_id: string | null; model: string | null; tools: string[] }
  | { kind: "text"; text: string }
  | { kind: "tool_call"; name: string; framehand: boolean; input: unknown }
  | { kind: "tool_result"; name: string | null; ok: boolean; text: string | null }
  | { kind: "approval_requested"; what: string; approved: boolean }
  | { kind: "generated"; media: string; path: string }
  | { kind: "checkpoint"; id: string; label: string }
  | { kind: "turn_done"; usage: unknown }
  | { kind: "error"; message: string };

export interface ChatEntry {
  at: number; role: "user" | "agent"; text?: string; cli?: CliName;
  model?: string | null; deep_check?: boolean; event?: AgentEvent;
}

export const api = {
  settings: () => invoke<Settings>("settings"),
  setProjectsDir: (dir: string) => invoke<Settings>("set_projects_dir", { dir }),
  clis: () => invoke<CliInfo[]>("clis"),
  models: (cli: CliName) => invoke<string[]>("models", { cliName: cli }),
  projects: () => invoke<ProjectEntry[]>("projects"),
  createProject: (name: string, aspect: string, fps: number) =>
    invoke<string>("create_project", { name, aspect, fps }),
  overview: (project: string) => invoke<Overview>("overview", { project }),
  createVideo: (project: string, name: string, aspect?: string) =>
    invoke<string>("create_video", { project, name, aspect }),
  videoState: (project: string, video: string) => invoke<VideoState>("video_state", { project, video }),
  preview: (project: string, video: string, frame: number, width: number) =>
    invoke<string>("preview", { project, video, frame, width }),
  chatHistory: (project: string, video: string) => invoke<ChatEntry[]>("chat_history", { project, video }),
  checkpoints: (project: string, video: string) => invoke<Checkpoint[]>("checkpoints", { project, video }),
  history: (project: string, video: string, action: "undo" | "redo" | "restore", id?: string) =>
    invoke<string>("history", { project, video, action, id }),
  setAutoApprove: (project: string, on: boolean) => invoke<void>("set_auto_approve", { project, on }),
  proposals: (project: string) => invoke<Proposal[]>("proposals", { project }),
  decideProposal: (project: string, id: string, accept: boolean) =>
    invoke<string>("decide_proposal", { project, id, accept }),
  chatSend: (project: string, video: string, cli: CliName, model: string | null, message: string, deepCheck: boolean) =>
    invoke<void>("chat_send", { project, video, cliName: cli, model, message, deepCheck }),
  chatStop: (project: string, video: string) => invoke<void>("chat_stop", { project, video }),
};

export function onAgentEvent(f: (video: string, e: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<{ video: string; event: AgentEvent }>("agent-event", (m) => f(m.payload.video, m.payload.event));
}

export function onAgentDone(f: (video: string, error: string | null) => void): Promise<UnlistenFn> {
  return listen<{ video: string; error: string | null }>("agent-done", (m) => f(m.payload.video, m.payload.error));
}

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
