//! `framehand`: Framehand's agent tools from a terminal (plan 6.1, M2), and
//! the MCP server for Claude Code and Codex.
//!
//! ```text
//! framehand init --name "My channel" [--in DIR] [--format landscape|vertical|square] [--fps 30]
//! framehand tools [NAME]
//! framehand mcp [--project DIR] [--session NAME]
//! framehand <tool> [--project DIR] [--json '{...}'] [--key value ...]
//! ```
//!
//! Tool arguments come from `--json` and/or `--key value` pairs. A value that
//! parses as JSON (numbers, true/false, arrays, objects, quoted strings) is
//! used as JSON; anything else is a string, so `--at 2.5s` works. A `--key`
//! with no value is `true`. The project defaults to `$FRAMEHAND_PROJECT`, then
//! the current folder.

use framehand_core::project::Project;
use framehand_core::{Author, Format, Rational};
use framehand_tools::{specs, Workspace};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "framehand: edit Framehand projects from a terminal or an agent.

Usage:
  framehand init --name NAME [--in DIR] [--format landscape|vertical|square] [--fps N]
  framehand tools [NAME]            list the tools, or show one tool's arguments
  framehand mcp [--project DIR]     run the MCP server on stdin/stdout
  framehand memory [show|proposals|accept ID|reject ID|commit]
  framehand memory set KIND [--id ID] --file FILE.json   (KIND: character,
                                    style_kit, editing_style, story, facts, recipe)
  framehand <tool> [--project DIR] [--json '{...}'] [--key value ...]

Examples:
  framehand project_overview
  framehand video_create --name \"Launch short\" --format vertical
  framehand text_add --video vid_1a2 --text \"Hello\" --at 0 --duration 2s
  framehand render_frames --video vid_1a2 --times '[\"1s\",\"5s\"]' --out shots

Add Framehand to Claude Code:
  claude mcp add framehand -- framehand mcp --project /path/to/project
Add it to Codex (~/.codex/config.toml):
  [mcp_servers.framehand]
  command = \"framehand\"
  args = [\"mcp\", \"--project\", \"/path/to/project\"]

Options for tools:
  --project DIR   project folder (default: $FRAMEHAND_PROJECT, then the current folder)
  --session NAME  agent session recorded on changes (default: cli)
  --out DIR       where images are saved (default: <project>/cache/cli)
";

/// Parsed command line: the command, the options and positional words.
#[derive(Debug, Default)]
struct Args {
    command: Option<String>,
    opts: Vec<(String, Value)>,
    words: Vec<String>,
}

fn parse_value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
}

fn parse(argv: &[String]) -> Args {
    let mut a = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let w = &argv[i];
        if let Some(key) = w.strip_prefix("--") {
            if let Some((k, v)) = key.split_once('=') {
                a.opts.push((k.to_string(), parse_value(v)));
            } else if i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                a.opts.push((key.to_string(), parse_value(&argv[i + 1])));
                i += 1;
            } else {
                a.opts.push((key.to_string(), Value::Bool(true)));
            }
        } else if a.command.is_none() {
            a.command = Some(w.clone());
        } else {
            a.words.push(w.clone());
        }
        i += 1;
    }
    a
}

impl Args {
    /// Take a CLI-only option out, so it isn't passed to the tool.
    fn take(&mut self, key: &str) -> Option<Value> {
        let pos = self.opts.iter().position(|(k, _)| k == key)?;
        Some(self.opts.remove(pos).1)
    }

    fn take_str(&mut self, key: &str) -> Option<String> {
        self.take(key).map(|v| match v {
            Value::String(s) => s,
            other => other.to_string(),
        })
    }

    /// The tool's arguments: `--json` first, then each `--key value`.
    fn tool_args(&mut self) -> Result<Value, String> {
        let mut map = Map::new();
        if let Some(j) = self.take("json") {
            let j = match j {
                Value::String(s) => serde_json::from_str(&s)
                    .map_err(|e| format!("--json is not valid JSON: {e}"))?,
                v => v,
            };
            match j {
                Value::Object(m) => map.extend(m),
                _ => return Err("--json must be a JSON object".into()),
            }
        }
        for (k, v) in self.opts.drain(..) {
            map.insert(k.replace('-', "_"), v);
        }
        Ok(Value::Object(map))
    }
}

fn project_dir(a: &mut Args) -> PathBuf {
    a.take_str("project")
        .or_else(|| std::env::var("FRAMEHAND_PROJECT").ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn init(mut a: Args) -> Result<String, String> {
    let name = a
        .take_str("name")
        .or_else(|| a.words.first().cloned())
        .ok_or("init needs --name")?;
    let parent = a
        .take_str("in")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let fps = a.take("fps").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
    let (w, h) = match a.take_str("format").as_deref() {
        None | Some("landscape") => (1920, 1080),
        Some("vertical") => (1080, 1920),
        Some("square") => (1080, 1080),
        Some(o) => {
            return Err(format!(
                "unknown format {o} (landscape, vertical or square)"
            ))
        }
    };
    if !(1..=240).contains(&fps) {
        return Err("--fps must be between 1 and 240".into());
    }
    std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let p = Project::create(&parent, &name, Format::new(w, h, Rational::fps(fps)))
        .map_err(|e| e.to_string())?;
    let at = std::fs::canonicalize(p.root()).unwrap_or_else(|_| p.root().to_path_buf());
    Ok(format!(
        "created project \"{name}\" at {} ({w}x{h} {fps}fps)",
        at.display()
    ))
}

fn tools(a: &Args) -> Result<String, String> {
    let all = specs::all();
    match a.words.first() {
        None => {
            let w = all.iter().map(|s| s.name.len()).max().unwrap_or(0);
            Ok(all
                .iter()
                .map(|s| {
                    let mark = if s.read_only { " " } else { "*" };
                    format!("{mark} {:w$}  {}", s.name, s.description)
                })
                .chain(["\n* changes the project (one undo step)".to_string()])
                .collect::<Vec<_>>()
                .join("\n"))
        }
        Some(name) => {
            let s = all
                .iter()
                .find(|s| s.name == name)
                .ok_or_else(|| format!("no tool {name}; see `framehand tools`"))?;
            Ok(format!(
                "{}\n{}\n\narguments (JSON schema):\n{}",
                s.name,
                s.description,
                serde_json::to_string_pretty(&s.schema).unwrap_or_default()
            ))
        }
    }
}

fn mcp(mut a: Args) -> Result<String, String> {
    let root = project_dir(&mut a);
    let session = a.take_str("session").unwrap_or_else(|| "mcp".into());
    let server =
        framehand_mcp::FramehandServer::open(&root, &session).map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(server.serve_stdio())
        .map_err(|e| e.to_string())?;
    Ok(String::new())
}

/// Memory commands, run as you (the user), not as an agent.
fn memory(mut a: Args) -> Result<String, String> {
    let root = project_dir(&mut a);
    let mut ws = Workspace::open(&root, Author::User).map_err(|e| e.to_string())?;
    let sub = a.words.first().cloned().unwrap_or_else(|| "show".into());
    match sub.as_str() {
        "show" => ws
            .call("memory_get", &json!({}))
            .map(|o| o.text)
            .map_err(|e| e.to_string()),
        "proposals" => {
            let list = ws.memory_proposals().map_err(|e| e.to_string())?;
            if list.is_empty() {
                return Ok("no proposals".into());
            }
            Ok(list
                .iter()
                .map(|p| {
                    format!(
                        "{} {:?} {:?} {} by {}: {}",
                        p.id, p.status, p.change.kind, p.change.id, p.by, p.reason
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "accept" | "reject" => {
            let id = a.words.get(1).ok_or("give the proposal id (prop_...)")?;
            ws.memory_decide(id, sub == "accept")
                .map_err(|e| e.to_string())
        }
        "commit" => ws.memory_commit().map_err(|e| e.to_string()),
        "set" => {
            let kind = a
                .words
                .get(1)
                .ok_or("give the kind, e.g. character")?
                .clone();
            let file = a
                .take_str("file")
                .ok_or("give --file with the JSON (or text for story)")?;
            let raw = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
            let value = if kind == "story" {
                Value::String(raw)
            } else {
                serde_json::from_str(&raw).map_err(|e| format!("{file}: {e}"))?
            };
            let mut args = json!({"kind": kind, "value": value, "reason": "set by the user"});
            if let Some(id) = a.take_str("id") {
                args["id"] = json!(id);
            }
            ws.call("memory_propose_update", &args)
                .map(|o| o.text)
                .map_err(|e| e.to_string())
        }
        other => Err(format!("unknown memory command {other}")),
    }
}

fn run_tool(name: &str, mut a: Args) -> Result<String, String> {
    if !specs::all().iter().any(|s| s.name == name) {
        return Err(format!(
            "unknown command or tool `{name}`; see `framehand help` and `framehand tools`"
        ));
    }
    let root = project_dir(&mut a);
    let session = a.take_str("session").unwrap_or_else(|| "cli".into());
    let out_dir = a.take_str("out").map(PathBuf::from);
    let mut args = a.tool_args()?;
    // A background job would die with this process, so exports wait here.
    if name == "render_export" {
        args["wait"] = json!(true);
    }
    let mut ws = Workspace::open(&root, Author::Agent { session })
        .map_err(|e| e.to_string())?
        .with_config(framehand_tools::access::config_dir());
    let out = ws.call(name, &args).map_err(|e| e.to_string())?;
    let mut text = out.text;
    if !out.images.is_empty() {
        let dir = out_dir.unwrap_or_else(|| ws.project().root().join("cache").join("cli"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (i, img) in out.images.iter().enumerate() {
            let path = next_free(&dir, name, i);
            std::fs::write(&path, &img.data).map_err(|e| format!("{}: {e}", path.display()))?;
            text.push_str(&format!("\nimage: {}", path.display()));
        }
    }
    Ok(text)
}

/// `<tool>-<n>.png`, not overwriting earlier images.
fn next_free(dir: &Path, tool: &str, i: usize) -> PathBuf {
    let mut n = i;
    loop {
        let p = dir.join(format!("{tool}-{n}.png"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut a = parse(&argv);
    let result = match a.command.take().as_deref() {
        None | Some("help") | Some("-h") => Ok(HELP.to_string()),
        Some("--version") | Some("version") => {
            Ok(format!("framehand {}", env!("CARGO_PKG_VERSION")))
        }
        Some("init") => init(a),
        Some("tools") => tools(&a),
        Some("mcp") => mcp(a),
        Some("memory") => memory(a),
        Some(tool) => {
            if a.opts.iter().any(|(k, _)| k == "help") {
                tools(&Args {
                    words: vec![tool.to_string()],
                    ..Default::default()
                })
            } else {
                run_tool(tool, a)
            }
        }
    };
    match result {
        Ok(t) => {
            if !t.is_empty() {
                println!("{t}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn values_are_json_when_they_parse() {
        let mut a = parse(&argv(&[
            "text_add",
            "--video",
            "vid_1",
            "--at",
            "0",
            "--duration",
            "2.5s",
            "--position",
            "[0,300]",
            "--fade",
            "--style={\"size\":40}",
        ]));
        assert_eq!(a.command.as_deref(), Some("text_add"));
        let v = a.tool_args().unwrap();
        assert_eq!(v["video"], "vid_1");
        assert_eq!(v["at"], 0);
        assert_eq!(v["duration"], "2.5s");
        assert_eq!(v["position"], json!([0, 300]));
        assert_eq!(v["fade"], true);
        assert_eq!(v["style"]["size"], 40);
    }

    #[test]
    fn json_and_flags_merge() {
        let mut a = parse(&argv(&[
            "clip_add",
            "--json",
            "{\"video\":\"v\",\"at\":5}",
            "--at",
            "7",
            "--source-start",
            "1s",
        ]));
        let v = a.tool_args().unwrap();
        assert_eq!(v["video"], "v");
        assert_eq!(v["at"], 7);
        assert_eq!(v["source_start"], "1s");
    }

    #[test]
    fn cli_options_are_not_tool_args() {
        let mut a = parse(&argv(&[
            "undo",
            "--project",
            "/p",
            "--session",
            "s",
            "--video",
            "v",
        ]));
        assert_eq!(project_dir(&mut a), PathBuf::from("/p"));
        assert_eq!(a.take_str("session").as_deref(), Some("s"));
        assert_eq!(a.tool_args().unwrap(), json!({"video": "v"}));
    }
}
