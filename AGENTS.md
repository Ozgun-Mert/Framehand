# AGENTS.md

Guide for coding agents (and humans) working in this repo.

## What Framehand is

A desktop video editor in the style of DaVinci Resolve, built to be driven by
LLM agents through the official Claude Code and Codex CLIs, plus an MCP server
and a `framehand` CLI for external agents. Agents edit a structured timeline;
Framehand renders it the same way every time. Stack: Tauri 2, a Rust core, and
a React + TypeScript web UI.

Read these first:

- `plan/PLAN.md`: the full plan, decisions, milestones (M0 to M10) and legal notes.
- `plan/M9-UI.md`: the UI redesign (M9) and the decisions behind it.
- `plan/M10-AGENT.md`: files, internet and Plan mode for the agent (M10).
- `RULES.md`: hard rules. Follow them over anything else here.

## Layout

```
plan/                   project plan
crates/
  framehand-core/       model and engine: rational time, timeline, edit
                        commands, transactions with undo/redo and conflict
                        checks, project store (JSON + SQLite index), job queue,
                        agent-friendly summaries
  framehand-media/      FFmpeg sidecar: probe, decode, encode, audio mix,
                        proxies, thumbnails, contact sheets, waveforms
  framehand-render/     compositor (wgpu + vello + parley): one render path for
                        preview and export; `fh-render` demo binary
  framehand-speech/     whisper speech-to-text (built in, model downloaded on
                        first use) and TTS engines run as separate programs
                        (Kokoro)
  framehand-tools/      the agent tools (plan 6.1): names, schemas and one
                        `Workspace::call` used by MCP, the CLI and the app
  framehand-mcp/        MCP server (rmcp, stdio) over framehand-tools
  framehand-cli/        the `framehand` binary: `<tool> --key value`, `init`,
                        `tools`, `mcp`
  framehand-kokoro/     the `framehand-kokoro` voice program: Kokoro on ONNX
                        Runtime, with espeak-ng run as a separate program
  framehand-agents/     drivers for the official Claude Code and Codex CLIs
                        (stream-json and App Server), chat sessions with a
                        checkpoint per turn; `fh-fake-cli` stands in for both
                        in tests (feature `test-clis`)
app/                    the Tauri app: React + TypeScript UI in `src/`, Rust in
                        `src-tauri/` (its own cargo workspace). The app exe is
                        also the MCP server agents start (`framehand-app mcp`)
docs/                   how to try each milestone; docs/examples/ has memory
                        files (a character rig, a style kit, a recipe)
spikes/                 M0 experiments (own workspace), see spikes/README.md
.github/workflows/      CI (Linux and Windows), spikes, Windows builds
packaging/              scripts that fetch the bundled sidecars (FFmpeg, Kokoro,
                        ONNX Runtime, espeak-ng) from official sources, check
                        them against checksums.sha256 and stage the installer
```

M0 to M10 in the plan are built. New work starts with a plan change.

Key ideas in the code:

- Agent tools live in `framehand-tools` only. To add one: a `ToolSpec` in
  `specs.rs` (underscore names, short description, JSON schema) and a branch
  in `Workspace::call`. MCP and the CLI pick it up with no other change.
- Project memory (`framehand-core/src/memory.rs`) is structured, versioned
  data. Videos pin the version they were made with; render through
  `MediaSource::with_memory` with the pinned version. Agents only propose
  memory changes; the user accepts them.
- Every timeline change is a `Command` inside a `Transaction` applied by
  `history::Editor`: atomic, one undo step, items stamped with the revision
  that last changed them. Agents pass the revisions they read (`expect`) and
  get `ChangedSinceRead` if someone edited those items meanwhile.
- `compose::Compositor::render_frame` is the only way frames are drawn, for
  preview and export alike. Golden-frame tests in
  `crates/framehand-render/tests/golden.rs` guard it; run them with
  `UPDATE_GOLDEN=1` after an intended visual change and review the PNGs.
- A project is any folder: `Project::folder()` is the user's folder and
  `Project::root()` is Framehand's own `.framehand` inside it (older projects
  have both in one place). `framehand-core/src/folder.rs` lists the media found
  there; ids come from the path and nothing is written until a file is used.
  Agents can't read outside the folder (`Workspace::fenced`), except in
  folders the user allowed for that project (`access.rs`). Files that look
  like passwords or keys are skipped everywhere.
- A video's conversation is kept in `session.json`: the next message resumes
  the CLI's own session, or starts a new one with a summary when that's gone
  or the CLI changed. Model names and effort levels come from the CLIs
  (`framehand-agents/src/models.rs`); never write one into the code.
- Every agent tool needs words for the chat in `app/src/chat/steps.json`; a
  test in `framehand-tools` fails when one is missing.
- `app/src/dev/pretend.ts` stands in for the Rust side in a browser. CI opens
  every screen with it (`npm run screens`) and keeps the pictures.
- Agents started by Framehand only get Framehand's MCP tools, plus the CLI's
  own web search and question tool: Claude Code starts with exactly those
  built-in tools (`--tools`), and Codex asks before any command, which the
  driver declines. Keep it that way.
- Only the user gives permission. A tool that needs it opens a card
  (`cards.rs`, `asks.rs`): the app shows it in the video's chat and writes the
  answer. Permissions, switches and questions live in the app's settings
  folder, never in a project, and agents outside the app can't ask.
- Plan mode is enforced in `Workspace::call`: only tools marked `read_only`
  (and the few in `plan::allowed_in_plan`) run. A new tool has to be added to
  the list in `tests/looking.rs` or left out of it on purpose.
- Web tools start with `web_` and disappear when the user turns Web off. They
  open public https addresses only (`web.rs`, and the gate in `browser.rs`
  for the PC's own Edge or Chrome), never sign in, and never get past a check
  for people. Framehand has no video downloader; `video_watch` learns from a
  file, or from a link the user plays in a window of its own.
- Higgsfield (M7) is the only outside generation service, and only through
  the user's own subscription: its MCP server is handed to the CLI only once
  the user picks a mode in Settings (until then agents make videos with
  Framehand's own tools), the CLI keeps the sign-in, and each call goes
  through `SessionConfig::approve` (asks the user in the app in "ask" mode,
  runs in "auto" mode). `generation_import` downloads results from public https addresses only.
- Tool arguments never reach paths outside the project: ids are checked
  before they become paths, and only media files are imported.
- Tests that need FFmpeg or a GPU adapter skip with a message when those are
  missing. CI installs FFmpeg and uses a software adapter.

## Commands

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p framehand-agents --features test-clis

# the app (needs Node; on Linux the webkit2gtk 4.1 dev packages)
cd app && npm ci && npm run build && npm test && cd src-tauri && cargo test
cd app && npm run screens   # pictures of every screen; needs Chrome
cd app && npx tauri dev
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
