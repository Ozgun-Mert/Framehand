//! Spike MCP server over stdio. `fh-spike-mcp [--state clips.json]`.
use spike_agent_drivers::mcp::SpikeServer;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let state = args
        .iter()
        .position(|a| a == "--state")
        .and_then(|i| args.get(i + 1))
        .map(Into::into);
    let stdin = std::io::stdin();
    SpikeServer::new(state).serve(stdin.lock(), std::io::stdout().lock())
}
