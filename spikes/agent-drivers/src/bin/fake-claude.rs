//! Test stand-in for `claude -p --input-format stream-json --output-format stream-json`.
//! It reads the MCP config, really calls the Framehand server, writes a PNG and
//! prints the same event shapes the real CLI does.
use serde_json::{json, Value};
use spike_agent_drivers::mcp::Client;
use std::io::BufRead;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    assert!(
        !args.iter().any(|a| a == "--bare"),
        "--bare must never be used"
    );
    let cfg_path = args
        .iter()
        .position(|a| a == "--mcp-config")
        .map(|i| args[i + 1].clone())
        .expect("--mcp-config");
    let cfg: Value = serde_json::from_slice(&std::fs::read(cfg_path)?)?;
    let srv = &cfg["mcpServers"]["framehand"];
    let cmd = srv["command"].as_str().expect("command").to_string();
    let sargs: Vec<String> = serde_json::from_value(srv["args"].clone())?;
    let mut mcp = Client::spawn(cmd.as_ref(), &sargs)?;
    let tools = mcp.call("tools/list", json!({}))?;
    let mut names = vec!["Read".to_string()];
    for t in tools["tools"].as_array().unwrap() {
        names.push(format!("mcp__framehand__{}", t["name"].as_str().unwrap()));
    }
    println!(
        "{}",
        json!({"type":"system","subtype":"init","session_id":"fake-1","model":"fake-model","tools":names,"mcp_servers":[{"name":"framehand","status":"connected"}]})
    );
    for line in std::io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line?)?;
        let prompt = msg["message"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let input = json!({"text": prompt.chars().take(20).collect::<String>(), "start_frame": 0, "duration_frames": 60});
        println!(
            "{}",
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu_1","name":"mcp__framehand__clip_add","input":input}]}})
        );
        let r = mcp.call("tools/call", json!({"name":"clip_add","arguments":input}))?;
        println!(
            "{}",
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","is_error":false,"content":r["content"]}]}})
        );
        std::fs::write("hero.png", b"\x89PNG fake")?;
        let text = format!(
            "{} Saved ./hero.png",
            r["content"][0]["text"].as_str().unwrap_or("")
        );
        println!(
            "{}",
            json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}})
        );
        println!(
            "{}",
            json!({"type":"result","subtype":"success","is_error":false,"result":text,"usage":{"input_tokens":10,"output_tokens":5},"total_cost_usd":0.0})
        );
    }
    Ok(())
}
