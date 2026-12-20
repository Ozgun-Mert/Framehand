//! A minimal MCP server over stdio (newline-delimited JSON-RPC 2.0).
//!
//! Real Framehand will use the `rmcp` SDK (plan section 9). This hand-rolled
//! version only proves the CLIs can see and call a Framehand tool.
//!
//! Finding: Claude's tool names must match `^[a-zA-Z0-9_-]{1,64}$`, so the
//! plan's dotted names (`timeline.summary`) become `timeline_summary` on the wire.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

pub struct SpikeServer {
    /// Clips added through `clip_add`, persisted so the demo can show them.
    pub state_file: Option<PathBuf>,
    clips: Vec<Value>,
}

impl SpikeServer {
    pub fn new(state_file: Option<PathBuf>) -> Self {
        Self {
            state_file,
            clips: Vec::new(),
        }
    }

    pub fn tools() -> Value {
        json!([
            {
                "name": "timeline_summary",
                "description": "Compact text table of the current video's tracks and clips.",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
            },
            {
                "name": "clip_add",
                "description": "Add a title clip to track V2. Returns the new clip id.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": {"type": "string"},
                        "start_frame": {"type": "integer", "minimum": 0},
                        "duration_frames": {"type": "integer", "minimum": 1}
                    },
                    "required": ["text", "start_frame", "duration_frames"],
                    "additionalProperties": false
                }
            }
        ])
    }

    /// Handle one JSON-RPC message; returns the reply, if any.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method")?.as_str()?;
        let result = match method {
            "initialize" => json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "framehand", "version": env!("CARGO_PKG_VERSION")}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": Self::tools()}),
            "tools/call" => self.call(&msg["params"]),
            _ if id.is_none() => return None, // notifications such as notifications/initialized
            _ => {
                return Some(json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": format!("unknown method {method}")}}))
            }
        };
        id.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn call(&mut self, params: &Value) -> Value {
        let name = params["name"].as_str().unwrap_or_default();
        let args = &params["arguments"];
        let text = match name {
            "timeline_summary" => {
                let mut s = String::from(
                    "video vid_demo 1080x1920 30fps 900f\ntrack V1: clip_a01 footage 0-900\n",
                );
                for c in &self.clips {
                    s.push_str(&format!(
                        "track V2: {} title \"{}\" {}-{}\n",
                        c["id"].as_str().unwrap_or("?"),
                        c["text"].as_str().unwrap_or(""),
                        c["start"],
                        c["end"]
                    ));
                }
                s
            }
            "clip_add" => {
                let (Some(t), Some(st), Some(d)) = (
                    args["text"].as_str(),
                    args["start_frame"].as_u64(),
                    args["duration_frames"].as_u64(),
                ) else {
                    return json!({"isError": true, "content": [{"type": "text", "text": "need text, start_frame, duration_frames"}]});
                };
                let id = format!("clip_{:03x}", 0x8f2 + self.clips.len());
                self.clips
                    .push(json!({"id": id, "text": t, "start": st, "end": st + d}));
                if let Some(p) = &self.state_file {
                    let _ = std::fs::write(
                        p,
                        serde_json::to_vec_pretty(&self.clips).unwrap_or_default(),
                    );
                }
                format!("added {id}")
            }
            _ => {
                return json!({"isError": true, "content": [{"type": "text", "text": format!("unknown tool {name}")}]})
            }
        };
        json!({"content": [{"type": "text", "text": text}]})
    }

    /// Serve until stdin closes.
    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write) -> anyhow::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(reply) = self.handle(&msg) {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

/// A tiny MCP client, used by the fake CLIs and tests to talk to the server.
pub struct Client {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::io::BufReader<std::process::ChildStdout>,
    next_id: u64,
}

impl Client {
    pub fn spawn(command: &std::path::Path, args: &[String]) -> anyhow::Result<Self> {
        use std::process::{Command, Stdio};
        let mut child = Command::new(command)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin");
        let stdout = std::io::BufReader::new(child.stdout.take().expect("stdout"));
        let mut c = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        c.call(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "fake", "version": "0"}}),
        )?;
        writeln!(
            c.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )?;
        Ok(c)
    }

    pub fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )?;
        self.stdin.flush()?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.stdout.read_line(&mut line)? == 0 {
                anyhow::bail!("server closed");
            }
            let v: Value = serde_json::from_str(&line)?;
            if v["id"] == json!(id) {
                return Ok(v["result"].clone());
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_calls_tools() {
        let mut s = SpikeServer::new(None);
        let list = s
            .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .unwrap();
        let names: Vec<_> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["timeline_summary", "clip_add"]);
        for n in &names {
            assert!(n
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        }
        let r = s.handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"clip_add","arguments":{"text":"Hi","start_frame":0,"duration_frames":30}}})).unwrap();
        assert_eq!(r["result"]["content"][0]["text"], "added clip_8f2");
        let r = s
            .handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"timeline_summary","arguments":{}}}))
            .unwrap();
        assert!(r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("clip_8f2 title \"Hi\" 0-30"));
        assert!(s
            .handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .is_none());
    }
}
