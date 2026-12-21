//! The `framehand` binary end to end: CLI tool calls, and the MCP server
//! spoken to over stdio exactly as Claude Code or Codex would.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_framehand");

fn fh(project: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(BIN)
        .args(args)
        .env("FRAMEHAND_PROJECT", project)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn init(dir: &Path) -> std::path::PathBuf {
    let (ok, t) = fh(
        dir,
        &[
            "init",
            "--name",
            "Bin test",
            "--in",
            dir.to_str().unwrap(),
            "--fps",
            "25",
        ],
    );
    assert!(ok, "{t}");
    dir.join("bin-test")
}

#[test]
fn cli_edits_and_undoes_across_calls() {
    let dir = tempfile::tempdir().unwrap();
    let p = init(dir.path());
    let (ok, t) = fh(&p, &["video_create", "--name", "Clip"]);
    assert!(ok, "{t}");
    let vid = t.split_whitespace().nth(2).unwrap().to_string();
    let (ok, t) = fh(
        &p,
        &[
            "text_add",
            "--video",
            &vid,
            "--text",
            "Hello",
            "--at",
            "0",
            "--duration",
            "2s",
        ],
    );
    assert!(ok && t.contains("\"Hello\""), "{t}");
    let (ok, t) = fh(&p, &["undo", "--video", &vid]);
    assert!(ok && t.starts_with("undo:"), "{t}");
    let (_, t) = fh(&p, &["timeline_summary", "--video", &vid]);
    assert!(!t.contains("Hello"), "{t}");

    let (ok, t) = fh(
        &p,
        &[
            "item_move",
            "--video",
            &vid,
            "--id",
            "text_zzz",
            "--at",
            "1",
        ],
    );
    assert!(!ok && t.contains("error"), "{t}");
    let (ok, t) = fh(&p, &["no_such_tool"]);
    assert!(!ok && t.contains("unknown"), "{t}");
    let (ok, t) = fh(&p, &["tools"]);
    assert!(ok && t.contains("render_export"), "{t}");
}

/// A line-based JSON-RPC client for the MCP server.
struct Client {
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<String>,
    child: std::process::Child,
}

impl Client {
    fn start(project: &Path) -> Self {
        let mut child = Command::new(BIN)
            .args([
                "mcp",
                "--project",
                project.to_str().unwrap(),
                "--session",
                "t",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            stdin: child.stdin.take().unwrap(),
            lines: rx,
            child,
        }
    }

    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(60))
                .expect("MCP server answered in time");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                assert!(v.get("error").is_none(), "{method}: {v}");
                return v["result"].clone();
            }
        }
    }

    fn call(&mut self, id: u64, name: &str, args: Value) -> (bool, String) {
        let r = self.request(id, "tools/call", json!({"name": name, "arguments": args}));
        let text = r["content"][0]["text"].as_str().unwrap_or("").to_string();
        (!r["isError"].as_bool().unwrap_or(false), text)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn mcp_server_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let p = init(dir.path());
    let mut c = Client::start(&p);
    let init = c.request(
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
    );
    assert_eq!(init["serverInfo"]["name"], "framehand");
    assert!(init["instructions"]
        .as_str()
        .unwrap()
        .contains("timeline_summary"));
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = c.request(2, "tools/list", json!({}));
    let tools = list["tools"].as_array().unwrap();
    assert!(tools.len() >= 30);
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "timeline_summary",
        "clip_add",
        "captions_add",
        "render_frames",
        "render_export",
    ] {
        assert!(names.contains(&n), "missing {n}");
    }
    let summary = tools
        .iter()
        .find(|t| t["name"] == "timeline_summary")
        .unwrap();
    assert_eq!(summary["annotations"]["readOnlyHint"], true);

    let (ok, t) = c.call(3, "video_create", json!({"name": "Agent video"}));
    assert!(ok, "{t}");
    let vid = t.split_whitespace().nth(2).unwrap().to_string();
    let (ok, t) = c.call(
        4,
        "text_add",
        json!({"video": vid, "text": "From MCP", "at": 0, "duration": "1s"}),
    );
    assert!(ok && t.contains("From MCP"), "{t}");
    // Tool errors come back as readable results, not protocol errors.
    let (ok, t) = c.call(5, "item_delete", json!({"video": vid, "id": "clip_nope"}));
    assert!(!ok && t.starts_with("error:"), "{t}");

    // The CLI sees the agent's edit in the same project.
    let (_, t) = fh(&p, &["timeline_summary", "--video", &vid]);
    assert!(t.contains("From MCP"), "{t}");
}
