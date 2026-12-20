//! Spike demo: drive the real `claude` or `codex` CLI through the Framehand MCP tool.
//!
//!   fh-spike-agent claude [--model M] [--bin PATH] [--image] [prompt...]
//!   fh-spike-agent codex  [--model M] [--bin PATH] [--image] [prompt...]
//!
//! Uses your own signed-in CLI and counts against your plan, so keep prompts small.
//! `--image` asks the model to generate an image with whatever built-in tool it
//! has, to see where generated files land (plan P4, P4c).
//! Every protocol line is written to `raw.jsonl` in the session folder.

use spike_agent_drivers::*;
use std::path::PathBuf;

const DEFAULT_PROMPT: &str =
    "Use the framehand MCP tools: call timeline_summary, then add a title clip \
with clip_add (text \"Hello from the agent\", start_frame 0, duration_frames 90), then call \
timeline_summary again and reply with the new clip id only.";

const IMAGE_PROMPT: &str = "If you have a built-in tool that generates images, generate a 512x512 image \
of a red fox in a flat vector style and save it in the current folder, then reply with its file path. \
If you have no such tool, reply exactly NO_IMAGE_TOOL and do nothing else.";

fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match args.first().map(String::as_str) {
        Some("claude") => Cli::Claude,
        Some("codex") => Cli::Codex,
        _ => anyhow::bail!(
            "usage: fh-spike-agent claude|codex [--model M] [--bin PATH] [--image] [prompt...]"
        ),
    };
    args.remove(0);
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        (i < args.len()).then(|| args.remove(i))
    };
    let model = take("--model");
    let bin = take("--bin");
    let image = if let Some(i) = args.iter().position(|a| a == "--image") {
        args.remove(i);
        true
    } else {
        false
    };
    let prompt = if !args.is_empty() {
        args.join(" ")
    } else if image {
        IMAGE_PROMPT.into()
    } else {
        DEFAULT_PROMPT.into()
    };

    let exe_dir = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let mcp = exe_dir.join(if cfg!(windows) {
        "fh-spike-mcp.exe"
    } else {
        "fh-spike-mcp"
    });
    let name = if cli == Cli::Claude {
        "claude"
    } else {
        "codex"
    };
    let workdir =
        std::env::temp_dir().join(format!("framehand-spike-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&workdir)?;
    let cfg = SessionConfig {
        bin: bin
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(name)),
        workdir: workdir.clone(),
        mcp_command: mcp,
        mcp_args: vec![
            "--state".into(),
            workdir.join("clips.json").to_string_lossy().into(),
        ],
        model,
        raw_log: Some(workdir.join("raw.jsonl")),
    };
    println!("session folder: {}", workdir.display());
    let report = run_once(cli, cfg, &prompt, |e| println!("event: {e:?}"))?;

    println!("\n== {name} spike report ==");
    println!("turn finished: {}", report.done);
    println!("tools offered: {}", report.tools_offered.join(", "));
    println!(
        "framehand tool calls: {} ({} ok)",
        report.framehand_calls, report.framehand_ok
    );
    println!("approvals declined: {}", report.declined);
    println!(
        "new media files in session folder: {:?}",
        report.artifacts_on_disk
    );
    println!(
        "media paths named in events: {:?}",
        report.artifacts_mentioned
    );
    if !report.models.is_null() {
        println!("models offered by the CLI: {}", report.models);
    }
    println!("raw protocol log: {}", workdir.join("raw.jsonl").display());
    Ok(())
}
