//! What the app's screens ask for (plan section 7, M4), kept apart from Tauri
//! so it can be tested headless. Every timeline change goes through the same
//! tool layer agents use (RULES 9); changes made here are the user's.

use crate::sidebar::{self, Choice, Remembered, SidebarProject, SidebarVideo, VideoRef};
use framehand_agents::detect::{self, CliInfo};
use framehand_agents::models::{self, ModelInfo};
use framehand_agents::session::{Attachment, ChatSession, ChatSetup, StopHandle};
use framehand_agents::{AgentEvent, ApprovalAsk, Approver, Asker, Cli};
use framehand_core::memory::MemoryStore;
use framehand_core::project::Project;
use framehand_core::{Author, Format, Rational};
use framehand_tools::access::{project_key, Access};
use framehand_tools::asks::{Ask, Asks, Reply};
use framehand_tools::plan::{self, VideoPlan};
use framehand_tools::switches::{SwitchStore, Switches};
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

/// One CLI's part of the model menu.
#[derive(Debug, Clone, Serialize)]
pub struct CliModels {
    pub cli: Cli,
    pub label: String,
    pub installed: bool,
    /// Empty while the CLI hasn't answered yet, or can't.
    pub models: Vec<ModelInfo>,
}

/// A folder the user picked, before anything is made in it.
#[derive(Debug, Clone, Serialize)]
pub struct FolderPick {
    pub path: PathBuf,
    pub name: String,
    pub is_project: bool,
}

/// A message to the agent.
#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub cli: Cli,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    pub text: String,
    #[serde(default)]
    pub deep_check: bool,
    #[serde(default)]
    pub files: Vec<Attachment>,
}

pub struct Backend {
    config_dir: PathBuf,
    settings_file: PathBuf,
    pub settings: Mutex<Settings>,
    /// The program agents start for Framehand's MCP tools: this app itself.
    mcp_command: PathBuf,
    workspaces: Mutex<HashMap<PathBuf, Arc<Mutex<Workspace>>>>,
    chats: Mutex<HashMap<String, Arc<Mutex<ChatSession>>>>,
    stops: Mutex<HashMap<String, StopHandle>>,
    /// Remote tool calls waiting for the user's OK (M7).
    pub approvals: Arc<Approvals>,
    /// The sidebar and the last picks (M9), in `sidebar.json`.
    remembered: Mutex<Remembered>,
    /// Videos the user plays for an agent, by their card (M10).
    pub watches: crate::watch::Watches,
    /// Videos whose agent is working, by key.
    running: Mutex<HashMap<String, VideoRef>>,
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
        let project = chat.strip_suffix(&format!("|{video}")).unwrap_or(chat);
        let notify = self.notify.lock().expect("notify").clone();
        match notify {
            Some(n) => n(
                json!({"id": id, "project": project, "video": video, "server": a.server,
                "tool": a.tool, "input": a.input}),
            ),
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

use sidebar::key as chat_key;

/// Width and height for a shape's name.
fn shape(aspect: &str) -> (u32, u32) {
    match aspect {
        "vertical" => (1080, 1920),
        "square" => (1080, 1080),
        _ => (1920, 1080),
    }
}

fn shape_name(f: &Format) -> &'static str {
    match f.width.cmp(&f.height) {
        std::cmp::Ordering::Greater => "landscape",
        std::cmp::Ordering::Equal => "square",
        std::cmp::Ordering::Less => "vertical",
    }
}

fn folder_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// A video's first name: the start of the message that made it.
pub fn name_from(message: &str) -> String {
    let line = message
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("New video");
    let mut out = String::new();
    for w in line.split_whitespace() {
        if !out.is_empty() && out.chars().count() + w.chars().count() > 40 {
            out.push('…');
            return out;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    // One very long word.
    out.chars().take(60).collect()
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
        // Nothing waits for an answer yet.
        Asks::new(config_dir).clear_all();
        let _ = std::fs::remove_dir_all(config_dir.join("watch"));
        Self {
            remembered: Mutex::new(Remembered::load(&config_dir.join("sidebar.json"))),
            watches: Default::default(),
            running: Mutex::new(HashMap::new()),
            config_dir: config_dir.to_path_buf(),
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

    fn models_file(&self, cli: Cli) -> PathBuf {
        self.config_dir
            .join(format!("models-{}.json", cli.program()))
    }

    /// The model menu as it was last time, so it opens at once.
    /// [`Backend::refresh_models`] asks the CLIs again.
    pub fn models(&self) -> Vec<CliModels> {
        [Cli::Claude, Cli::Codex]
            .into_iter()
            .map(|cli| CliModels {
                cli,
                label: cli.label().into(),
                installed: detect::find(cli).is_some(),
                models: std::fs::read(self.models_file(cli))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Ask the installed CLIs for their models and keep the answers. A CLI
    /// that can't answer keeps its last list.
    pub fn refresh_models(&self) -> Vec<CliModels> {
        std::thread::scope(|s| {
            for cli in [Cli::Claude, Cli::Codex] {
                let Some(bin) = detect::find(cli) else {
                    continue;
                };
                let file = self.models_file(cli);
                let dir = self.config_dir.join("models").join(cli.program());
                s.spawn(move || {
                    if let Ok(list) = models::list(cli, &bin, &dir) {
                        if !list.is_empty() {
                            let _ = framehand_core::project::write_json_atomic(&file, &list);
                        }
                    }
                });
            }
        });
        self.models()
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
        let (w, h) = shape(aspect);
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
        let memory = MemoryStore::new(p.root()).current().map_err(err)?;
        Ok(json!({
            "name": p.info().name,
            "path": p.folder(),
            "format": format!("{}x{} {}fps", f.width, f.height, f.fps),
            "videos": p.videos().map_err(err)?,
            "memory": memory.summary(),
            "auto_approve": p.info().settings.get("memory_auto_approve").and_then(Value::as_bool).unwrap_or(false),
            "media": p.all_media().map(|m| m.0.len()).unwrap_or(0),
        }))
    }

    pub fn create_video(
        &self,
        project: &Path,
        name: &str,
        aspect: Option<&str>,
        fps: Option<u32>,
    ) -> Res<String> {
        let mut args = json!({"name": name});
        if let Some(f) = fps {
            args["fps"] = json!(f);
        }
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
        effort: Option<String>,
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
        let web = self.switches(project, video).web;
        let mut chats = self.chats.lock().expect("chats");
        if let Some(c) = chats.get(&key) {
            // Never wait here: other videos need the list of chats.
            let mut old = c.try_lock().map_err(|_| "this chat is busy".to_string())?;
            let s = old.setup();
            if s.cli == cli
                && s.model == model
                && s.effort == effort
                && s.remote == remote
                && s.web == web
                && s.approver.is_some() == ask
            {
                return Ok(c.clone());
            }
            // Another CLI, model or effort: end the old process first. The
            // new one goes on with its session.
            old.stop();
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
        let asks = Asks::new(&self.config_dir);
        let (folder, vid) = (project.to_path_buf(), video.to_string());
        // The agent's own questions wait for as long as it takes; Stop takes
        // them back.
        let asker = Asker(Arc::new(move |questions: &Value| {
            let data = json!({"questions": questions});
            let a = asks
                .open(&folder, &vid, "questions", &questions.to_string(), data)
                .ok()?;
            match asks.wait(&a.id, None) {
                Reply::Answer(v) => Some(v["answers"].clone()),
                _ => None,
            }
        }));
        let session = ChatSession::new(ChatSetup {
            project: project.into(),
            video: video.into(),
            cli,
            bin,
            model,
            effort,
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
            config: Some(self.config_dir.clone()),
            web,
            asker: Some(asker),
        });
        self.stops
            .lock()
            .expect("stops")
            .insert(key.clone(), session.stop_handle());
        let c = Arc::new(Mutex::new(session));
        chats.insert(key, c.clone());
        Ok(c)
    }

    /// Send a chat message; blocks until the agent's turn ends. Several videos
    /// can work at the same time.
    pub fn send(
        &self,
        project: &Path,
        video: &str,
        m: &Message,
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> Res<()> {
        let clean = |s: &Option<String>| s.clone().filter(|m| !m.trim().is_empty());
        let (model, effort) = (clean(&m.model), clean(&m.effort));
        let choice = Choice {
            cli: m.cli,
            model: model.clone(),
            effort: effort.clone(),
        };
        let key = chat_key(project, video);
        let me = VideoRef {
            project: project.into(),
            video: video.into(),
        };
        let chat = self.chat(project, video, m.cli, model, effort)?;
        let mut chat = chat
            .try_lock()
            .map_err(|_| "this chat is busy".to_string())?;
        self.remember(|r| {
            r.choices.insert(key.clone(), choice.clone());
            r.last = Some(choice);
            sidebar::set(&mut r.unseen, me.clone(), false);
        });
        self.running
            .lock()
            .expect("running")
            .insert(key.clone(), me.clone());
        let result = chat
            .send_with(
                &m.text,
                m.deep_check,
                self.switches(project, video).plan,
                &m.files,
                on_event,
            )
            .map_err(err);
        self.running.lock().expect("running").remove(&key);
        // Whatever still waited for an answer belonged to this turn.
        Asks::new(&self.config_dir).clear(project, video);
        self.remember(|r| sidebar::set(&mut r.unseen, me, true));
        result
    }

    /// Videos whose agent is working now.
    pub fn running(&self) -> Vec<VideoRef> {
        self.running
            .lock()
            .expect("running")
            .values()
            .cloned()
            .collect()
    }

    /// The model picked for a video, or the last one used anywhere.
    pub fn choice(&self, project: &Path, video: &str) -> Option<Choice> {
        let r = self.remembered.lock().expect("remembered");
        r.choices
            .get(&chat_key(project, video))
            .cloned()
            .or_else(|| r.last.clone())
    }

    /// Keep a pick in the model menu for a video, or for new videos.
    pub fn set_choice(&self, project: Option<&Path>, video: Option<&str>, choice: Choice) {
        self.remember(|r| {
            if let (Some(p), Some(v)) = (project, video) {
                r.choices.insert(chat_key(p, v), choice.clone());
            }
            r.last = Some(choice);
        });
    }

    // ---- the sidebar (plan M9 3.2) ----

    fn remember(&self, f: impl FnOnce(&mut Remembered)) {
        let mut r = self.remembered.lock().expect("remembered");
        f(&mut r);
        let _ =
            framehand_core::project::write_json_atomic(&self.config_dir.join("sidebar.json"), &*r);
    }

    /// Projects and their videos: folders the user added, then the ones in
    /// the projects folder. Pinned projects first.
    pub fn sidebar(&self) -> Res<Vec<SidebarProject>> {
        let r = self.remembered.lock().expect("remembered").clone();
        let mut paths: Vec<PathBuf> = r.folders.clone();
        for p in self.projects()? {
            if !paths.contains(&p.path) && !r.hidden.contains(&p.path) {
                paths.push(p.path);
            }
        }
        paths.sort_by_key(|p| !r.pinned_projects.contains(p));
        Ok(paths
            .into_iter()
            .map(|path| {
                let mut out = SidebarProject {
                    name: folder_name(&path),
                    pinned: r.pinned_projects.contains(&path),
                    open: !r.closed.contains(&path),
                    missing: true,
                    aspect: "landscape".into(),
                    fps: 30,
                    videos: vec![],
                    path,
                };
                let Ok(p) = Project::open(&out.path) else {
                    return out;
                };
                out.missing = false;
                out.name = p.info().name.clone();
                let mark = |list: &[VideoRef], id: &str| {
                    list.iter().any(|v| v.project == out.path && v.video == id)
                };
                out.videos = p
                    .videos()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| SidebarVideo {
                        touched: p.video_touched(&v.id),
                        pinned: mark(&r.pinned_videos, &v.id),
                        unseen: mark(&r.unseen, &v.id),
                        id: v.id,
                        name: v.name,
                    })
                    .collect();
                out.videos
                    .sort_by(|a, b| b.touched.cmp(&a.touched).then(a.id.cmp(&b.id)));
                let last = p.info().settings.get("last_format").cloned();
                let format = last
                    .and_then(|v| serde_json::from_value::<Format>(v).ok())
                    .unwrap_or(p.info().default_format);
                out.aspect = shape_name(&format).into();
                out.fps = format.fps.as_f64().round() as u32;
                out
            })
            .collect())
    }

    /// Look at a folder the user picked. Nothing is made in it yet.
    pub fn pick_folder(&self, folder: &Path) -> Res<FolderPick> {
        let is_project = Project::is_project(folder);
        if !is_project {
            framehand_core::folder::check_folder(folder).map_err(err)?;
        }
        Ok(FolderPick {
            path: folder.into(),
            name: if is_project {
                Project::open(folder).map_err(err)?.info().name.clone()
            } else {
                folder_name(folder)
            },
            is_project,
        })
    }

    /// Put a folder in the sidebar, making it a project if it isn't one yet.
    pub fn add_folder(&self, folder: &Path, aspect: &str, fps: u32) -> Res<PathBuf> {
        if !Project::is_project(folder) {
            let (w, h) = shape(aspect);
            let format = Format::new(w, h, Rational::fps(fps.clamp(1, 240)));
            Project::create_in_folder(folder, &folder_name(folder), format).map_err(err)?;
        }
        let in_projects_dir = folder.parent() == Some(self.settings().projects_dir.as_path());
        self.remember(|r| {
            r.hidden.retain(|p| p != folder);
            if !in_projects_dir && !r.folders.iter().any(|p| p == folder) {
                r.folders.insert(0, folder.into());
            }
        });
        Ok(folder.into())
    }

    /// The first message of a new video makes it (and the project, if the
    /// folder isn't one yet).
    pub fn new_video(&self, folder: &Path, message: &str, aspect: &str, fps: u32) -> Res<VideoRef> {
        let project = self.add_folder(folder, aspect, fps)?;
        let video = self.create_video(&project, &name_from(message), Some(aspect), Some(fps))?;
        let (w, h) = shape(aspect);
        let format = Format::new(w, h, Rational::fps(fps.clamp(1, 240)));
        let mut p = Project::open(&project).map_err(err)?;
        p.set_setting("last_format", json!(format)).map_err(err)?;
        self.workspaces.lock().expect("workspaces").remove(&project);
        Ok(VideoRef { project, video })
    }

    pub fn rename_video(&self, project: &Path, video: &str, name: &str) -> Res<()> {
        self.tool(
            project,
            "video_rename",
            json!({"video": video, "name": name}),
        )
        .map(|_| ())
    }

    /// Move a video to the Recycle Bin. A working agent is stopped first.
    pub fn delete_video(&self, project: &Path, video: &str) -> Res<()> {
        let key = chat_key(project, video);
        self.stop(project, video);
        let chat = self.chats.lock().expect("chats").remove(&key);
        if let Some(c) = chat {
            // Waits for the stopped turn to end, so nothing writes any more.
            if let Ok(mut c) = c.lock() {
                c.stop();
            }
        }
        self.stops.lock().expect("stops").remove(&key);
        self.workspaces.lock().expect("workspaces").remove(project);
        let dir = Project::open(project)
            .map_err(err)?
            .video_folder(video)
            .map_err(err)?;
        // Windows can hold the folder for a moment after the agent ended.
        let mut last = None;
        for _ in 0..10 {
            match trash::delete(&dir) {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if let Some(e) = last {
            return Err(format!("couldn't move the video to the Recycle Bin: {e}"));
        }
        self.remember(|r| r.forget_video(project, video));
        let _ = SwitchStore::new(&self.config_dir).set(project, video, None);
        Ok(())
    }

    pub fn rename_project(&self, project: &Path, name: &str) -> Res<()> {
        if name.trim().is_empty() {
            return Err("give the project a name".into());
        }
        let mut p = Project::open(project).map_err(err)?;
        p.set_name(name.trim()).map_err(err)?;
        self.workspaces.lock().expect("workspaces").remove(project);
        Ok(())
    }

    /// Take a project out of the sidebar. No file is touched.
    pub fn remove_project(&self, project: &Path) {
        self.remember(|r| {
            r.folders.retain(|p| p != project);
            r.pinned_projects.retain(|p| p != project);
            r.pinned_videos.retain(|v| v.project != project);
            r.unseen.retain(|v| v.project != project);
            sidebar::set(&mut r.hidden, project.to_path_buf(), true);
        });
    }

    pub fn pin_project(&self, project: &Path, on: bool) {
        self.remember(|r| sidebar::set(&mut r.pinned_projects, project.to_path_buf(), on));
    }

    pub fn pin_video(&self, v: VideoRef, on: bool) {
        self.remember(|r| sidebar::set(&mut r.pinned_videos, v, on));
    }

    pub fn open_project(&self, project: &Path, open: bool) {
        self.remember(|r| sidebar::set(&mut r.closed, project.to_path_buf(), !open));
    }

    /// The user looked at a video whose agent finished.
    pub fn seen(&self, v: VideoRef) {
        if self
            .remembered
            .lock()
            .expect("remembered")
            .unseen
            .contains(&v)
        {
            self.remember(|r| sidebar::set(&mut r.unseen, v, false));
        }
    }

    /// The folder to show for a video or, without one, for a project.
    pub fn folder_of(&self, project: &Path, video: Option<&str>) -> Res<PathBuf> {
        let p = Project::open(project).map_err(err)?;
        match video {
            Some(v) => p.video_folder(v).map_err(err),
            None => Ok(p.folder().to_path_buf()),
        }
    }

    // ---- what the agent may do (M10) ----

    /// Plan or Make and the internet, as the user has them for this video.
    pub fn switches(&self, project: &Path, video: &str) -> Switches {
        SwitchStore::new(&self.config_dir).get(project, video)
    }

    pub fn set_switches(&self, project: &Path, video: &str, s: Switches) -> Res<()> {
        SwitchStore::new(&self.config_dir).set(project, video, Some(s))
    }

    /// The video's storyboards, oldest first.
    pub fn plans(&self, project: &Path, video: &str) -> Res<Vec<VideoPlan>> {
        Ok(plan::plans(&Project::open(project).map_err(err)?, video))
    }

    /// "Make the video": the plan is approved and the chat goes to Make.
    pub fn accept_plan(&self, project: &Path, video: &str, version: u32) -> Res<Switches> {
        plan::accept(&Project::open(project).map_err(err)?, video, version).map_err(err)?;
        let s = Switches {
            plan: false,
            ..self.switches(project, video)
        };
        self.set_switches(project, video, s)?;
        Ok(s)
    }

    /// Cards waiting in the chats of videos whose agent is working.
    pub fn asks(&self) -> Vec<Ask> {
        let running = self.running();
        let all = Asks::new(&self.config_dir).list();
        let ids: Vec<String> = all.iter().map(|a| a.id.clone()).collect();
        self.watches.keep_only(&ids);
        all.into_iter()
            .filter_map(|mut a| {
                let key = project_key(&a.project);
                let v = running
                    .iter()
                    .find(|v| v.video == a.video && project_key(&v.project) == key)?;
                a.project = v.project.clone();
                if let Some(w) = self.watches.status(&a.id) {
                    a.data["watching"] = w;
                }
                Some(a)
            })
            .collect()
    }

    /// The user's answer to a card. A folder's permission is written down
    /// here, by the app, before the agent hears about it.
    pub fn answer_ask(&self, id: &str, answer: &Value) -> Res<()> {
        let asks = Asks::new(&self.config_dir);
        let a = asks.get(id).ok_or("that question isn't waiting any more")?;
        if a.kind == "folder" && answer["allow"] == true {
            let folder = a.data["folder"].as_str().ok_or("no folder in the card")?;
            self.allow_folder(&a.project, Path::new(folder))?;
        }
        if a.kind == "watch" {
            // A yes comes from the window, once there's something to see.
            if answer["allow"] == true {
                return Err("open the player first".into());
            }
            self.watches.end(id, false);
        }
        asks.answer(id, answer)?;
        // What the user picked is part of the conversation.
        let picked = answer["answers"].as_object().filter(|m| !m.is_empty());
        if let (true, Some(picked)) = (a.kind == "questions", picked) {
            Project::open(&a.project)
                .map_err(err)?
                .append_chat(
                    &a.video,
                    &json!({"at": framehand_core::project::now_secs(), "role": "answer",
                        "answers": picked}),
                )
                .map_err(err)?;
        }
        Ok(())
    }

    /// The link of a card that waits for the user to play it.
    pub fn watch_link(&self, id: &str) -> Res<String> {
        Asks::new(&self.config_dir)
            .get(id)
            .filter(|a| a.kind == "watch")
            .and_then(|a| a.data["link"].as_str().map(String::from))
            .filter(|l| l.starts_with("https://"))
            .ok_or_else(|| "that question isn't waiting any more".into())
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Folders the agent may read besides the project's own.
    pub fn allowed_folders(&self, project: &Path) -> Vec<PathBuf> {
        Access::new(&self.config_dir).folders(project)
    }

    pub fn allow_folder(&self, project: &Path, folder: &Path) -> Res<()> {
        Access::new(&self.config_dir).allow(project, folder)
    }

    pub fn disallow_folder(&self, project: &Path, folder: &Path) -> Res<()> {
        Access::new(&self.config_dir).remove(project, folder)
    }

    // ---- files added to a message ----

    /// Bring files into the project. One that's in its folder already is used
    /// where it is; others are copied in.
    pub fn attach(&self, project: &Path, files: &[PathBuf]) -> Res<Vec<Attachment>> {
        let mut out = vec![];
        for f in files {
            let t = self
                .tool(project, "media_import", json!({"path": f}))
                .map_err(|e| format!("{}: {e}", folder_name(f)))?;
            // A pasted file waited in the app's own folder for this.
            if f.starts_with(self.config_dir.join("pasted")) {
                if let Some(d) = f.parent() {
                    let _ = std::fs::remove_dir_all(d);
                }
            }
            let id = t
                .text
                .split_whitespace()
                .find(|w| w.starts_with("med_"))
                .ok_or_else(|| format!("unexpected answer: {}", t.text))?;
            let rec = Project::open(project)
                .map_err(err)?
                .media_record(id)
                .map_err(err)?;
            out.push(Attachment {
                media: rec.id,
                name: rec.name,
                kind: format!("{:?}", rec.kind).to_lowercase(),
            });
        }
        Ok(out)
    }

    /// Save a pasted file, which has no path, so it can be attached. It waits
    /// in the app's own folder until then.
    pub fn keep_pasted(&self, name: &str, data_b64: &str) -> Res<PathBuf> {
        use base64::Engine;
        let name = Path::new(name)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| framehand_core::media::kind_from_extension(Path::new(n)).is_some())
            .ok_or("only video, sound and picture files can be added")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_b64)
            .map_err(err)?;
        let dir = self.config_dir.join("pasted").join(format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).map_err(err)?;
        let file = dir.join(name);
        std::fs::write(&file, bytes).map_err(err)?;
        Ok(file)
    }

    // ---- sound that needs a license (RULES 16) ----

    pub fn license_asks(&self, project: &Path) -> Res<Vec<framehand_tools::LicenseAsk>> {
        self.with_ws(project, |w| Ok(w.license_asks()))
    }

    pub fn license_answer(&self, project: &Path, media: &str, license: Option<&str>) -> Res<()> {
        self.with_ws(project, |w| w.license_answer(media, license).map_err(err))
    }

    /// Put the video back to how it was before one of the user's messages.
    /// The chat stays, with a quiet line that the agent hears about too.
    pub fn restore_before(
        &self,
        project: &Path,
        video: &str,
        checkpoint: &str,
        message: &str,
    ) -> Res<()> {
        self.history(project, video, "restore", Some(checkpoint))?;
        let short = name_from(message);
        Project::open(project)
            .map_err(err)?
            .append_chat(
                video,
                &json!({"at": framehand_core::project::now_secs(), "role": "note",
                    "text": format!("The user restored the video to before their message \"{short}\"."),
                    "restored": short}),
            )
            .map_err(err)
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

    /// The library and the files found in the project's folder. `more` says
    /// the folder has more than Framehand lists.
    pub fn media(&self, project: &Path) -> Res<Value> {
        let p = Project::open(project).map_err(err)?;
        let (files, more) = p.all_media().map_err(err)?;
        Ok(json!({"files": files, "more": more}))
    }

    /// One media file with its details, read now if nobody did before.
    pub fn media_details(&self, project: &Path, media: &str) -> Res<Value> {
        let rec = self.with_ws(project, |w| w.media(media).map_err(err))?;
        serde_json::to_value(rec).map_err(err)
    }

    /// A picture of a media file at `secs`, `width` pixels wide, as a data URL
    /// (media bin thumbnails and the source monitor).
    pub fn media_frame(&self, project: &Path, media: &str, secs: f64, width: u32) -> Res<String> {
        use base64::Engine;
        let rec = self.with_ws(project, |w| w.media(media).map_err(err))?;
        let p = Project::open(project).map_err(err)?;
        let path = p.media_path(&rec);
        if rec.info.width.is_none() {
            return Err("this media has no picture".into());
        }
        let sc = framehand_media::Sidecar::locate().map_err(err)?;
        // The last frame starts a little before the end.
        let last = (rec.info.duration_secs.unwrap_or(0.0) - 0.1).max(0.0);
        let jpg =
            framehand_media::picture(&sc, &path, secs.clamp(0.0, last), width.clamp(16, 1920))
                .map_err(err)?;
        Ok(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(jpg)
        ))
    }

    /// Audio peaks of a media file for drawing waveforms.
    pub fn media_peaks(&self, project: &Path, media: &str, buckets: usize) -> Res<Vec<f32>> {
        let rec = self.with_ws(project, |w| w.media(media).map_err(err))?;
        let p = Project::open(project).map_err(err)?;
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

    /// Turn a spoken chat message (base64 audio from the microphone, webm,
    /// ogg or wav) into text with whisper (M8 voice prompts).
    pub fn voice_to_text(&self, audio_b64: &str, ext: &str) -> Res<String> {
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
        let dir = self.config_dir.join("voice");
        std::fs::create_dir_all(&dir).map_err(err)?;
        let file = dir.join(format!(
            "prompt-{}-{}.{ext}",
            std::process::id(),
            framehand_core::project::now_secs()
        ));
        std::fs::write(&file, bytes).map_err(err)?;
        let text = framehand_tools::transcribe_voice(&file).map_err(err);
        let _ = std::fs::remove_file(&file);
        let text = text?.trim().to_string();
        if text.is_empty() {
            return Err("I didn't hear any words.".into());
        }
        Ok(text)
    }

    /// The video's sound as WAV bytes for playback.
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
        Asks::new(&self.config_dir).clear(project, video);
    }
}
