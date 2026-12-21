//! One agent chat for one video (plan 7: project = series, chat = one video).
//! Starts the CLI on the first message, logs everything to the video's
//! `chat.jsonl`, imports media the agent generated, and makes a checkpoint at
//! the end of every turn (RULES 10).

use crate::{
    artifacts, prompt, start, AgentError, AgentEvent, AgentResult, Cli, Driver, SessionConfig,
};
use framehand_core::memory::{parse_version, MemoryStore};
use framehand_core::project::{now_secs, ImportMode, Project};
use serde_json::json;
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

    fn config(&self) -> AgentResult<SessionConfig> {
        let s = &self.setup;
        let project = Project::open(&s.project)?;
        let tl = project.load_timeline(&s.video)?;
        let store = MemoryStore::new(&s.project);
        let memory = match tl.memory_version.as_deref().and_then(parse_version) {
            Some(v) => store.at(v)?,
            None => store.current()?,
        };
        let system_prompt = prompt::system_prompt(&prompt::PromptContext {
            project_name: &project.info().name,
            timeline: &tl,
            memory: &memory,
        });
        let mut system_prompt = system_prompt;
        if !s.remote.is_empty() {
            let names: Vec<&str> = s.remote.iter().map(|r| r.name.as_str()).collect();
            system_prompt.push_str(&format!(
                "\n\nGeneration: the user connected {} with their own subscription. \
                 Generate only what the video needs; the user may be asked to allow each call. \
                 When a clip, picture or sound is ready, bring it into the project with \
                 generation_import (its https address, the prompt, the model, and the ids of \
                 characters from memory that appear in it), then edit with it like any media.",
                names.join(", ")
            ));
        }
        let mut mcp_args = s.mcp_prefix.clone();
        mcp_args.push("--project".into());
        mcp_args.push(absolute(&s.project).to_string_lossy().into_owned());
        mcp_args.push("--session".into());
        mcp_args.push(format!("{}-{}", s.cli.program(), s.video));
        Ok(SessionConfig {
            bin: s.bin.clone(),
            workdir: project.agent_dir(&s.video),
            mcp_command: s.mcp_command.clone(),
            mcp_args,
            model: s.model.clone(),
            system_prompt,
            raw_log: s.raw_log.clone(),
            remote: s.remote.clone(),
            approver: s.approver.clone(),
        })
    }

    /// Send one message and stream the turn's events. Returns when the turn ends.
    pub fn send(
        &mut self,
        message: &str,
        deep_check: bool,
        on_event: &mut dyn FnMut(&AgentEvent),
    ) -> AgentResult<()> {
        self.stopped
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let s = self.setup.clone();
        let project = Project::open(&s.project)?;
        project.append_chat(
            &s.video,
            &json!({"at": now_secs(), "role": "user", "text": message,
                "cli": s.cli, "model": s.model, "deep_check": deep_check}),
        )?;
        let mut log = |e: &AgentEvent| {
            let _ = project.append_chat(
                &s.video,
                &json!({"at": now_secs(), "role": "agent", "cli": s.cli, "event": e}),
            );
            on_event(e);
        };
        if self.driver.is_none() {
            let cfg = self.config()?;
            match start(s.cli, cfg) {
                Ok(d) => {
                    *self.killer.lock().expect("kill slot") = Some(d.killer());
                    self.driver = Some(d);
                }
                Err(e) => {
                    log(&AgentEvent::Error {
                        message: e.to_string(),
                    });
                    return Err(e);
                }
            }
        }
        let workdir = project.agent_dir(&s.video);
        let before = artifacts::snapshot(&workdir);
        let text = format!("{}\n\n{message}", prompt::deep_check_note(deep_check));
        let mut mentioned: Vec<PathBuf> = vec![];
        let result = {
            let driver = self.driver.as_mut().expect("started");
            driver.send(&text, &mut |e| {
                if let AgentEvent::Text { text } = &e {
                    mentioned.extend(artifacts::paths_in_text(text));
                }
                log(&e);
            })
        };
        if let Err(e) = result {
            // The CLI is gone (stopped, crashed or timed out): start fresh next time.
            if let Some(mut d) = self.driver.take() {
                d.stop();
            }
            *self.killer.lock().expect("kill slot") = None;
            let e = if self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
                AgentError::Stopped
            } else {
                e
            };
            log(&AgentEvent::Error {
                message: e.to_string(),
            });
            self.checkpoint(&project, message, &mut log)?;
            return Err(e);
        }
        self.import_generated(&workdir, &before, &mentioned, message, &mut log)?;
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
        let short: String = message.chars().take(48).collect();
        let label = format!(
            "after {} turn: {short}{}",
            self.setup.cli.label(),
            if message.chars().count() > 48 {
                "..."
            } else {
                ""
            }
        );
        let cp = project.checkpoint(&tl, &label)?;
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

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}
