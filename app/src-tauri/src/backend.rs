//! What the app's screens ask for (plan section 7, M4), kept apart from Tauri
//! so it can be tested headless. Every timeline change goes through the same
//! tool layer agents use (RULES 9); changes made here are the user's.

use framehand_agents::detect::{self, CliInfo};
use framehand_agents::session::{ChatSession, ChatSetup, StopHandle};
use framehand_agents::{AgentEvent, ApprovalAsk, Approver, Cli};
use framehand_core::memory::MemoryStore;
use framehand_core::project::Project;
use framehand_core::{Author, Format, Rational};
use framehand_tools::Workspace;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub projects_dir: PathBuf,
    /// H.264/H.265 export encoder: auto, cpu, nvenc, amf or qsv.
    #[serde(default = "auto")]
    pub hardware: String,
    /// Play videos from their proxies in the editor where made.
    #[serde(default = "yes")]
    pub playback_proxies: bool,
    /// How agents may use Higgsfield (M7, the user's own subscription):
    /// "" (not chosen yet) and "off" give agents no Higgsfield, so they make
    /// videos with Framehand's own tools; "ask" asks before each call;
    /// "auto" runs calls without asking.
    #[serde(default)]
    pub higgsfield_mode: String,
}

impl Settings {
    /// Higgsfield is on only once the user picked "ask" or "auto".
    pub fn higgsfield_on(&self) -> bool {
        matches!(self.higgsfield_mode.as_str(), "ask" | "auto")
    }
}

fn auto() -> String {
    "auto".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectEntry {
    pub path: PathBuf,
    pub name: String,
    pub videos: usize,
    pub format: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VideoState {
    pub id: String,
    pub name: String,
    pub rev: u64,
    pub frames: i64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckpointInfo {
    pub id: String,
    pub label: String,
    pub rev: u64,
    pub created_at: u64,
}

pub struct Backend {
    settings_file: PathBuf,
    pub settings: Mutex<Settings>,
    /// The program agents start for Framehand's MCP tools: this app itself.
    mcp_command: PathBuf,
    workspaces: Mutex<HashMap<PathBuf, Arc<Mutex<Workspace>>>>,
    chats: Mutex<HashMap<String, Arc<Mutex<ChatSession>>>>,
    stops: Mutex<HashMap<String, StopHandle>>,
    /// Remote tool calls waiting for the user's OK (M7).
    pub approvals: Arc<Approvals>,
}

type Notify = Arc<dyn Fn(Value) + Send + Sync>;

/// Remote tool calls (Higgsfield) that wait for the user to allow or deny
/// them in the app. Each is shown with `notify` and answered by `answer`.
#[derive(Default)]
pub struct Approvals {
    next: std::sync::atomic::AtomicU64,
    waiting: Mutex<HashMap<u64, (String, std::sync::mpsc::Sender<bool>)>>,
    notify: Mutex<Option<Notify>>,
}

impl Approvals {
    pub fn set_notify(&self, f: impl Fn(Value) + Send + Sync + 'static) {
        *self.notify.lock().expect("notify") = Some(Arc::new(f));
    }

    /// Ask and wait (up to 15 minutes; no answer means no).
    pub fn ask(&self, chat: &str, video: &str, a: &ApprovalAsk) -> bool {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let (tx, rx) = std::sync::mpsc::channel();
        self.waiting
            .lock()
            .expect("waiting")
            .insert(id, (chat.to_string(), tx));
        let notify = self.notify.lock().expect("notify").clone();
        match notify {
            Some(n) => n(json!({"id": id, "video": video, "server": a.server,
                "tool": a.tool, "input": a.input})),
            None => {
                self.waiting.lock().expect("waiting").remove(&id);
                return false;
            }
        }
        let ok = rx
            .recv_timeout(std::time::Duration::from_secs(15 * 60))
            .unwrap_or(false);
        self.waiting.lock().expect("waiting").remove(&id);
        ok
    }

    pub fn answer(&self, id: u64, allow: bool) -> Res<()> {
        let w = self.waiting.lock().expect("waiting");
        let (_, tx) = w.get(&id).ok_or("that request isn't waiting any more")?;
        let _ = tx.send(allow);
        Ok(())
    }

    /// Say no to everything a chat is waiting on (its Stop button).
    pub fn deny_chat(&self, chat: &str) {
        for (c, tx) in self.waiting.lock().expect("waiting").values() {
            if c == chat {
                let _ = tx.send(false);
            }
        }
    }
}

fn default_projects_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let docs = home.join("Documents");
    if docs.is_dir() {
        docs.join("Framehand")
    } else {
        home.join("Framehand")
    }
}

fn chat_key(project: &Path, video: &str) -> String {
    format!("{}|{video}", project.display())
}

impl Backend {
    pub fn new(config_dir: &Path, mcp_command: PathBuf) -> Self {
        let settings_file = config_dir.join("settings.json");
        let settings = std::fs::read(&settings_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| Settings {
                projects_dir: default_projects_dir(),
                hardware: auto(),
                playback_proxies: true,
                higgsfield_mode: String::new(),
            });
        Self {
            settings_file,
            settings: Mutex::new(settings),
            mcp_command,
            workspaces: Mutex::new(HashMap::new()),
            chats: Mutex::new(HashMap::new()),
            stops: Mutex::new(HashMap::new()),
            approvals: Arc::new(Approvals::default()),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().expect("settings").clone()
    }

    pub fn set_projects_dir(&self, dir: PathBuf) -> Res<Settings> {
        std::fs::create_dir_all(&dir).map_err(err)?;
        self.update_settings(|s| s.projects_dir = dir)
    }

    pub fn set_hardware(&self, hw: &str) -> Res<Settings> {
        if !["auto", "cpu", "nvenc", "amf", "qsv"].contains(&hw) {
            return Err(format!("unknown encoder {hw}"));
        }
        self.update_settings(|s| s.hardware = hw.into())
    }

    /// How agents may use Higgsfield: off, ask (before each call) or auto.
    pub fn set_higgsfield_mode(&self, mode: &str) -> Res<Settings> {
        if !["off", "ask", "auto"].contains(&mode) {
            return Err(format!("unknown Higgsfield mode {mode}"));
        }
        self.update_settings(|s| s.higgsfield_mode = mode.into())
    }

    pub fn set_playback_proxies(&self, on: bool) -> Res<Settings> {
        self.update_settings(|s| s.playback_proxies = on)
    }

    /// Graphics card encoders that work on this PC, by a test encode.
    pub fn hardware_found(&self) -> Res<Vec<String>> {
        let sc = framehand_media::Sidecar::locate().map_err(err)?;
        Ok(framehand_media::working_hardware(&sc)
            .into_iter()
            .map(|h| {
                serde_json::to_value(h)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_default()
            })
            .collect())
    }

    fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> Res<Settings> {
        let mut s = self.settings.lock().expect("settings");
        f(&mut s);
        if let Some(d) = self.settings_file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(
            &self.settings_file,
            serde_json::to_vec_pretty(&*s).unwrap_or_default(),
        )
        .map_err(err)?;
        Ok(s.clone())
    }

    pub fn clis(&self) -> Vec<CliInfo> {
        detect::detect_all()
    }

    /// Models for the picker. Codex lists its own; Claude Code has none to
    /// list, so its documented aliases are offered (any name can be typed).
    pub fn models(&self, cli: Cli) -> Res<Vec<String>> {
        match cli {
            Cli::Claude => Ok(detect::CLAUDE_MODEL_ALIASES
                .iter()
                .map(|s| s.to_string())
                .collect()),
            Cli::Codex => {
                let bin = detect::find(Cli::Codex).ok_or("Codex is not installed")?;
                let tmp = std::env::temp_dir().join("framehand-codex-models");
                let v =
                    framehand_agents::codex::CodexDriver::list_models(&bin, &tmp).map_err(err)?;
                let list = v["data"]
                    .as_array()
                    .or(v["models"].as_array())
                    .cloned()
                    .unwrap_or_default();
                Ok(list
                    .iter()
                    .filter_map(|m| {
                        m["id"]
                            .as_str()
                            .or(m["model"].as_str())
                            .or(m.as_str())
                            .map(String::from)
                    })
                    .collect())
            }
        }
    }

    pub fn projects(&self) -> Res<Vec<ProjectEntry>> {
        let dir = self.settings().projects_dir;
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for e in rd.flatten() {
            let p = e.path();
            if !p.join("project.json").is_file() {
                continue;
            }
            let Ok(proj) = Project::open(&p) else {
                continue;
            };
            let f = proj.info().default_format;
            out.push(ProjectEntry {
                name: proj.info().name.clone(),
                videos: proj.videos().map(|v| v.len()).unwrap_or(0),
                format: format!("{}x{} {}fps", f.width, f.height, f.fps),
                path: p,
            });
        }
        out.sort_by_key(|p| p.name.to_lowercase());
        Ok(out)
    }

    pub fn create_project(&self, name: &str, aspect: &str, fps: u32) -> Res<PathBuf> {
        let dir = self.settings().projects_dir;
        std::fs::create_dir_all(&dir).map_err(err)?;
        let (w, h) = match aspect {
            "vertical" => (1080, 1920),
            "square" => (1080, 1080),
            _ => (1920, 1080),
        };
        if name.trim().is_empty() {
            return Err("give the project a name".into());
        }
        let format = Format::new(w, h, Rational::fps(fps.clamp(1, 240)));
        let p = Project::create(&dir, name.trim(), format).map_err(err)?;
        Ok(p.root().to_path_buf())
    }

    /// The user's workspace for a project (renders and edits from the app).
    fn workspace(&self, project: &Path) -> Res<Arc<Mutex<Workspace>>> {
        let mut map = self.workspaces.lock().expect("workspaces");
        if let Some(w) = map.get(project) {
            return Ok(w.clone());
        }
        let w = Arc::new(Mutex::new(
            Workspace::open(project, Author::User).map_err(err)?,
        ));
        map.insert(project.to_path_buf(), w.clone());
        Ok(w)
    }

    /// Run a tool as the user.
    pub fn tool(&self, project: &Path, name: &str, args: Value) -> Res<framehand_tools::Output> {
        let w = self.workspace(project)?;
        let mut w = w.lock().map_err(err)?;
        w.call(name, &args).map_err(err)
    }

    pub fn overview(&self, project: &Path) -> Res<Value> {
        let p = Project::open(project).map_err(err)?;
        let f = p.info().default_format;
        let memory = MemoryStore::new(project).current().map_err(err)?;
        Ok(json!({
            "name": p.info().name,
            "path": project,
            "format": format!("{}x{} {}fps", f.width, f.height, f.fps),
            "videos": p.videos().map_err(err)?,
            "memory": memory.summary(),
            "auto_approve": p.info().settings.get("memory_auto_approve").and_then(Value::as_bool).unwrap_or(false),
            "media": p.media().map(|m| m.len()).unwrap_or(0),
        }))
    }

    pub fn create_video(&self, project: &Path, name: &str, aspect: Option<&str>) -> Res<String> {
        let mut args = json!({"name": name});
        if let Some(a) = aspect.filter(|a| !a.is_empty()) {
            args["format"] = json!(a);
        }
        let out = self.tool(project, "video_create", args)?;
        out.text
            .split_whitespace()
            .find(|w| w.starts_with("vid_"))
            .map(String::from)
            .ok_or_else(|| format!("unexpected answer: {}", out.text))
    }

    pub fn video_state(&self, project: &Path, video: &str) -> Res<VideoState> {
        let p = Project::open(project).map_err(err)?;
        let tl = p.load_timeline(video).map_err(err)?;
        let summary = framehand_core::summary::summary(&tl);
        Ok(VideoState {
            id: tl.id.clone(),
            name: tl.name.clone(),
            rev: tl.rev,
            frames: tl.duration(),
            fps: tl.format.fps.as_f64(),
            width: tl.format.width,
            height: tl.format.height,
            summary,
        })
    }

    /// A preview frame as a PNG data URL (the chat screen's live preview).
    pub fn preview(&self, project: &Path, video: &str, frame: i64, width: u32) -> Res<String> {
        use base64::Engine;
        let out = self.tool(
            project,
            "render_frames",
            json!({"video": video, "times": [frame.max(0)], "width": width.clamp(64, 1280)}),
        )?;
        let img = out.images.first().ok_or("no frame rendered")?;
        Ok(format!(
            "data:{};base64,{}",
            img.mime,
            base64::engine::general_purpose::STANDARD.encode(&img.data)
        ))
    }

    pub fn chat_history(&self, project: &Path, video: &str) -> Res<Vec<Value>> {
        Project::open(project)
            .map_err(err)?
            .chat(video)
            .map_err(err)
    }

    pub fn checkpoints(&self, project: &Path, video: &str) -> Res<Vec<CheckpointInfo>> {
        let p = Project::open(project).map_err(err)?;
        Ok(p.checkpoints(video)
            .map_err(err)?
            .into_iter()
            .map(|c| CheckpointInfo {
                id: c.id,
                label: c.label,
                rev: c.rev,
                created_at: c.created_at,
            })
            .collect())
    }

    pub fn set_auto_approve(&self, project: &Path, on: bool) -> Res<()> {
        let mut p = Project::open(project).map_err(err)?;
        p.set_setting("memory_auto_approve", json!(on))
            .map_err(err)?;
        // Reopen the workspace so it sees the setting.
        self.workspaces.lock().expect("workspaces").remove(project);
        Ok(())
    }

    pub fn proposals(&self, project: &Path) -> Res<Value> {
        let w = self.workspace(project)?;
        let w = w.lock().map_err(err)?;
        let list = w.memory_proposals().map_err(err)?;
        Ok(serde_json::to_value(list).unwrap_or_default())
    }

    pub fn decide_proposal(&self, project: &Path, id: &str, accept: bool) -> Res<String> {
        let w = self.workspace(project)?;
        let w = w.lock().map_err(err)?;
        w.memory_decide(id, accept).map_err(err)
    }

    fn chat(
        &self,
        project: &Path,
        video: &str,
        cli: Cli,
        model: Option<String>,
    ) -> Res<Arc<Mutex<ChatSession>>> {
        let key = chat_key(project, video);
        let settings = self.settings();
        // No mode chosen (or off): agents get no Higgsfield and make videos
        // with Framehand's own tools.
        let remote = if settings.higgsfield_on() {
            vec![framehand_agents::higgsfield()]
        } else {
            vec![]
        };
        let ask = settings.higgsfield_mode == "ask";
        let mut chats = self.chats.lock().expect("chats");
        if let Some(c) = chats.get(&key) {
            let same = c
                .lock()
                .map(|c| {
                    let s = c.setup();
                    s.cli == cli
                        && s.model == model
                        && s.remote == remote
                        && s.approver.is_some() == ask
                })
                .unwrap_or(false);
            if same {
                return Ok(c.clone());
            }
            // Another CLI or model: end the old session first.
            if let Ok(mut old) = c.lock() {
                old.stop();
            }
        }
        let bin = detect::find(cli).ok_or_else(|| {
            format!(
                "{} is not installed or not on PATH. Install it and sign in to it in a terminal first.",
                cli.label()
            )
        })?;
        let approver = ask.then(|| {
            let approvals = self.approvals.clone();
            let (chat, video) = (key.clone(), video.to_string());
            Approver(Arc::new(move |a: &ApprovalAsk| {
                approvals.ask(&chat, &video, a)
            }))
        });
        let session = ChatSession::new(ChatSetup {
            project: project.into(),
            video: video.into(),
            cli,
            bin,
            model,
            mcp_command: self.mcp_command.clone(),
            mcp_prefix: vec!["mcp".into()],
            raw_log: Some(
                Project::open(project)
                    .map_err(err)?
                    .agent_dir(video)
                    .join("raw.jsonl"),
            ),
            remote,
            approver,
        });
        self.stops
            .lock()
            .expect("stops")
            .insert(key.clone(), session.stop_handle());
        let c = Arc::new(Mutex::new(session));
        chats.insert(key, c.clone());
        Ok(c)
    }

    /// Send a chat message; blocks until the agent's turn ends.
    #[allow(clippy::too_many_arguments)]
    pub fn send(
        &self,
        project: &Path,
        video: &str,
        cli: Cli,
        model: Option<String>,
        message: &str,
        deep_check: bool,
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> Res<()> {
        let model = model.filter(|m| !m.trim().is_empty());
        let chat = self.chat(project, video, cli, model)?;
        let mut chat = chat.lock().map_err(|_| "this chat is busy".to_string())?;
        chat.send(message, deep_check, on_event).map_err(err)
    }

    /// Undo, redo or restore a checkpoint, as the user.
    pub fn history(
        &self,
        project: &Path,
        video: &str,
        action: &str,
        id: Option<&str>,
    ) -> Res<String> {
        let (name, args) = match action {
            "undo" => ("undo", json!({"video": video})),
            "redo" => ("redo", json!({"video": video})),
            "restore" => (
                "checkpoint_restore",
                json!({"video": video, "id": id.ok_or("which checkpoint?")?}),
            ),
            other => return Err(format!("unknown action {other}")),
        };
        Ok(self.tool(project, name, args)?.text)
    }

    fn with_ws<T>(&self, project: &Path, f: impl FnOnce(&mut Workspace) -> Res<T>) -> Res<T> {
        let w = self.workspace(project)?;
        let mut w = w.lock().map_err(err)?;
        f(&mut w)
    }

    /// The whole timeline as stored (the editor draws from it).
    pub fn timeline(&self, project: &Path, video: &str) -> Res<Value> {
        let tl = Project::open(project)
            .map_err(err)?
            .load_timeline(video)
            .map_err(err)?;
        serde_json::to_value(tl).map_err(err)
    }

    /// Edit commands as one undo step, as the user.
    pub fn edit(
        &self,
        project: &Path,
        video: &str,
        commands: Value,
        expect: Option<Value>,
        label: Option<String>,
    ) -> Res<String> {
        let mut args = json!({"video": video, "commands": commands});
        if let Some(e) = expect {
            args["expect"] = e;
        }
        if let Some(l) = label {
            args["label"] = json!(l);
        }
        Ok(self.tool(project, "edit", args)?.text)
    }

    pub fn media(&self, project: &Path) -> Res<Value> {
        let p = Project::open(project).map_err(err)?;
        serde_json::to_value(p.media().map_err(err)?).map_err(err)
    }

    /// A picture of a media file at `secs`, `width` pixels wide, as a data URL
    /// (media bin thumbnails and the source monitor).
    pub fn media_frame(&self, project: &Path, media: &str, secs: f64, width: u32) -> Res<String> {
        use base64::Engine;
        let p = Project::open(project).map_err(err)?;
        let rec = p.media_record(media).map_err(err)?;
        let path = p.media_path(&rec);
        let (Some(w), Some(h)) = (rec.info.width, rec.info.height) else {
            return Err("this media has no picture".into());
        };
        let width = width.clamp(16, 1920);
        let height = ((width as u64 * h as u64 / w.max(1) as u64) as u32).max(2);
        let sc = framehand_media::Sidecar::locate().map_err(err)?;
        let img = if rec.kind == framehand_core::media::MediaKind::Video {
            let rate = rec.info.fps.unwrap_or(Rational::fps(30));
            let index = rate.secs_to_frames(secs.max(0.0));
            framehand_media::decode_frame(&sc, &path, index, rate, (width, height)).map_err(err)?
        } else {
            framehand_media::decode_image(&sc, &path, (width, height)).map_err(err)?
        };
        Ok(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(framehand_tools::png_bytes(&img))
        ))
    }

    /// Audio peaks of a media file for drawing waveforms.
    pub fn media_peaks(&self, project: &Path, media: &str, buckets: usize) -> Res<Vec<f32>> {
        let p = Project::open(project).map_err(err)?;
        let rec = p.media_record(media).map_err(err)?;
        if !rec.info.has_audio() {
            return Ok(vec![]);
        }
        let secs = rec.info.duration_secs.unwrap_or(0.0);
        let sc = framehand_media::Sidecar::locate().map_err(err)?;
        framehand_media::peaks(&sc, &p.media_path(&rec), buckets.clamp(1, 20_000), secs)
            .map_err(err)
    }

    /// One program-monitor frame as raw RGBA, after an 8-byte header with
    /// the width and height (little-endian u32 each).
    pub fn frame_raw(&self, project: &Path, video: &str, frame: i64, width: u32) -> Res<Vec<u8>> {
        let proxies = self.settings().playback_proxies;
        let img = self.with_ws(project, |w| {
            w.set_use_proxies(proxies);
            w.frame_cached(video, frame, width).map_err(err)
        })?;
        let mut out = Vec::with_capacity(8 + img.data.len());
        out.extend_from_slice(&img.width.to_le_bytes());
        out.extend_from_slice(&img.height.to_le_bytes());
        out.extend_from_slice(&img.data);
        Ok(out)
    }

    /// The video's sound as WAV bytes for playback.
    /// Turn a spoken chat message (base64 audio from the microphone, webm,
    /// ogg or wav) into text with whisper (M8 voice prompts).
    pub fn voice_to_text(&self, project: &Path, audio_b64: &str, ext: &str) -> Res<String> {
        use base64::Engine;
        if !["webm", "ogg", "wav", "m4a", "mp4"].contains(&ext) {
            return Err(format!("unsupported recording type {ext}"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(audio_b64)
            .map_err(err)?;
        if bytes.len() > 50 << 20 {
            return Err("the recording is too long".into());
        }
        let dir = Project::open(project)
            .map_err(err)?
            .root()
            .join("cache")
            .join("voice");
        std::fs::create_dir_all(&dir).map_err(err)?;
        let file = dir.join(format!(
            "prompt-{}-{}.{ext}",
            std::process::id(),
            framehand_core::project::now_secs()
        ));
        std::fs::write(&file, bytes).map_err(err)?;
        let text = self.with_ws(project, |w| w.transcribe_voice(&file).map_err(err));
        let _ = std::fs::remove_file(&file);
        let text = text?;
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err("I didn't hear any words.".into());
        }
        Ok(text)
    }

    pub fn preview_mix(&self, project: &Path, video: &str) -> Res<Vec<u8>> {
        let path = self.with_ws(project, |w| w.preview_mix(video).map_err(err))?;
        std::fs::read(path).map_err(err)
    }

    /// Histogram, waveform and vectorscope of a frame.
    pub fn scopes(&self, project: &Path, video: &str, frame: i64) -> Res<Value> {
        use base64::Engine;
        let img = self.with_ws(project, |w| w.frame_rgba(video, frame, 480).map_err(err))?;
        let png = |i: &framehand_media::RgbaImage| {
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(framehand_tools::png_bytes(i))
            )
        };
        let wave = framehand_render::scopes::waveform(&img, 256, 128);
        let vec = framehand_render::scopes::vectorscope(&img, 128);
        Ok(json!({
            "histogram": framehand_render::scopes::histogram(&img),
            "waveform": png(&wave),
            "vectorscope": png(&vec),
        }))
    }

    pub fn presets(&self) -> Value {
        serde_json::to_value(framehand_render::named_presets()).unwrap_or_default()
    }

    pub fn luts(&self, project: &Path) -> Res<Vec<String>> {
        self.with_ws(project, |w| Ok(w.luts()))
    }

    pub fn jobs(&self, project: &Path) -> Res<Value> {
        self.with_ws(project, |w| serde_json::to_value(w.jobs()).map_err(err))
    }

    pub fn cancel_job(&self, project: &Path, id: &str) -> Res<()> {
        self.with_ws(project, |w| {
            w.cancel_job(id);
            Ok(())
        })
    }

    pub fn stop(&self, project: &Path, video: &str) {
        self.approvals.deny_chat(&chat_key(project, video));
        if let Some(h) = self
            .stops
            .lock()
            .expect("stops")
            .get(&chat_key(project, video))
        {
            h.stop();
        }
    }
}
