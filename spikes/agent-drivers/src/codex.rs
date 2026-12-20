//! Codex driver through the official App Server (`codex app-server`), JSON-RPC
//! over stdio, identifying as `clientInfo.name = "framehand"` (plan 11.3).
//!
//! The Framehand MCP server is added with `-c mcp_servers.framehand.*`
//! overrides. Approvals: Framehand tools are accepted, everything else is
//! declined. stdin stays open for the whole session, which avoids the reported
//! `codex exec` issue where MCP calls are cancelled when stdin closes.

use crate::{artifacts, log_line, Driver, DriverEvent, SessionConfig, MCP_SERVER_NAME};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

pub struct CodexDriver {
    cfg: SessionConfig,
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next_id: u64,
    pub thread_id: Option<String>,
    pub models: Value,
    pub turn_timeout: Duration,
}

/// TOML literal string, so Windows backslashes need no escaping.
fn toml_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', ""))
}

impl CodexDriver {
    pub fn start(cfg: SessionConfig) -> Result<Self> {
        std::fs::create_dir_all(&cfg.workdir)?;
        let args_toml = format!(
            "[{}]",
            cfg.mcp_args
                .iter()
                .map(|a| toml_lit(a))
                .collect::<Vec<_>>()
                .join(",")
        );
        let mut child = Command::new(&cfg.bin)
            .current_dir(&cfg.workdir)
            .arg("app-server")
            .arg("-c")
            .arg(format!(
                "mcp_servers.{MCP_SERVER_NAME}.command={}",
                toml_lit(&cfg.mcp_command.to_string_lossy())
            ))
            .arg("-c")
            .arg(format!("mcp_servers.{MCP_SERVER_NAME}.args={args_toml}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("starting {} app-server", cfg.bin.display()))?;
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
        let mut d = Self {
            cfg,
            child,
            stdin,
            rx,
            next_id: 1,
            thread_id: None,
            models: Value::Null,
            turn_timeout: Duration::from_secs(600),
        };
        d.request(
            "initialize",
            json!({"clientInfo": {"name": "framehand", "title": "Framehand", "version": env!("CARGO_PKG_VERSION")}}),
            &mut |_| {},
        )?;
        d.write(&json!({"method": "initialized"}))?;
        // Model picker data comes from the CLI at runtime (plan P5).
        d.models = d
            .request("model/list", json!({}), &mut |_| {})
            .unwrap_or(Value::Null);
        let mut params = json!({
            "cwd": d.cfg.workdir,
            "approvalPolicy": "never",
            "sandbox": "read-only",
        });
        if let Some(m) = &d.cfg.model {
            params["model"] = json!(m);
        }
        let started = d.request("thread/start", params, &mut |_| {})?;
        d.thread_id = started["thread"]["id"].as_str().map(String::from);
        if d.thread_id.is_none() {
            bail!("thread/start returned no thread id: {started}");
        }
        Ok(d)
    }

    fn write(&mut self, v: &Value) -> Result<()> {
        let line = v.to_string();
        log_line(&self.cfg.raw_log, ">>", &line);
        writeln!(self.stdin, "{line}")?;
        self.stdin.flush()?;
        Ok(())
    }

    fn next_line(&mut self) -> Result<Value> {
        loop {
            let line = match self.rx.recv_timeout(self.turn_timeout) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => bail!("codex timed out"),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(anyhow!("codex exited: {:?}", self.child.try_wait()?))
                }
            };
            log_line(&self.cfg.raw_log, "<<", &line);
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                return Ok(v);
            }
        }
    }

    /// Send a request and wait for its response, handling anything else that
    /// arrives meanwhile.
    fn request(
        &mut self,
        method: &str,
        params: Value,
        on_event: &mut dyn FnMut(&DriverEvent),
    ) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"id": id, "method": method, "params": params}))?;
        loop {
            let v = self.next_line()?;
            if v.get("method").is_none() && v["id"] == json!(id) {
                if let Some(err) = v.get("error") {
                    bail!("{method} failed: {err}");
                }
                return Ok(v["result"].clone());
            }
            let mut evs = Vec::new();
            self.handle_incoming(&v, &mut evs)?;
            for e in &evs {
                on_event(e);
            }
        }
    }

    /// Server requests (approvals) and notifications. Returns true at turn end.
    fn handle_incoming(&mut self, v: &Value, out: &mut Vec<DriverEvent>) -> Result<bool> {
        let Some(method) = v["method"].as_str() else {
            return Ok(false);
        };
        let params = &v["params"];
        if let Some(id) = v.get("id").cloned() {
            // A request from the server: almost always an approval.
            let what = format!(
                "{method} {}",
                params
                    .get("command")
                    .or(params.get("reason"))
                    .unwrap_or(&Value::Null)
            );
            let approved = method.contains("mcp")
                && params
                    .to_string()
                    .contains(&format!("\"{MCP_SERVER_NAME}\""));
            out.push(DriverEvent::ApprovalRequested { what, approved });
            if method.contains("requestApproval") || method.contains("approval") {
                let decision = if approved { "accept" } else { "decline" };
                self.write(&json!({"id": id, "result": {"decision": decision}}))?;
            } else {
                self.write(&json!({"id": id, "error": {"code": -32601, "message": "framehand: not supported"}}))?;
            }
            return Ok(false);
        }
        match method {
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let done = method == "item/completed";
                match item["type"].as_str() {
                    Some("agentMessage") if done => {
                        let t = item["text"].as_str().unwrap_or_default();
                        for p in artifacts::paths_in_text(t) {
                            out.push(DriverEvent::FileMentioned(p));
                        }
                        out.push(DriverEvent::Text(t.to_string()));
                    }
                    Some("mcpToolCall") => {
                        let name = format!(
                            "{}.{}",
                            item["server"].as_str().unwrap_or("?"),
                            item["tool"].as_str().unwrap_or("?")
                        );
                        if done {
                            let ok = item["status"].as_str() == Some("completed")
                                && item["error"].is_null();
                            out.push(DriverEvent::ToolResult {
                                name: Some(name),
                                ok,
                            });
                        } else {
                            out.push(DriverEvent::ToolCall {
                                name,
                                input: item["arguments"].clone(),
                            });
                        }
                    }
                    Some("fileChange") if done => {
                        for c in item["changes"].as_array().into_iter().flatten() {
                            if let Some(p) = c["path"].as_str() {
                                out.push(DriverEvent::FileMentioned(p.into()));
                            }
                        }
                    }
                    Some(other) if !done => {
                        out.push(DriverEvent::ToolCall {
                            name: format!("codex:{other}"),
                            input: Value::Null,
                        });
                    }
                    _ => {}
                }
            }
            "turn/completed" => {
                let turn = &params["turn"];
                if turn["status"].as_str() == Some("failed") {
                    out.push(DriverEvent::Error(turn["error"].to_string()));
                }
                out.push(DriverEvent::TurnDone {
                    usage: turn.get("usage").cloned().filter(|u| !u.is_null()),
                });
                return Ok(true);
            }
            "error" => out.push(DriverEvent::Error(params.to_string())),
            _ => {}
        }
        Ok(false)
    }
}

impl Driver for CodexDriver {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(&DriverEvent)) -> Result<()> {
        let thread_id = self.thread_id.clone().ok_or_else(|| anyhow!("no thread"))?;
        self.request(
            "turn/start",
            json!({"threadId": thread_id, "input": [{"type": "text", "text": prompt}]}),
            on_event,
        )?;
        loop {
            let v = self.next_line()?;
            let mut evs = Vec::new();
            let done = self.handle_incoming(&v, &mut evs)?;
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

impl Drop for CodexDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn framehand_tools_only() {
        assert!(crate::is_framehand_tool("mcp__framehand__clip_add"));
        assert!(!crate::is_framehand_tool("Bash"));
    }
}
