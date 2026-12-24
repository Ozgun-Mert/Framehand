// A pretend backend, so every screen can be seen in a plain browser without
// Tauri, FFmpeg or an agent: `npx vite --mode pretend`, then open
// http://localhost:5173/?scene=chat. `scripts/screens.mjs` takes pictures of
// each scene. The app's own build never contains this file.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { AgentEvent, Ask, ChatEntry, CliModels, MediaRecord, SidebarProject, Timeline, VideoPlan } from "../api";

const WORK = "C:\\Videos\\formsynced";
const FUN = "C:\\Users\\me\\Documents\\Framehand\\my-channel";
const now = Math.floor(Date.now() / 1000);

const video = (id: string, name: string, ago: number, more = {}) => ({ id, name, touched: now - ago, pinned: false, unseen: false, ...more });
let projects: SidebarProject[] = [
  {
    path: WORK, name: "formsynced", pinned: false, open: true, missing: false, aspect: "landscape", fps: 30, videos: [
      video("vid_1a2", "Trial Video", 60),
      video("vid_2b3", "Ad, vertical", 900, { unseen: true }),
      video("vid_3c4", "A walkthrough of every form with a very long name", 4000),
      video("vid_4d5", "Launch teaser", 90000, { pinned: true }),
      video("vid_5e6", "Customer story", 190000), video("vid_6f7", "Pricing explained", 290000), video("vid_7a8", "Changelog, November", 390000),
    ],
  },
  { path: FUN, name: "my-channel", pinned: false, open: true, missing: false, aspect: "vertical", fps: 60, videos: [video("vid_8b9", "Fox at dawn", 7000)] },
  { path: "E:\\Archive\\old", name: "old", pinned: false, open: true, missing: true, aspect: "landscape", fps: 30, videos: [] },
];

const efforts = ["low", "medium", "high", "xhigh", "max"];
const MODELS: CliModels[] = [
  {
    cli: "claude", label: "Claude Code", installed: true, models: [
      { cli: "claude", id: "default", name: "Default (recommended)", description: "Use the default model (currently Large 2.1)", more: false, default: true, efforts, default_effort: null },
      { cli: "claude", id: "large", name: "Large 2.1", description: "For complex work and everyday tasks", more: false, default: false, efforts, default_effort: null },
      { cli: "claude", id: "medium", name: "Medium 2.1", description: "Most efficient for simpler tasks", more: false, default: false, efforts, default_effort: null },
      { cli: "claude", id: "small", name: "Small 2.0", description: "Fastest for quick answers", more: false, default: false, efforts: [], default_effort: null },
      { cli: "claude", id: "old", name: "Large 1.9", description: "The one before", more: true, default: false, efforts, default_effort: null },
    ],
  },
  { cli: "codex", label: "Codex", installed: false, models: [] },
];

const ev = (event: AgentEvent): ChatEntry => ({ at: now, role: "agent", cli: "claude", event });
const did = (name: string, input: unknown = {}, ok = true, text = "ok, rev 12\nchanged: text_4f2 on trk_v2"): ChatEntry[] =>
  [ev({ kind: "tool_call", name, framehand: true, input }), ev({ kind: "tool_result", name, ok, text })];
const say = (text: string) => ev({ kind: "text", text });

// The turn from the owner's screenshot (plan M9 1), as the log has it.
const FONT_TURN: ChatEntry[] = [
  { at: now, role: "user", text: "Use Inter for every form, the font looks off right now", cli: "claude", before: "cp_0004", files: [{ media: "med_1", name: "logo.png", kind: "image" }] },
  ev({ kind: "started", session_id: "b7c1", model: "large", tools: [] }),
  say("I'll switch the font on every form title and check how it looks."),
  ...did("timeline_summary", { video: "vid_1a2" }),
  ...did("edit", { video: "vid_1a2", commands: [{ op: "set_prop", id: "text_4f2", path: "/style/font", value: "Inter" }] }, false, "error: text_4f2 changed since you read it (rev 9, now 11)"),
  ...did("edit", { video: "vid_1a2", commands: [{ op: "set_prop", id: "text_4f2", path: "/style/font", value: "Inter" }, { op: "set_prop", id: "text_5a1", path: "/style/font", value: "Inter" }] }),
  ...did("prop_set"),
  ...did("render_frames", { times: ["1s", "3s"] }),
  ...did("validate_run"),
  say("Done: every form uses **Inter**, and the two longest titles still fit.\n\n- The sign-up title is one size smaller\n- Colours and timing are unchanged"),
  ev({ kind: "turn_done", usage: { input_tokens: 1200, cache_read_input_tokens: 48000, output_tokens: 900, total_cost_usd: 0.07 } }),
  ev({ kind: "checkpoint", id: "cp_0005", label: "after Claude Code turn" }),
];
const chats: Record<string, ChatEntry[]> = { vid_1a2: FONT_TURN };

const media: MediaRecord[] = [
  { id: "med_1", name: "logo.png", kind: "image", tags: [], info: { width: 512, height: 512 }, path: "logo.png", in_folder: true, imported_at: 1 },
  { id: "med_2", name: "talk.mp4", kind: "video", tags: [], info: { width: 1920, height: 1080, duration_secs: 83, fps: "30", sample_rate: 48000 }, path: "talk.mp4", in_folder: true, imported_at: 1 },
  { id: "med_3", name: "calm.mp3", kind: "audio", tags: [], info: {}, path: "music/calm.mp3", in_folder: true, imported_at: 0 },
];
const timeline: Timeline = {
  id: "vid_1a2", name: "Trial Video", rev: 12, format: { width: 1920, height: 1080, fps: "30" }, tracks: [
    { id: "trk_v1", kind: "video", name: "V1", items: [{ type: "clip", id: "clip_1", media: "med_2", source_in: { frames: 0, rate: "30" }, duration: 150 }] },
    { id: "trk_v2", kind: "video", name: "Titles", items: [{ type: "gap", duration: 20 }, { type: "text", id: "text_4f2", text: "Sign up in seconds", style: { size: 96, color: "#ffffff" }, duration: 70 }] },
    { id: "trk_a1", kind: "audio", name: "A1", items: [] },
  ],
};

/** A made-up frame: the header and pixels `frame_raw` answers with. */
function frame(w: number, h: number, f: number): ArrayBuffer {
  const c = document.createElement("canvas");
  c.width = w; c.height = h;
  const g = c.getContext("2d")!;
  const fill = g.createLinearGradient(0, 0, w, h);
  fill.addColorStop(0, "#233a5e"); fill.addColorStop(1, "#8a4b2f");
  g.fillStyle = fill; g.fillRect(0, 0, w, h);
  g.fillStyle = "#fff"; g.textAlign = "center"; g.font = `600 ${Math.round(w / 14)}px system-ui`;
  g.fillText("Sign up in seconds", w / 2, h / 2);
  g.fillRect(0, h - 4, (w * f) / 150, 4);
  const out = new ArrayBuffer(8 + w * h * 4);
  new DataView(out).setUint32(0, w, true);
  new DataView(out).setUint32(4, h, true);
  new Uint8Array(out, 8).set(g.getImageData(0, 0, w, h).data);
  return out;
}

const kept = new Map<string, unknown>();
let proposals = [{
  id: "prop_1", reason: "You said every form should use Inter, so new videos can start with it.", by: "claude", status: "pending",
  change: { kind: "style_kit", value: { fonts: ["Inter"], colors: { brand: "#e8743b" } } },
}];
let licenses: { media: string; name: string; video: string }[] = [];
// A storyboard, before and after a change (plan M10 3).
const plan = (version: number, more: Partial<VideoPlan> = {}): VideoPlan => ({
  version, fps: "30", title: "FormSynced teaser", style: "Dark navy with green, Inter, quick cuts", music: "Light electronic, from your folder",
  missing: ["The logo as a file with a clear background"], accepted: false, scenes: [
    { start: 0, duration: 120, title: "Hook", see: "Dark screen. The question types itself in, then stops halfway.", text: "Still typing the same details?", voice: "Every job form. Again.", done: false },
    { start: 120, duration: 210, title: "Same form, two ways", see: "Left, someone types by hand while a clock runs. Right, one click fills it all.", text: "4:12 against 0:03", done: false },
    { start: 330, duration: 360, title: "Install it free", see: "The logo, the browser button and the site's address.", voice: "FormSynced. Fill it once.", sound: "Soft click, then the music ends", done: false },
  ], ...more,
});
let plans: VideoPlan[] = [];
let asks: Ask[] = [];
let switches = { plan: false, web: true };
let folders = ["C:\\Development\\formsynced", "D:\\Brand\\2026"];
const PLAN_TURN: ChatEntry[] = [
  { at: now, role: "user", text: "Make a teaser for FormSynced. The code is in C:\\Development\\formsynced", cli: "claude", plan: true, before: "cp_0001" },
  say("I'll look at what it does first."),
  ...did("files_list"), ...did("files_read"), ...did("files_read"), ...did("files_read"),
  ev({ kind: "tool_call", name: "WebSearch", framehand: false, input: { query: "form filling extension" } }), ev({ kind: "tool_result", name: "WebSearch", ok: true, text: "" }),
  ...did("web_read"), ...did("web_read"),
  ev({ kind: "tool_call", name: "AskUserQuestion", framehand: false, input: {} }),
  { at: now, role: "answer", answers: { "How long should it be?": "About 20 seconds", "Who is it for?": "People looking for a job" } },
  ev({ kind: "tool_result", name: "AskUserQuestion", ok: true, text: "" }),
  ...did("plan_write", {}, true, "saved plan 1 (0:30)."),
  say("Here's the plan. The hook is a question they ask themselves every day."),
  ev({ kind: "turn_done", usage: null }),
  { at: now, role: "user", text: "Shorter, and end on the browser button", cli: "claude", plan: true, before: "cp_0002" },
  ...did("plan_write", {}, true, "saved plan 2 (0:23)."),
  say("Now it's 23 seconds and ends on the button."),
  ev({ kind: "turn_done", usage: null }),
];

let running: { project: string; video: string }[] = [];

export async function pretend() {
  const scene = new URLSearchParams(location.search).get("scene") ?? "chat";
  const at = { project: WORK, video: "vid_1a2" };
  const route: Record<string, unknown> = {
    new: { page: "new" }, start: { page: "new" }, memory: { page: "memory", project: WORK }, editor: { page: "editor", ...at },
    "editor-chat": { page: "editor", ...at },
  };
  localStorage.clear();
  localStorage.setItem("framehand.route", JSON.stringify(route[scene] ?? { page: "chat", ...at }));
  if (scene !== "memory" && scene !== "cards") proposals = [];
  if (scene === "start") projects = [];
  if (scene === "empty") chats.vid_1a2 = [];
  if (scene === "working" || scene === "cards") {
    running = [at, { project: FUN, video: "vid_8b9" }];
    chats.vid_1a2 = [
      ...FONT_TURN, { at: now, role: "user", text: "Now move both titles up a little", cli: "claude", before: "cp_0005" },
      say("Moving them clear of the captions."),
      ev({ kind: "tool_call", name: "edit", framehand: true, input: { commands: [{ op: "move", id: "text_4f2" }, { op: "move", id: "text_5a1" }] } }),
    ];
  }
  if (scene === "plan" || scene === "making" || scene === "asking") {
    chats.vid_1a2 = [...PLAN_TURN];
    plans = [plan(1), plan(2)];
    switches = { plan: true, web: true };
  }
  if (scene === "making") {
    const p = plan(2, { accepted: true, missing: [] });
    p.scenes[0].done = true;
    plans = [plan(1), p];
    switches = { plan: false, web: false };
    running = [at];
    chats.vid_1a2.push(
      { at: now, role: "user", text: "Make the video from this plan.", cli: "claude", before: "cp_0003" },
      ...did("text_add"), ...did("plan_scene_done"),
      ev({ kind: "tool_call", name: "text_add", framehand: true, input: {} }));
  }
  if (scene === "asking") {
    running = [at];
    chats.vid_1a2 = [PLAN_TURN[0], say("Two things decide how this should look."), ev({ kind: "tool_call", name: "AskUserQuestion", framehand: false, input: {} })];
    plans = [];
    asks = [
      { id: "ask_1", ...at, kind: "folder", data: { folder: "C:\\Development\\formsynced" } },
      { id: "ask_2", ...at, kind: "address", data: { address: "https://example.com/search?q=fill+forms+automatically&from=framehand" } },
      { id: "ask_3", ...at, kind: "questions", data: { questions: [
        { question: "How long should it be?", header: "Length", options: [{ label: "About 15 seconds", description: "Best for Reels and Shorts" }, { label: "About 30 seconds", description: "Room for a voice" }] },
        { question: "What should it show?", header: "Content", multiSelect: true, options: [{ label: "The real site" }, { label: "Drawn forms" }] },
      ] } },
    ];
  }
  if (scene === "downloads") {
    running = [at];
    chats.vid_1a2 = [{ at: now, role: "user", text: "Find a photo of a busy desk and calm music", cli: "claude", before: "cp_0001" },
      ev({ kind: "tool_call", name: "WebSearch", framehand: false, input: {} }), ev({ kind: "tool_result", name: "WebSearch", ok: true, text: "" }), ...did("web_read"), ...did("web_screenshot"),
      ev({ kind: "tool_call", name: "web_download", framehand: true, input: {} })];
    const c = document.createElement("canvas");
    c.width = 480; c.height = 320;
    const x = c.getContext("2d")!;
    x.fillStyle = "#35506b"; x.fillRect(0, 0, 480, 320); x.fillStyle = "#d9b48a"; x.fillRect(0, 210, 480, 110);
    asks = [
      { id: "ask_4", ...at, kind: "download", data: { address: "https://images.example.org/desk.jpg", from: "example.org", name: "Busy desk", kind: "image", size: [2400, 1600], license: null, picture: c.toDataURL("image/jpeg").split(",")[1] } },
      { id: "ask_5", ...at, kind: "download", data: { address: "https://music.example.org/calm.mp3", from: "music.example.org", name: "Calm morning", kind: "audio", seconds: 143, license: "CC BY 4.0" } },
    ];
  }
  if (scene === "watching") {
    running = [at];
    chats.vid_1a2 = [{ at: now, role: "user", text: "Make it like https://www.youtube.com/watch?v=abc123", cli: "claude", before: "cp_0001" },
      say("I'll watch it first to see how it's cut."), ev({ kind: "tool_call", name: "video_watch", framehand: true, input: {} })];
    const link = "https://www.youtube.com/watch?v=abc123", from = "www.youtube.com";
    asks = [
      { id: "ask_6", ...at, kind: "watch", data: { link, from } },
      { id: "ask_7", ...at, kind: "rights", data: { media: "med_2", name: "talk.mp4" } },
    ];
  }
  if (scene === "cards") licenses = [{ media: "med_3", name: "calm.mp3", video: "vid_1a2" }];
  if (scene === "trouble") {
    chats.vid_1a2 = [
      ...FONT_TURN, { at: now, role: "user", text: "Add music", cli: "claude", before: "cp_0005", deep_check: true },
      ...did("music_add", {}, false, "error: no license"), ev({ kind: "stopped" }),
      { at: now, role: "note", text: "", restored: "Use Inter for every form" },
      { at: now, role: "user", text: "continue", cli: "claude", before: "cp_0006" },
      ev({ kind: "notice", text: "Claude Code started a new session with a summary of this chat." }),
      ev({ kind: "error", message: "claude exited" }),
    ];
  }

  mockWindows("main");
  mockIPC(async (cmd, raw) => {
    const a = (raw ?? {}) as Record<string, never> & { video?: string; name?: string; project?: string; on?: boolean };
    const mine = projects.find((p) => p.path === a.project);
    const vid = mine?.videos.find((v) => v.id === a.video);
    switch (cmd) {
      case "app_status": return { crashed_last_time: false, logs: "" };
      case "settings": return { projects_dir: "C:\\Users\\me\\Documents\\Framehand", hardware: "auto", playback_proxies: true, higgsfield_mode: "ask" };
      case "hardware_found": return ["nvenc"];
      case "clis": return [
        { cli: "claude", label: "Claude Code", path: "C:\\Users\\me\\.local\\bin\\claude.exe", version: "2.1.355 (Claude Code)" },
        { cli: "codex", label: "Codex", path: null, version: null }];
      case "models": return MODELS;
      case "choice": return kept.get("choice") ?? { cli: "claude", model: "large", effort: "high" };
      case "set_choice": kept.set("choice", a.choice); return null;
      case "sidebar": return structuredClone(projects);
      case "running": return running;
      case "open_project": mine!.open = a.open as unknown as boolean; return null;
      case "pin_video": vid!.pinned = !!a.on; return null;
      case "rename_video": vid!.name = a.name!; return null;
      case "delete_video": mine!.videos = mine!.videos.filter((v) => v !== vid); return null;
      case "chat_history": return structuredClone(chats[a.video!] ?? []);
      case "chat_send": {
        const m = a.message as unknown as { text: string };
        const v = { project: a.project, video: a.video };
        (chats[a.video!] ??= []).push({ at: now, role: "user", text: m.text, cli: "claude", before: "cp_0009" });
        const later = async () => {
          for (const e of [say("On it."), ...did("text_add"), say(`Done with “${m.text}”.`), ev({ kind: "turn_done", usage: null })]) {
            await new Promise((r) => setTimeout(r, 250));
            chats[a.video!].push(e);
            await emit("agent-event", { ...v, event: e.event });
          }
          await emit("agent-done", { ...v, error: null });
        };
        later();
        return null;
      }
      case "video_state": return { id: a.video, name: vid?.name ?? "Trial Video", rev: 12, frames: scene === "empty" ? 0 : 150, fps: 30, width: 1920, height: 1080, summary: "" };
      case "frame_raw": return frame(640, 360, Number(a.frame));
      case "preview_mix": throw "no sound in the pretend backend";
      case "overview": return {
        name: mine?.name, path: a.project, format: "1920x1080 30fps", auto_approve: false, media: 3,
        memory: 'memory v3\ncharacter blob "Blob" rig poses: idle, wave voice kokoro:af_heart\nstyle kit: fonts Inter; colours brand, ink; text styles title, caption; titles use title\nrecipe short "30 second short" (short, 5 steps)\nstory: 240 words (memory_get story)',
      };
      case "proposals": return proposals;
      case "decide_proposal": proposals = []; return "";
      case "license_asks": return licenses;
      case "license_answer": licenses = []; return null;
      case "asks": return asks;
      case "answer_ask": {
        const id = a.id as unknown as string, said = a.answer as unknown as { answers?: Record<string, string> };
        asks = asks.filter((x) => x.id !== id);
        if (said.answers) chats.vid_1a2.push({ at: now, role: "answer", answers: said.answers });
        return null;
      }
      case "watch_open": case "watch_done":
        asks = asks.flatMap((x) => (x.id !== (a.id as unknown as string) || x.kind !== "watch" ? [x]
          : cmd === "watch_open" ? [{ ...x, data: { ...x.data, watching: { secs: 12 } } }] : []));
        return null;
      case "allowed_folders": return [...folders];
      case "allow_folder": folders.push(a.folder as unknown as string); return null;
      case "disallow_folder": folders = folders.filter((f) => f !== (a.folder as unknown as string)); return null;
      case "switches": return switches;
      case "set_switches": switches = a.switches as unknown as typeof switches; return null;
      case "plans": return structuredClone(plans);
      case "accept_plan": plans[plans.length - 1].accepted = true; switches = { ...switches, plan: false }; return switches;
      case "media": return { files: media, more: false };
      case "media_details": return { ...media.find((m) => m.id === (a.media as unknown as string)), imported_at: 1 };
      case "timeline": return timeline;
      case "scopes": return { histogram: { r: [], g: [], b: [], luma: [] }, waveform: "", vectorscope: "" };
      case "presets": case "luts": case "jobs": case "media_peaks": return [];
      case "tool_call": return "";
      case "media_frame": throw "no pictures";
      default: return null;
    }
  }, { shouldMockEvents: true });
  if (scene === "cards") {
    setTimeout(() => emit("approval-ask", { ...at, id: 1, server: "higgsfield", tool: "generate_video", input: { prompt: "A red fox trots through morning fog, slow camera move", seconds: 6 } }), 300);
  }
}
