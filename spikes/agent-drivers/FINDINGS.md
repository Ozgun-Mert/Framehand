# Spike (c): driving claude and codex headless through a Framehand MCP tool

**Question.** Can Framehand run the official, unmodified `claude` and `codex`
CLIs headless, give them its own MCP tools, stream their events into one
shape, keep approvals under control, and find files they generate
(plan P3, P4, P4c, P5)?

## What was built

- `Driver` trait with one event type (`Started`, `Text`, `ToolCall`,
  `ToolResult`, `ApprovalRequested`, `FileMentioned`, `TurnDone`, `Error`).
- **Claude Code driver**: one long-lived `claude -p --input-format stream-json
  --output-format stream-json --verbose` process per chat, with
  `--mcp-config` (only Framehand's server, `--strict-mcp-config`) and
  `--allowedTools mcp__framehand`. Never `--bare`, never reads `~/.claude`.
- **Codex driver**: `codex app-server` over JSON-RPC, `clientInfo.name =
  "framehand"`, Framehand's server added with `-c mcp_servers.framehand.*`,
  `approvalPolicy: never`, read-only sandbox, `model/list` for the model
  picker. stdin stays open all session (avoids the `codex exec` MCP cancel issue).
  Any approval request that isn't for a Framehand tool is declined.
- `fh-spike-mcp`: a minimal MCP stdio server with `timeline_summary` and
  `clip_add`.
- Artifact collector: new media files in the session folder plus media paths
  named in the event stream.

## Results

| Check | Cloud result |
|---|---|
| MCP server: initialize, tools/list, tools/call | passes (unit test) |
| Claude driver end to end against a stand-in CLI that really calls the MCP server | passes |
| Codex driver end to end against a stand-in app server, including a declined shell approval | passes |
| Artifact collector finds files written to disk and named in text | passes |
| **Real `claude`** | **not run here**: it would spend your plan |
| **Real `codex`** | **not run here**: not installed, and would spend your plan |

The stand-ins follow the documented protocols, but the real CLIs may differ in
details. The `raw.jsonl` log from your runs shows every line both ways, so any
mismatch is quick to fix.

## Findings so far

- **Tool names can't contain dots.** Claude's tool names must match
  `^[a-zA-Z0-9_-]{1,64}$`. The plan's `timeline.summary` becomes
  `timeline_summary` on the wire (shown to Claude as
  `mcp__framehand__timeline_summary`). The plan's grouping stays in the docs.
- One process per chat (Claude) or one thread per chat (Codex) keeps context
  between turns without Framehand storing any tokens.
- Usage per turn: Claude reports tokens and cost in its `result` event; the
  driver passes it on as `TurnDone.usage` for the per-chat usage hint (P2).

## Choice (to confirm with your runs)

- Claude Code: stream-json, one process per chat, as built.
- Codex: App Server, as built. ACP is not needed so far.
- M2 uses the `rmcp` SDK for the real MCP server (stdio and localhost HTTP);
  the hand-written one here was only for the spike.
- Capability registry: decided from what each CLI reports at runtime
  (`init.tools` for Claude, `model/list` for Codex) plus the `--image` probe.

Waiting on your PC: the four `fh-spike-agent` reports (see `../README.md`),
especially whether either CLI can generate an image inside your plan and
where the file lands.
