//! Agent drivers (plan P3, 6.2, M4): Framehand runs the official, unmodified
//! `claude` and `codex` CLIs that the user signed in to, gives them only
//! Framehand's MCP tools, and turns their output into one stream of events.
//!
//! Rules this crate keeps (RULES.md 4-8): never patch, wrap or proxy the
//! CLIs; never read or store their credentials; never pass `--bare` to Claude
//! Code; Codex goes through its App Server as `clientInfo.name = "framehand"`;
//! only Framehand's own MCP tools are pre-approved.

pub mod artifacts;
pub mod claude;
pub mod codex;
pub mod detect;
pub mod prompt;
pub mod session;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("could not start {0}: {1}")]
    Spawn(String, std::io::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} exited")]
    Exited(String),
    #[error("{0} did not answer in time")]
    Timeout(String),
    #[error("{0}")]
    Protocol(String),
    #[error(transparent)]
    Store(#[from] framehand_core::project::StoreError),
    #[error(transparent)]
    Tool(#[from] framehand_tools::ToolError),
    #[error("stopped")]
    Stopped,
}

pub type AgentResult<T> = Result<T, AgentError>;

/// Which CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cli {
    Claude,
    Codex,
}

impl Cli {
    pub fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Codex => "Codex",
        }
    }
}

/// Everything a driver reports, in one shape for both CLIs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentEvent {
    /// The session is up.
    Started {
        session_id: Option<String>,
        model: Option<String>,
        tools: Vec<String>,
    },
    /// Assistant text.
    Text {
        text: String,
    },
    /// The agent called a tool. `name` is the plain tool name for Framehand's
    /// tools (`clip_add`), otherwise what the CLI calls it.
    ToolCall {
        name: String,
        framehand: bool,
        input: Value,
    },
    /// A tool call finished.
    ToolResult {
        name: Option<String>,
        ok: bool,
        text: Option<String>,
    },
    /// The CLI asked to do something outside Framehand's tools; Framehand
    /// declines those (only its own tools are pre-approved).
    ApprovalRequested {
        what: String,
        approved: bool,
    },
    /// A media file the agent made (plan P4c), imported into the project.
    Generated {
        media: String,
        path: PathBuf,
    },
    /// A checkpoint was made at the end of the turn.
    Checkpoint {
        id: String,
        label: String,
    },
    /// The turn ended. `usage` is what the CLI reports (tokens, cost).
    TurnDone {
        usage: Option<Value>,
    },
    Error {
        message: String,
    },
}

/// How to start a CLI session.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Path of the CLI program.
    pub bin: PathBuf,
    /// Working folder (Framehand's agent folder for the video).
    pub workdir: PathBuf,
    /// Command and arguments that start Framehand's MCP server for this project.
    pub mcp_command: PathBuf,
    pub mcp_args: Vec<String>,
    /// Model to ask for; None keeps the CLI's own default.
    pub model: Option<String>,
    /// Framehand's instructions for this chat (plan 6.2).
    pub system_prompt: String,
    /// Append every raw protocol line here (debugging real CLIs).
    pub raw_log: Option<PathBuf>,
}

/// One running CLI: send a prompt, stream events until the turn ends.
pub trait Driver: Send {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(AgentEvent)) -> AgentResult<()>;
    fn stop(&mut self);
    /// A handle that stops the CLI from another thread (the Stop button).
    fn killer(&self) -> std::sync::Arc<std::sync::Mutex<std::process::Child>>;
}

/// Framehand's MCP server name: tools appear as `mcp__framehand__<tool>` in
/// Claude Code and as server `framehand` in Codex.
pub const MCP_SERVER_NAME: &str = "framehand";

/// The plain Framehand tool name, if `name` is one of Framehand's tools.
pub fn framehand_tool(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__framehand__")
        .or_else(|| name.strip_prefix("framehand."))
        .or_else(|| name.strip_prefix("framehand/"))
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

/// Start the right driver.
pub fn start(cli: Cli, cfg: SessionConfig) -> AgentResult<Box<dyn Driver>> {
    Ok(match cli {
        Cli::Claude => Box::new(claude::ClaudeDriver::start(cfg)?),
        Cli::Codex => Box::new(codex::CodexDriver::start(cfg)?),
    })
}

/// A command that won't open a console window on Windows.
pub(crate) fn command(bin: &std::path::Path) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Lines from a child's stdout, read on a thread.
pub(crate) fn line_reader(
    out: impl std::io::Read + Send + 'static,
) -> std::sync::mpsc::Receiver<String> {
    use std::io::BufRead;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}
