// The app's backend commands (app/src-tauri/src/main.rs), typed.
import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

export type CliName = "claude" | "codex";

export interface Settings { projects_dir: string; hardware: string; playback_proxies: boolean; higgsfield_mode: "" | "off" | "ask" | "auto" }

/** A Higgsfield call waiting for the user's OK (M7). */
export interface ApprovalAsk { id: number; project: string; video: string; server: string; tool: string; input: unknown }
/** Sound without a license on record that an agent wants to use (M9). */
export interface LicenseAsk { media: string; name: string; video: string }
/** A question on a card (M10), in Claude Code's own form. */
export interface Question { question: string; header?: string; multiSelect?: boolean; options: { label: string; description?: string }[] }
/** A file from the web that waits for your yes. */
export interface Download {
  address: string; from: string; name: string; kind: "image" | "audio" | "video" | "svg";
  seconds?: number | null; size?: [number, number] | null; license?: string | null;
  /** A small JPEG, in base64. */
  picture?: string | null;
}
/** Something only you can decide while an agent works. */
export type Ask = { id: string; project: string; video: string } & (
  | { kind: "folder"; data: { folder: string } }
  | { kind: "address"; data: { address: string } }
  | { kind: "questions"; data: { questions: Question[] } }
  | { kind: "download"; data: Download }
  /** A link you play yourself while the agent watches. */
  | { kind: "watch"; data: { link: string; from: string; watching?: { secs?: number; problem?: string } } }
  | { kind: "rights"; data: { media: string; name: string } }
);
/** Plan or Make, and the internet, for one video. */
export interface Switches { plan: boolean; web: boolean }
export interface Scene { start: number; duration: number; title: string; see?: string; text?: string; voice?: string; sound?: string; done: boolean }
export interface VideoPlan {
  version: number; fps: string; title: string; scenes: Scene[]; style: string; music: string; missing: string[]; accepted: boolean;
}
export interface CliInfo { cli: CliName; label: string; path: string | null; version: string | null }

export interface ModelInfo {
  cli: CliName; id: string; name: string; description: string; more: boolean; default: boolean;
  efforts: string[]; default_effort: string | null;
}
export interface CliModels { cli: CliName; label: string; installed: boolean; models: ModelInfo[] }
/** A pick in the model menu; null is the CLI's own default. */
export interface Choice { cli: CliName; model: string | null; effort: string | null }

export interface VideoRef { project: string; video: string }
export interface SidebarVideo { id: string; name: string; touched: number; pinned: boolean; unseen: boolean }
export interface SidebarProject {
  path: string; name: string; pinned: boolean; open: boolean; missing: boolean;
  aspect: Aspect; fps: number; videos: SidebarVideo[];
}
export type Aspect = "landscape" | "vertical" | "square";
export interface FolderPick { path: string; name: string; is_project: boolean }

export interface Overview {
  name: string; path: string; format: string; memory: string; auto_approve: boolean; media: number;
}
export interface VideoState {
  id: string; name: string; rev: number; frames: number; fps: number;
  width: number; height: number; summary: string;
}
export interface Proposal {
  id: string; reason?: string; by?: string; status?: unknown;
  change?: { kind: string; id?: string; value: unknown };
}
export interface Attachment { media: string; name: string; kind: string }

export type AgentEvent =
  | { kind: "started"; session_id: string | null; model: string | null; tools: string[] }
  | { kind: "text"; text: string }
  | { kind: "tool_call"; name: string; framehand: boolean; input: unknown }
  | { kind: "tool_result"; name: string | null; ok: boolean; text: string | null }
  | { kind: "approval_requested"; what: string; approved: boolean }
  | { kind: "generated"; media: string; path: string }
  | { kind: "checkpoint"; id: string; label: string }
  | { kind: "notice"; text: string }
  | { kind: "stopped" }
  | { kind: "turn_done"; usage: unknown }
  | { kind: "error"; message: string };

/** One line of a video's chat log. */
export interface ChatEntry {
  at: number; role: "user" | "agent" | "note" | "answer"; text?: string; cli?: CliName;
  model?: string | null; effort?: string | null; deep_check?: boolean; plan?: boolean; event?: AgentEvent;
  /** Your message: the checkpoint from right before it, and files you added. */
  before?: string; files?: Attachment[];
  /** A note: the message the video was put back to before. */
  restored?: string;
  /** Your answers to the agent's questions. */
  answers?: Record<string, string>;
}

export interface SendMessage {
  cli: CliName; model: string | null; effort: string | null; text: string; deep_check: boolean; files: Attachment[];
}

export const api = {
  settings: () => invoke<Settings>("settings"),
  appStatus: () => invoke<{ crashed_last_time: boolean; logs: string }>("app_status"),
  setHardware: (hardware: string) => invoke<Settings>("set_hardware", { hardware }),
  setPlaybackProxies: (on: boolean) => invoke<Settings>("set_playback_proxies", { on }),
  setHiggsfieldMode: (mode: string) => invoke<Settings>("set_higgsfield_mode", { mode }),
  answerApproval: (id: number, allow: boolean) => invoke<void>("answer_approval", { id, allow }),
  voiceToText: (audio: string, ext: string) => invoke<string>("voice_to_text", { audio, ext }),
  hardwareFound: () => invoke<string[]>("hardware_found"),
  setProjectsDir: (dir: string) => invoke<Settings>("set_projects_dir", { dir }),
  clis: () => invoke<CliInfo[]>("clis"),
  /** The menu as last known; a fresh one follows as `models-changed`. */
  models: () => invoke<CliModels[]>("models"),
  choice: (project: string, video: string) => invoke<Choice | null>("choice", { project, video }),
  setChoice: (project: string | null, video: string | null, choice: Choice) =>
    invoke<void>("set_choice", { project, video, choice }),
  sidebar: () => invoke<SidebarProject[]>("sidebar"),
  running: () => invoke<VideoRef[]>("running"),
  pickFolder: (folder: string) => invoke<FolderPick>("pick_folder", { folder }),
  addFolder: (folder: string) => invoke<string>("add_folder", { folder }),
  newVideo: (folder: string, message: string, aspect: Aspect, fps: number) =>
    invoke<VideoRef>("new_video", { folder, message, aspect, fps }),
  renameVideo: (project: string, video: string, name: string) => invoke<void>("rename_video", { project, video, name }),
  deleteVideo: (project: string, video: string) => invoke<void>("delete_video", { project, video }),
  renameProject: (project: string, name: string) => invoke<void>("rename_project", { project, name }),
  removeProject: (project: string) => invoke<void>("remove_project", { project }),
  pinProject: (project: string, on: boolean) => invoke<void>("pin_project", { project, on }),
  pinVideo: (project: string, video: string, on: boolean) => invoke<void>("pin_video", { project, video, on }),
  openProject: (project: string, open: boolean) => invoke<void>("open_project", { project, open }),
  seen: (project: string, video: string) => invoke<void>("seen", { project, video }),
  folderOf: (project: string, video?: string) => invoke<string>("folder_of", { project, video }),
  attach: (project: string, files: string[]) => invoke<Attachment[]>("attach", { project, files }),
  keepPasted: (name: string, data: string) => invoke<string>("keep_pasted", { name, data }),
  licenseAsks: (project: string) => invoke<LicenseAsk[]>("license_asks", { project }),
  licenseAnswer: (project: string, media: string, license: string | null) =>
    invoke<void>("license_answer", { project, media, license }),
  asks: () => invoke<Ask[]>("asks"),
  answerAsk: (id: string, answer: unknown) => invoke<void>("answer_ask", { id, answer }),
  watchOpen: (id: string) => invoke<void>("watch_open", { id }),
  watchDone: (id: string) => invoke<void>("watch_done", { id }),
  allowedFolders: (project: string) => invoke<string[]>("allowed_folders", { project }),
  allowFolder: (project: string, folder: string) => invoke<void>("allow_folder", { project, folder }),
  disallowFolder: (project: string, folder: string) => invoke<void>("disallow_folder", { project, folder }),
  switches: (project: string, video: string) => invoke<Switches>("switches", { project, video }),
  setSwitches: (project: string, video: string, switches: Switches) => invoke<void>("set_switches", { project, video, switches }),
  plans: (project: string, video: string) => invoke<VideoPlan[]>("plans", { project, video }),
  /** "Make the video": gives back the switches, now in Make. */
  acceptPlan: (project: string, video: string, version: number) => invoke<Switches>("accept_plan", { project, video, version }),
  restoreBefore: (project: string, video: string, checkpoint: string, message: string) =>
    invoke<void>("restore_before", { project, video, checkpoint, message }),
  overview: (project: string) => invoke<Overview>("overview", { project }),
  videoState: (project: string, video: string) => invoke<VideoState>("video_state", { project, video }),
  preview: (project: string, video: string, frame: number, width: number) =>
    invoke<string>("preview", { project, video, frame, width }),
  chatHistory: (project: string, video: string) => invoke<ChatEntry[]>("chat_history", { project, video }),
  history: (project: string, video: string, action: "undo" | "redo" | "restore", id?: string) =>
    invoke<string>("history", { project, video, action, id }),
  setAutoApprove: (project: string, on: boolean) => invoke<void>("set_auto_approve", { project, on }),
  proposals: (project: string) => invoke<Proposal[]>("proposals", { project }),
  decideProposal: (project: string, id: string, accept: boolean) =>
    invoke<string>("decide_proposal", { project, id, accept }),
  chatSend: (project: string, video: string, message: SendMessage) =>
    invoke<void>("chat_send", { project, video, message }),
  chatStop: (project: string, video: string) => invoke<void>("chat_stop", { project, video }),
  timeline: (project: string, video: string) => invoke<Timeline>("timeline", { project, video }),
  edit: (project: string, video: string, commands: Command[], label?: string, expect?: Record<string, number>) =>
    invoke<string>("edit", { project, video, commands, label, expect }),
  tool: (project: string, name: string, args: Record<string, unknown>) =>
    invoke<string>("tool_call", { project, name, args }),
  media: (project: string) => invoke<{ files: MediaRecord[]; more: boolean }>("media", { project }),
  /** One file with its details, read now if nobody did before. */
  mediaDetails: (project: string, media: string) => invoke<MediaRecord>("media_details", { project, media }),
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
  proxy?: string | null; path: string; in_folder?: boolean;
  /** 0: found in the project's folder, details not read yet. */
  imported_at: number;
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

export function onAgentEvent(f: (at: VideoRef, e: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<VideoRef & { event: AgentEvent }>("agent-event", (m) => f(m.payload, m.payload.event));
}

export function onAgentDone(f: (at: VideoRef, error: string | null) => void): Promise<UnlistenFn> {
  return listen<VideoRef & { error: string | null }>("agent-done", (m) => f(m.payload, m.payload.error));
}

export function onModelsChanged(f: (m: CliModels[]) => void): Promise<UnlistenFn> {
  return listen<CliModels[]>("models-changed", (m) => f(m.payload));
}

/** One key for a video across projects. */
export const videoKey = (v: VideoRef) => `${v.project}|${v.video}`;

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

export function onApprovalAsk(f: (a: ApprovalAsk) => void): Promise<UnlistenFn> {
  return listen<ApprovalAsk>("approval-ask", (m) => f(m.payload));
}
