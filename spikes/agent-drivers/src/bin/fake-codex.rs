//! Test stand-in for `codex app-server` (JSON-RPC over stdio, no "jsonrpc" field).
use serde_json::{json, Value};
use spike_agent_drivers::mcp::Client;
use std::io::{BufRead, Write};

fn toml_str(v: &str) -> String {
    v.trim().trim_matches('\'').to_string()
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    assert_eq!(args.get(1).map(String::as_str), Some("app-server"));
    let (mut cmd, mut sargs) = (String::new(), Vec::new());
    for w in args.windows(2) {
        if w[0] != "-c" {
            continue;
        }
        if let Some(v) = w[1].strip_prefix("mcp_servers.framehand.command=") {
            cmd = toml_str(v);
        }
        if let Some(v) = w[1].strip_prefix("mcp_servers.framehand.args=") {
            sargs = v
                .trim_matches(['[', ']'])
                .split(',')
                .filter(|s| !s.is_empty())
                .map(toml_str)
                .collect();
        }
    }
    let mut mcp = Client::spawn(cmd.as_ref(), &sargs)?;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = std::io::stdout();
    let mut send = |v: Value| {
        writeln!(out, "{v}").unwrap();
        out.flush().unwrap();
    };
    while let Some(line) = lines.next() {
        let msg: Value = serde_json::from_str(&line?)?;
        let id = msg["id"].clone();
        match msg["method"].as_str().unwrap_or("") {
            "initialize" => {
                assert_eq!(msg["params"]["clientInfo"]["name"], "framehand");
                send(json!({"id": id, "result": {"userAgent": "fake-codex/0"}}));
            }
            "initialized" => {}
            "model/list" => send(
                json!({"id": id, "result": {"data": [{"id": "fake-model", "inputModalities": ["text", "image"]}]}}),
            ),
            "thread/start" => send(json!({"id": id, "result": {"thread": {"id": "thr_1"}}})),
            "turn/start" => {
                send(
                    json!({"id": id, "result": {"turn": {"id": "turn_1", "status": "inProgress"}}}),
                );
                // Ask for a shell command approval; the driver must decline it.
                send(
                    json!({"id": 900, "method": "item/commandExecution/requestApproval", "params": {"command": "rm -rf /"}}),
                );
                let reply: Value = serde_json::from_str(&lines.next().unwrap()?)?;
                assert_eq!(reply["result"]["decision"], "decline");
                let input =
                    json!({"text": "Codex title", "start_frame": 30, "duration_frames": 30});
                send(
                    json!({"method": "item/started", "params": {"item": {"type": "mcpToolCall", "server": "framehand", "tool": "clip_add", "arguments": input, "status": "inProgress"}}}),
                );
                let r = mcp.call(
                    "tools/call",
                    json!({"name": "clip_add", "arguments": input}),
                )?;
                send(
                    json!({"method": "item/completed", "params": {"item": {"type": "mcpToolCall", "server": "framehand", "tool": "clip_add", "status": "completed", "error": null, "result": r}}}),
                );
                std::fs::create_dir_all("gen")?;
                std::fs::write("gen/frame.png", b"\x89PNG fake")?;
                send(
                    json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "text": format!("{} wrote gen/frame.png", r["content"][0]["text"].as_str().unwrap_or(""))}}}),
                );
                send(
                    json!({"method": "turn/completed", "params": {"turn": {"id": "turn_1", "status": "completed"}}}),
                );
            }
            m => send(json!({"id": id, "error": {"code": -32601, "message": m}})),
        }
    }
    Ok(())
}
