//! One agent chat for one video (plan 7: project = series, chat = one video).
//! Starts the CLI on the first message, goes on with the CLI's own session
//! after Stop, a restart or a change of model (M9), logs everything to the video's
//! `chat.jsonl`, imports media the agent generated, and makes a checkpoint
//! before and after every turn (RULES 10).

use crate::{
    artifacts, prompt, start, AgentError, AgentEvent, AgentResult, Cli, Driver, SessionConfig,
};
use framehand_core::memory::{parse_version, MemoryStore};
use framehand_core::project::{now_secs, ImportMode, Project};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};

/// What a chat needs to start its CLI.
#[derive(Debug, Clone)]
pub struct ChatSetup {
    pub project: PathBuf,
    pub video: String,
    pub cli: Cli,
    /// Path of the CLI program.
    pub bin: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Program that serves Framehand's MCP tools (the app itself, or
    /// `framehand`), started by the CLI with `mcp --project <dir>`.
    pub mcp_command: PathBuf,
    /// Extra arguments before `--project` (usually just `mcp`).
    pub mcp_prefix: Vec<String>,
    pub raw_log: Option<PathBuf>,
    /// Remote MCP servers the user turned on (M7, Higgsfield).
    pub remote: Vec<crate::RemoteMcp>,
    /// Asks the user before a remote tool runs; None = pre-approved.
    pub approver: Option<crate::Approver>,
    /// The app's settings folder, where the user's folder permissions, the
    /// chat's switches and the cards waiting for an answer are (M10).
    pub config: Option<PathBuf>,
    /// The agent may use the internet.
    pub web: bool,
    /// Shows the agent's questions to the user.
    pub asker: Option<crate::Asker>,
}

/// The CLI session a video's chat goes on with, in `videos/<id>/session.json`.
/// Only the CLI's own id is kept; the conversation stays with the CLI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedSession {
    cli: Cli,
    id: String,
    /// Fingerprint of the memory the session was told about.
    #[serde(default)]
    told: String,
}

impl SavedSession {
    fn path(project: &Project, video: &str) -> AgentResult<PathBuf> {
        Ok(project.video_folder(video)?.join("session.json"))
    }

    fn load(project: &Project, video: &str) -> Option<Self> {
        let p = Self::path(project, video).ok()?;
        serde_json::from_slice(&std::fs::read(p).ok()?).ok()
    }

    /// Best effort: without it, the next start uses a summary.
    fn save(&self, project: &Project, video: &str) {
        if let Ok(p) = Self::path(project, video) {
            let _ = framehand_core::project::write_json_atomic(&p, self);
        }
    }
}

fn fingerprint(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// A file the user added to a message; it's in the project already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// Media id.
    pub media: String,
    pub name: String,
    pub kind: String,
}

pub struct ChatSession {
    setup: ChatSetup,
    driver: Option<Box<dyn Driver>>,
    killer: KillSlot,
    stopped: Arc<std::sync::atomic::AtomicBool>,
    turns: usize,
}

type KillSlot = Arc<Mutex<Option<Arc<Mutex<Child>>>>>;

/// Something that can stop a running turn from another thread.
#[derive(Clone)]
pub struct StopHandle {
    killer: KillSlot,
    stopped: Arc<std::sync::atomic::AtomicBool>,
}

impl StopHandle {
    pub fn stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(k) = self.killer.lock().ok().and_then(|k| k.clone()) {
            if let Ok(mut c) = k.lock() {
                let _ = c.kill();
            }
        }
    }
}

impl ChatSession {
    pub fn new(setup: ChatSetup) -> Self {
        Self {
            setup,
            driver: None,
            killer: Arc::new(Mutex::new(None)),
            stopped: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            turns: 0,
        }
    }

    pub fn setup(&self) -> &ChatSetup {
        &self.setup
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn is_running(&self) -> bool {
        self.driver.is_some()
    }

    /// A handle for the Stop button; it works for this session's later turns too.
    pub fn stop_handle(&self) -> StopHandle {
        StopHandle {
            killer: self.killer.clone(),
            stopped: self.stopped.clone(),
        }
    }

    /// What to start the CLI with, and the part of its instructions that can
    /// change during a chat.
    fn config(&self, resume: Option<String>) -> AgentResult<(SessionConfig, String)> {
        let s = &self.setup;
        let project = Project::open(&s.project)?;
        let tl = project.load_timeline(&s.video)?;
        let store = MemoryStore::new(project.root());
        let memory = match tl.memory_version.as_deref().and_then(parse_version) {
            Some(v) => store.at(v)?,
            None => store.current()?,
        };
        let system_prompt = prompt::system_prompt(&prompt::PromptContext {
            project_name: &project.info().name,
            timeline: &tl,
            memory: &memory,
            named: project.named_by(&s.video).is_some(),
            folder: project.is_folder_project(),
            web: s.web,
        });
        let mut generation = String::new();
        if !s.remote.is_empty() {
            let names: Vec<&str> = s.remote.iter().map(|r| r.name.as_str()).collect();
            generation = format!(
                "Generation: the user connected {} with their own subscription. \
                 Generate only what the video needs; the user may be asked to allow each call. \
                 When a clip, picture or sound is ready, bring it into the project with \
                 generation_import (its https address, the prompt, the model, and the ids of \
                 characters from memory that appear in it), then edit with it like any media.",
                names.join(", ")
            );
        }
        let changing = prompt::changing_part(&memory, &generation);
        let system_prompt = if generation.is_empty() {
            system_prompt
        } else {
            format!("{system_prompt}\n\n{generation}")
        };
        let mut mcp_args = s.mcp_prefix.clone();
        mcp_args.push("--project".into());
        mcp_args.push(absolute(&s.project).to_string_lossy().into_owned());
        mcp_args.push("--session".into());
        mcp_args.push(format!("{}-{}", s.cli.program(), s.video));
        if let Some(config) = &s.config {
            // Codex ends a tool call after a minute; Claude Code waits.
            let wait = if s.cli == Cli::Codex { 45 } else { 600 };
            for (k, v) in [
                ("--video", s.video.clone()),
                ("--config", absolute(config).to_string_lossy().into_owned()),
                ("--wait", wait.to_string()),
            ] {
                mcp_args.push(k.into());
                mcp_args.push(v);
            }
        }
        let cfg = SessionConfig {
            bin: s.bin.clone(),
            workdir: project.agent_dir(&s.video),
            mcp_command: s.mcp_command.clone(),
            mcp_args,
            model: s.model.clone(),
            effort: s.effort.clone(),
            resume,
            system_prompt,
            raw_log: s.raw_log.clone(),
            remote: s.remote.clone(),
            approver: s.approver.clone(),
            web: s.web,
            asker: s.asker.clone(),
        };
        Ok((cfg, changing))
    }

    /// Send one message and stream the turn's events. Returns when the turn ends.
    pub fn send(
        &mut self,
        message: &str,
        deep_check: bool,
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> AgentResult<()> {
        self.send_with(message, deep_check, false, &[], on_event)
    }

    /// The same, in Plan mode or not, with files the user added.
    pub fn send_with(
        &mut self,
        message: &str,
        deep_check: bool,
        plan: bool,
        files: &[Attachment],
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> AgentResult<()> {
        self.stopped
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let s = self.setup.clone();
        let project = Project::open(&s.project)?;
        let earlier = project.chat(&s.video)?;
        // The way back from this message: the video as it is now, with any
        // edits made by hand since the last turn.
        let before = project.checkpoint_now(
            &project.load_timeline(&s.video)?,
            &format!("before: {}", short(message)),
        )?;
        let mut entry = json!({"at": now_secs(), "role": "user", "text": message,
            "cli": s.cli, "model": s.model, "effort": s.effort,
            "deep_check": deep_check, "before": before.id});
        if plan {
            entry["plan"] = json!(true);
        }
        if !files.is_empty() {
            entry["files"] = json!(files);
        }
        project.append_chat(&s.video, &entry)?;
        let mut log = |e: &AgentEvent| {
            let _ = project.append_chat(
                &s.video,
                &json!({"at": now_secs(), "role": "agent", "cli": s.cli, "event": e}),
            );
            on_event(e);
        };
        let workdir = project.agent_dir(&s.video);
        let files_before = artifacts::snapshot(&workdir);
        let mut mentioned: Vec<PathBuf> = vec![];
        let news = notes_since(&earlier);
        let text = format!(
            "{}{}{}\n{}\n{message}",
            news.map(|n| format!("[Since your last turn: {n}]\n"))
                .unwrap_or_default(),
            framehand_tools::plan::note(&project, &s.video, plan),
            prompt::deep_check_note(deep_check),
            attached(files),
        );
        let talked = earlier.iter().any(|e| e["role"] == "user");
        let saved = SavedSession::load(&project, &s.video);
        let mut resume = saved
            .as_ref()
            .filter(|x| x.cli == s.cli)
            .map(|x| x.id.clone());
        let result = loop {
            let (cfg, changing) = self.config(resume.clone())?;
            let told = fingerprint(&changing);
            let mut intro = String::new();
            // A session keeps the instructions it started with.
            if (self.driver.is_some() || resume.is_some())
                && saved.as_ref().is_some_and(|x| x.told != told)
            {
                intro = format!(
                    "[The project's memory or settings changed since you started. They are now:\n{}]\n",
                    changing.trim()
                );
            }
            if self.driver.is_none() {
                if resume.is_none() && talked {
                    // A session that never saw this chat.
                    let who = s.cli.label();
                    log(&AgentEvent::Notice {
                        text: match &saved {
                            Some(x) if x.cli != s.cli => {
                                format!("{who} took over with a summary of this chat.")
                            }
                            _ => {
                                format!("{who} started a new session with a summary of this chat.")
                            }
                        },
                    });
                    intro = format!("{}\n", prompt::chat_summary(&earlier));
                }
                match start(s.cli, cfg) {
                    Ok(d) => {
                        *self.killer.lock().expect("kill slot") = Some(d.killer());
                        self.driver = Some(d);
                    }
                    Err(AgentError::SessionGone) if resume.take().is_some() => continue,
                    Err(e) => {
                        log(&AgentEvent::Error {
                            message: e.to_string(),
                        });
                        return Err(e);
                    }
                }
            }
            // Stop can be pressed while the CLI is still starting.
            if self.is_stopped() {
                break Err(AgentError::Stopped);
            }
            if let Some(x) = saved.as_ref().filter(|x| x.cli == s.cli && x.told != told) {
                let mut x = x.clone();
                x.told = told.clone();
                x.save(&project, &s.video);
            }
            let driver = self.driver.as_mut().expect("started");
            let sent = driver.send(&format!("{intro}{text}"), &mut |e| {
                match &e {
                    AgentEvent::Text { text } => mentioned.extend(artifacts::paths_in_text(text)),
                    AgentEvent::Started {
                        session_id: Some(id),
                        ..
                    } => {
                        SavedSession {
                            cli: s.cli,
                            id: id.clone(),
                            told: told.clone(),
                        }
                        .save(&project, &s.video);
                    }
                    _ => {}
                }
                log(&e);
            });
            match sent {
                Err(AgentError::SessionGone) if !self.is_stopped() && resume.is_some() => {
                    if let Some(mut d) = self.driver.take() {
                        d.stop();
                    }
                    resume = None;
                }
                r => break r,
            }
        };
        if let Err(e) = result {
            // The CLI is gone (stopped, crashed or timed out). The next
            // message starts it again and goes on with its session.
            if let Some(mut d) = self.driver.take() {
                d.stop();
            }
            *self.killer.lock().expect("kill slot") = None;
            let e = if self.is_stopped() {
                log(&AgentEvent::Stopped);
                AgentError::Stopped
            } else {
                log(&AgentEvent::Error {
                    message: e.to_string(),
                });
                e
            };
            self.checkpoint(&project, message, &mut log)?;
            return Err(e);
        }
        self.import_generated(&workdir, &files_before, &mentioned, message, &mut log)?;
        self.checkpoint(&project, message, &mut log)?;
        Ok(())
    }

    /// Media the agent made in its folder, or named, become project media
    /// with their prompt and model on record (RULES 2).
    fn import_generated(
        &self,
        workdir: &Path,
        before: &std::collections::BTreeSet<PathBuf>,
        mentioned: &[PathBuf],
        message: &str,
        log: &mut dyn FnMut(&AgentEvent),
    ) -> AgentResult<()> {
        let mut files = artifacts::new_files(workdir, before);
        for p in mentioned {
            let p = if p.is_absolute() {
                p.clone()
            } else {
                workdir.join(p)
            };
            // Only files inside the agent's folder, never anything it merely names.
            if p.starts_with(workdir) && p.is_file() && !files.contains(&p) {
                files.push(p);
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        let Ok(sc) = framehand_media::Sidecar::locate() else {
            return Ok(());
        };
        let mut project = Project::open(&self.setup.project)?;
        let model = format!(
            "{}:{}",
            self.setup.cli.program(),
            self.setup.model.as_deref().unwrap_or("default")
        );
        for f in files {
            let Ok(p) = framehand_media::probe(&sc, &f) else {
                continue;
            };
            let mut rec = project.import(&f, ImportMode::Copy, p.kind, p.info)?;
            rec.license = Some(format!("generated: {model}"));
            rec.tags = vec!["generated".into()];
            rec.generated = Some(framehand_core::media::Generated {
                prompt: message.into(),
                model: model.clone(),
                character_ids: vec![],
                source: None,
                job: None,
            });
            project.update_media(&rec)?;
            log(&AgentEvent::Generated {
                media: rec.id.clone(),
                path: f,
            });
        }
        Ok(())
    }

    fn checkpoint(
        &mut self,
        project: &Project,
        message: &str,
        log: &mut dyn FnMut(&AgentEvent),
    ) -> AgentResult<()> {
        self.turns += 1;
        let tl = project.load_timeline(&self.setup.video)?;
        let label = format!("after {} turn: {}", self.setup.cli.label(), short(message));
        let cp = project.checkpoint_now(&tl, &label)?;
        log(&AgentEvent::Checkpoint { id: cp.id, label });
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut d) = self.driver.take() {
            d.stop();
        }
        if let Ok(mut k) = self.killer.lock() {
            *k = None;
        }
    }
}

impl Drop for ChatSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn attached(files: &[Attachment]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let list: Vec<String> = files
        .iter()
        .map(|f| format!("{} \"{}\" ({})", f.media, f.name, f.kind))
        .collect();
    format!(
        "[The user added to this message, already in the project: {}]\n",
        list.join(", ")
    )
}

fn short(message: &str) -> String {
    let s: String = message.chars().take(48).collect();
    if message.chars().count() > 48 {
        format!("{s}...")
    } else {
        s
    }
}

/// What happened outside the chat since the agent's last turn, such as the
/// user restoring the video. It would otherwise trust what it remembers.
fn notes_since(chat: &[Value]) -> Option<String> {
    let mut notes: Vec<&str> = chat
        .iter()
        .rev()
        .take_while(|e| e["role"] != "user")
        .filter(|e| e["role"] == "note")
        .filter_map(|e| e["text"].as_str())
        .collect();
    notes.reverse();
    (!notes.is_empty()).then(|| {
        format!(
            "{} Read the timeline again before you change it.",
            notes.join(" ")
        )
    })
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}
