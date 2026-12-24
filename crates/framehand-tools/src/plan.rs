//! Plan mode (plan/M10-AGENT.md section 3): the agent looks around, asks and
//! writes a storyboard; nothing in the project changes until the user
//! approves it. The tool layer enforces that, not the model's good will.

use super::*;
use framehand_core::project::{now_secs, write_json_atomic};
use framehand_core::time::Rational;
use serde::{Deserialize, Serialize};

/// One scene. Times are frames of the video (RULES 11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub start: Frames,
    pub duration: Frames,
    /// A few words, such as "Hook".
    pub title: String,
    /// What the viewer sees.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub see: String,
    /// Words on the screen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Words that are spoken.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// Music and sound effects.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// Made, while the video is being made from the plan.
    #[serde(default)]
    pub done: bool,
}

/// A storyboard. Every change of it is a new version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoPlan {
    pub version: u32,
    pub at: u64,
    pub fps: Rational,
    #[serde(default)]
    pub title: String,
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub music: String,
    /// What the agent still needs from the user.
    #[serde(default)]
    pub missing: Vec<String>,
    /// The user pressed "Make the video".
    #[serde(default)]
    pub accepted: bool,
}

/// Versions kept per video.
const KEEP: usize = 30;

/// A video's plans, oldest first: `plan.json` in the video's folder.
pub fn plans(project: &Project, video: &str) -> Vec<VideoPlan> {
    project
        .video_folder(video)
        .ok()
        .and_then(|d| std::fs::read(d.join("plan.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(project: &Project, video: &str, all: &[VideoPlan]) -> ToolResult<()> {
    let file = project.video_folder(video)?.join("plan.json");
    write_json_atomic(&file, &all)?;
    Ok(())
}

/// The user approved the newest plan.
pub fn accept(project: &Project, video: &str, version: u32) -> ToolResult<()> {
    let mut all = plans(project, video);
    match all.last_mut() {
        Some(p) if p.version == version => p.accepted = true,
        _ => return bad("There's a newer plan. Look at that one first."),
    }
    save(project, video, &all)
}

/// "0:07.5"
fn clock(frames: Frames, fps: Rational) -> String {
    let secs = frames as f64 / fps.as_f64();
    let whole = secs.floor();
    let tenth = ((secs - whole) * 10.0).floor() as u32;
    let t = format!("{}:{:02}", whole as u64 / 60, whole as u64 % 60);
    if tenth == 0 {
        t
    } else {
        format!("{t}.{tenth}")
    }
}

/// The plan in words, for an agent that has to make it or change it.
pub fn describe(p: &VideoPlan) -> String {
    let mut t = format!("storyboard {} \"{}\"", p.version, p.title);
    for (i, s) in p.scenes.iter().enumerate() {
        t.push_str(&format!(
            "\n{}. {}-{} {}{}",
            i + 1,
            clock(s.start, p.fps),
            clock(s.start + s.duration, p.fps),
            s.title,
            if s.done { " (done)" } else { "" }
        ));
        for (what, says) in [
            ("see", &s.see),
            ("text", &s.text),
            ("voice", &s.voice),
            ("sound", &s.sound),
        ] {
            if !says.is_empty() {
                t.push_str(&format!("\n   {what}: {says}"));
            }
        }
    }
    for (what, says) in [("style", &p.style), ("music", &p.music)] {
        if !says.is_empty() {
            t.push_str(&format!("\n{what}: {says}"));
        }
    }
    if !p.missing.is_empty() {
        t.push_str(&format!("\nstill missing: {}", p.missing.join("; ")));
    }
    t
}

/// What the agent hears with each message about the mode the user is in.
pub fn note(project: &Project, video: &str, plan_mode: bool) -> String {
    let all = plans(project, video);
    let last = all.last();
    if plan_mode {
        let so_far = last
            .map(|p| format!(" The plan so far:\n{}", describe(p)))
            .unwrap_or_default();
        return format!(
            "[Plan mode is on: look around, ask what you need to know, then save a storyboard \
with plan_write. Nothing can be changed or made until the user approves it. They see the storyboard \
as a card, so don't repeat it in your words.{so_far}]\n"
        );
    }
    match last {
        Some(p) if p.accepted && p.scenes.iter().any(|s| !s.done) => format!(
            "[The user approved this plan. Make it scene by scene, and call plan_scene_done after \
each one. When all are made, compare the video with the plan and tell the user what differs, if \
anything.\n{}]\n",
            describe(p)
        ),
        _ => String::new(),
    }
}

/// Whether a tool may run in Plan mode: everything that only looks, and
/// writing the plan itself. Page pictures are only shown then, not saved.
pub(crate) fn allowed_in_plan(tool: &str) -> bool {
    matches!(tool, "plan_write" | "web_screenshot")
        || specs::all().iter().any(|s| s.name == tool && s.read_only)
}

impl Workspace {
    pub(crate) fn plan_write(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let fps = self.timeline(video)?.format.fps;
        let list = arg(args, "scenes")
            .and_then(Value::as_array)
            .filter(|l| !l.is_empty() && l.len() <= 60)
            .ok_or_else(|| ToolError::BadArgs("give 1 to 60 scenes".into()))?;
        let words = |v: &Value, key: &str| -> String {
            opt_s(v, key).unwrap_or_default().trim().to_string()
        };
        let mut scenes = vec![];
        let mut start = 0;
        for (i, v) in list.iter().enumerate() {
            let duration = arg(v, "duration")
                .ok_or_else(|| "missing `duration`".to_string())
                .and_then(|d| timearg::parse(d, fps))
                .and_then(|d| {
                    if d > 0 {
                        Ok(d)
                    } else {
                        Err("`duration` must be more than nothing".into())
                    }
                })
                .map_err(|e| ToolError::BadArgs(format!("scene {}: {e}", i + 1)))?;
            let scene = Scene {
                start,
                duration,
                title: words(v, "title"),
                see: words(v, "see"),
                text: words(v, "text"),
                voice: words(v, "voice"),
                sound: words(v, "sound"),
                done: false,
            };
            if scene.title.is_empty() || scene.see.is_empty() {
                return bad(format!(
                    "scene {} needs a `title` and what you `see`",
                    i + 1
                ));
            }
            start += duration;
            scenes.push(scene);
        }
        let mut all = plans(&self.project, video);
        let version = all.last().map(|p| p.version).unwrap_or(0) + 1;
        let missing = arg(args, "missing")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        all.push(VideoPlan {
            version,
            at: now_secs(),
            fps,
            title: words(args, "title"),
            scenes,
            style: words(args, "style"),
            music: words(args, "music"),
            missing,
            accepted: false,
        });
        let extra = all.len().saturating_sub(KEEP);
        all.drain(..extra);
        save(&self.project, video, &all)?;
        Ok(Output::text(format!(
            "saved plan {version} ({}). The user sees it as a card with \"Make the video\" and \"Keep planning\". End your turn now and wait for them.",
            clock(start, fps)
        )))
    }

    pub(crate) fn plan_scene_done(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let n = arg(args, "scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut all = plans(&self.project, video);
        let Some(p) = all.last_mut().filter(|p| p.accepted) else {
            return bad("there's no plan the user approved");
        };
        let count = p.scenes.len();
        let Some(scene) = n.checked_sub(1).and_then(|i| p.scenes.get_mut(i)) else {
            return bad(format!("scene must be 1 to {count}"));
        };
        scene.done = true;
        let next = p.scenes.iter().position(|s| !s.done);
        save(&self.project, video, &all)?;
        Ok(Output::text(match next {
            Some(i) => format!("scene {n} of {count} is done; next is scene {}", i + 1),
            None => format!(
                "all {count} scenes are done; compare the video with the plan before you finish"
            ),
        }))
    }
}
