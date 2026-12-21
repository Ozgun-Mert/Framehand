//! Which agent CLIs are installed (plan screen 5: connected CLIs). Framehand
//! only looks for the programs and asks for their version; it never reads
//! their sign-in files (RULES 5). Sign-in problems show on the first turn.

use crate::Cli;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliInfo {
    pub cli: Cli,
    pub label: String,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
}

/// Look for a CLI: `FRAMEHAND_CLAUDE` / `FRAMEHAND_CODEX`, then `PATH`.
pub fn find(cli: Cli) -> Option<PathBuf> {
    let var = match cli {
        Cli::Claude => "FRAMEHAND_CLAUDE",
        Cli::Codex => "FRAMEHAND_CODEX",
    };
    if let Some(p) = std::env::var_os(var).map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
    }
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|e| format!("{}.{e}", cli.program()))
            .collect()
    } else {
        vec![cli.program().to_string()]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    // Where the official installers put them, in case PATH lacks it.
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
    }
    if let Some(app) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(app).join("npm"));
    }
    for d in dirs {
        for n in &names {
            let p = d.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// The CLI and its version (`<cli> --version`), or None if not installed.
pub fn detect(cli: Cli) -> CliInfo {
    let path = find(cli);
    let version = path.as_ref().and_then(|p| {
        let out = crate::command(p)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !v.is_empty()).then_some(v)
    });
    CliInfo {
        cli,
        label: cli.label().into(),
        path,
        version,
    }
}

pub fn detect_all() -> Vec<CliInfo> {
    vec![detect(Cli::Claude), detect(Cli::Codex)]
}

/// Model names Claude Code accepts as `--model` aliases. Claude Code has no
/// command that lists models, so the picker offers its documented aliases and
/// the model the CLI reports when a chat starts; anything else can be typed.
pub const CLAUDE_MODEL_ALIASES: &[&str] = &["sonnet", "opus", "haiku"];
