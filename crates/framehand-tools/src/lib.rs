//! One tool layer for agents (plan 6.1, M2). The MCP server and the
//! `framehand` CLI both call [`Workspace::call`], and the in-app agent will
//! too, so anything one surface can do, the others can (plan section 4 rule).

pub mod access;
pub mod asks;
pub mod browser;
mod cards;
mod download;
mod files;
mod m3;
mod m5;
mod m6;
mod m7;
mod m8;
mod m9;
pub mod page;
pub mod plan;
mod web;
pub use m7::check_url;
pub use m8::{crop_path, search_transcript, subject_x, transcribe_voice, Hit};
pub use m9::LicenseAsk;
pub use web::{is_public, Reach};
mod shots;
pub mod specs;
mod specs_m10;
pub mod switches;
pub mod timearg;
mod validate;
pub mod watch;

use framehand_core::commands::{Command, Edge, EditError, PlaceMode};
use framehand_core::history::{Applied, Author, Editor, Transaction};
use framehand_core::jobs::{JobQueue, JobStatus};
use framehand_core::media::{MediaKind, MediaRecord};
use framehand_core::project::{ImportMode, Project, StoreError};
use framehand_core::time::{convert_frames, Frames, Range, RationalTime};
use framehand_core::timeline::{Item, Timeline, TrackKind};
use framehand_media::Sidecar;
use framehand_render::{Compositor, MediaSource, Mode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use specs::{ToolSpec, INSTRUCTIONS};

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("unknown tool {0}")]
    UnknownTool(String),
    #[error("{0}")]
    BadArgs(String),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Media(#[from] framehand_media::MediaError),
    #[error(transparent)]
    Render(#[from] framehand_render::RenderError),
}

pub type ToolResult<T> = Result<T, ToolError>;

fn bad<T>(msg: impl Into<String>) -> ToolResult<T> {
    Err(ToolError::BadArgs(msg.into()))
}

/// An image returned by a tool.
#[derive(Debug, Clone)]
pub struct Image {
    pub data: Vec<u8>,
    pub mime: &'static str,
}

/// What a tool returns: short text for the agent, optional images and data.
#[derive(Debug, Clone, Default)]
pub struct Output {
    pub text: String,
    pub images: Vec<Image>,
}

impl Output {
    fn text(t: impl Into<String>) -> Self {
        Self {
            text: t.into(),
            images: vec![],
        }
    }
}

/// Undo steps kept on disk per video (each holds a copy of the timeline).
const HISTORY_KEEP: usize = 50;

/// An open project plus the state tools need between calls.
pub struct Workspace {
    project: Project,
    author: Author,
    sc: Option<Sidecar>,
    comp: Option<Compositor>,
    editors: HashMap<String, Editor>,
    jobs: JobQueue,
    /// Media kept open for the editor's playback (m5.rs).
    player: Option<m5::Player>,
    use_proxies: bool,
    /// Only files in the project's folder may be brought in (agents, M9).
    fenced: bool,
    /// How long a call waits for the user's answer in the app (M9).
    ask_wait: std::time::Duration,
    /// The app's settings folder and the chat this session belongs to (M10).
    link: cards::Link,
}

fn arg<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|v| !v.is_null())
}

fn s<'a>(args: &'a Value, key: &str) -> ToolResult<&'a str> {
    arg(args, key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::BadArgs(format!("missing string argument `{key}`")))
}

fn opt_s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    arg(args, key).and_then(Value::as_str)
}

/// "45s", "3 min", "1h 20 min".
fn fmt_secs(secs: f64) -> String {
    let s = secs.round() as u64;
    if s < 120 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{} min", (s + 30) / 60)
    } else if s.is_multiple_of(3600) {
        format!("{}h", s / 3600)
    } else {
        format!("{}h {} min", s / 3600, (s % 3600 + 30) / 60)
    }
}

fn b(args: &Value, key: &str) -> bool {
    arg(args, key).and_then(Value::as_bool).unwrap_or(false)
}

fn f(args: &Value, key: &str) -> Option<f64> {
    arg(args, key).and_then(Value::as_f64)
}

fn pos(args: &Value) -> ToolResult<Option<[f64; 2]>> {
    match arg(args, "position") {
        None => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| ToolError::BadArgs("position must be [x, y]".into())),
    }
}

/// PNG file bytes of a picture.
pub fn png_bytes(img: &framehand_media::RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&img.data).expect("png data");
    }
    out
}

fn media_line(m: &MediaRecord) -> String {
    let i = &m.info;
    let mut parts = vec![m.id.clone(), format!("{:?}", m.kind).to_lowercase()];
    if let Some(d) = i.duration_secs {
        parts.push(format!("{d:.2}s"));
    }
    if let (Some(w), Some(h)) = (i.width, i.height) {
        parts.push(format!("{w}x{h}"));
    }
    if let Some(fps) = i.fps {
        parts.push(format!(
            "{fps}fps{}",
            if i.vfr { " (variable)" } else { "" }
        ));
    }
    if i.has_audio() {
        parts.push("audio".into());
    }
    if let Some(l) = &m.license {
        parts.push(format!("license={l}"));
    }
    if !m.tags.is_empty() {
        parts.push(format!("tags={}", m.tags.join(",")));
    }
    parts.push(format!("\"{}\"", m.name));
    parts.join(" ")
}

impl Workspace {
    /// Open a project. `author` is recorded on every change (agent sessions
    /// vs the user), and decides who "changed since you read it" refers to.
    pub fn open(root: &Path, author: Author) -> ToolResult<Self> {
        Ok(Self {
            project: Project::open(root)?,
            author,
            sc: None,
            comp: None,
            editors: HashMap::new(),
            jobs: JobQueue::new(1),
            player: None,
            use_proxies: true,
            fenced: false,
            ask_wait: std::time::Duration::ZERO,
            link: cards::Link::default(),
        })
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    fn sidecar(&mut self) -> ToolResult<Sidecar> {
        if self.sc.is_none() {
            self.sc = Some(Sidecar::locate()?);
        }
        Ok(self.sc.clone().expect("set"))
    }

    fn compositor(&mut self) -> ToolResult<&mut Compositor> {
        if self.comp.is_none() {
            self.comp = Some(Compositor::new()?);
        }
        Ok(self.comp.as_mut().expect("set"))
    }

    /// The editor for a video, reloaded if the file changed on disk (another
    /// process such as the CLI or the app edited it).
    fn editor(&mut self, video: &str) -> ToolResult<&mut Editor> {
        let disk = self.project.load_timeline(video)?;
        let stale = self
            .editors
            .get(video)
            .is_none_or(|e| e.timeline().rev != disk.rev || e.timeline() != &disk);
        if stale {
            let history = self.project.load_history(video)?.unwrap_or_default();
            self.editors
                .insert(video.to_string(), Editor::with_history(disk, history));
        }
        Ok(self.editors.get_mut(video).expect("inserted"))
    }

    fn timeline(&mut self, video: &str) -> ToolResult<Timeline> {
        Ok(self.editor(video)?.timeline().clone())
    }

    fn apply(
        &mut self,
        video: &str,
        label: &str,
        commands: Vec<Command>,
        expect: Vec<(String, u64)>,
    ) -> ToolResult<Applied> {
        self.check_rights(&commands)?;
        let mut txn = Transaction {
            label: label.into(),
            author: self.author.clone(),
            commands,
            expect: Default::default(),
        };
        for (id, rev) in expect {
            txn = txn.expecting(id, rev);
        }
        let ed = self.editor(video)?;
        let applied = ed.apply(&txn)?;
        let tl = ed.timeline().clone();
        let history = ed.history(HISTORY_KEEP);
        self.project.save_timeline(&tl)?;
        self.project.save_history(video, &history)?;
        self.project.log_transaction(video, &txn, &applied)?;
        self.keep_used_media(&tl)?;
        Ok(applied)
    }

    /// Describe what an edit did, with the lines of new and changed items.
    fn report(&mut self, video: &str, a: &Applied) -> ToolResult<Output> {
        let tl = self.timeline(video)?;
        let mut t = format!("ok, rev {}", a.rev);
        for (label, ids) in [("created", &a.created), ("changed", &a.changed)] {
            for id in ids {
                if let Some(r) = tl.item_range(id) {
                    let item = tl.item(id).expect("exists");
                    t.push_str(&format!(
                        "\n{label}: {}",
                        framehand_core::summary::item_line(item, r, &tl)
                    ));
                } else if tl.track(id).is_some() {
                    t.push_str(&format!("\n{label}: track {id}"));
                }
            }
        }
        if !a.removed.is_empty() {
            t.push_str(&format!("\nremoved: {}", a.removed.join(", ")));
        }
        Ok(Output::text(t))
    }

    fn expect_of(args: &Value, id: &str) -> Vec<(String, u64)> {
        arg(args, "expect_rev")
            .and_then(Value::as_u64)
            .map(|r| vec![(id.to_string(), r)])
            .unwrap_or_default()
    }

    fn time(&mut self, video: &str, args: &Value, key: &str) -> ToolResult<Option<Frames>> {
        let fps = self.timeline(video)?.format.fps;
        match arg(args, key) {
            None => Ok(None),
            Some(v) => timearg::parse(v, fps)
                .map(Some)
                .map_err(|e| ToolError::BadArgs(format!("{key}: {e}"))),
        }
    }

    fn req_time(&mut self, video: &str, args: &Value, key: &str) -> ToolResult<Frames> {
        self.time(video, args, key)?
            .ok_or_else(|| ToolError::BadArgs(format!("missing `{key}`")))
    }

    /// Find a track by name or create it (on top) in the same transaction.
    fn track_named(tl: &Timeline, kind: TrackKind, name: &str, cmds: &mut Vec<Command>) -> String {
        if let Some(t) = tl.tracks.iter().find(|t| t.kind == kind && t.name == name) {
            return t.id.clone();
        }
        let id = format!(
            "trk_{}",
            name.to_lowercase()
                .replace(|c: char| !c.is_ascii_alphanumeric(), "")
        );
        let id = if tl.track(&id).is_some() {
            format!("{id}2")
        } else {
            id
        };
        cmds.push(Command::AddTrack {
            id: Some(id.clone()),
            kind,
            name: Some(name.into()),
            index: None,
        });
        id
    }

    fn check_track(tl: &Timeline, id: &str) -> ToolResult<()> {
        if tl.track(id).is_none() {
            return bad(format!("no track {id}; see timeline_summary"));
        }
        Ok(())
    }

    /// Run a tool by name with JSON arguments.
    pub fn call(&mut self, name: &str, args: &Value) -> ToolResult<Output> {
        let empty = json!({});
        let args = if args.is_null() { &empty } else { args };
        if self.switches().plan && !plan::allowed_in_plan(name) {
            return bad("The user has Plan mode on: look, ask and write the plan (plan_write), but change nothing yet.");
        }
        match name {
            "plan_write" => self.plan_write(args),
            "plan_scene_done" => self.plan_scene_done(args),
            "project_overview" => self.project_overview(),
            "files_list" => self.files_list(args),
            "files_search" => self.files_search(args),
            "files_read" => self.files_read(args),
            "web_read" => self.web_read(args),
            "web_screenshot" => self.web_screenshot(args),
            "web_clip" => self.web_clip(args),
            "web_download" => self.web_download(args),
            "video_watch" => self.video_watch(args),
            "ask_user" => self.ask_user(args),
            "video_create" => self.video_create(args),
            "timeline_summary" => {
                let tl = self.timeline(s(args, "video")?)?;
                Ok(Output::text(framehand_core::summary::summary(&tl)))
            }
            "timeline_get" => self.timeline_get(args),
            "video_rename" => self.video_rename(args),
            "media_list" => self.media_list(),
            "media_search" => {
                let m = self.project.search_media(s(args, "query")?)?;
                Ok(Output::text(if m.is_empty() {
                    "no matches".into()
                } else {
                    m9::media_lines(&m, false, 40)
                }))
            }
            "media_import" => self.media_import(args),
            "media_inspect" => self.media_inspect(args),
            "clip_add" => self.clip_add(args),
            "text_add" => self.text_add(args),
            "shape_add" => self.shape_add(args),
            "svg_add" => self.svg_add(args),
            "captions_add" => self.captions_add(args),
            "item_move" => {
                let (video, id) = (s(args, "video")?, s(args, "id")?);
                let at = self.req_time(video, args, "at")?;
                let cmd = Command::Move {
                    id: id.into(),
                    at,
                    track: opt_s(args, "track").map(String::from),
                };
                let a = self.apply(
                    video,
                    &format!("move {id}"),
                    vec![cmd],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "item_trim" => {
                let (video, id) = (s(args, "video")?, s(args, "id")?);
                let edge = match s(args, "edge")? {
                    "start" => Edge::Start,
                    "end" => Edge::End,
                    o => return bad(format!("edge must be start or end, not {o}")),
                };
                let delta = self.req_time(video, args, "delta")?;
                let cmd = Command::Trim {
                    id: id.into(),
                    edge,
                    delta,
                    ripple: b(args, "ripple"),
                };
                let a = self.apply(
                    video,
                    &format!("trim {id}"),
                    vec![cmd],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "item_split" => {
                let (video, id) = (s(args, "video")?, s(args, "id")?);
                let at = self.req_time(video, args, "at")?;
                let a = self.apply(
                    video,
                    &format!("split {id}"),
                    vec![Command::Split { id: id.into(), at }],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "item_delete" => {
                let (video, id) = (s(args, "video")?, s(args, "id")?);
                let a = self.apply(
                    video,
                    &format!("delete {id}"),
                    vec![Command::Delete {
                        id: id.into(),
                        ripple: b(args, "ripple"),
                    }],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "prop_set" => {
                let (video, id, path) = (s(args, "video")?, s(args, "id")?, s(args, "path")?);
                let value = arg(args, "value")
                    .cloned()
                    .ok_or_else(|| ToolError::BadArgs("missing `value`".into()))?;
                let cmd = Command::SetProp {
                    id: id.into(),
                    path: path.into(),
                    value,
                };
                let a = self.apply(
                    video,
                    &format!("set {path} on {id}"),
                    vec![cmd],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "keyframe_set" => {
                let (video, id, path) = (s(args, "video")?, s(args, "id")?, s(args, "path")?);
                let t = self.req_time(video, args, "t")?;
                let value = arg(args, "value")
                    .cloned()
                    .ok_or_else(|| ToolError::BadArgs("missing `value`".into()))?;
                let easing = match arg(args, "easing") {
                    Some(e) => serde_json::from_value(e.clone())
                        .map_err(|e| ToolError::BadArgs(format!("easing: {e}")))?,
                    None => Default::default(),
                };
                let cmd = Command::SetKeyframe {
                    id: id.into(),
                    path: path.into(),
                    t,
                    value,
                    easing,
                };
                let a = self.apply(
                    video,
                    &format!("keyframe {path} on {id}"),
                    vec![cmd],
                    Self::expect_of(args, id),
                )?;
                self.report(video, &a)
            }
            "transition_add" => {
                let (video, left) = (s(args, "video")?, s(args, "left")?);
                let duration = self.req_time(video, args, "duration")?;
                let kind = match opt_s(args, "kind").unwrap_or("dissolve") {
                    "dissolve" => framehand_core::timeline::TransitionKind::Dissolve,
                    "dip_to_black" => framehand_core::timeline::TransitionKind::DipToBlack,
                    o => return bad(format!("unknown transition {o}")),
                };
                let a = self.apply(
                    video,
                    "transition",
                    vec![Command::AddTransition {
                        left: left.into(),
                        kind,
                        duration,
                    }],
                    vec![],
                )?;
                self.report(video, &a)
            }
            "cut_remove_silences" => self.cut_remove_silences(args),
            "format_reframe" => self.format_reframe(args),
            "edit" => {
                let video = s(args, "video")?;
                let commands: Vec<Command> =
                    serde_json::from_value(arg(args, "commands").cloned().unwrap_or(json!([])))
                        .map_err(|e| ToolError::BadArgs(format!("commands: {e}")))?;
                let expect: HashMap<String, u64> = match arg(args, "expect") {
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|e| ToolError::BadArgs(format!("expect: {e}")))?,
                    None => HashMap::new(),
                };
                let a = self.apply(
                    video,
                    opt_s(args, "label").unwrap_or("edit"),
                    commands,
                    expect.into_iter().collect(),
                )?;
                self.report(video, &a)
            }
            "undo" | "redo" => {
                let video = s(args, "video")?;
                let ed = self.editor(video)?;
                let label = if name == "undo" { ed.undo() } else { ed.redo() };
                let tl = ed.timeline().clone();
                let history = ed.history(HISTORY_KEEP);
                match label {
                    Some(l) => {
                        self.project.save_timeline(&tl)?;
                        self.project.save_history(video, &history)?;
                        Ok(Output::text(format!("{name}: {l} (rev {})", tl.rev)))
                    }
                    None => Ok(Output::text(format!("nothing to {name}"))),
                }
            }
            "checkpoint" => {
                let video = s(args, "video")?;
                let tl = self.timeline(video)?;
                let cp = self.project.checkpoint(&tl, s(args, "label")?)?;
                Ok(Output::text(format!(
                    "checkpoint {} at rev {}",
                    cp.id, cp.rev
                )))
            }
            "checkpoint_list" => {
                let video = s(args, "video")?;
                let list = self.project.checkpoints(video)?;
                if list.is_empty() {
                    return Ok(Output::text("no checkpoints"));
                }
                Ok(Output::text(
                    list.iter()
                        .map(|c| format!("{} rev {} \"{}\"", c.id, c.rev, c.label))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ))
            }
            "checkpoint_restore" => {
                let video = s(args, "video")?;
                let tl = self.project.load_checkpoint(video, s(args, "id")?)?;
                let now = self.timeline(video)?;
                let before = self.project.checkpoint_now(&now, "before restore")?;
                let author = self.author.clone();
                let ed = self.editor(video)?;
                ed.replace(tl, "restore", author);
                let tl = ed.timeline().clone();
                let history = ed.history(HISTORY_KEEP);
                let rev = tl.rev;
                self.project.save_timeline(&tl)?;
                self.project.save_history(video, &history)?;
                Ok(Output::text(format!(
                    "restored {} (now rev {rev}); the previous state is {}. Use timeline_summary to see it.",
                    s(args, "id")?,
                    before.id
                )))
            }
            "effect_add" => self.effect_add(args),
            "effect_remove" => self.effect_remove(args),
            "adjustment_add" => self.adjustment_add(args),
            "lut_import" => self.lut_import(args),
            "generation_import" => self.generation_import(args),
            "footage_search" => self.footage_search(args),
            "reframe_vertical" => self.reframe_vertical(args),
            "track_set" => self.track_set(args),
            "export_presets" => self.export_presets(),
            "export_otio" => self.export_otio(args),
            "media_proxy" => self.media_proxy(args),
            "template_list" => Ok(self.template_list()),
            "template_save" => self.template_save(args),
            "template_apply" => self.template_apply(args),
            "memory_get" => self.memory_get(args),
            "memory_propose_update" => self.memory_propose_update(args),
            "memory_pin" => self.memory_pin(args),
            "character_place" => self.character_place(args),
            "character_lipsync" => self.character_lipsync(args),
            "voice_tts" => self.voice_tts(args),
            "recipe_apply" => self.recipe_apply(args),
            "music_add" => self.music_add(args),
            "audio_duck" => self.audio_duck(args),
            "media_transcribe" => self.media_transcribe(args),
            "captions_generate" => self.captions_generate(args),
            "deep_check_run" => self.deep_check_run(args),
            "render_frames" => self.render_frames(args),
            "render_contact_sheet" => self.render_contact_sheet(args),
            "validate_run" => {
                let video = s(args, "video")?;
                let tl = self.timeline(video)?;
                let media = self.project.media()?;
                let memory = self.pinned_memory(&tl)?;
                let mut issues = validate::run(&tl, &media, &memory);
                let mut note = String::new();
                if b(args, "audio") && tl.duration() > 0 {
                    let (more, summary) = self.audio_checks(&tl)?;
                    issues.extend(more);
                    note = summary;
                }
                let mut text = if issues.is_empty() {
                    "no problems found".to_string()
                } else {
                    format!("{} problem(s):\n{}", issues.len(), issues.join("\n"))
                };
                if !note.is_empty() {
                    text = format!("{text}\n{note}");
                }
                Ok(Output::text(text))
            }
            "render_export" => self.render_export(args),
            "jobs_status" => {
                let list = match opt_s(args, "id") {
                    Some(id) => self.jobs.status(id).into_iter().collect(),
                    None => self.jobs.list(),
                };
                if list.is_empty() {
                    return Ok(Output::text("no jobs"));
                }
                Ok(Output::text(
                    list.iter()
                        .map(|j| {
                            format!(
                                "{} {} \"{}\" {}",
                                j.id,
                                j.kind,
                                j.label,
                                serde_json::to_string(&j.status).unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                ))
            }
            other => Err(ToolError::UnknownTool(other.into())),
        }
    }

    fn project_overview(&mut self) -> ToolResult<Output> {
        let info = self.project.info().clone();
        let f = info.default_format;
        let videos = self.project.videos()?;
        let (media, _) = self.project.all_media()?;
        let mut t = format!(
            "project {} \"{}\" default {}x{} {}fps\n{} media item(s); use media_list\n",
            info.id,
            info.name,
            f.width,
            f.height,
            f.fps,
            media.len()
        );
        t.push_str(&self.memory_store().current()?.summary());
        t.push('\n');
        if videos.is_empty() {
            t.push_str("no videos yet; use video_create\n");
        }
        for v in videos {
            t.push_str(&format!(
                "video {} \"{}\" {} frames ({}) rev {}\n",
                v.id,
                v.name,
                v.duration,
                framehand_core::time::timecode(v.duration, f.fps),
                v.rev
            ));
        }
        Ok(Output::text(t.trim_end()))
    }

    fn video_create(&mut self, args: &Value) -> ToolResult<Output> {
        let mut format = self.project.info().default_format;
        match opt_s(args, "format") {
            None => {}
            Some("landscape") => (format.width, format.height) = (1920, 1080),
            Some("vertical") => (format.width, format.height) = (1080, 1920),
            Some("square") => (format.width, format.height) = (1080, 1080),
            Some(o) => return bad(format!("unknown format {o}")),
        }
        match arg(args, "fps").map(|v| v.as_u64()) {
            None => {}
            Some(Some(n @ 1..=240)) => format.fps = framehand_core::Rational::fps(n as u32),
            Some(_) => return bad("fps must be a whole number from 1 to 240"),
        }
        let memory_version = self.memory_store().version()?;
        let tl = self.project.create_video(s(args, "name")?, Some(format))?;
        // Start with one video and one audio track.
        let id = tl.id.clone();
        self.apply(
            &id,
            "set up tracks",
            vec![
                Command::AddTrack {
                    id: Some("trk_v1".into()),
                    kind: TrackKind::Video,
                    name: Some("V1".into()),
                    index: None,
                },
                Command::AddTrack {
                    id: Some("trk_a1".into()),
                    kind: TrackKind::Audio,
                    name: Some("A1".into()),
                    index: None,
                },
                // Pin the memory as it is now, so this video keeps rendering
                // the same when memory changes later (plan P8).
                Command::PinMemory {
                    version: (memory_version > 0).then(|| format!("v{memory_version}")),
                },
            ],
            vec![],
        )?;
        Ok(Output::text(format!(
            "created video {id} {}x{} {}fps with tracks trk_v1 (video) and trk_a1 (audio)",
            format.width, format.height, format.fps
        )))
    }

    fn timeline_get(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let from = self.time(video, args, "from")?;
        let to = self.time(video, args, "to")?;
        let ids: Option<Vec<String>> =
            arg(args, "ids").and_then(|v| serde_json::from_value(v.clone()).ok());
        let mut out = vec![];
        for t in &tl.tracks {
            for item in &t.items {
                let Some(id) = item.id() else { continue };
                let Some(r) = tl.item_range(id) else { continue };
                let wanted = match &ids {
                    Some(list) => list.iter().any(|x| x == id),
                    None => {
                        let range = Range::new(
                            from.unwrap_or(0),
                            to.unwrap_or(tl.duration().max(1)) - from.unwrap_or(0),
                        );
                        r.overlaps(range)
                    }
                };
                if wanted {
                    out.push(
                        json!({"track": t.id, "start": r.start, "end": r.end(), "item": item}),
                    );
                }
            }
        }
        Ok(Output::text(
            serde_json::to_string(&out).unwrap_or_default(),
        ))
    }

    fn media_import(&mut self, args: &Value) -> ToolResult<Output> {
        let path = PathBuf::from(s(args, "path")?);
        if framehand_core::media::kind_from_extension(&path).is_none() {
            return bad(format!(
                "{} is not a video, audio, image or SVG file",
                path.display()
            ));
        }
        self.check_fence(&path)?;
        // Agents name files by their place in the project folder.
        let path = if self.fenced && path.is_relative() {
            self.project.folder().join(path)
        } else {
            path
        };
        let mut license = opt_s(args, "license").map(String::from);
        let mut rec = match self.import_in_place(&path)? {
            Some(rec) => rec,
            None => {
                let sc = self.sidecar()?;
                let p = framehand_media::probe(&sc, &path)?;
                // An agent gets a copy: a link would keep reaching into a
                // folder whose permission can be taken back.
                let mode = if b(args, "link") && !self.fenced {
                    ImportMode::Link
                } else {
                    ImportMode::Copy
                };
                self.project.import(&path, mode, p.kind, p.info)?
            }
        };
        // Whether the user's own sound, or a video that was watched as an
        // example, may be used is theirs to say.
        if self.fenced && (rec.kind == MediaKind::Audio || rec.watched) {
            license = None;
        }
        let tags: Vec<String> = arg(args, "tags")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if license.is_some() || !tags.is_empty() {
            rec.license = license.or(rec.license);
            if !tags.is_empty() {
                rec.tags = tags;
            }
            self.project.update_media(&rec)?;
        }
        let mut t = format!("imported {}", media_line(&rec));
        if rec.info.vfr {
            t.push_str(
                "\nnote: variable frame rate footage; frames are addressed at its nominal rate",
            );
        }
        Ok(Output::text(t))
    }

    fn media_inspect(&mut self, args: &Value) -> ToolResult<Output> {
        let rec = self.media(s(args, "media")?)?;
        let path = self.project.media_path(&rec);
        let sc = self.sidecar()?;
        let mut out = Output::text(media_line(&rec));
        if let Some(desc) = &rec.description {
            out.text.push_str(&format!("\ndescription: {desc}"));
        }
        let dur = rec.info.duration_secs.unwrap_or(0.0);
        if rec.info.has_audio() && dur > 0.0 {
            let sil = framehand_media::detect_silences(&sc, &path, 0.0, dur, -35.0, 0.5)?;
            if sil.is_empty() {
                out.text.push_str("\nsilences: none over 0.5s");
            } else {
                let list: Vec<String> = sil
                    .iter()
                    .take(40)
                    .map(|(a, b)| format!("{a:.2}-{b:.2}s"))
                    .collect();
                out.text
                    .push_str(&format!("\nsilences (media seconds): {}", list.join(", ")));
            }
        }
        if rec.kind == MediaKind::Video
            && dur > 0.0
            && arg(args, "sheet").and_then(Value::as_bool) != Some(false)
        {
            let tmp = std::env::temp_dir().join(format!(
                "framehand-sheet-{}-{}.jpg",
                rec.id,
                std::process::id()
            ));
            framehand_media::contact_sheet(&sc, &path, dur, 4, 3, 240, &tmp)?;
            let data = std::fs::read(&tmp).map_err(|e| ToolError::BadArgs(e.to_string()))?;
            let _ = std::fs::remove_file(&tmp);
            let step = dur / 12.0;
            out.text.push_str(&format!(
                "\ncontact sheet: 4x3 frames, one every {step:.2}s, left to right, top to bottom"
            ));
            out.images.push(Image {
                data,
                mime: "image/jpeg",
            });
        }
        Ok(out)
    }

    fn clip_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let rec = self.media(s(args, "media")?)?;
        let rec = self.need_license(rec, video)?;
        let rec = self.need_rights(rec)?;
        let tl = self.timeline(video)?;
        let fps = tl.format.fps;
        let mut cmds = vec![];
        let kind = if rec.kind == MediaKind::Audio {
            TrackKind::Audio
        } else {
            TrackKind::Video
        };
        let track = match opt_s(args, "track") {
            Some(t) => {
                Self::check_track(&tl, t)?;
                t.to_string()
            }
            None => match tl.tracks.iter().find(|t| t.kind == kind) {
                Some(t) => t.id.clone(),
                None => Self::track_named(
                    &tl,
                    kind,
                    if kind == TrackKind::Audio { "A1" } else { "V1" },
                    &mut cmds,
                ),
            },
        };
        let at = match self.time(video, args, "at")? {
            Some(a) => a,
            None => tl.track(&track).map(|t| t.duration()).unwrap_or(0),
        };
        let rate = rec.info.fps.unwrap_or(fps);
        let start_tl = self.time(video, args, "source_start")?.unwrap_or(0);
        let source_in = RationalTime::new(convert_frames(start_tl, fps, rate), rate);
        let duration = match self.time(video, args, "duration")? {
            Some(d) => d,
            None => match rec.info.duration_secs {
                Some(d) if rec.kind != MediaKind::Image => fps.secs_to_frames(d) - start_tl,
                _ => fps.secs_to_frames(5.0),
            },
        };
        if duration <= 0 {
            return bad("duration must be positive (is source_start past the end of the media?)");
        }
        let mut item = json!({"type": "clip", "id": "", "media": rec.id, "source_in": source_in, "duration": duration});
        if let Some(fit) = opt_s(args, "fit") {
            item["fit"] = json!(fit);
        }
        if let Some(v) = f(args, "volume") {
            item["volume"] = json!(v);
        }
        let item: Item =
            serde_json::from_value(item).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let mode = if b(args, "insert") {
            PlaceMode::Insert
        } else {
            PlaceMode::Overwrite
        };
        cmds.push(Command::Place {
            track,
            at,
            item,
            mode,
        });
        let a = self.apply(video, &format!("add {}", rec.id), cmds, vec![])?;
        self.report(video, &a)
    }

    fn text_item(
        style: Option<&Value>,
        base: Value,
        text: &str,
        duration: Frames,
        position: Option<[f64; 2]>,
        fade: Option<Frames>,
    ) -> ToolResult<Item> {
        let mut st = base;
        if let Some(Value::Object(m)) = style {
            for (k, v) in m {
                st[k] = v.clone();
            }
        }
        let mut item = json!({"type": "text", "id": "", "text": text, "duration": duration, "style": st, "transform": {}});
        if let Some(p) = position {
            item["transform"]["position"] = json!(p);
        }
        if let Some(fd) = fade.filter(|f| *f > 0 && f * 2 < duration) {
            item["transform"]["opacity"] = json!({"keyframes": [
                {"t": 0, "v": 0.0}, {"t": fd, "v": 1.0}, {"t": duration - 1 - fd, "v": 1.0}, {"t": duration - 1, "v": 0.0}
            ]});
        }
        serde_json::from_value(item).map_err(|e| ToolError::BadArgs(format!("style: {e}")))
    }

    /// Record which kit style a text item came from.
    fn tag_style(item: &mut Item, style_id: Option<String>) {
        if let Item::Text(t) = item {
            t.style_id = style_id;
        }
    }

    fn text_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let (at, duration) = (
            self.req_time(video, args, "at")?,
            self.req_time(video, args, "duration")?,
        );
        let fade = self.time(video, args, "fade")?;
        let mut cmds = vec![];
        let track = match opt_s(args, "track") {
            Some(t) => {
                Self::check_track(&tl, t)?;
                t.to_string()
            }
            None => Self::track_named(&tl, TrackKind::Video, "Titles", &mut cmds),
        };
        let size = (tl.format.width.min(tl.format.height) as f64 * 0.07).round();
        let style_id = self.style_id_for(&tl, args, false)?;
        let base = match &style_id {
            Some(id) => self.kit_style(&tl, id)?,
            None => {
                json!({"size": size, "weight": 700, "max_width": tl.format.width as f64 * 0.85})
            }
        };
        let mut item = Self::text_item(
            arg(args, "style"),
            base,
            s(args, "text")?,
            duration,
            pos(args)?,
            fade,
        )?;
        Self::tag_style(&mut item, style_id);
        cmds.push(Command::Place {
            track,
            at,
            item,
            mode: PlaceMode::Overwrite,
        });
        let a = self.apply(video, "add text", cmds, vec![])?;
        self.report(video, &a)
    }

    fn captions_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let fps = tl.format.fps;
        let segs = arg(args, "segments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if segs.is_empty() {
            return bad("segments is empty");
        }
        let (w, h) = (tl.format.width as f64, tl.format.height as f64);
        let size = (w.min(h) * 0.055).round();
        let base = json!({"size": size, "weight": 700, "color": "#ffffff", "background": "#000000b3",
            "padding": (size * 0.35).round(), "max_width": w * 0.8, "line_height": 1.15});
        let style_id = self.style_id_for(&tl, args, true)?;
        let base = match &style_id {
            Some(id) => self.kit_style(&tl, id)?,
            None => base,
        };
        let position = pos(args)?.unwrap_or([0.0, (h * (if h > w { 0.22 } else { 0.33 })).round()]);
        let mut cmds = vec![];
        let track = Self::track_named(&tl, TrackKind::Video, "Captions", &mut cmds);
        for (i, seg) in segs.iter().enumerate() {
            let text = seg
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::BadArgs(format!("segment {i}: missing text")))?;
            let start = timearg::parse(seg.get("start").unwrap_or(&Value::Null), fps)
                .map_err(|e| ToolError::BadArgs(format!("segment {i} start: {e}")))?;
            let end = timearg::parse(seg.get("end").unwrap_or(&Value::Null), fps)
                .map_err(|e| ToolError::BadArgs(format!("segment {i} end: {e}")))?;
            if end <= start {
                return bad(format!("segment {i}: end must be after start"));
            }
            let mut item = Self::text_item(
                arg(args, "style"),
                base.clone(),
                text,
                end - start,
                Some(position),
                None,
            )?;
            Self::tag_style(&mut item, style_id.clone());
            cmds.push(Command::Place {
                track: track.clone(),
                at: start,
                item,
                mode: PlaceMode::Overwrite,
            });
        }
        let a = self.apply(video, "add captions", cmds, vec![])?;
        let mut out = self.report(video, &a)?;
        out.text = format!("{} caption(s) added\n{}", segs.len(), out.text);
        Ok(out)
    }

    fn shape_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let (at, duration) = (
            self.req_time(video, args, "at")?,
            self.req_time(video, args, "duration")?,
        );
        let (w, h) = (
            f(args, "width").unwrap_or(100.0),
            f(args, "height").unwrap_or(100.0),
        );
        let shape = match s(args, "kind")? {
            "rect" => {
                json!({"kind": "rect", "width": w, "height": h, "radius": f(args, "radius").unwrap_or(0.0)})
            }
            "ellipse" => json!({"kind": "ellipse", "width": w, "height": h}),
            o => return bad(format!("unknown shape {o}")),
        };
        let mut item = json!({"type": "shape", "id": "", "shape": shape, "duration": duration,
            "fill": opt_s(args, "fill").unwrap_or("#ffffff"), "stroke_width": f(args, "stroke_width").unwrap_or(0.0), "transform": {}});
        if let Some(st) = opt_s(args, "stroke") {
            item["stroke"] = json!(st);
        }
        if let Some(p) = pos(args)? {
            item["transform"]["position"] = json!(p);
        }
        let item: Item =
            serde_json::from_value(item).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let mut cmds = vec![];
        let track = match opt_s(args, "track") {
            Some(t) => t.to_string(),
            None => Self::track_named(&tl, TrackKind::Video, "Graphics", &mut cmds),
        };
        cmds.push(Command::Place {
            track,
            at,
            item,
            mode: PlaceMode::Overwrite,
        });
        let a = self.apply(video, "add shape", cmds, vec![])?;
        self.report(video, &a)
    }

    fn svg_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let (at, duration) = (
            self.req_time(video, args, "at")?,
            self.req_time(video, args, "duration")?,
        );
        let source = match (opt_s(args, "svg"), opt_s(args, "media")) {
            (Some(m), _) => json!({"inline": m}),
            (None, Some(id)) => json!({"media": id}),
            _ => return bad("give svg markup or an svg media id"),
        };
        let mut item = json!({"type": "svg", "id": "", "source": source, "duration": duration, "transform": {}});
        if let Some(sc) = f(args, "scale") {
            item["transform"]["scale"] = json!(sc);
        }
        if let Some(p) = pos(args)? {
            item["transform"]["position"] = json!(p);
        }
        let item: Item =
            serde_json::from_value(item).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let mut cmds = vec![];
        let track = match opt_s(args, "track") {
            Some(t) => t.to_string(),
            None => Self::track_named(&tl, TrackKind::Video, "Graphics", &mut cmds),
        };
        cmds.push(Command::Place {
            track,
            at,
            item,
            mode: PlaceMode::Overwrite,
        });
        let a = self.apply(video, "add svg", cmds, vec![])?;
        self.report(video, &a)
    }

    fn cut_remove_silences(&mut self, args: &Value) -> ToolResult<Output> {
        let (video, id) = (s(args, "video")?, s(args, "id")?);
        let tl = self.timeline(video)?;
        let fps = tl.format.fps;
        let Some(Item::Clip(clip)) = tl.item(id).cloned() else {
            return bad(format!("{id} is not a media clip"));
        };
        let range = tl.item_range(id).expect("located");
        let rec = self.media(&clip.media)?;
        if !rec.info.has_audio() {
            return bad(format!("{} has no audio to find silences in", rec.id));
        }
        let path = self.project.media_path(&rec);
        let sc = self.sidecar()?;
        let min = f(args, "min_silence").unwrap_or(0.6);
        let keep = f(args, "keep").unwrap_or(0.15);
        let src_start = clip.source_in.secs();
        let dur_secs = fps.frames_to_secs(range.duration);
        let silences = framehand_media::detect_silences(
            &sc,
            &path,
            src_start,
            dur_secs,
            f(args, "threshold_db").unwrap_or(-35.0),
            min,
        )?;
        // Silent spans in timeline frames, keeping a little pause at each cut.
        let mut cuts: Vec<(Frames, Frames)> = silences
            .iter()
            .filter_map(|&(a, b)| {
                let (a, b) = (
                    (a + keep / 2.0 - src_start).max(0.0),
                    (b - keep / 2.0 - src_start).min(dur_secs),
                );
                let fa = range.start + (a * fps.as_f64()).round() as Frames;
                let fb = range.start + (b * fps.as_f64()).round() as Frames;
                (fb - fa >= 1).then_some((fa.max(range.start), fb.min(range.end())))
            })
            .collect();
        if cuts.is_empty() {
            return Ok(Output::text(format!(
                "no silences of {min}s or more in {id}"
            )));
        }
        // From the last cut back, so earlier cut positions stay valid.
        cuts.sort_by_key(|c| std::cmp::Reverse(c.0));
        let mut cmds = vec![];
        let mut end = range.end();
        let mut removed = 0;
        for (a, b) in &cuts {
            let (a, b) = (*a, *b);
            if a <= range.start && b >= end {
                cmds.push(Command::Delete {
                    id: id.into(),
                    ripple: true,
                });
                removed += b - a;
                break;
            }
            if a <= range.start {
                cmds.push(Command::Trim {
                    id: id.into(),
                    edge: Edge::Start,
                    delta: b - range.start,
                    ripple: true,
                });
            } else {
                if b < end {
                    cmds.push(Command::Split {
                        id: id.into(),
                        at: b,
                    });
                }
                cmds.push(Command::Trim {
                    id: id.into(),
                    edge: Edge::End,
                    delta: -(b - a),
                    ripple: true,
                });
            }
            removed += b - a;
            end = a;
        }
        let a = self.apply(video, "remove silences", cmds, Self::expect_of(args, id))?;
        let mut out = self.report(video, &a)?;
        out.text = format!(
            "removed {} silent stretch(es), {:.2}s in total\n{}",
            cuts.len(),
            fps.frames_to_secs(removed),
            out.text
        );
        Ok(out)
    }

    fn format_reframe(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let (w, h) = match s(args, "aspect")? {
            "9:16" => (1080, 1920),
            "16:9" => (1920, 1080),
            "1:1" => (1080, 1080),
            "4:5" => (1080, 1350),
            o => return bad(format!("unknown aspect {o}")),
        };
        let tl = self.timeline(video)?;
        let media = self.project.media()?;
        let mut cmds = vec![Command::SetFormat {
            width: w,
            height: h,
        }];
        for t in &tl.tracks {
            for item in &t.items {
                if let Item::Clip(c) = item {
                    let visual = media.iter().any(|m| {
                        m.id == c.media && matches!(m.kind, MediaKind::Video | MediaKind::Image)
                    });
                    if visual {
                        cmds.push(Command::SetProp {
                            id: c.id.clone(),
                            path: "/fit".into(),
                            value: json!("cover"),
                        });
                    }
                }
            }
        }
        let a = self.apply(video, &format!("reframe to {w}x{h}"), cmds, vec![])?;
        Ok(Output::text(format!(
            "video is now {w}x{h}; {} clip(s) set to fit=cover (rev {}). Check titles and captions with render_frames: positions are in pixels from the centre.",
            a.changed.len(),
            a.rev
        )))
    }

    fn render_frames(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let times = arg(args, "times")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if times.is_empty() || times.len() > 6 {
            return bad("give 1 to 6 times");
        }
        let width = arg(args, "width")
            .and_then(Value::as_u64)
            .unwrap_or(480)
            .clamp(64, 1280) as u32;
        let height =
            ((width as u64 * tl.format.height as u64 / tl.format.width as u64) as u32).max(2) & !1;
        let mut src = self.sources_for(&tl, Mode::Preview)?;
        let mut out = Output::default();
        let mut lines = vec![];
        for t in &times {
            let frame = timearg::parse(t, tl.format.fps).map_err(ToolError::BadArgs)?;
            let img =
                self.compositor()?
                    .render_frame_sized(&tl, frame, &mut src, (width, height))?;
            out.images.push(Image {
                data: png_bytes(&img),
                mime: "image/png",
            });
            lines.push(format!(
                "frame {frame} ({})",
                framehand_core::time::timecode(frame, tl.format.fps)
            ));
        }
        out.text = format!(
            "{} image(s), {width}x{height}: {}",
            lines.len(),
            lines.join(", ")
        );
        Ok(out)
    }

    fn render_contact_sheet(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let from = self.time(video, args, "from")?.unwrap_or(0);
        let to = self.time(video, args, "to")?.unwrap_or(tl.duration());
        if to <= from {
            return bad("nothing to show: the range is empty");
        }
        let cols = arg(args, "cols")
            .and_then(Value::as_u64)
            .unwrap_or(4)
            .clamp(1, 8) as u32;
        let rows = arg(args, "rows")
            .and_then(Value::as_u64)
            .unwrap_or(3)
            .clamp(1, 8) as u32;
        let tw = arg(args, "width")
            .and_then(Value::as_u64)
            .unwrap_or(240)
            .clamp(64, 640) as u32;
        let th =
            ((tw as u64 * tl.format.height as u64 / tl.format.width as u64) as u32).max(2) & !1;
        let n = cols * rows;
        let mut sheet = framehand_media::RgbaImage::new(tw * cols, th * rows);
        let mut src = self.sources_for(&tl, Mode::Preview)?;
        let mut frames = vec![];
        for i in 0..n {
            let frame = from + ((to - from) as f64 * (i as f64 + 0.5) / n as f64) as Frames;
            frames.push(frame);
            let tile = self
                .compositor()?
                .render_frame_sized(&tl, frame, &mut src, (tw, th))?;
            let (ox, oy) = ((i % cols) * tw, (i / cols) * th);
            for y in 0..th {
                let s0 = (y * tw * 4) as usize;
                let d0 = (((oy + y) * sheet.width + ox) * 4) as usize;
                sheet.data[d0..d0 + (tw * 4) as usize]
                    .copy_from_slice(&tile.data[s0..s0 + (tw * 4) as usize]);
            }
        }
        Ok(Output {
            text: format!(
                "{cols}x{rows} grid, left to right, top to bottom, frames: {}",
                frames
                    .iter()
                    .map(|f| f.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            images: vec![Image {
                data: png_bytes(&sheet),
                mime: "image/png",
            }],
        })
    }

    fn render_export(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?.to_string();
        let name = opt_s(args, "preset").unwrap_or("h264");
        let Some(named) = framehand_render::named_presets()
            .into_iter()
            .find(|p| p.id == name)
        else {
            let ids: Vec<_> = framehand_render::named_presets()
                .iter()
                .map(|p| p.id)
                .collect();
            return bad(format!(
                "unknown preset {name} (use one of {})",
                ids.join(", ")
            ));
        };
        let preset = named.preset;
        let short_side = named.short_side;
        let hardware: framehand_media::Hardware = match arg(args, "hardware") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| ToolError::BadArgs("hardware: auto, cpu, nvenc, amf or qsv".into()))?,
            None => Default::default(),
        };
        let tl = self.timeline(&video)?;
        if tl.duration() == 0 {
            return bad("the video is empty");
        }
        // Platform presets bring the sound to their level; `loudness` (LUFS)
        // overrides it and `loudness: false` keeps the mix as it is.
        let loudness = match arg(args, "loudness") {
            Some(Value::Bool(false)) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|l| (-40.0..=-5.0).contains(l))
                    .ok_or_else(|| {
                        ToolError::BadArgs("loudness: LUFS between -40 and -5, or false".into())
                    })?,
            ),
            None => named.loudness,
        };
        let mut notes = Vec::new();
        let shape = framehand_render::frame_shape(tl.format.width, tl.format.height);
        if let Some(want) = named.shape.filter(|w| *w != shape) {
            notes.push(format!(
                "note: {} is made for a {want} video and this one is {shape}{}",
                named.label,
                if want == "vertical" {
                    "; reframe_vertical makes a vertical copy"
                } else {
                    ""
                }
            ));
        }
        let secs = tl.format.fps.frames_to_secs(tl.duration());
        if let Some(max) = named.max_secs.filter(|m| secs > *m as f64) {
            notes.push(format!(
                "note: {} takes up to {}; this video is {}",
                named.label,
                fmt_secs(max as f64),
                fmt_secs(secs)
            ));
        }
        let sc = self.sidecar()?;
        let root = self.project.root().to_path_buf();
        let out = self.project.renders_dir(&video).join(format!(
            "{video}-rev{}-{name}.{}",
            tl.rev,
            preset.extension()
        ));
        let out2 = out.clone();
        let memory = self.pinned_memory(&tl)?;
        let id = self.jobs.submit("export", &format!("export {video}"), move |p| {
            let project = Project::open(&root).map_err(|e| e.to_string())?;
            let mut comp = Compositor::new().map_err(|e| e.to_string())?;
            let mut src = MediaSource::for_project(&project, sc.clone(), Mode::Export)
                .map_err(|e| e.to_string())?
                .with_memory(&memory);
            let opts = framehand_render::ExportOptions { preset, range: None, short_side, hardware, loudness };
            let r = framehand_render::export(&mut comp, &tl, &mut src, &sc, &out2, &opts, &mut |d, t| {
                p.set(d as f32 / t.max(1) as f32, format!("frame {d}/{t}"));
                !p.cancelled()
            })
            .map_err(|e| e.to_string())?;
            Ok(json!({"path": r.path, "frames": r.frames, "seconds": r.seconds, "codec": r.codec, "render_fps": r.render_fps, "loudness_before": r.loudness_before}))
        });
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!("\n{}", notes.join("\n"))
        };
        if b(args, "wait") {
            return match self.jobs.wait(&id) {
                Some(JobStatus::Done { result }) => Ok(Output::text(format!(
                    "exported {} ({} frames in {:.1}s){}{notes}",
                    result["path"].as_str().unwrap_or_default(),
                    result["frames"],
                    result["seconds"].as_f64().unwrap_or(0.0),
                    match (result["loudness_before"].as_f64(), loudness) {
                        (Some(b), Some(t)) => format!(", sound {b:.1} -> {t:.0} LUFS"),
                        _ => String::new(),
                    }
                ))),
                Some(JobStatus::Failed { error }) => bad(format!("export failed: {error}")),
                other => bad(format!("export ended: {other:?}")),
            };
        }
        Ok(Output::text(format!(
            "export started as {id}; poll jobs_status. Output: {}{notes}",
            out.display()
        )))
    }
}
