import { describe, expect, it } from "vitest";
import type { AgentEvent, ChatEntry } from "../api";
import TOOLS from "./steps.json";
import { blocks, kindOf, plainError, stepLabel, summary, usageLine } from "./steps";

const ev = (event: AgentEvent): ChatEntry => ({ at: 1, role: "agent", cli: "claude", event });
const call = (name: string, input: unknown = {}, framehand = true) => ev({ kind: "tool_call", name, framehand, input });
const done = (name: string, ok = true, text = "ok, rev 7\nchanged: text_4f2") => ev({ kind: "tool_result", name, ok, text });
const text = (t: string) => ev({ kind: "text", text: t });
const user = (t: string): ChatEntry => ({ at: 1, role: "user", text: t, before: "cp_0001" });

/** What a reader sees without opening anything. */
const visible = (log: ChatEntry[]) => blocks(log).map((b) =>
  b.type === "user" ? b.entry.text : b.type === "plan" ? `plan ${b.version}` : b.type === "answers" ? b.list.map((x) => x.join(" ")).join("; ") : b.type === "steps" ? (b.steps.some((s) => s.state === "running") ? stepLabel(b.steps.at(-1)!) + "..." : summary(b.steps)) : b.text);

describe("the chat in plain words", () => {
  it("shows a turn as sentences and gray lines", () => {
    const log = [
      user("Use Inter everywhere"),
      ev({ kind: "started", session_id: "abc", model: "some-model", tools: ["mcp__framehand__edit"] }),
      text("I'll switch the font."),
      call("timeline_summary"), done("timeline_summary"),
      call("edit", { commands: [{ op: "set_prop", id: "text_1" }] }), done("edit"),
      call("prop_set"), done("prop_set"),
      call("render_frames", { times: ["1s", "2s"] }), done("render_frames"),
      text("Done: every form uses Inter."),
      ev({ kind: "turn_done", usage: { input_tokens: 10, output_tokens: 5, total_cost_usd: 0.12 } }),
      ev({ kind: "checkpoint", id: "cp_0004", label: "after Claude Code turn" }),
    ];
    expect(visible(log)).toEqual([
      "Use Inter everywhere",
      "I'll switch the font.",
      "Looked through the project, edited the timeline, checked 2 frames",
      "Done: every form uses Inter.",
    ]);
  });

  it("never shows a tool name, id or revision on a line", () => {
    const names = [...Object.keys(TOOLS), "mcp__other__thing", "codex:commandExecution"];
    const log = names.flatMap((n) => [call(n, { video: "vid_1a2" }, n in TOOLS), done(n)]);
    const lines = [...visible(log), ...blocks(log).flatMap((b) => (b.type === "steps" ? b.steps.map(stepLabel) : []))].join("\n");
    expect(lines).not.toMatch(/_|\brev\b|\{|codex:|mcp/);
    expect(kindOf("a_tool_from_the_future")).toBe("other");
    expect(lines).toContain("did 2 more steps");
  });

  it("says how much was read, and what the agent searched", () => {
    const log = [
      call("files_list"), done("files_list"), ...[1, 2, 3, 4].flatMap(() => [call("files_read"), done("files_read")]),
      call("WebSearch", { query: "form tools" }, false), done("WebSearch"), call("web_read"), done("web_read"), call("web_read"), done("web_read"),
    ];
    expect(visible(log)).toEqual(["Looked through your files, read 4 files, searched the web, opened 2 pages"]);
    expect(visible([call("AskUserQuestion", {}, false)])).toEqual(["Waiting for your answer..."]);
    expect(visible([call("files_read"), done("files_read")])).toEqual(["Read a file"]);
  });

  it("puts the plan and your answers where they happened", () => {
    const log = [
      call("ask_user"), { at: 1, role: "answer", answers: { "How long?": "20 s" } } as ChatEntry, done("ask_user"),
      call("plan_write"), done("plan_write", true, "saved plan 2 (0:20). The user sees it"), call("plan_write"), done("plan_write", false, "scene 1: missing"),
    ];
    expect(visible(log)).toEqual(["Asked you", "How long? 20 s", "Wrote a plan", "plan 2", "Tried something that didn't work"]);
  });

  it("shows the step that's running", () => {
    const two = { commands: [{ op: "move", id: "a" }, { op: "move", id: "b" }] };
    expect(visible([call("edit", two)])).toEqual(["Moving 2 items..."]);
    expect(visible([call("edit", { commands: [{ op: "set_prop", id: "a" }, { op: "set_prop", id: "a" }] })])).toEqual(["Changing 1 item..."]);
    expect(visible([call("edit", { commands: [{ op: "move" }, { op: "trim" }] })])).toEqual(["Editing the timeline..."]);
    expect(visible([call("render_frames", { times: [1] })])).toEqual(["Checking 1 frame..."]);
  });

  it("keeps failed steps inside the list", () => {
    const log = [call("clip_add"), done("clip_add", false, "error: no track"), call("clip_add"), done("clip_add")];
    expect(visible(log)).toEqual(["Added media"]);
    const b = blocks(log)[0];
    expect(b.type === "steps" && b.steps.map((s) => s.state)).toEqual(["failed", "ok"]);
    expect(visible([call("edit"), done("edit", false)])).toEqual(["Tried something that didn't work"]);
  });

  it("matches answers to calls that ran at the same time", () => {
    const log = [call("text_add", { n: 1 }), call("clip_add", { n: 2 }), done("clip_add", true, "clip"), done("text_add", true, "text")];
    const b = blocks(log)[0];
    expect(b.type === "steps" && b.steps.map((s) => s.answer)).toEqual(["text", "clip"]);
  });

  it("ends a stopped turn quietly, also in chats from before", () => {
    expect(visible([call("edit"), ev({ kind: "stopped" })])).toEqual(["Editing the timeline", "Stopped"]);
    expect(visible([text("Hi"), ev({ kind: "error", message: "stopped" })])).toEqual(["Hi", "Stopped"]);
    expect(visible([{ at: 1, role: "note", text: "The user restored...", restored: "Use Inter" }])).toEqual(["You put the video back to before “Use Inter”"]);
  });

  it("says errors in plain words", () => {
    expect(plainError("claude exited", "Claude Code")).toMatch(/^Claude Code closed unexpectedly/);
    expect(plainError('API Error: 429 {"type":"error","error":{"message":"You have hit your limit."}}')).toBe("You have hit your limit.");
    expect(plainError('failed {"a":1')).not.toMatch(/\{/);
    expect(plainError("Usage limit reached, resets 3pm")).toBe("Usage limit reached, resets 3pm");
  });

  it("puts usage in a tooltip line", () => {
    expect(usageLine({ input_tokens: 1000, cache_read_input_tokens: 500, output_tokens: 40, total_cost_usd: 0.123 })).toBe("1,500 tokens read · 40 written · $0.12");
    expect(usageLine(null)).toBeNull();
  });
});
