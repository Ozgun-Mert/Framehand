//! End to end against stand-in CLIs: driver -> fake CLI -> real spike MCP server.
use spike_agent_drivers::*;
use std::path::PathBuf;

fn bin(name: &str) -> PathBuf {
    PathBuf::from(match name {
        "fake-claude" => env!("CARGO_BIN_EXE_fake-claude"),
        "fake-codex" => env!("CARGO_BIN_EXE_fake-codex"),
        _ => env!("CARGO_BIN_EXE_fh-spike-mcp"),
    })
}

fn cfg(cli: &str) -> SessionConfig {
    let workdir = std::env::temp_dir().join(format!("fh-drv-test-{cli}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&workdir);
    std::fs::create_dir_all(&workdir).unwrap();
    SessionConfig {
        bin: bin(cli),
        workdir: workdir.clone(),
        mcp_command: bin("mcp"),
        mcp_args: vec![
            "--state".into(),
            workdir.join("clips.json").to_string_lossy().into(),
        ],
        model: None,
        raw_log: Some(workdir.join("raw.jsonl")),
    }
}

#[test]
fn claude_driver_end_to_end() {
    let c = cfg("fake-claude");
    let state = c.workdir.join("clips.json");
    let r = run_once(Cli::Claude, c, "Make a title", |_| {}).unwrap();
    assert!(r.done);
    assert!(r
        .tools_offered
        .iter()
        .any(|t| t == "mcp__framehand__clip_add"));
    assert_eq!((r.framehand_calls, r.framehand_ok), (1, 1));
    assert_eq!(r.artifacts_on_disk.len(), 1);
    assert!(r
        .artifacts_mentioned
        .iter()
        .any(|p| p.ends_with("hero.png")));
    assert!(std::fs::read_to_string(state).unwrap().contains("clip_8f2"));
}

#[test]
fn codex_driver_end_to_end() {
    let c = cfg("fake-codex");
    let r = run_once(Cli::Codex, c, "Make a title", |_| {}).unwrap();
    assert!(r.done);
    assert_eq!((r.framehand_calls, r.framehand_ok), (1, 1));
    assert_eq!(r.declined, 1, "shell command must be declined");
    assert_eq!(r.models["data"][0]["id"], "fake-model");
    assert!(r
        .artifacts_on_disk
        .iter()
        .any(|p| p.ends_with("gen/frame.png")));
}
