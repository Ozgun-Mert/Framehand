// The app's backend commands (app/src-tauri/src/main.rs), typed.
import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

export type CliName = "claude" | "codex";

export interface Settings { projects_dir: string; hardware: string; playback_proxies: boolean; higgsfield: boolean; higgsfield_ask: boolean }

/** A Higgsfield call waiting for the user's OK (M7). */
export interface ApprovalAsk { id: number; video: string; server: string; tool: string; input: unknown }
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
  appStatus: () => invoke<{ crashed_last_time: boolean; logs: string }>("app_status"),
  setHardware: (hardware: string) => invoke<Settings>("set_hardware", { hardware }),
  setPlaybackProxies: (on: boolean) => invoke<Settings>("set_playback_proxies", { on }),
  setHiggsfield: (on: boolean, ask: boolean) => invoke<Settings>("set_higgsfield", { on, ask }),
  answerApproval: (id: number, allow: boolean) => invoke<void>("answer_approval", { id, allow }),
  voiceToText: (project: string, audio: string, ext: string) => invoke<string>("voice_to_text", { project, audio, ext }),
  hardwareFound: () => invoke<string[]>("hardware_found"),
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
  timeline: (project: string, video: string) => invoke<Timeline>("timeline", { project, video }),
  edit: (project: string, video: string, commands: Command[], label?: string, expect?: Record<string, number>) =>
    invoke<string>("edit", { project, video, commands, label, expect }),
  tool: (project: string, name: string, args: Record<string, unknown>) =>
    invoke<string>("tool_call", { project, name, args }),
  media: (project: string) => invoke<MediaRecord[]>("media", { project }),
  mediaFrame: (project: string, media: string, secs: number, width: number) =>
    invoke<string>("media_frame", { project, media, secs, width }),
  mediaPeaks: (project: string, media: string, buckets: number) =>
    invoke<number[]>("media_peaks", { project, media, buckets }),
  frameRaw: (project: string, video: string, frame: number, width: number) =>
    invoke<unknown>("frame_raw", { project, video, frame, width }).then(bytes),
  previewMix: (project: string, video: string) => invoke<unknown>("preview_mix", { project, video }).then(bytes),
  scopes: (project: string, video: string, frame: number) => invoke<Scopes>("scopes", { project, video, frame }),
  presets: () => invoke<ExportPreset[]>("presets"),
  luts: (project: string) => invoke<string[]>("luts", { project }),
  jobs: (project: string) => invoke<Job[]>("jobs", { project }),
  cancelJob: (project: string, id: string) => invoke<void>("cancel_job", { project, id }),
};

// The timeline as stored (crates/framehand-core/src/timeline.rs).
export type Prop<T> = T | { keyframes: { t: number; v: T; easing?: string }[] };
export interface Transform { position?: Prop<[number, number]>; scale?: Prop<number>; rotation?: Prop<number>; opacity?: Prop<number> }
export type Effect =
  | { type: "color"; on?: boolean; exposure?: Prop<number>; contrast?: Prop<number>; saturation?: Prop<number>; temperature?: Prop<number>; tint?: Prop<number> }
  | { type: "lut"; on?: boolean; file: string; strength?: Prop<number> }
  | { type: "blur"; on?: boolean; radius: Prop<number> }
  | { type: "vignette"; on?: boolean; amount: Prop<number> };
export interface BaseItem { id?: string; duration?: number; rev?: number; transform?: Transform; effects?: Effect[] }
export type Item =
  | (BaseItem & { type: "clip"; media: string; source_in: { frames: number; rate: string }; volume?: Prop<number>; fit?: string; name?: string })
  | (BaseItem & { type: "gap"; duration: number })
  | (BaseItem & { type: "transition"; kind?: string; in_offset: number; out_offset: number })
  | (BaseItem & { type: "text"; text: string; style?: Record<string, unknown> })
  | (BaseItem & { type: "shape"; shape: { kind: string; width: number; height: number; radius?: number }; fill?: string; stroke?: string; stroke_width?: number })
  | (BaseItem & { type: "svg"; source: unknown })
  | (BaseItem & { type: "character"; character: string; pose?: string })
  | (BaseItem & { type: "adjustment" });
export interface Track { id: string; kind: "video" | "audio"; name: string; items: Item[]; muted?: boolean; hidden?: boolean; locked?: boolean; volume?: number }
export interface Timeline {
  id: string; name: string; rev: number; memory_version?: string;
  format: { width: number; height: number; fps: string; sample_rate?: number };
  tracks: Track[]; markers?: { frame: number; label: string }[];
}
export type Command = Record<string, unknown> & { op: string };
export interface MediaRecord {
  id: string; name: string; kind: "video" | "audio" | "image" | "svg"; license?: string | null; tags: string[];
  info: { duration_secs?: number; width?: number; height?: number; fps?: string; sample_rate?: number };
  proxy?: string | null;
}
export interface Scopes { histogram: { r: number[]; g: number[]; b: number[]; luma: number[] }; waveform: string; vectorscope: string }
export interface ExportPreset { id: string; label: string; preset: string; short_side: number | null; shape: string | null }
export interface Job {
  id: string; kind: string; label: string;
  status: { state: "queued" | "running" | "done" | "failed" | "cancelled"; progress?: number; note?: string; result?: { path?: string }; error?: string };
}

/** Binary command results arrive as an ArrayBuffer, a typed array or, on
 * some platforms, a plain list of numbers. */
function bytes(v: unknown): ArrayBuffer {
  if (v instanceof ArrayBuffer) return v;
  if (ArrayBuffer.isView(v)) return v.buffer.slice(v.byteOffset, v.byteOffset + v.byteLength) as ArrayBuffer;
  if (Array.isArray(v)) return new Uint8Array(v as number[]).buffer;
  throw new Error("unexpected binary result");
}

export function onAgentEvent(f: (video: string, e: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<{ video: string; event: AgentEvent }>("agent-event", (m) => f(m.payload.video, m.payload.event));
}

export function onAgentDone(f: (video: string, error: string | null) => void): Promise<UnlistenFn> {
  return listen<{ video: string; error: string | null }>("agent-done", (m) => f(m.payload.video, m.payload.error));
}

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

export function onApprovalAsk(f: (a: ApprovalAsk) => void): Promise<UnlistenFn> {
  return listen<ApprovalAsk>("approval-ask", (m) => f(m.payload));
}
