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
pub mod models;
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
    /// The CLI doesn't have the session Framehand asked it to go on with.
    #[error("that session is gone")]
    SessionGone,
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
    /// The CLI asked to do something outside Framehand's tools. Framehand
    /// declines those, except tools of a remote server the user turned on,
    /// which ask the user (or run, if the user pre-approved them).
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
    /// Something worth a quiet line in the chat, in plain words (M9).
    Notice {
        text: String,
    },
    /// The user pressed Stop.
    Stopped,
    /// The turn ended. `usage` is what the CLI reports (tokens, cost).
    TurnDone {
        usage: Option<Value>,
    },
    Error {
        message: String,
    },
}

/// A remote MCP server that the user connected and signed in to in the CLI
/// itself (M7: Higgsfield with the user's own subscription). Framehand only
/// names the server; the CLI keeps the sign-in (RULES 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteMcp {
    pub name: String,
    pub url: String,
}

/// Higgsfield's official MCP server (plan M7).
pub fn higgsfield() -> RemoteMcp {
    RemoteMcp {
        name: "higgsfield".into(),
        url: "https://mcp.higgsfield.ai/mcp".into(),
    }
}

/// One call to a remote server's tool that waits for the user's OK.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApprovalAsk {
    pub server: String,
    pub tool: String,
    pub input: Value,
}

/// Asks the user about a remote tool call; true means allow. `None` in
/// [`SessionConfig`] means remote tools run without asking (pre-approved).
#[derive(Clone)]
pub struct Approver(pub std::sync::Arc<dyn Fn(&ApprovalAsk) -> bool + Send + Sync>);

impl std::fmt::Debug for Approver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Approver")
    }
}

/// Shows the agent's questions to the user and waits for as long as it takes
/// (M10). Gets Claude Code's list of questions and gives back the answers by
/// question; None when the user stopped the turn instead.
#[derive(Clone)]
pub struct Asker(pub std::sync::Arc<AskFn>);

pub type AskFn = dyn Fn(&Value) -> Option<Value> + Send + Sync;

impl std::fmt::Debug for Asker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Asker")
    }
}

/// Which remote server a CLI tool name belongs to, and the plain tool name.
pub fn remote_tool<'a>(name: &'a str, servers: &[RemoteMcp]) -> Option<(&'a str, &'a str)> {
    servers.iter().find_map(|s| {
        let rest = name
            .strip_prefix("mcp__")
            .and_then(|r| r.strip_prefix(s.name.as_str()))
            .and_then(|r| r.strip_prefix("__"))
            .or_else(|| {
                name.strip_prefix(s.name.as_str())
                    .and_then(|r| r.strip_prefix(['.', '/']))
            })?;
        Some((&name[..name.len() - rest.len()], rest))
    })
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
    /// How hard the model works, one of the levels the CLI lists for it.
    pub effort: Option<String>,
    /// The CLI's own id of the session to go on with (M9).
    pub resume: Option<String>,
    /// Framehand's instructions for this chat (plan 6.2).
    pub system_prompt: String,
    /// Append every raw protocol line here (debugging real CLIs).
    pub raw_log: Option<PathBuf>,
    /// Remote MCP servers the user turned on (M7). Empty by default.
    pub remote: Vec<RemoteMcp>,
    /// Asks the user before a remote tool runs; None = pre-approved.
    pub approver: Option<Approver>,
    /// The CLI's own web search is on (the video's Web switch, M10).
    pub web: bool,
    /// Shows the agent's questions to the user.
    pub asker: Option<Asker>,
}

impl SessionConfig {
    /// Ask about a remote tool call. Tools of servers that aren't on are
    /// always refused.
    pub fn approve(&self, tool: &str, input: &Value) -> Option<bool> {
        let (server, plain) = remote_tool(tool, &self.remote)?;
        let server = server
            .trim_start_matches("mcp__")
            .trim_end_matches(['_', '.', '/'])
            .to_string();
        Some(match &self.approver {
            None => true,
            Some(a) => (a.0)(&ApprovalAsk {
                server,
                tool: plain.to_string(),
                input: input.clone(),
            }),
        })
    }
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
