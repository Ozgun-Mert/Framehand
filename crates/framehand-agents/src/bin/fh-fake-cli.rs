//! Test stand-in for the `claude` and `codex` CLIs (built only with the
//! `test-clis` feature). It speaks each CLI's protocol, starts the MCP server
//! it is given and really calls Framehand's tools, like the real CLIs do.
//! `fh-fake-cli mcp ...` serves Framehand's MCP tools itself.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A 1x1 PNG, the "image" the fake agent generates.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

struct Mcp {
    _child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    id: u64,
}

impl Mcp {
    fn spawn(cmd: &str, args: &[String]) -> Self {
        let mut child = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start MCP server");
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut m = Self {
            _child: child,
            stdin,
            out,
            id: 0,
        };
        m.call("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}}));
        writeln!(
            m.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        m
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        )
        .unwrap();
        self.stdin.flush().unwrap();
        loop {
            let mut line = String::new();
            if self.out.read_line(&mut line).unwrap() == 0 {
                panic!("MCP server closed");
            }
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if v["id"] == json!(self.id) {
                return v["result"].clone();
            }
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.call("tools/call", json!({"name": name, "arguments": args}));
        (
            !r["isError"].as_bool().unwrap_or(false),
            r["content"][0]["text"].as_str().unwrap_or("").to_string(),
        )
    }
}

fn video_in(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find(|w| w.starts_with("vid_"))
        .unwrap_or("vid_missing")
        .to_string()
}

/// What the fake agent does with a message: a title with the message's last line.
fn title_of(prompt: &str) -> String {
    prompt
        .lines()
        .last()
        .unwrap_or("")
        .chars()
        .take(30)
        .collect()
}

fn out(v: Value) {
    let mut o = std::io::stdout().lock();
    writeln!(o, "{v}").unwrap();
    o.flush().unwrap();
}

/// Ask Framehand about a tool, like the real CLI does with
/// `--permission-prompt-tool stdio`. True when allowed.
fn ask(
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
    tool: &str,
    input: Value,
) -> bool {
    out(
        json!({"type":"control_request","request_id":format!("req-{tool}"),"request":{"subtype":"can_use_tool","tool_name":tool,"input":input,"permission_suggestions":[]}}),
    );
    let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap_or(Value::Null);
    assert_eq!(reply["type"], "control_response");
    assert_eq!(reply["response"]["request_id"], format!("req-{tool}"));
    reply["response"]["response"]["behavior"] == "allow"
}

fn claude(args: &[String]) {
    assert!(
        !args.iter().any(|a| a == "--bare"),
        "--bare must never be used"
    );
    let arg = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .map(|i| args[i + 1].clone())
    };
    // The real CLI would otherwise let the agent run commands or read files.
    let off = arg("--disallowedTools").expect("--disallowedTools");
    for t in ["Bash", "Read", "Write", "Edit", "WebFetch", "WebSearch"] {
        assert!(off.split(',').any(|x| x == t), "{t} must be disallowed");
    }
    let cfg: Value =
        serde_json::from_slice(&std::fs::read(arg("--mcp-config").expect("--mcp-config")).unwrap())
            .unwrap();
    let srv = &cfg["mcpServers"]["framehand"];
    let sargs: Vec<String> = serde_json::from_value(srv["args"].clone()).unwrap();
    let mut mcp = Mcp::spawn(srv["command"].as_str().unwrap(), &sargs);
    let tools = mcp.call("tools/list", json!({}));
    let mut names = vec!["Read".to_string()];
    for t in tools["tools"].as_array().unwrap() {
        names.push(format!("mcp__framehand__{}", t["name"].as_str().unwrap()));
    }
    let video = video_in(&arg("--append-system-prompt").unwrap_or_default());
    let model = arg("--model").unwrap_or_else(|| "fake-default".into());
    out(
        json!({"type":"system","subtype":"init","session_id":"fake-claude","model":model,"tools":names}),
    );
    assert_eq!(arg("--permission-prompt-tool").as_deref(), Some("stdio"));
    let higgsfield = cfg["mcpServers"]["higgsfield"]["url"].as_str().is_some();
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut turn = 0;
    while let Some(Ok(line)) = lines.next() {
        turn += 1;
        let turn = turn - 1;
        let msg: Value = serde_json::from_str(&line).unwrap();
        let prompt = msg["message"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if prompt.contains("crash please") {
            std::process::exit(3);
        }
        // Built-in tools are refused whatever the agent tries.
        assert!(
            !ask(&mut lines, "Bash", json!({"command": "ls"})),
            "Bash must be refused"
        );
        if prompt.contains("generate") {
            // A tool of the remote generation server: allowed only if it is
            // turned on and the user says yes.
            let gen = json!({"prompt": "a red fox at dawn"});
            let ok = ask(&mut lines, "mcp__higgsfield__generate_video", gen.clone());
            assert!(higgsfield || !ok, "a server that isn't on must be refused");
            let text = if ok {
                "generation allowed"
            } else {
                "generation refused"
            };
            out(json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}}));
        }
        let input = json!({"video": video, "text": title_of(&prompt), "at": 0, "duration": 25});
        out(
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Adding the title."},
            {"type":"tool_use","id":format!("t{turn}"),"name":"mcp__framehand__text_add","input":input}]}}),
        );
        let (ok, text) = mcp.tool("text_add", input);
        out(
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":format!("t{turn}"),"is_error":!ok,"content":[{"type":"text","text":text}]}]}}),
        );
        std::fs::write(format!("made-{turn}.png"), PNG).unwrap();
        out(
            json!({"type":"assistant","message":{"content":[{"type":"text","text":format!("Done. I also saved ./made-{turn}.png")}]}}),
        );
        out(
            json!({"type":"result","subtype":"success","is_error":false,"result":"done","usage":{"input_tokens":120,"output_tokens":40},"total_cost_usd":0.002}),
        );
    }
}

fn toml_lit_value(s: &str) -> String {
    s.trim().trim_matches('\'').to_string()
}

fn codex(args: &[String]) {
    // -c mcp_servers.framehand.command='...'  -c mcp_servers.framehand.args=['a','b']
    let mut command = String::new();
    let mut sargs: Vec<String> = vec![];
    for w in args.windows(2) {
        if w[0] != "-c" {
            continue;
        }
        if let Some(v) = w[1].strip_prefix("mcp_servers.framehand.command=") {
            command = toml_lit_value(v);
        }
        if let Some(v) = w[1].strip_prefix("mcp_servers.framehand.args=") {
            let inner = v.trim().trim_start_matches('[').trim_end_matches(']');
            sargs = inner
                .split("','")
                .map(toml_lit_value)
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    let higgsfield = args
        .iter()
        .any(|a| a == "mcp_servers.higgsfield.url='https://mcp.higgsfield.ai/mcp'");
    let mut mcp: Option<Mcp> = None;
    let mut video = String::from("vid_missing");
    let mut generate = false;
    let mut pending_approval: Option<u64> = None;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    while let Some(Ok(line)) = lines.next() {
        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let id = v["id"].clone();
        match v["method"].as_str() {
            Some("initialize") => {
                assert_eq!(v["params"]["clientInfo"]["name"], "framehand");
                out(json!({"id": id, "result": {"userAgent": "fake-codex"}}));
            }
            Some("model/list") => out(
                json!({"id": id, "result": {"data": [{"id": "fake-model-a"}, {"id": "fake-model-b"}]}}),
            ),
            Some("thread/start") => {
                video = video_in(v["params"]["developerInstructions"].as_str().unwrap_or(""));
                assert_eq!(v["params"]["sandbox"], "read-only");
                assert_eq!(v["params"]["approvalPolicy"], "untrusted");
                mcp = Some(Mcp::spawn(&command, &sargs));
                out(json!({"id": id, "result": {"thread": {"id": "thr_1"}}}));
            }
            Some("turn/start") => {
                let prompt = v["params"]["input"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                out(json!({"id": id, "result": {"turn": {"id": "turn_1"}}}));
                let args =
                    json!({"video": video, "text": title_of(&prompt), "at": 0, "duration": 25});
                out(
                    json!({"method": "item/started", "params": {"item": {"type": "mcpToolCall", "server": "framehand", "tool": "text_add", "arguments": args}}}),
                );
                let (ok, text) = mcp.as_mut().unwrap().tool("text_add", args.clone());
                out(
                    json!({"method": "item/completed", "params": {"item": {"type": "mcpToolCall", "server": "framehand", "tool": "text_add", "arguments": args,
                    "status": if ok { "completed" } else { "failed" }, "error": null, "result": {"content": [{"type": "text", "text": text}]}}}}),
                );
                generate = prompt.contains("generate");
                // Ask to run a shell command: Framehand must decline it.
                pending_approval = Some(900);
                out(
                    json!({"id": 900, "method": "item/commandExecution/requestApproval", "params": {"command": "rm -rf /", "reason": "cleanup"}}),
                );
            }
            None if v["id"] == json!(900) && generate && pending_approval.is_some() => {
                assert_eq!(v["result"]["decision"], "decline");
                generate = false;
                out(
                    json!({"id": 900, "method": "item/mcpToolCall/requestApproval", "params": {"server": "higgsfield", "tool": "generate_video", "arguments": {"prompt": "a red fox at dawn"}}}),
                );
            }
            None if v["id"] == json!(900) && pending_approval.take().is_some() => {
                let decision = v["result"]["decision"].as_str().unwrap_or("?").to_string();
                if !higgsfield {
                    assert_eq!(decision, "decline");
                }
                out(
                    json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "text": format!("Title added; shell request was {decision}.")}}}),
                );
                out(
                    json!({"method": "turn/completed", "params": {"turn": {"id": "turn_1", "status": "completed", "usage": {"input_tokens": 99}}}}),
                );
            }
            _ => {}
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("mcp") => {
            let arg = |k: &str| {
                args.iter()
                    .position(|a| a == k)
                    .map(|i| args[i + 1].clone())
            };
            let root = arg("--project").expect("--project");
            let server = framehand_mcp::FramehandServer::open(
                std::path::Path::new(&root),
                &arg("--session").unwrap_or_default(),
            )
            .unwrap();
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(server.serve_stdio())
                .unwrap();
        }
        Some("--version") => println!("fh-fake-cli 1.0.0"),
        Some("app-server") => codex(&args),
        _ => claude(&args),
    }
}
