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

- M0 spikes: done (`spikes/`).
- M1 engine: timeline model, commands with undo, project store, FFmpeg media
  service and the compositor. Try it with `fh-render demo <folder>`, which
  builds a small project and exports `demo.mp4`.
- M2 agent access: the MCP server and the `framehand` CLI, both over one tool
  layer (`framehand tools` lists them). Add it to Claude Code with
  `claude mcp add framehand -- framehand mcp --project <folder>`.

- M3 harness and memory: versioned project memory (characters with SVG rigs,
  style kit, editing style, story, recipes), rule checks and a deep check,
  speech-to-text with whisper, Kokoro voices with lip-sync, and music that
  ducks under speech.
- M4 app shell: the desktop app (`app/`). Make projects and videos, chat with
  Claude Code or Codex about a video, watch each tool call and a live preview,
  undo or restore checkpoints, and accept or reject memory changes.
- M5 manual editor: timeline with trim tools, source and program monitors with
  playback, inspector with keyframes, colour and effects (LUTs, blur,
  vignette, adjustment items) with scopes, mixer, captions and export presets.
  The Windows installer carries a checksum-checked FFmpeg.
- M6 polish: GPU encoding picked automatically (NVIDIA, AMD or Intel, CPU
  fallback), proxies for smooth playback, templates, OTIO export, crash
  recovery, and an installer that includes FFmpeg and the Kokoro voice. Agents
  started by Framehand only get Framehand's own tools.
- M7 generation: agents can make clips and pictures with Higgsfield using your
  own Higgsfield subscription (you sign in inside Claude Code or Codex) once you
  pick a mode: ask before each generation or generate without asking. Until
  then agents make videos with Framehand's own tools. Results land in the media
  bin with their prompt and model.
- M8 creator tools: speak your chat messages, make a vertical copy that
  follows the person on screen, platform export presets (YouTube, Shorts,
  TikTok, Instagram) with the right size and loudness, and search clips by
  what's said.
- M9 redesign: the app feels like Claude Code. A sidebar with projects and
  videos, a quiet chat whose steps fold into one line, one model and effort
  menu read from the CLIs, conversations that go on after Stop or a restart,
  and any folder on your PC as a project.
- M10: the agent can look around and plan first. It reads the project folder
  and folders you allow (never passwords or keys), searches and reads the web,
  takes pictures and scrolling clips of pages, offers you downloads with their
  source and license, and learns from videos you play. In Plan mode it asks
  questions and writes a storyboard, and nothing changes until you approve it.

`docs/TRY-IT.md` shows what to run, including on Windows.

## Building

Requires a stable Rust toolchain. Running and testing needs `ffmpeg` and
`ffprobe` next to the programs, on `PATH`, or in `FRAMEHAND_FFMPEG_DIR`.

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

The FFmpeg and espeak-ng builds that ship next to Framehand are separate
programs under their own license (GPL), not covered by Framehand's license.
Their notices are in the `licenses/` folder of the installer.
