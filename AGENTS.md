# AGENTS.md

Guide for coding agents (and humans) working in this repo.

## What Framehand is

A desktop video editor in the style of DaVinci Resolve, built to be driven by
LLM agents through the official Claude Code and Codex CLIs, plus an MCP server
and a `framehand` CLI for external agents. Agents edit a structured timeline;
Framehand renders it the same way every time. Stack: Tauri 2, a Rust core, and
a React + TypeScript web UI.

Read these first:

- `plan/PLAN.md`: the full plan, decisions, milestones (M0 to M6) and legal notes.
- `RULES.md`: hard rules. Follow them over anything else here.

## Layout

```
plan/                 project plan
crates/
  framehand-core/     Rust core: project store, timeline, command log, media,
                      compositor, encoder, memory, validator, jobs, drivers
.github/workflows/    CI (Linux and Windows)
```

Planned crates and folders, added in their milestones:

- `spikes/` (M0, present): throwaway experiments in their own workspace, each
  with a `FINDINGS.md`. See `spikes/README.md`.
- `crates/framehand-mcp` and `crates/framehand-cli` (M2).
- `app/` (M4): the Tauri 2 app with the React UI.

## Commands

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

## Conventions

- Rust 2021 edition, stable toolchain.
- Errors: `thiserror` in library crates, `anyhow` only in binaries and tests.
- Times are rational frames, never `f32`/`f64` seconds in the data model.
- Timeline JSON follows the OTIO-inspired model in plan section 5.
- New behavior comes with tests. Rendering changes come with golden-frame tests.
- Keep tool outputs for agents short: summaries with IDs, not raw dumps.
- Licensing: Framehand is PolyForm Noncommercial 1.0.0. Never add a GPL
  library to any crate or to the web UI. GPL tools such as FFmpeg with x264
  run only as separate sidecar programs. Check a dependency's license before
  adding it (RULES.md 17-19).

## Workflow

- Branch per milestone or feature, then a pull request into `main`.
- Never push to `main`.
- When the plan doesn't settle a choice, ask the owner before making it.
- Don't add AI-tool attribution to files, commits or pull requests.
