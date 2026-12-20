//! Claude Code driver: `claude -p` with stream-json in and out (plan P3, 10.5).
//!
//! Never passes `--bare` (it ignores the plan login). Only Framehand's MCP
//! server is loaded (`--strict-mcp-config`) and only its tools are pre-approved.

use crate::{artifacts, log_line, Driver, DriverEvent, SessionConfig, MCP_SERVER_NAME};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

pub struct ClaudeDriver {
    cfg: SessionConfig,
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    tool_names: HashMap<String, String>,
    pub turn_timeout: Duration,
}

impl ClaudeDriver {
    pub fn start(cfg: SessionConfig) -> Result<Self> {
        std::fs::create_dir_all(&cfg.workdir)?;
        let mcp_cfg = cfg.workdir.join(".framehand-mcp.json");
        let servers = json!({"mcpServers": {MCP_SERVER_NAME: {
            "type": "stdio",
            "command": cfg.mcp_command,
            "args": cfg.mcp_args,
        }}});
        std::fs::write(&mcp_cfg, serde_json::to_vec_pretty(&servers)?)?;

        let mut cmd = Command::new(&cfg.bin);
        cmd.current_dir(&cfg.workdir)
            .args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
            ])
            .arg("--mcp-config")
            .arg(&mcp_cfg)
            .arg("--strict-mcp-config")
            .args(["--allowedTools", &format!("mcp__{MCP_SERVER_NAME}")]);
        if let Some(m) = &cfg.model {
            cmd.args(["--model", m]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("starting {}", cfg.bin.display()))?;
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            cfg,
            child,
            stdin,
            rx,
            tool_names: HashMap::new(),
            turn_timeout: Duration::from_secs(600),
        })
    }

    /// Map one stream-json line to driver events. Returns true at end of turn.
    fn map(&mut self, v: &Value, out: &mut Vec<DriverEvent>) -> bool {
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => {
                let tools = v["tools"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| t.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                out.push(DriverEvent::Started {
                    session_id: v["session_id"].as_str().map(String::from),
                    model: v["model"].as_str().map(String::from),
                    tools,
                });
            }
            Some("assistant") => {
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => {
                            let t = block["text"].as_str().unwrap_or_default();
                            for p in artifacts::paths_in_text(t) {
                                out.push(DriverEvent::FileMentioned(p));
                            }
                            out.push(DriverEvent::Text(t.to_string()));
                        }
                        Some("tool_use") => {
                            let name = block["name"].as_str().unwrap_or_default().to_string();
                            if let Some(id) = block["id"].as_str() {
                                self.tool_names.insert(id.to_string(), name.clone());
                            }
                            out.push(DriverEvent::ToolCall {
                                name,
                                input: block["input"].clone(),
                            });
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        let name = block["tool_use_id"]
                            .as_str()
                            .and_then(|id| self.tool_names.get(id).cloned());
                        out.push(DriverEvent::ToolResult {
                            name,
                            ok: !block["is_error"].as_bool().unwrap_or(false),
                        });
                    }
                }
            }
            Some("result") => {
                if v["is_error"].as_bool().unwrap_or(false) {
                    out.push(DriverEvent::Error(v["result"].to_string()));
                }
                let mut usage = v["usage"].clone();
                if let (Some(u), Some(cost)) = (usage.as_object_mut(), v.get("total_cost_usd")) {
                    u.insert("total_cost_usd".into(), cost.clone());
                }
                out.push(DriverEvent::TurnDone {
                    usage: (!usage.is_null()).then_some(usage),
                });
                return true;
            }
            _ => {}
        }
        false
    }
}

impl Driver for ClaudeDriver {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(&DriverEvent)) -> Result<()> {
        let msg = json!({"type": "user", "message": {"role": "user",
            "content": [{"type": "text", "text": prompt}]}});
        let line = msg.to_string();
        log_line(&self.cfg.raw_log, ">>", &line);
        writeln!(self.stdin, "{line}")?;
        self.stdin.flush()?;
        loop {
            let line = match self.rx.recv_timeout(self.turn_timeout) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => bail!("turn timed out"),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(anyhow!("claude exited: {:?}", self.child.try_wait()?))
                }
            };
            log_line(&self.cfg.raw_log, "<<", &line);
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let mut evs = Vec::new();
            let done = self.map(&v, &mut evs);
            for e in &evs {
                on_event(e);
            }
            if done {
                return Ok(());
            }
        }
    }

    fn stop(&mut self) -> Result<()> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(())
    }
}

impl Drop for ClaudeDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
