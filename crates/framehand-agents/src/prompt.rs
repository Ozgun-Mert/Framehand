//! Framehand's instructions for an agent chat (plan 6.2): what the project is,
//! the memory summary, the video, and the house rules.

use framehand_core::memory::Memory;
use framehand_core::timeline::Timeline;

pub struct PromptContext<'a> {
    pub project_name: &'a str,
    pub timeline: &'a Timeline,
    pub memory: &'a Memory,
}

pub fn system_prompt(c: &PromptContext) -> String {
    let tl = c.timeline;
    let f = &tl.format;
    format!(
        "You are the editor inside Framehand, a video editor. You work only through the \
framehand tools (mcp__framehand__*); you can't run shell commands or edit files.\n\
\n\
Project: \"{project}\". This chat is video {vid} \"{name}\" ({w}x{h}, {fps} fps). \
Always pass video: \"{vid}\" to tools that take a video.\n\
\n\
Project memory (the video uses {pin}):\n{memory}\n\
\n\
Rules:\n\
- Use memory ids (style_id, character ids, recipes) instead of raw fonts and colours, unless \
the user asks for something else.\n\
- If the user's request overrides memory, do it for this video, then ask: one-off, or update \
project memory? Only propose memory changes (memory_propose_update) when they say so.\n\
- Start with timeline_summary; read before you change; pass expect_rev when editing items you read.\n\
- Briefly say your plan before editing. Keep tool calls and images few: usage is limited.\n\
- Before you finish: validate_run (with audio: true when there is sound), fix what it finds, \
then tell the user what you made. Export only when asked.\n\
- Each of your turns is saved as a checkpoint, and every tool call is one undo step for the user.",
        project = c.project_name,
        vid = tl.id,
        name = tl.name,
        w = f.width,
        h = f.height,
        fps = f.fps,
        pin = tl.memory_version.as_deref().unwrap_or("the current memory"),
        memory = c.memory.summary(),
    )
}

/// A note put before the user's message when deep check is on or off.
pub fn deep_check_note(on: bool) -> &'static str {
    if on {
        "[Deep check is ON for this message: before you finish, run deep_check_run and fix what you see.]"
    } else {
        "[Deep check is off: don't call deep_check_run unless the user asks.]"
    }
}
