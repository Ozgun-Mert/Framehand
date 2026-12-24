// The chat in plain words (plan M9 3.4): the agent's log becomes messages,
// texts and one line per run of steps. No tool name, id or revision ever
// reaches a line; the raw input and answer are only inside an opened step.
import type { AgentEvent, ChatEntry } from "../api";
import TOOLS from "./steps.json";

type Kind = (typeof TOOLS)[keyof typeof TOOLS] | "search" | "generated" | "other";

/** The agent programs' own tools that are on (M10). */
const OWN: Record<string, Kind> = { WebSearch: "search", AskUserQuestion: "ask" };

/** A finished step, and one that's running. */
const WORDS: Record<Kind, [done: string, now: string]> = {
  look: ["looked through the project", "Looking through the project"],
  create: ["made a new video", "Making a new video"],
  name: ["named the video", "Naming the video"],
  edit: ["edited the timeline", "Editing the timeline"],
  vertical: ["made a vertical copy", "Following the person on screen"],
  undo: ["went back a step", "Going back a step"],
  save: ["saved its work", "Saving its work"],
  titles: ["added titles and graphics", "Adding titles and graphics"],
  media: ["added media", "Adding media"],
  proxy: ["made a small copy for playback", "Making a small copy for playback"],
  check: ["checked the picture", "Checking the picture"],
  captions: ["made captions", "Making captions"],
  sound: ["worked on sound", "Working on sound"],
  validate: ["checked the video for problems", "Checking the video for problems"],
  memory: ["suggested a memory change", "Suggesting a memory change"],
  export: ["exported the video", "Exporting the video"],
  files: ["looked through your files", "Looking through your files"],
  read: ["read a file", "Reading a file"],
  web: ["opened a page", "Opening a page"],
  shot: ["took a picture of a page", "Taking a picture of a page"],
  clip: ["recorded a page", "Recording a page"],
  download: ["offered you a file from the web", "Getting a file from the web"],
  watch: ["watched a video", "Watching a video"],
  search: ["searched the web", "Searching the web"],
  ask: ["asked you", "Waiting for your answer"],
  plan: ["wrote a plan", "Writing the plan"],
  scene: ["finished a scene", "Finishing a scene"],
  generated: ["made media", "Making media"],
  other: ["did one more step", "Doing one more step"],
};

export interface Step {
  kind: Kind;
  input: unknown;
  /** The tool's answer; undefined while it runs. */
  answer?: string;
  state: "running" | "ok" | "failed" | "stopped";
}

export type Block =
  | { type: "user"; entry: ChatEntry }
  | { type: "text"; text: string; usage?: unknown; last?: boolean }
  | { type: "steps"; steps: Step[] }
  | { type: "quiet"; text: string }
  | { type: "answers"; list: [question: string, answer: string][] }
  | { type: "plan"; version: number }
  | { type: "error"; text: string };

export function kindOf(tool: string): Kind {
  return (TOOLS as Record<string, Kind>)[tool] ?? "other";
}

/** Steps that say how many: "read 4 files". */
const COUNTED: Partial<Record<Kind, [verb: string, thing: string]>> = { read: ["read", "file"], web: ["opened", "page"], scene: ["finished", "scene"] };

const many = (n: number, one: string, more = one + "s") => (n === 1 ? `1 ${one}` : `${n} ${more}`);

/** How many frames a check looked at. */
function frames(s: Step): number {
  const i = (s.input ?? {}) as { times?: unknown[]; cols?: number; rows?: number; count?: number };
  if (Array.isArray(i.times)) return i.times.length;
  if ("count" in i && typeof i.count === "number") return i.count;
  if (typeof i.cols === "number" || typeof i.rows === "number") return (i.cols ?? 4) * (i.rows ?? 3);
  return 0;
}

/** "Edited the timeline, checked 2 frames". */
export function summary(steps: Step[]): string {
  const ok = steps.filter((s) => s.state === "ok" || s.state === "running");
  const cut = steps.find((s) => s.state === "stopped");
  if (ok.length === 0 && cut) return running(cut);
  // Failed steps are inside the list; the agent usually fixes them itself.
  if (ok.length === 0) return steps.length ? "Tried something that didn't work" : "";
  const kinds = [...new Set(ok.map((s) => s.kind))];
  const parts = kinds.map((k) => {
    const mine = ok.filter((s) => s.kind === k);
    if (k === "check") {
      const n = mine.reduce((sum, s) => sum + frames(s), 0);
      return n ? `checked ${many(n, "frame")}` : WORDS.check[0];
    }
    const counted = COUNTED[k];
    if (counted && mine.length > 1) return `${counted[0]} ${many(mine.length, counted[1])}`;
    if (k === "other" && mine.length > 1) return `did ${mine.length} more steps`;
    return WORDS[k][0];
  });
  const line = parts.join(", ");
  return line[0].toUpperCase() + line.slice(1);
}

const EDITS: Record<string, [string, string]> = {
  move: ["Moving", "item"], trim: ["Trimming", "item"], split: ["Splitting", "item"], delete: ["Removing", "item"],
  place: ["Placing", "item"], set_prop: ["Changing", "item"], set_keyframe: ["Animating", "item"],
  add_track: ["Adding", "track"], remove_track: ["Removing", "track"], set_track: ["Changing", "track"],
  add_transition: ["Adding", "transition"],
};

/** What a running step is doing: "Moving 2 items". */
export function running(s: Step): string {
  if (s.kind === "check") {
    const n = frames(s);
    if (n) return `Checking ${many(n, "frame")}`;
  }
  const cmds = (s.input as { commands?: { op?: string; id?: string }[] } | null)?.commands;
  if (s.kind === "edit" && Array.isArray(cmds) && cmds.length) {
    const op = cmds[0]?.op ?? "";
    const known = EDITS[op];
    if (known && cmds.every((c) => c?.op === op)) {
      // Several changes to one item are one item.
      const ids = new Set(cmds.map((c, i) => c.id ?? i));
      return `${known[0]} ${many(ids.size, known[1])}`;
    }
  }
  return WORDS[s.kind][1];
}

/** One step inside the opened list. */
export function stepLabel(s: Step): string {
  if (s.state === "running") return running(s);
  return s.state === "stopped" ? running(s) : summary([{ ...s, state: "ok" }]);
}

/** An error that ended a turn, in plain words. */
export function plainError(message: string, cli = "The agent"): string {
  const m = message.trim();
  if (/^(claude|codex) exited$/i.test(m)) return `${cli} closed unexpectedly. Send a message to go on where it stopped.`;
  if (/did not answer in time$/i.test(m)) return `${cli} stopped answering. Send a message to go on where it stopped.`;
  if (/^could not start /i.test(m)) return `${cli} couldn't be started. Check in Settings that it's installed.`;
  if (/error_during_execution/i.test(m)) return `${cli} ran into a problem and ended its turn. Send a message to go on.`;
  if (/error_max_turns/i.test(m)) return `${cli} reached its step limit for one turn. Send "continue" to go on.`;
  // Errors from the service can come wrapped in JSON: show its sentence.
  const json = m.indexOf("{");
  if (json >= 0) {
    try {
      const v = JSON.parse(m.slice(json)) as { error?: { message?: unknown }; message?: unknown };
      const inner = v.error?.message ?? v.message;
      if (typeof inner === "string" && inner) return inner;
    } catch { /* not JSON after all */ }
    return `${cli} ran into a problem and ended its turn. Send a message to go on.`;
  }
  return m || `${cli} ran into a problem.`;
}

const LABEL = { claude: "Claude Code", codex: "Codex" } as const;

/** The log as the chat shows it. */
export function blocks(entries: ChatEntry[]): Block[] {
  const out: Block[] = [];
  const steps = (): Step[] => {
    const last = out[out.length - 1];
    if (last?.type === "steps") return last.steps;
    const b: Block = { type: "steps", steps: [] };
    out.push(b);
    return b.steps;
  };
  // Calls whose answer is still to come, oldest first. Agents can start
  // several at once, so an answer goes to the oldest call of its tool.
  let open: { name: string; step: Step }[] = [];
  const close = () => {
    for (const o of open) o.step.state = "stopped";
    open = [];
  };
  for (const e of entries) {
    if (e.role === "user") {
      close();
      out.push({ type: "user", entry: e });
      continue;
    }
    if (e.role === "answer") {
      out.push({ type: "answers", list: Object.entries(e.answers ?? {}) });
      continue;
    }
    if (e.role === "note") {
      if (e.restored) out.push({ type: "quiet", text: `You put the video back to before “${e.restored}”` });
      continue;
    }
    const ev = e.event;
    if (!ev) continue;
    const cli = e.cli ? LABEL[e.cli] : undefined;
    switch (ev.kind) {
      case "text":
        out.push({ type: "text", text: ev.text });
        break;
      case "tool_call": {
        const step: Step = { kind: ev.framehand ? kindOf(ev.name) : OWN[ev.name] ?? "other", input: ev.input, state: "running" };
        steps().push(step);
        open.push({ name: ev.name, step });
        break;
      }
      case "tool_result": {
        const i = open.findIndex((o) => o.name === ev.name);
        const step = i >= 0 ? open.splice(i, 1)[0].step : null;
        if (step) {
          step.state = ev.ok ? "ok" : "failed";
          step.answer = ev.text ?? "";
          const saved = step.kind === "plan" && ev.ok ? /\bplan (\d+)/.exec(ev.text ?? "") : null;
          if (saved) out.push({ type: "plan", version: Number(saved[1]) });
        }
        break;
      }
      case "generated":
        steps().push({ kind: "generated", input: null, answer: "", state: "ok" });
        break;
      case "notice":
        out.push({ type: "quiet", text: ev.text });
        break;
      case "stopped":
        close();
        out.push({ type: "quiet", text: "Stopped" });
        break;
      case "error":
        close();
        // Before M9 a Stop was logged as an error.
        if (ev.message === "stopped") out.push({ type: "quiet", text: "Stopped" });
        else out.push({ type: "error", text: plainError(ev.message, cli) });
        break;
      case "turn_done": {
        close();
        const last = [...out].reverse().find((b) => b.type === "text" || b.type === "user");
        if (last?.type === "text") { last.usage = ev.usage; last.last = true; }
        break;
      }
      // "started", checkpoints and declined requests say nothing to the user.
    }
  }
  return out;
}

/** Tokens and cost of a turn, for the tooltip in its "..." menu. */
export function usageLine(u: unknown): string | null {
  if (!u || typeof u !== "object") return null;
  const o = u as Record<string, unknown>;
  const parts: string[] = [];
  const cost = o.total_cost_usd ?? o.cost_usd;
  const t = (o.usage ?? o) as Record<string, unknown>;
  const num = (...keys: string[]) => keys.map((k) => t[k]).find((v): v is number => typeof v === "number");
  const fresh = num("input_tokens", "inputTokens");
  const cached = (num("cache_read_input_tokens", "cachedInputTokens") ?? 0) + (num("cache_creation_input_tokens") ?? 0);
  const written = num("output_tokens", "outputTokens");
  if (fresh !== undefined) parts.push(`${(fresh + cached).toLocaleString("en")} tokens read`);
  if (written !== undefined) parts.push(`${written.toLocaleString("en")} written`);
  if (typeof cost === "number") parts.push(`$${cost.toFixed(2)}`);
  return parts.length ? parts.join(" · ") : null;
}

/** Whether an event can change the storyboard. */
export function plans(e: AgentEvent): boolean {
  return e.kind === "tool_result" && (e.name === "plan_write" || e.name === "plan_scene_done");
}

/** Whether an event can change what the sidebar shows. */
export function renames(e: AgentEvent): boolean {
  return e.kind === "tool_result" && e.name === "video_rename";
}
