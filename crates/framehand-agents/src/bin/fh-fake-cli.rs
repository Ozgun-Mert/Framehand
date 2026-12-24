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

/// The messages of a session, kept in the working folder like the real CLIs
/// keep theirs, so a later process can go on with it.
struct Memory(std::path::PathBuf);

impl Memory {
    fn of(id: &str) -> Self {
        Self(format!("fake-session-{id}.txt").into())
    }
    fn exists(&self) -> bool {
        self.0.is_file()
    }
    fn count(&self) -> usize {
        std::fs::read_to_string(&self.0)
            .map(|t| t.lines().count())
            .unwrap_or(0)
    }
    fn add(&self, prompt: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)
            .unwrap();
        writeln!(f, "{}", prompt.replace('\n', " ")).unwrap();
    }
}

fn new_id() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("s{}-{t}", std::process::id())
}

/// What the agent knew when it got a message, for the tests to check.
fn recall(before: usize, effort: &str, prompt: &str) -> String {
    let mut t = format!("I remember {before} message(s), effort {effort}.");
    for (mark, says) in [
        ("[You are taking over this chat", "I got a summary."),
        ("[Since your last turn", "I got news."),
        (
            "[The project's memory or settings changed",
            "Memory changed.",
        ),
    ] {
        if prompt.contains(mark) {
            t.push_str(&format!(" {says}"));
        }
    }
    t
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
    asking(lines, tool, input)["behavior"] == "allow"
}

/// The same, with the whole answer.
fn asking(
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
    tool: &str,
    input: Value,
) -> Value {
    out(
        json!({"type":"control_request","request_id":format!("req-{tool}"),"request":{"subtype":"can_use_tool","tool_name":tool,"input":input,"permission_suggestions":[]}}),
    );
    let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap_or(Value::Null);
    assert_eq!(reply["type"], "control_response");
    assert_eq!(reply["response"]["request_id"], format!("req-{tool}"));
    reply["response"]["response"].clone()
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
    // `Framehand` asks for the models without starting a session.
    if arg("--tools").is_none() {
        let line = std::io::stdin().lock().lines().next().unwrap().unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["request"]["subtype"], "initialize");
        out(json!({"type": "system", "subtype": "status"}));
        let efforts = json!(["low", "medium", "high"]);
        out(
            json!({"type": "control_response", "response": {"subtype": "success", "request_id": v["request_id"], "response": {
            "account": {"email": "someone@example.com"},
            "models": [
                {"value": "default", "displayName": "Default (recommended)", "description": "Use the default model (currently Fake Large 2.1)", "supportedEffortLevels": efforts},
                {"value": "fake-large", "displayName": "Fake Large", "description": "Fake Large 2.1 · For complex work", "supportedEffortLevels": efforts},
                {"value": "fake-small", "displayName": "Fake Small", "description": "Fake Small 2.0 · Fastest"},
                {"value": "fake-old", "displayName": "Fake Large 1.9", "description": "Older", "overflow": true}
            ]}}}),
        );
        return;
    }
    // The real CLI would otherwise let the agent run commands or read files.
    let own = arg("--tools").unwrap();
    for t in own.split(',').filter(|t| !t.is_empty()) {
        assert!(["WebSearch", "AskUserQuestion"].contains(&t), "{t} is on");
    }
    let cfg: Value =
        serde_json::from_slice(&std::fs::read(arg("--mcp-config").expect("--mcp-config")).unwrap())
            .unwrap();
    let srv = &cfg["mcpServers"]["framehand"];
    let sargs: Vec<String> = serde_json::from_value(srv["args"].clone()).unwrap();
    let resumed = arg("--resume");
    let id = resumed.clone().unwrap_or_else(new_id);
    let memory = Memory::of(&id);
    if resumed.is_some() && !memory.exists() {
        // As Claude Code 2.1 answers.
        out(
            json!({"type":"result","subtype":"error_during_execution","is_error":true,"session_id":id,"errors":[format!("No conversation found with session ID: {id}")],"startup_failure_reason":"resume_target_not_found"}),
        );
        std::process::exit(1);
    }
    let effort = arg("--effort").unwrap_or_else(|| "default".into());
    let untitled = arg("--append-system-prompt").is_some_and(|p| p.contains("video_rename"));
    let mut mcp = Mcp::spawn(srv["command"].as_str().unwrap(), &sargs);
    let tools = mcp.call("tools/list", json!({}));
    let mut names = vec!["Read".to_string()];
    for t in tools["tools"].as_array().unwrap() {
        names.push(format!("mcp__framehand__{}", t["name"].as_str().unwrap()));
    }
    let video = video_in(&arg("--append-system-prompt").unwrap_or_default());
    let model = arg("--model").unwrap_or_else(|| "fake-default".into());
    out(json!({"type":"system","subtype":"init","session_id":id,"model":model,"tools":names}));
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
        if title_of(&prompt) == "crash please" {
            std::process::exit(3);
        }
        let before = memory.count();
        memory.add(&prompt);
        out(
            json!({"type":"assistant","message":{"content":[{"type":"text","text":recall(before, &effort, &prompt)}]}}),
        );
        if title_of(&prompt) == "wait please" {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        if untitled && turn == 0 {
            mcp.tool(
                "video_rename",
                json!({"video": video, "name": "A short title"}),
            );
        }
        // Built-in tools are refused whatever the agent tries.
        assert!(
            !ask(&mut lines, "Bash", json!({"command": "ls"})),
            "Bash must be refused"
        );
        if prompt.contains("ask me") {
            // A question with Claude Code's own tool.
            let questions = json!([{"question": "How long?", "header": "Length", "multiSelect": false,
                "options": [{"label": "15 s", "description": ""}, {"label": "30 s", "description": ""}]}]);
            let a = asking(
                &mut lines,
                "AskUserQuestion",
                json!({"questions": questions}),
            );
            let picked = a["updatedInput"]["answers"]["How long?"]
                .as_str()
                .unwrap_or("nothing");
            let text = format!("You picked {picked}.");
            out(json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}}));
        }
        if let Some(folder) = prompt.split("look at ").nth(1) {
            let (ok, text) = mcp.tool("files_list", json!({"folder": folder.trim()}));
            let text = format!("{ok}: {text}");
            out(json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}}));
        }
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
    let mut thread = String::new();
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
            Some("model/list") => out(json!({"id": id, "result": {"data": [
                    {"id": "fake-model-a", "model": "fake-model-a", "displayName": "Fake A 6", "description": "Newest", "hidden": false, "isDefault": true,
                     "defaultReasoningEffort": "low", "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": ""}, {"reasoningEffort": "high", "description": ""}]},
                    {"id": "fake-model-b", "model": "fake-model-b", "displayName": "Fake B 5", "description": "Older", "hidden": false, "isDefault": false,
                     "upgrade": "fake-model-a", "defaultReasoningEffort": "low", "supportedReasoningEfforts": []}
                ], "nextCursor": null}})),
            Some("thread/resume")
                if !Memory::of(v["params"]["threadId"].as_str().unwrap()).exists() =>
            {
                out(
                    json!({"id": id, "error": {"code": -32600, "message": format!("no rollout found for thread id {}", v["params"]["threadId"].as_str().unwrap())}}),
                )
            }
            Some("thread/start") | Some("thread/resume") => {
                thread = v["params"]["threadId"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(new_id);
                video = video_in(v["params"]["developerInstructions"].as_str().unwrap_or(""));
                assert_eq!(v["params"]["sandbox"], "read-only");
                assert_eq!(v["params"]["approvalPolicy"], "untrusted");
                mcp = Some(Mcp::spawn(&command, &sargs));
                out(json!({"id": id, "result": {"thread": {"id": thread}}}));
            }
            Some("turn/start") => {
                let prompt = v["params"]["input"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                out(json!({"id": id, "result": {"turn": {"id": "turn_1"}}}));
                let memory = Memory::of(&thread);
                let before = memory.count();
                memory.add(&prompt);
                let effort = v["params"]["effort"].as_str().unwrap_or("default");
                out(
                    json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "text": recall(before, effort, &prompt)}}}),
                );
                if title_of(&prompt) == "wait please" {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
                // Codex asks before an MCP tool runs; only Framehand's may,
                // and a server's own questions are never answered yes.
                for (server, kind, want) in [
                    ("framehand", "mcp_tool_call", "accept"),
                    ("stranger", "mcp_tool_call", "decline"),
                    ("framehand", "something_else", "decline"),
                ] {
                    out(
                        json!({"id": 800, "method": "mcpServer/elicitation/request", "params": {"threadId": thread, "turnId": "turn_1", "serverName": server, "mode": "form", "message": "Allow it?", "requestedSchema": {"type": "object", "properties": {}}, "_meta": {"codex_approval_kind": kind, "tool_title": "text_add"}}}),
                    );
                    let r: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                    assert_eq!(r["result"]["action"], want, "{server} {kind}");
                }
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
                    json!({"id": 900, "method": "mcpServer/elicitation/request", "params": {"serverName": "higgsfield", "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "generate_video", "tool_params": {"prompt": "a red fox at dawn"}}}}),
                );
            }
            None if v["id"] == json!(900) && pending_approval.take().is_some() => {
                let decision = v["result"]["decision"]
                    .as_str()
                    .or(v["result"]["action"].as_str())
                    .unwrap_or("?")
                    .to_string();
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
