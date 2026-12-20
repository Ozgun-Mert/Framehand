# Framehand

A desktop video editor built to be driven by LLM agents.

Framehand lets Claude (through Claude Code) and OpenAI models (through Codex)
edit videos for you. The agent builds a structured, editable timeline from your
footage, code-drawn graphics, images, voice and music, and Framehand renders it
the same way every time. Project memory (characters, style kit, editing style,
story facts) keeps a series consistent from video to video, and a full manual
editor lets you finish anything by hand.

- Desktop app: Tauri 2 + Rust core + React UI
- Agents: the official `claude` and `codex` CLIs, signed in by you
- External agents: an MCP server and a `framehand` CLI
- Providers: Anthropic and OpenAI only

## Status

Early development. See `plan/PLAN.md` for the plan and milestones.

## Building

Requires a stable Rust toolchain.

```sh
cargo build --workspace
cargo test --workspace
```

## Contributing

Read `AGENTS.md` and `RULES.md` before changing anything.

## License

Copyright (c) 2026 Özgün Mert Sahin.

Licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE): free for
personal and other non-commercial use; commercial use is not allowed.

The FFmpeg build that ships next to Framehand is a separate program under its
own license (GPL), not covered by Framehand's license.
