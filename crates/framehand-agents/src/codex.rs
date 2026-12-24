//! Codex through its official App Server (`codex app-server`): JSON-RPC over
//! stdio as `clientInfo.name = "framehand"` (RULES 7), one thread per chat
//! (M0 spike c). Framehand's MCP server is added with `-c mcp_servers.*`
//! overrides. Approvals: Framehand's tools are accepted, anything else is
//! declined. The sandbox is read-only: the agent edits through Framehand.

use crate::{
    framehand_tool, line_reader, log_line, AgentError, AgentEvent, AgentResult, Driver,
    SessionConfig, MCP_SERVER_NAME,
};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct CodexDriver {
    cfg: SessionConfig,
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next_id: u64,
    pub thread_id: Option<String>,
    pub turn_timeout: Duration,
    reported_start: bool,
}

/// TOML literal string, so Windows backslashes need no escaping.
fn toml_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', ""))
}

/// The arguments Framehand passes to `codex`.
pub fn args(cfg: &SessionConfig) -> Vec<String> {
    let list = cfg
        .mcp_args
        .iter()
        .map(|a| toml_lit(a))
        .collect::<Vec<_>>()
        .join(",");
    let mut a = vec![
        "app-server".into(),
        "-c".into(),
        format!(
            "mcp_servers.{MCP_SERVER_NAME}.command={}",
            toml_lit(&cfg.mcp_command.to_string_lossy())
        ),
        "-c".into(),
        format!("mcp_servers.{MCP_SERVER_NAME}.args=[{list}]"),
    ];
    // Its own web search follows the video's Web switch (M10).
    a.push("-c".into());
    a.push(format!(
        "web_search={}",
        toml_lit(if cfg.web { "live" } else { "disabled" })
    ));
    for r in &cfg.remote {
        a.push("-c".into());
        a.push(format!("mcp_servers.{}.url={}", r.name, toml_lit(&r.url)));
    }
    a
}

impl CodexDriver {
    pub fn start(cfg: SessionConfig) -> AgentResult<Self> {
        let mut d = Self::spawn(cfg)?;
        let mut params = json!({
            "cwd": d.cfg.workdir,
            // Everything that isn't Framehand's asks first, and the driver
            // declines it (see handle_incoming), so the agent can't run
            // commands or read files; it works through Framehand's tools.
            "approvalPolicy": "untrusted",
            "sandbox": "read-only",
        });
        if !d.cfg.system_prompt.is_empty() {
            params["developerInstructions"] = json!(d.cfg.system_prompt);
        }
        if let Some(m) = d.cfg.model.as_deref().filter(|m| !m.is_empty()) {
            params["model"] = json!(m);
        }
        let started = match d.cfg.resume.clone().filter(|r| !r.is_empty()) {
            Some(id) => {
                params["threadId"] = json!(id);
                match d.request("thread/resume", params, &mut |_| {}) {
                    Err(AgentError::Protocol(_)) => return Err(AgentError::SessionGone),
                    r => r?,
                }
            }
            None => d.request("thread/start", params, &mut |_| {})?,
        };
        d.thread_id = started["thread"]["id"].as_str().map(String::from);
        if d.thread_id.is_none() {
            return Err(AgentError::Protocol(format!(
                "codex thread/start returned no thread id: {started}"
            )));
        }
        Ok(d)
    }

    fn spawn(cfg: SessionConfig) -> AgentResult<Self> {
        std::fs::create_dir_all(&cfg.workdir)?;
        let mut child = crate::command(&cfg.bin)
            .current_dir(&cfg.workdir)
            .args(args(&cfg))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AgentError::Spawn(cfg.bin.display().to_string(), e))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let rx = line_reader(child.stdout.take().expect("piped stdout"));
        let mut d = Self {
            cfg,
            child: Arc::new(Mutex::new(child)),
            stdin,
            rx,
            next_id: 1,
            thread_id: None,
            turn_timeout: Duration::from_secs(30 * 60),
            reported_start: false,
        };
        d.request(
            "initialize",
            json!({"clientInfo": {"name": "framehand", "title": "Framehand", "version": env!("CARGO_PKG_VERSION")}}),
            &mut |_| {},
        )?;
        d.write(&json!({"method": "initialized"}))?;
        Ok(d)
    }

    /// Models the signed-in Codex offers (plan P5: never hard-coded). Starts
    /// an App Server just to ask; no model is called.
    pub fn list_models(bin: &std::path::Path, workdir: &std::path::Path) -> AgentResult<Value> {
        let mut d = Self::spawn(SessionConfig {
            bin: bin.into(),
            workdir: workdir.into(),
            mcp_command: "framehand".into(),
            mcp_args: vec![],
            model: None,
            effort: None,
            resume: None,
            system_prompt: String::new(),
            raw_log: None,
            remote: vec![],
            approver: None,
            web: false,
            asker: None,
        })?;
        d.turn_timeout = Duration::from_secs(20);
        let r = d.request("model/list", json!({}), &mut |_| {});
        d.stop();
        r
    }

    fn write(&mut self, v: &Value) -> AgentResult<()> {
        let line = v.to_string();
        log_line(&self.cfg.raw_log, ">>", &line);
        writeln!(self.stdin, "{line}").map_err(|_| AgentError::Exited("codex".into()))?;
        self.stdin
            .flush()
            .map_err(|_| AgentError::Exited("codex".into()))
    }

    fn next_line(&mut self) -> AgentResult<Value> {
        loop {
            let line = match self.rx.recv_timeout(self.turn_timeout) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => return Err(AgentError::Timeout("codex".into())),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(AgentError::Exited("codex".into()))
                }
            };
            log_line(&self.cfg.raw_log, "<<", &line);
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                return Ok(v);
            }
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        on_event: &mut dyn FnMut(AgentEvent),
    ) -> AgentResult<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"id": id, "method": method, "params": params}))?;
        loop {
            let v = self.next_line()?;
            if v.get("method").is_none() && v["id"] == json!(id) {
                if let Some(err) = v.get("error") {
                    return Err(AgentError::Protocol(format!("codex {method}: {err}")));
                }
                return Ok(v["result"].clone());
            }
            let mut evs = Vec::new();
            self.handle_incoming(&v, &mut evs)?;
            for e in evs {
                on_event(e);
            }
        }
    }

    /// An MCP server's question to the user. Codex uses these to ask whether a
    /// tool may run: Framehand's own may, a remote server's asks the user.
    /// Real questions from a server (forms, links) are declined.
    fn elicitation(&self, params: &Value) -> (String, bool) {
        let server = params["serverName"].as_str().unwrap_or_default();
        let meta = &params["_meta"];
        let tool = ["tool_name", "tool", "tool_title"]
            .iter()
            .find_map(|k| meta[*k].as_str())
            .unwrap_or("tool");
        let what = format!("{server}.{tool}");
        if meta["codex_approval_kind"] != "mcp_tool_call" {
            return (what, false);
        }
        let ok = server == MCP_SERVER_NAME
            || self
                .cfg
                .approve(&what, &meta["tool_params"])
                .unwrap_or(false);
        (what, ok)
    }

    /// Server requests (approvals) and notifications. True at turn end.
    fn handle_incoming(&mut self, v: &Value, out: &mut Vec<AgentEvent>) -> AgentResult<bool> {
        let Some(method) = v["method"].as_str() else {
            return Ok(false);
        };
        let params = &v["params"];
        if let Some(id) = v.get("id").cloned() {
            // Codex 0.18x asks about MCP tools this way (its app-server schema).
            if method == "mcpServer/elicitation/request" {
                let (what, approved) = self.elicitation(params);
                out.push(AgentEvent::ApprovalRequested { what, approved });
                let result = if approved {
                    json!({"action": "accept", "content": {}})
                } else {
                    json!({"action": "decline", "content": null})
                };
                self.write(&json!({"id": id, "result": result}))?;
                return Ok(false);
            }
            // A request from Codex: an approval. Only Framehand's tools pass.
            let what = match (params["server"].as_str(), params["tool"].as_str()) {
                (Some(srv), Some(tool)) => format!("{method} {srv}.{tool}"),
                _ => format!(
                    "{method} {}",
                    params
                        .get("command")
                        .or(params.get("reason"))
                        .unwrap_or(&Value::Null)
                ),
            };
            let text = params.to_string();
            let approved =
                if method.contains("mcp") && text.contains(&format!("\"{MCP_SERVER_NAME}\"")) {
                    true
                } else if let Some(r) = self
                    .cfg
                    .remote
                    .iter()
                    .find(|r| text.contains(&format!("\"{}\"", r.name)))
                {
                    // A tool of a remote server the user turned on: ask them.
                    let tool = ["tool", "toolName", "name"]
                        .iter()
                        .find_map(|k| params[*k].as_str())
                        .unwrap_or("tool");
                    let input = ["arguments", "input", "params"]
                        .iter()
                        .map(|k| &params[*k])
                        .find(|v| !v.is_null())
                        .cloned()
                        .unwrap_or(Value::Null);
                    self.cfg
                        .approve(&format!("{}.{tool}", r.name), &input)
                        .unwrap_or(false)
                } else {
                    false
                };
            out.push(AgentEvent::ApprovalRequested { what, approved });
            if method.to_ascii_lowercase().contains("approval") {
                let decision = if approved { "accept" } else { "decline" };
                self.write(&json!({"id": id, "result": {"decision": decision}}))?;
            } else {
                self.write(&json!({"id": id, "error": {"code": -32601, "message": "not supported by Framehand"}}))?;
            }
            return Ok(false);
        }
        match method {
            "thread/started" | "sessionConfigured" if !self.reported_start => {
                self.reported_start = true;
                out.push(AgentEvent::Started {
                    session_id: self.thread_id.clone(),
                    model: params["model"].as_str().map(String::from),
                    tools: vec![],
                });
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let done = method == "item/completed";
                match item["type"].as_str() {
                    Some("agentMessage") if done => {
                        let t = item["text"].as_str().unwrap_or_default();
                        if !t.trim().is_empty() {
                            out.push(AgentEvent::Text {
                                text: t.to_string(),
                            });
                        }
                    }
                    // Its own web search (M10), named like Claude Code's.
                    Some("webSearch") if done => {
                        out.push(AgentEvent::ToolCall {
                            name: "WebSearch".into(),
                            framehand: false,
                            input: json!({"query": item["query"]}),
                        });
                        out.push(AgentEvent::ToolResult {
                            name: Some("WebSearch".into()),
                            ok: true,
                            text: None,
                        });
                    }
                    Some("mcpToolCall") => {
                        let server = item["server"].as_str().unwrap_or("?");
                        let tool = item["tool"].as_str().unwrap_or("?");
                        let full = format!("{server}.{tool}");
                        let (name, fh) = match framehand_tool(&full) {
                            Some(n) => (n.to_string(), true),
                            None => (full.clone(), false),
                        };
                        if done {
                            let text = item["result"]["content"][0]["text"]
                                .as_str()
                                .map(|t| t.chars().take(600).collect());
                            out.push(AgentEvent::ToolResult {
                                name: Some(name),
                                ok: item["status"].as_str() == Some("completed")
                                    && item["error"].is_null(),
                                text,
                            });
                        } else {
                            out.push(AgentEvent::ToolCall {
                                name,
                                framehand: fh,
                                input: item["arguments"].clone(),
                            });
                        }
                    }
                    Some(other) if !done && other != "userMessage" && other != "reasoning" => {
                        out.push(AgentEvent::ToolCall {
                            name: format!("codex:{other}"),
                            framehand: false,
                            input: Value::Null,
                        });
                    }
                    _ => {}
                }
            }
            "turn/completed" => {
                let turn = &params["turn"];
                if turn["status"].as_str() == Some("failed") {
                    out.push(AgentEvent::Error {
                        message: turn["error"]["message"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| turn["error"].to_string()),
                    });
                }
                out.push(AgentEvent::TurnDone {
                    usage: turn
                        .get("usage")
                        .or(params.get("usage"))
                        .cloned()
                        .filter(|u| !u.is_null()),
                });
                return Ok(true);
            }
            "error" => out.push(AgentEvent::Error {
                message: params["error"]["message"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| params.to_string()),
            }),
            _ => {}
        }
        Ok(false)
    }
}

impl Driver for CodexDriver {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(AgentEvent)) -> AgentResult<()> {
        let thread_id = self
            .thread_id
            .clone()
            .ok_or_else(|| AgentError::Protocol("no codex thread".into()))?;
        if !self.reported_start {
            self.reported_start = true;
            on_event(AgentEvent::Started {
                session_id: Some(thread_id.clone()),
                model: self.cfg.model.clone(),
                tools: vec![],
            });
        }
        let mut params =
            json!({"threadId": thread_id, "input": [{"type": "text", "text": prompt}]});
        if let Some(e) = self.cfg.effort.as_deref().filter(|e| !e.is_empty()) {
            params["effort"] = json!(e);
        }
        self.request("turn/start", params, on_event)?;
        loop {
            let v = self.next_line()?;
            let mut evs = Vec::new();
            let done = self.handle_incoming(&v, &mut evs)?;
            for e in evs {
                on_event(e);
            }
            if done {
                return Ok(());
            }
        }
    }

    fn killer(&self) -> Arc<Mutex<Child>> {
        self.child.clone()
    }

    fn stop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for CodexDriver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_server_is_passed_as_overrides() {
        let a = args(&SessionConfig {
            bin: "codex".into(),
            workdir: ".".into(),
            mcp_command: r"C:\Program Files\Framehand\framehand.exe".into(),
            mcp_args: vec!["mcp".into(), "--project".into(), r"C:\p".into()],
            model: None,
            effort: None,
            resume: None,
            system_prompt: String::new(),
            raw_log: None,
            remote: vec![],
            approver: None,
            web: false,
            asker: None,
        });
        assert!(a.iter().any(|x| x == "web_search='disabled'"));
        assert_eq!(a[0], "app-server");
        assert_eq!(
            a[2],
            r"mcp_servers.framehand.command='C:\Program Files\Framehand\framehand.exe'"
        );
        assert_eq!(
            a[4],
            r"mcp_servers.framehand.args=['mcp','--project','C:\p']"
        );
    }
}
