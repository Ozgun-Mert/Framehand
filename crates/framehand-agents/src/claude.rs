//! Claude Code: `claude -p` with stream-json in and out, one process per chat
//! (M0 spike c). Never `--bare` (it ignores the plan login, RULES 6). Only
//! Framehand's MCP server is loaded (`--strict-mcp-config`) and only its tools
//! are pre-approved, with web search while the user has the internet on
//! (`--allowedTools`, RULES 8). Of Claude Code's own tools only web search and
//! questions to the user exist (`--tools`), so the agent can only work through
//! Framehand, whatever the user's own Claude Code settings allow.

use crate::{
    framehand_tool, line_reader, log_line, AgentError, AgentEvent, AgentResult, Driver,
    SessionConfig, MCP_SERVER_NAME,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct ClaudeDriver {
    cfg: SessionConfig,
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    rx: Receiver<String>,
    tool_names: HashMap<String, String>,
    started: bool,
    pub turn_timeout: Duration,
}

/// Claude Code's own tools that stay on: its web search and its questions to
/// the user (M10). `--tools` names all of them, so a tool that a new version
/// brings is off until it's added here. Files and pages go through Framehand's
/// tools, where the user's folder permissions and the Web switch hold.
pub fn builtin_tools(cfg: &SessionConfig) -> String {
    let mut t = vec![];
    if cfg.web {
        t.push("WebSearch");
    }
    if cfg.asker.is_some() {
        t.push(ASK_TOOL);
    }
    t.join(",")
}

const ASK_TOOL: &str = "AskUserQuestion";

/// The arguments Framehand passes to `claude` (tested: never `--bare`).
pub fn args(cfg: &SessionConfig, mcp_config: &std::path::Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--mcp-config",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(mcp_config.to_string_lossy().into_owned());
    a.push("--strict-mcp-config".into());
    a.push("--allowedTools".into());
    a.push(if cfg.web {
        format!("mcp__{MCP_SERVER_NAME},WebSearch")
    } else {
        format!("mcp__{MCP_SERVER_NAME}")
    });
    a.push("--tools".into());
    a.push(builtin_tools(cfg));
    a.push("--permission-mode".into());
    a.push("default".into());
    // Anything not pre-approved comes to Framehand as a control request on
    // stdout (see `permission`): remote tools the user turned on ask the
    // user, everything else is refused.
    a.push("--permission-prompt-tool".into());
    a.push("stdio".into());
    if !cfg.system_prompt.is_empty() {
        a.push("--append-system-prompt".into());
        a.push(cfg.system_prompt.clone());
    }
    if let Some(m) = cfg.model.as_deref().filter(|m| !m.is_empty()) {
        a.push("--model".into());
        a.push(m.into());
    }
    if let Some(e) = cfg.effort.as_deref().filter(|e| !e.is_empty()) {
        a.push("--effort".into());
        a.push(e.into());
    }
    if let Some(id) = cfg.resume.as_deref().filter(|r| !r.is_empty()) {
        a.push("--resume".into());
        a.push(id.into());
    }
    a
}

/// The error text of a `result` line: what the CLI says, else its kind.
fn result_error(v: &Value) -> String {
    v["result"]
        .as_str()
        .or_else(|| v["errors"][0].as_str())
        .map(String::from)
        .unwrap_or_else(|| v["subtype"].as_str().unwrap_or("unknown error").into())
}

/// Claude Code couldn't find the session to resume. It says so before it
/// starts (no `init` line) and calls no model.
fn session_gone(v: &Value) -> bool {
    v["type"] == "result"
        && v["is_error"].as_bool().unwrap_or(false)
        && (v["startup_failure_reason"] == "resume_target_not_found"
            || result_error(v).contains("No conversation found"))
}

/// How much of a tool's answer the chat keeps.
const ANSWER_CHARS: usize = 600;
/// More of a search: its addresses are fine to open later (M10).
const SEARCH_CHARS: usize = 12_000;

fn result_text(content: &Value, most: usize) -> Option<String> {
    let t = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    (!t.is_empty()).then(|| t.chars().take(most).collect())
}

/// The models the signed-in Claude Code offers, as its own menu shows them
/// (plan M9 3.6). It answers an `initialize` control request without calling a
/// model. The answer also has an account part: only `models` is read, and
/// nothing is logged (RULES 5).
pub fn list_models(bin: &std::path::Path, workdir: &std::path::Path) -> AgentResult<Value> {
    std::fs::create_dir_all(workdir)?;
    let mut child = crate::command(bin)
        .current_dir(workdir)
        .args(["-p", "--input-format", "stream-json"])
        .args(["--output-format", "stream-json", "--verbose"])
        .args(["--strict-mcp-config", "--mcp-config"])
        .arg(r#"{"mcpServers":{}}"#)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AgentError::Spawn(bin.display().to_string(), e))?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let rx = line_reader(child.stdout.take().expect("piped stdout"));
    let ask = json!({"type": "control_request", "request_id": "models",
        "request": {"subtype": "initialize"}});
    let _ = writeln!(stdin, "{ask}").and_then(|_| stdin.flush());
    let end = std::time::Instant::now() + Duration::from_secs(30);
    let answer = loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => {
                let Ok(mut v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v["type"] == "control_response" {
                    break Ok(v["response"]["response"]["models"].take());
                }
            }
            Err(RecvTimeoutError::Timeout) => break Err(AgentError::Timeout("claude".into())),
            Err(RecvTimeoutError::Disconnected) => break Err(AgentError::Exited("claude".into())),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    answer
}

impl ClaudeDriver {
    pub fn start(cfg: SessionConfig) -> AgentResult<Self> {
        std::fs::create_dir_all(&cfg.workdir)?;
        let mcp_cfg = cfg.workdir.join(".framehand-mcp.json");
        let mut servers = json!({"mcpServers": {MCP_SERVER_NAME: {
            "type": "stdio",
            "command": cfg.mcp_command,
            "args": cfg.mcp_args,
        }}});
        for r in &cfg.remote {
            servers["mcpServers"][r.name.as_str()] = json!({"type": "http", "url": r.url});
        }
        std::fs::write(
            &mcp_cfg,
            serde_json::to_vec_pretty(&servers).unwrap_or_default(),
        )?;
        let mut child = crate::command(&cfg.bin)
            .current_dir(&cfg.workdir)
            .args(args(&cfg, &mcp_cfg))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AgentError::Spawn(cfg.bin.display().to_string(), e))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let rx = line_reader(child.stdout.take().expect("piped stdout"));
        Ok(Self {
            cfg,
            child: Arc::new(Mutex::new(child)),
            stdin,
            rx,
            tool_names: HashMap::new(),
            started: false,
            turn_timeout: Duration::from_secs(30 * 60),
        })
    }

    pub(crate) fn map(&mut self, v: &Value, out: &mut Vec<AgentEvent>) -> bool {
        map_line(v, &mut self.tool_names, &mut self.started, out)
    }
}

/// One stream-json line to events. Returns true at the end of a turn.
pub(crate) fn map_line(
    v: &Value,
    tool_names: &mut HashMap<String, String>,
    started: &mut bool,
    out: &mut Vec<AgentEvent>,
) -> bool {
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            if !*started {
                *started = true;
                out.push(AgentEvent::Started {
                    session_id: v["session_id"].as_str().map(String::from),
                    model: v["model"].as_str().map(String::from),
                    tools: v["tools"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|t| t.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default(),
                });
            }
        }
        Some("assistant") => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => {
                        let t = block["text"].as_str().unwrap_or_default();
                        if !t.trim().is_empty() {
                            out.push(AgentEvent::Text {
                                text: t.to_string(),
                            });
                        }
                    }
                    Some("tool_use") => {
                        let raw = block["name"].as_str().unwrap_or_default().to_string();
                        let (name, fh) = match framehand_tool(&raw) {
                            Some(n) => (n.to_string(), true),
                            None => (raw.clone(), false),
                        };
                        if let Some(id) = block["id"].as_str() {
                            tool_names.insert(id.to_string(), name.clone());
                        }
                        out.push(AgentEvent::ToolCall {
                            name,
                            framehand: fh,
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
                        .and_then(|id| tool_names.get(id).cloned());
                    let most = if name.as_deref() == Some("WebSearch") {
                        SEARCH_CHARS
                    } else {
                        ANSWER_CHARS
                    };
                    out.push(AgentEvent::ToolResult {
                        name,
                        ok: !block["is_error"].as_bool().unwrap_or(false),
                        text: result_text(&block["content"], most),
                    });
                }
            }
        }
        Some("result") => {
            if v["is_error"].as_bool().unwrap_or(false) {
                out.push(AgentEvent::Error {
                    message: result_error(v),
                });
            }
            let mut usage = v["usage"].clone();
            if let (Some(u), Some(cost)) = (usage.as_object_mut(), v.get("total_cost_usd")) {
                u.insert("total_cost_usd".into(), cost.clone());
            }
            out.push(AgentEvent::TurnDone {
                usage: (!usage.is_null()).then_some(usage),
            });
            return true;
        }
        _ => {}
    }
    false
}

/// The answer to one control request from Claude Code. `can_use_tool` is
/// allowed only for a remote server's tool the user OKs (or pre-approved), and
/// a question to the user comes back with their answers. Any other request is
/// refused.
pub(crate) fn permission(cfg: &SessionConfig, v: &Value) -> (Value, Option<AgentEvent>) {
    let id = v["request_id"].clone();
    let req = &v["request"];
    if req["subtype"] != "can_use_tool" {
        return (
            json!({"type": "control_response", "response": {"subtype": "error",
                "request_id": id, "error": "not supported by Framehand"}}),
            None,
        );
    }
    let tool = req["tool_name"].as_str().unwrap_or_default();
    let input = &req["input"];
    if let (ASK_TOOL, Some(asker)) = (tool, &cfg.asker) {
        let decision = match (asker.0)(&input["questions"]) {
            Some(answers) => json!({"behavior": "allow", "updatedInput":
                {"questions": input["questions"], "answers": answers}}),
            None => json!({"behavior": "deny", "message": "The user didn't answer."}),
        };
        let reply = json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": id, "response": decision}});
        return (reply, None);
    }
    let ok = cfg.approve(tool, input).unwrap_or(false);
    let decision = if ok {
        json!({"behavior": "allow", "updatedInput": input})
    } else {
        json!({"behavior": "deny", "message": "Framehand didn't allow this tool. Use Framehand's tools."})
    };
    (
        json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": id, "response": decision}}),
        Some(AgentEvent::ApprovalRequested {
            what: tool.to_string(),
            approved: ok,
        }),
    )
}

impl Driver for ClaudeDriver {
    fn send(&mut self, prompt: &str, on_event: &mut dyn FnMut(AgentEvent)) -> AgentResult<()> {
        let line = json!({"type": "user", "message": {"role": "user",
            "content": [{"type": "text", "text": prompt}]}})
        .to_string();
        log_line(&self.cfg.raw_log, ">>", &line);
        let sent = writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush());
        // A CLI that couldn't resume is gone already, but said why.
        if sent.is_err() && (self.cfg.resume.is_none() || self.started) {
            return Err(AgentError::Exited("claude".into()));
        }
        loop {
            let line = match self.rx.recv_timeout(self.turn_timeout) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => return Err(AgentError::Timeout("claude".into())),
                // Resuming can also end with only a line on stderr.
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(if self.cfg.resume.is_some() && !self.started {
                        AgentError::SessionGone
                    } else {
                        AgentError::Exited("claude".into())
                    })
                }
            };
            log_line(&self.cfg.raw_log, "<<", &line);
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if self.cfg.resume.is_some() && !self.started && session_gone(&v) {
                return Err(AgentError::SessionGone);
            }
            if v["type"] == "control_request" {
                let (reply, ev) = permission(&self.cfg, &v);
                if let Some(e) = ev {
                    on_event(e);
                }
                let reply = reply.to_string();
                log_line(&self.cfg.raw_log, ">>", &reply);
                writeln!(self.stdin, "{reply}").map_err(|_| AgentError::Exited("claude".into()))?;
                self.stdin
                    .flush()
                    .map_err(|_| AgentError::Exited("claude".into()))?;
                continue;
            }
            let mut evs = Vec::new();
            let done = self.map(&v, &mut evs);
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

impl Drop for ClaudeDriver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SessionConfig {
        SessionConfig {
            bin: "claude".into(),
            workdir: ".".into(),
            mcp_command: "framehand".into(),
            mcp_args: vec![],
            model: Some("sonnet".into()),
            effort: Some("high".into()),
            resume: Some("abc".into()),
            system_prompt: "You edit video vid_1.".into(),
            raw_log: None,
            remote: vec![],
            approver: None,
            web: true,
            asker: Some(crate::Asker(Arc::new(|q| {
                (q[0]["question"] == "How long?").then(|| json!({"How long?": "15 seconds"}))
            }))),
        }
    }

    #[test]
    fn never_bare_and_only_framehand_tools() {
        let a = args(&cfg(), std::path::Path::new("m.json"));
        assert!(!a.iter().any(|x| x == "--bare"));
        let i = a.iter().position(|x| x == "--allowedTools").unwrap();
        assert_eq!(a[i + 1], "mcp__framehand,WebSearch");
        assert!(a.iter().any(|x| x == "--strict-mcp-config"));
        // Exactly these of Claude Code's own tools: no Read, no WebFetch.
        assert!(a
            .windows(2)
            .any(|w| w == ["--tools", "WebSearch,AskUserQuestion"]));
        let m = a.iter().position(|x| x == "--model").unwrap();
        assert_eq!(a[m + 1], "sonnet");
        assert!(a.windows(2).any(|w| w == ["--effort", "high"]));
        assert!(a.windows(2).any(|w| w == ["--resume", "abc"]));
    }

    #[test]
    fn without_the_internet_there_is_no_search() {
        let mut c = cfg();
        c.web = false;
        c.asker = None;
        let a = args(&c, std::path::Path::new("m.json"));
        assert!(a.windows(2).any(|w| w == ["--tools", ""]));
        assert!(!a.iter().any(|x| x.contains("WebSearch")));
    }

    #[test]
    fn questions_go_to_the_user() {
        let ask = |q: &str| {
            let questions = json!([{"question": q, "header": "Length", "options": []}]);
            let v = json!({"type": "control_request", "request_id": "r1", "request":
                {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": questions}}});
            permission(&cfg(), &v).0["response"]["response"].clone()
        };
        let yes = ask("How long?");
        assert_eq!(yes["behavior"], "allow");
        assert_eq!(yes["updatedInput"]["answers"]["How long?"], "15 seconds");
        assert_eq!(yes["updatedInput"]["questions"][0]["header"], "Length");
        assert_eq!(ask("Stopped?")["behavior"], "deny");
    }

    #[test]
    fn knows_a_missing_session_from_other_errors() {
        // As Claude Code 2.1 answers.
        assert!(session_gone(&json!({"type": "result",
            "subtype": "error_during_execution", "is_error": true,
            "errors": ["No conversation found with session ID: x"]})));
        let limit = json!({"type": "result", "is_error": true, "result": "usage limit reached"});
        assert!(!session_gone(&limit));
        assert_eq!(result_error(&limit), "usage limit reached");
    }

    #[test]
    fn maps_stream_json() {
        let (mut names, mut started, mut out) = (HashMap::new(), false, vec![]);
        let mut m =
            |v: Value, out: &mut Vec<AgentEvent>| map_line(&v, &mut names, &mut started, out);
        m(
            json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"Adding a title."},
            {"type":"tool_use","id":"t1","name":"mcp__framehand__text_add","input":{"text":"Hi"}},
            {"type":"tool_use","id":"t2","name":"Bash","input":{}}]}}),
            &mut out,
        );
        m(
            json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"t1","is_error":false,"content":[{"type":"text","text":"ok, rev 2"}]}]}}),
            &mut out,
        );
        let done = m(
            json!({"type":"result","is_error":false,"usage":{"input_tokens":3},"total_cost_usd":0.01}),
            &mut out,
        );
        assert!(done);
        assert_eq!(
            out[1],
            AgentEvent::ToolCall {
                name: "text_add".into(),
                framehand: true,
                input: json!({"text":"Hi"})
            }
        );
        assert!(matches!(
            &out[2],
            AgentEvent::ToolCall {
                framehand: false,
                ..
            }
        ));
        assert_eq!(
            out[3],
            AgentEvent::ToolResult {
                name: Some("text_add".into()),
                ok: true,
                text: Some("ok, rev 2".into())
            }
        );
        assert!(
            matches!(&out[4], AgentEvent::TurnDone { usage: Some(u) } if u["total_cost_usd"] == 0.01)
        );
    }
}
