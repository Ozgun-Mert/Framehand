//! Spike (c): one Driver interface over the official `claude` and `codex` CLIs
//! (plan P3), a tiny Framehand MCP server (plan 6.1) and an artifact collector
//! (plan P4c).
//!
//! Framehand only spawns the unmodified binaries the user signed in to. It never
//! reads their credential files and never passes `--bare` to Claude Code (RULES 4-7).

pub mod artifacts;
pub mod claude;
pub mod codex;
pub mod mcp;

use serde_json::Value;
use std::path::PathBuf;

/// Everything a driver reports back, in one shape for both CLIs.
#[derive(Debug, Clone, PartialEq)]
pub enum DriverEvent {
    /// Session is up. `tools` is what the CLI says it can call.
    Started {
        session_id: Option<String>,
        model: Option<String>,
        tools: Vec<String>,
    },
    /// Assistant text (complete message or a delta).
    Text(String),
    /// The agent called a tool.
    ToolCall { name: String, input: Value },
    /// A tool call finished.
    ToolResult { name: Option<String>, ok: bool },
    /// The CLI asked to run something that needs approval.
    ApprovalRequested { what: String, approved: bool },
    /// A file the CLI said it wrote.
    FileMentioned(PathBuf),
    /// The turn ended.
    TurnDone { usage: Option<Value> },
    /// Something went wrong.
    Error(String),
}

/// How to start a session.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Path to the CLI binary (`claude` or `codex` on PATH by default).
    pub bin: PathBuf,
    /// Working directory for the CLI; generated files are collected from here.
    pub workdir: PathBuf,
    /// Command line that starts the Framehand MCP server.
    pub mcp_command: PathBuf,
    pub mcp_args: Vec<String>,
    /// Model to request, if any. Picked at runtime, never hard-coded (plan P5).
    pub model: Option<String>,
    /// Where to append every raw protocol line, for the spike report.
    pub raw_log: Option<PathBuf>,
}

/// The common interface from plan P3: start, send, stream events, approve, stop.
/// Approvals are decided by a policy callback so the UI can plug in later.
pub trait Driver {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(&DriverEvent)) -> anyhow::Result<()>;
    fn stop(&mut self) -> anyhow::Result<()>;
}

/// Framehand's MCP server name; tools show up to Claude Code as `mcp__framehand__<tool>`.
pub const MCP_SERVER_NAME: &str = "framehand";

/// Only Framehand's own tools are pre-approved.
pub fn is_framehand_tool(name: &str) -> bool {
    name.starts_with("mcp__framehand__")
        || name.starts_with("framehand.")
        || name.starts_with("framehand/")
}

pub(crate) fn log_line(path: &Option<PathBuf>, dir: &str, line: &str) {
    if let Some(p) = path {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let _ = writeln!(f, "{dir} {line}");
        }
    }
}

/// Which CLI to drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
}

/// What one spike turn found.
#[derive(Debug, Default)]
pub struct Report {
    pub events: Vec<DriverEvent>,
    pub tools_offered: Vec<String>,
    pub framehand_calls: usize,
    pub framehand_ok: usize,
    pub declined: usize,
    pub artifacts_on_disk: Vec<PathBuf>,
    pub artifacts_mentioned: Vec<PathBuf>,
    pub models: serde_json::Value,
    pub done: bool,
}

/// Start a session, send one prompt, collect events and generated files.
pub fn run_once(
    cli: Cli,
    cfg: SessionConfig,
    prompt: &str,
    mut print: impl FnMut(&DriverEvent),
) -> anyhow::Result<Report> {
    let before = artifacts::snapshot(&cfg.workdir);
    let workdir = cfg.workdir.clone();
    let mut report = Report::default();
    let mut driver: Box<dyn Driver> = match cli {
        Cli::Claude => Box::new(claude::ClaudeDriver::start(cfg)?),
        Cli::Codex => {
            let d = codex::CodexDriver::start(cfg)?;
            report.models = d.models.clone();
            Box::new(d)
        }
    };
    let mut events = Vec::new();
    driver.send(prompt, &mut |e| {
        print(e);
        events.push(e.clone());
    })?;
    driver.stop()?;
    for e in &events {
        match e {
            DriverEvent::Started { tools, .. } => report.tools_offered = tools.clone(),
            DriverEvent::ToolCall { name, .. } if is_framehand_tool(name) => {
                report.framehand_calls += 1
            }
            DriverEvent::ToolResult {
                name: Some(n),
                ok: true,
            } if is_framehand_tool(n) => report.framehand_ok += 1,
            DriverEvent::ApprovalRequested {
                approved: false, ..
            } => report.declined += 1,
            DriverEvent::FileMentioned(p) => report.artifacts_mentioned.push(p.clone()),
            DriverEvent::TurnDone { .. } => report.done = true,
            _ => {}
        }
    }
    report.artifacts_on_disk = artifacts::new_files(&workdir, &before);
    report.events = events;
    Ok(report)
}
