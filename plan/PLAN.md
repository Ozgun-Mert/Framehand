# Framehand — Project Plan

> Project plan, kept in the repo under `plan/`. Written 2026-12-18 from the first clarification round.

## 1. One-line idea

A desktop video editor (DaVinci Resolve-style) that is built to be driven by LLM agents (Claude and OpenAI models). The agent doesn't use outside video-generation services, with one exception decided on 2026-12-21: Higgsfield, through the user's own Higgsfield subscription (M7). It **edits**: it builds a structured timeline from footage, code-drawn graphics, images, voice and music. If the model itself can generate images or video clips inside its own plan, it may use that too, and the results become normal media on the timeline. Framehand renders that timeline the same way every time. Consistency comes from stored project memory: characters, style kit, editing style and story facts.

## 2. Decisions so far

| Topic | Decision |
|---|---|
| Core idea | LLMs (Claude and OpenAI models) create videos by editing/composing. **No outside video-generation services** (Runway, Kling…). **Allowed:** if a model can itself make images/video/audio through its own CLI and plan, the agent may use that built-in generation, counted against your plan. **Exception (2026-12-21):** Higgsfield, only with the user's own subscription, through Higgsfield's official MCP server connected to Claude Code or Codex; no API keys, Framehand never sees the Higgsfield login (M7) |
| Video types | All four: edit real footage, motion graphics/explainers, story videos with characters, short-form social |
| Platform | Desktop app |
| Stack | **Tauri 2 + Rust core** (web UI inside Tauri) |
| License/business | Personal tool for now. Framehand is under the **PolyForm Noncommercial License 1.0.0**, copyright Özgün Mert Sahin: non-commercial use only (changed 2026-12-20, see 11.7) |
| Library licenses | **No GPL libraries linked or built into Framehand's own code** (GPL doesn't allow a no-commercial-use rule). Permissive (MIT, Apache-2.0, BSD, Zlib…), MPL-2.0 and dynamically linked LGPL are fine. **Exception:** a GPL FFmpeg build (with x264/x265) may ship as a **separate sidecar program** that Framehand runs, never linked in (see 11.7) |
| Logins / plans | **Drive the official CLIs: Claude Code and Codex CLI only.** You sign in to each one yourself and Framehand never touches tokens |
| Providers | **Anthropic + OpenAI only. No Google/Gemini models** (decided 2026-12-18, see 11.4) |
| External agents | **Yes.** Framehand exposes an **MCP server + `framehand` CLI**, so any agent (Claude Code in a terminal, Cursor…) can drive it. The in-app chat uses the same tools |
| Character visuals | Whatever the chosen model can produce itself through its own plan (SVG/code, built-in image or video generation where the model has it) + code-drawn characters (SVG rigs) + your own art/footage |
| Audio | TTS voiceover, your recorded voice, music & SFX library, auto captions (speech-to-text) |
| What must be consistent | Characters, brand/style kit, editing style, story/world facts. **Anything can be overridden by the prompt** |
| Memory scope | **Per project only** (no global library) |
| Chats | **Project = series/channel, chat = one video** (own timeline) |
| Projects | **Any folder on the PC** can be a project (decided 2026-12-23). Media in it is used in place; Framehand's own files go in a `.framehand` subfolder. Older projects in `Documents\Framehand` keep their layout (M9) |
| Look and feel | **Like Claude Code**: sidebar with projects and videos, a quiet chat, one model menu with version numbers. Dark only, own logo and orange accent (decided 2026-12-23, `plan/M9-UI.md`) |
| Files and internet | The agent may **read** the project folder and any folder you allow, except secrets, and use the web. Downloads ask first (decided 2026-12-24, `plan/M10-AGENT.md`) |
| Planning | **Plan** and **Make** modes in the message box. Plan writes a storyboard you approve before anything changes (decided 2026-12-24) |
| Co-editing | **Live edits + undo**: agent edits the real timeline, each agent step = one undo entry + checkpoint |
| Self-check | **Both**: rule checks always, plus a per-chat "deep check" toggle that renders frames and lets the model look at them |
| Editor MVP | Core timeline + text/captions/keyframes + audio tools + color & effects |
| Build order | **Engine + agent first** → projects/chat screen → full manual editor |

## 3. Problems found and the chosen solutions

| # | Problem | Solution in this plan |
|---|---|---|
| P1 | **Subscription login.** Anthropic's legal page forbids third-party apps from offering Claude.ai login, routing plan credentials for users, or storing Claude.ai tokens. It allows a user signing in to the **unmodified Claude Code binary** with their own subscription. | Framehand only launches the **official, unmodified** `claude` and `codex` binaries that you signed in to. It never reads or stores tokens. Personal use only. If it is ever shared, every user signs in to their own CLIs, or we add API-key mode. Full per-provider findings in **section 11** |
| P2 | **Plan usage.** As of the support page dated 2026-10-30, `claude -p` / Agent SDK usage with a plan login **still draws from your subscription limits**. The earlier change announced for June 15, 2026 is paused. Video agents can burn a lot of usage (vision checks especially) | Token-cheap tools (summaries, not raw dumps). Vision "deep check" is off by default per chat. Show usage/cost hints per chat. Re-check the support page before release because the policy has changed twice in 2026 |
| P3 | Each CLI speaks a different protocol (stream-json, `codex exec --json`/App Server) and has its own approval prompts. One reported issue: `codex exec` auto-cancels MCP tool calls when stdin is closed | A **Driver** layer in Rust with one interface (`start_session`, `send`, `stream events`, `approve`, `stop`). Per CLI: Claude Code via its stream-json mode; Codex via the official **App Server** (`clientInfo.name = "framehand"`). Pre-approve only Framehand's MCP tools in each CLI's config. Spike first (M0) |
| P4 | **Models differ in what they can generate.** Claude outputs text/code only (no images or video). Other models may have built-in image or video generation inside their CLI/plan | A **capability registry** per driver/model: text, vision, image-out, video-out, audio-out. It is detected at runtime from each CLI rather than hard-coded. The harness only offers `generate.image` / `generate.video_clip` when the active model can really do it **through its own CLI and plan**. Otherwise it falls back to SVG/code-drawn art or your assets. Outside generation services are never called |
| P4b | **Built-in video generation is the least consistent source** (faces/outfits drift between clips) and can use a lot of plan quota | Generated clips are treated like any other media: saved into `media/` with the prompt, model and character IDs that made them, so they are reused and never re-generated by accident. Character reference sheets are passed as input when the model accepts them. Deep check compares generated frames to the character sheet and asks before re-generating. The agent shows the estimated plan cost before a batch of generations |
| P4c | Generated files must reach Framehand. A CLI may save them to its own folder or only return a link | Each driver has an "artifact collector" that picks up files the CLI produced (watched output folder or the file paths in its event stream) and imports them into the project. Checked in the M0 spike for each CLI |
| P5 | The models you named (e.g. "astra 6.3") have to come from whatever each CLI currently exposes | The model picker reads the available models from each CLI at runtime. No hard-coded model list |
| P6 | **Video is huge for an LLM context.** An agent can't watch hours of footage | Agents never get raw video. Media is pre-analyzed into text and small images: transcript with word timings, scene cuts, shot descriptions, contact sheets, loudness/silence maps. Tools return compact summaries with IDs |
| P7 | **Consistency drift.** LLMs forget, rephrase and re-invent | Project memory is **structured data with IDs** (characters, style kit, recipes), not prose. Tools take IDs (`character: "mira"`, `style: "brand.caption.default"`), so the agent can't drift on hex codes or fonts. Rule checks flag anything off-kit |
| P8 | "Everything can change if the user says so in the prompt" vs. consistency | Prompt wins for that video. The agent then asks: **"One-off, or update project memory?"** Memory edits are versioned, so old episodes still render the same |
| P9 | Agent and you edit the **same timeline live** → conflicts | One **command/operation log** in the Rust core. UI and agent both send commands. Each agent tool call is an atomic transaction (one undo step). Each agent turn creates a checkpoint. If you edit a clip the agent is about to change, its command fails with a clear "changed by user" error and the agent re-reads the state |
| P10 | **Preview ≠ export** is a classic editor bug, and it breaks consistency | One compositor (wgpu) used for both preview and export. Golden-frame tests: render fixed frames and compare pixels in CI |
| P11 | Showing a GPU-rendered preview inside a Tauri webview is hard | M0 spike: (a) native wgpu child surface placed under/over the webview, vs (b) frames streamed to the webview over a custom protocol/shared memory. Pick by latency |
| P12 | FFmpeg linking on Windows is painful (`ffmpeg-next` link errors are a known issue) | Start with a **bundled FFmpeg/ffprobe sidecar** for decode/encode/probe, which is simpler and good enough for export. Move hot paths (scrubbing decode) to `ffmpeg-next` or GStreamer later if needed |
| P13 | Text, motion graphics and SVG characters need a real 2D renderer in Rust | `vello` (GPU 2D vector) or `resvg` for SVG, `cosmic-text`/`parley` for text layout. Optional Lottie later |
| P14 | Music/SFX licensing | Only use libraries with clear licenses (your own folder, CC0/royalty-free packs). Store the license per asset in the media DB |
| P15 | Long renders and agent turns can block the UI | Job queue in Rust (renders, proxies, transcription, TTS) with progress events; the agent polls job status through tools |

## 4. Architecture

```
┌──────────────────────── Tauri desktop app ────────────────────────┐
│  Web UI (React + TypeScript)                                       │
│   ├─ Home: projects as folders, chats per project (Claude-like)    │
│   ├─ Chat screen: prompt, model picker, live agent log, approvals  │
│   └─ Editor: media bin, preview, timeline, inspector, mixer…       │
│                 ▲ Tauri commands / events                          │
│  Rust core (framehand-core)                                        │
│   ├─ Project store (folders + SQLite index)                        │
│   ├─ Timeline model + command log (undo/redo, checkpoints)         │
│   ├─ Media service (probe, proxies, thumbnails, waveforms)         │
│   ├─ Analysis (whisper STT, scene detect, contact sheets)          │
│   ├─ Compositor (wgpu) + text/vector (vello/resvg, cosmic-text)    │
│   ├─ Encoder/decoder (FFmpeg sidecar → later ffmpeg-next)          │
│   ├─ Audio engine (mix, ducking, loudness)                         │
│   ├─ Memory service (characters, style kit, story, recipes)        │
│   ├─ Validator (rule checks) + deep-check renderer                 │
│   ├─ Job queue                                                     │
│   └─ Agent drivers: claude | codex (+ API-key later)               │
└───────────────┬─────────────────────────────┬─────────────────────┘
                │ MCP (stdio + local HTTP)      │ framehand CLI
        in-app agents (via drivers)     external agents (any MCP client)
```

Rule: **everything goes through the same command API.** UI clicks, the in-app agent and external agents all use the same commands, so anything the UI can do, an agent can do too.

## 5. Data model

### On disk (per project, human-readable, git-friendly)

```
Projects/<project-slug>/
  project.json            # name, default format (fps, resolution, aspect), settings
  memory/
    characters/<id>.json  # name, personality, voice id, look: palette, rig/ref images
    characters/<id>/      # reference sheet images, SVG rig parts
    style-kit.json        # fonts, colors, logo, caption styles, lower-thirds, LUT, intro/outro
    editing-style.json    # pacing, cut rhythm, transition set, music mood, hook structure
    story.md + facts.json # plot so far, locations, props, running jokes, episode list
    recipes/<id>.json     # reusable "how we make an episode/short" step lists
    history/              # versioned snapshots of memory (episodes keep their version)
  media/                  # imported originals (or links to them)
  cache/                  # proxies, thumbnails, waveforms, transcripts, analysis
  videos/<video-id>/
    timeline.json         # the edit (OTIO-inspired), pinned to a memory version
    chat.jsonl            # the chat/agent log that made it
    checkpoints/          # timeline snapshots per agent turn
    renders/              # exports
```

### Timeline (OpenTimelineIO-inspired)
- `Timeline → Stack → Tracks → [Clip | Gap | Transition | Nested]`, like OTIO, so OTIO export/import is possible later.
- Extra item types for agent-made content: `TextClip`, `ShapeClip`/`SvgClip`, `CharacterClip` (references a character ID + pose/expression), `CaptionTrack` (generated from transcript), `AdjustmentClip` (effects/color on everything below).
- Every property can be keyframed (`value | keyframes[{t, v, easing}]`).
- Every object has a stable short ID (`clip_8f2`) so agents can refer to it.
- Times stored as rational frames (`frame / fps`), never floats.

## 6. Agent harness (the "optimized for agents" part)

### 6.1 Tool design (MCP), small and ID-based
Read tools (cheap, compact):
- `project.overview`, `memory.get(kind, id)`, `timeline.summary(video)` (a compact text table of tracks/clips), `timeline.get(range|ids)`
- `media.search(query)`, `media.inspect(id)` → transcript excerpt, scenes, contact-sheet image, loudness
- `render.frames(video, times[])` / `render.contact_sheet(video, range)` → small images for vision models
- `jobs.status(id)`

Write tools (each = one undo step):
- Low level: `clip.add / move / trim / split / delete`, `track.add`, `prop.set / keyframe`, `transition.add`, `effect.add`
- High level (consistency built in): `captions.generate(style_id)`, `cut.remove_silences`, `cut.by_transcript(keep_text)`, `title.add(template_id, text)`, `character.place(id, pose, scene)`, `voice.tts(character_id, text)`, `music.add(mood)` + auto-duck, `recipe.apply(id)`, `format.reframe(9:16)`
- Built-in generation (only when the active model has it, through its own CLI/plan): `generate.image(prompt, character_ids, style_id)`, `generate.video_clip(prompt, character_ids, duration)`. Results are imported into `media/` with their prompt + model recorded
- Memory: `memory.propose_update(...)` (user confirms in UI unless auto-approved)
- Output: `validate.run(video)`, `deep_check.run(video)` (when toggled), `render.export(preset)`

### 6.2 System prompt / modes
- A Framehand system prompt per driver: what the project is, the memory summary, the rules ("use style kit IDs, never raw values unless the user asks", "validate before finishing", "ask one-off vs memory update when the prompt overrides memory").
- **Recipes** per video type: `short-form`, `explainer`, `story-episode`, `footage-edit`. Each is a step list the agent follows (hook → body → CTA; captions on; safe areas…).

### 6.3 Consistency loop
1. Load memory (pinned version) → 2. plan the edit (outline the agent shows in chat) → 3. execute tools → 4. **rule checks** (off-kit fonts/colors, gaps, black frames, audio peaks/loudness, caption safe areas, character IDs exist, durations match the format) → 5. optional **deep check** (render frames + compare to character sheets/style kit with vision) → 6. fix → 7. report + export.

### 6.4 Characters
- Character = JSON card + assets: name, personality, voice (TTS voice id + settings), look (palette, outfit description), and one of: **SVG rig** (parts + poses + mouth shapes for lip-flap), **reference sheet images** (yours, or made by an image-capable model), or **footage**.
- Agents place characters by ID + pose. The renderer composes the same parts every time, which gives perfect visual consistency for code-drawn characters.

## 7. Screens

M9 redesigns these screens; `plan/M9-UI.md` has the details and wins where the two differ.

1. **Home**: Claude-like sidebar. Projects as folders; inside a project, a list of videos (each = one chat). New project / new video.
2. **Chat**: prompt box, model picker (from available CLIs), deep-check toggle, live agent activity (tool calls as readable steps), approvals, small live preview, "Open in editor".
3. **Editor**: media bin, source/program preview, multi-track timeline, inspector (properties/keyframes), audio mixer, color panel, export. The chat panel can dock on the side so you can watch the agent edit live.
4. **Project memory**: characters, style kit, editing style, story/facts, recipes, with version history.
5. **Settings**: connected CLIs (detected install, signed-in status, which models), paths, render presets, TTS/STT engines.

## 8. Milestones

| M | Goal | Done when |
|---|---|---|
| **M0** spikes (1–2 wk) | De-risk: (a) wgpu preview inside Tauri, (b) FFmpeg sidecar decode/encode on Windows, (c) driving `claude` and `codex` headless with an MCP tool and streaming events, and checking which ones can generate images/video inside their plan and where the files land, (d) vello/resvg text+SVG render | Each spike has a tiny working demo + a written choice |
| **M1** engine | Rust core: project store, timeline model, command log/undo, media probe/proxies, compositor, export MP4 | A JSON timeline renders the same frames in preview and export (golden tests) |
| **M2** agent access | MCP server + `framehand` CLI with read/write/render tools | Claude Code **in a terminal** makes a 30 s captioned short from a clip |
| **M3** harness + memory | Memory service, characters (SVG rigs), style kit, recipes, rule checks, deep check, STT (whisper), TTS, music + ducking | Two episodes made in two chats look/sound consistent |
| **M4** app shell | Tauri app: home (projects/videos), chat screen, drivers for 2 CLIs (Claude Code and Codex), model picker, live agent log, checkpoints | You make a video from the chat screen only |
| **M5** manual editor | Timeline UI with trim tools, text/captions/keyframes, audio tools, color & effects, export presets | You can finish/fix any agent video by hand |
| **M6** polish | Performance (proxies, caching, hardware encode picked automatically: NVENC, AMF or Quick Sync with a test encode, CPU fallback, manual override), OTIO export, templates, crash safety/autosave, an installer with FFmpeg and Kokoro included, agents limited to Framehand's tools, checksum-checked downloads, security review | Daily-usable |
| **M7** generation | Higgsfield with the user's own subscription: Higgsfield's MCP server (`https://mcp.higgsfield.ai/mcp`) given to Claude Code or Codex only once the user picks a mode in Settings (not chosen or off: agents make videos with Framehand's own tools; ask: each call waits for the user's Allow in the app; auto: calls run without asking), the user signs in once inside the CLI, `generation_import` brings results into `media/` with prompt, model, source and character ids | An agent makes a clip with Higgsfield and edits it into a video |
| **M8** creator tools | Voice prompts in the chat (whisper), auto vertical 9:16 crop that follows the person, platform export presets (YouTube, TikTok, Instagram: size, length, loudness), search footage by what's said (transcripts) for B-roll | A wide talk clip becomes a captioned vertical short from one spoken request |
| **M9** UI | The app feels like Claude Code: sidebar, quiet chat, model and effort menu read from the CLIs, chats that continue after Stop or a restart, any folder as a project. Details in `plan/M9-UI.md` | You make and find videos without seeing tool names, forms or ids |
| **M10** agent that looks around and plans | Reading files in folders you allow, web search and pages, page screenshots and clips, downloads with your OK, watching a video you play, Plan and Make modes with a storyboard. Details in `plan/M10-AGENT.md` | The agent studies a product's folder and site, plans an ad with you, and makes it after you approve |

## 9. Proposed tech choices (inside Tauri + Rust)

| Area | Choice | Why |
|---|---|---|
| UI | React + TypeScript + Vite inside Tauri 2 | Fastest way to a Claude-like UI; huge component ecosystem |
| Timeline UI | Canvas-based custom component | DOM is too slow for thousands of clips |
| GPU compositor | `wgpu` | Cross-platform GPU; same path for preview + export |
| 2D vector/text | `vello` or `resvg` + `cosmic-text` | SVG characters, titles, captions |
| Decode/encode | FFmpeg sidecar first, `ffmpeg-next` later | Avoid Windows linking pain early. The sidecar may be a GPL build (x264/x265); an in-process `ffmpeg-next` must link an LGPL build without x264/x265 (11.7) |
| Alt engine (backup) | GStreamer Editing Services (Rust bindings) | Ready-made timeline engine if our own is too slow to build |
| STT | `whisper-rs` (whisper.cpp) locally | Free, offline, word timestamps |
| TTS | Pluggable: local (Kokoro/Piper) + cloud (ElevenLabs/OpenAI) via API key | Consistent voice per character. Check each engine's license before linking (Piper's espeak-ng phonemizer is GPL, so Piper only as a separate program, 11.7) |
| Storage | Project folders (JSON) + SQLite index (`rusqlite`) | Human/agent readable + fast search |
| MCP | Rust MCP SDK (`rmcp`), stdio + localhost HTTP | In-app and external agents |
| Agent protocols | Claude Code stream-json (plan login), Codex App Server (plan login) | Use each provider the way its terms allow (section 11) |

## 10. Research: key things in a video editor

### 10.1 What Resolve-class editors have (and what we need)
DaVinci Resolve splits work into **pages**: Media, Cut, Edit, Fusion (motion graphics/VFX), Color, Fairlight (audio), Deliver (export). That's a useful map for our editor, even if we merge pages.

| Area | Key features | Framehand MVP? |
|---|---|---|
| Non-destructive editing | Originals never change; the edit is a list of instructions (EDL) | Yes, the core principle |
| Timeline | Multi-track video/audio, snapping, zoom, markers, track lock/mute/solo, nested timelines (compound clips) | Yes (nested later) |
| Trim tools | **Ripple** (trim and shift the rest, no gaps), **Roll** (move a shared cut point), **Slip** (change source in/out, same position/length), **Slide** (move a clip, neighbors adjust); Resolve has a smart trim tool that switches mode by pointer position | Yes, as commands first, UI later |
| Editing ops | Split/blade, insert/overwrite, 3-point editing, ripple delete, lift/extract, speed change/ramps, freeze frame | Most yes |
| Playback | Frame stepping, J/K/L shuttle, playback resolution, **proxy media** (low-res copies for smooth playback), render cache | Yes (proxies essential for 4K) |
| Text & graphics | Titles, templates, animated captions, lower-thirds, shapes, keyframes with easing curves | Yes |
| Compositing | Opacity, blend modes, transform/crop, masks, chroma key (green screen), adjustment layers | Partly |
| Color | Basic correction (exposure, white balance, saturation), LUTs, scopes (waveform, vectorscope, histogram), color management (Rec.709 for web) | Basic + LUT + scopes |
| Audio | Waveforms, volume keyframes, fades, mixer, EQ/compressor, noise reduction, **ducking**, loudness normalization (LUFS) | Yes |
| Media management | Import, bins, metadata, relink missing media, proxies, thumbnails | Yes |
| Export | Presets (YouTube, Shorts/Reels/TikTok 9:16), codecs H.264/H.265/AV1/ProRes, hardware encode (NVENC/QSV/AMF), queue | Presets + H.264/H.265 first |
| Interchange | EDL/XML/AAF/**OpenTimelineIO** | OTIO later (M6) |
| Technical basics | Timecode, frame rates (23.976/25/29.97/30/60), variable-frame-rate phone footage (convert to constant), color spaces, audio sample rates, safe areas | Must handle VFR + safe areas |

### 10.2 Timeline data model: OpenTimelineIO (OTIO)
- Root `Timeline` → `tracks` is a `Stack` → holds `Track`s → hold `Clip`, `Gap`, `Transition`, nested `Track`/`Stack`.
- **Gaps** shift content inside a track. **Transitions** don't change track length; `in_offset`/`out_offset` say how much media they borrow from neighbors.
- Nested items aren't visible to the parent track's peers.
- Formal spec + JSON serialization exist (`Timeline.1` schema labels), so this is a good base for our `timeline.json` and future export.

### 10.3 AI / agent video editing landscape (late 2026)
- **Descript**: transcript-first editing (edit text → edits video), captions stay synced with cuts; reportedly connectable to Claude over MCP since May 2026.
- **CapCut**: strong auto-captions with styling and many languages; reviewers say they still often need manual fixes.
- **MCP video servers**: Kinocut (ex mcp-video, FFmpeg-based, DSL timeline, ~80+ tools, CLI), free-video-edit-mcp (FFmpeg/ffprobe, LUTs, edit verification), FableCut (browser editor with JSON timeline, MCP + REST), WeftCut (whole timeline exposed over MCP), OpusClip MCP (hosted), ChatCut Desktop (visual timeline + MCP).
- **Key lesson** from the comparison articles: a tool that returns a baked MP4 ends the conversation, while one that returns an **editable timeline** lets the agent keep iterating. That supports Framehand's design: the timeline is the product, and renders are disposable.
- **Our gap vs. them**: none of these put **project memory + consistency checks + a real NLE UI for humans** together. That's Framehand's angle.

### 10.4 Rust engine options
- **GStreamer Editing Services (GES)**: ready-made editing timeline (layers on tracks), cross-platform incl. Windows, Rust bindings (`gstreamer-editing-services` 0.24). Heavier, less idiomatic; use GES ≥1.16 (thread safety).
- **ffmpeg-next**: raw FFmpeg bindings. Full codec control, but timeline/compositing is ours to write. Windows linking issues are common.
- **ez-ffmpeg**: higher-level wrapper with optional wgpu GPU filters.
- **Prior art**: `avio` (FFmpeg engine, immutable timeline + undo/redo, wgpu compositing crate), Gausian (Rust editor: egui + wgpu + GStreamer, GStreamer for proxies, wgpu preview).

### 10.5 Agent CLIs (how Framehand will talk to them)
- **Claude Code**: headless mode (`claude -p`, streaming JSON). `--bare` mode does **not** use the subscription login (API key only), so we must **not** use `--bare` for plan usage. Legal page: OAuth is for plan purchasers; end users may sign in to the unmodified binary. Third-party apps may not offer Claude.ai login or handle its tokens. Plan-login usage of `claude -p` counts against plan limits (support page, 2026-10-30).
- **Codex CLI**: `codex exec` non-interactive mode reuses the saved CLI login (ChatGPT sign-in) by default; `CODEX_API_KEY` also works; fails hard if a required MCP server doesn't start; `codex mcp-server` (experimental) runs Codex as an MCP server; a reported issue with MCP tool approvals in `exec` mode → handle with pre-approved tools/config.
- **ACP (Agent Client Protocol)**: an open protocol from Zed for embedding agents in apps; adapters exist for Claude Code and Codex (community-maintained). An option if the native protocols get messy; decide in the M0 spike.

## 11. Legal & commercial (checked 2026-12-18, not legal advice)

These rules changed several times in 2026. Re-check every source in 11.6 before any release, and before starting a new provider driver.

### 11.1 Summary

| Provider | Personal use via the official CLI on your plan | Selling Framehand to others on users' plans | Ban risk (personal) |
|---|---|---|---|
| **Anthropic (Claude Code)** | **Allowed in practice.** You sign in to the unmodified binary yourself | **No.** Products should use API keys | Low, if usage stays "ordinary, individual" |
| **OpenAI (Codex)** | **Looks allowed.** The App Server is documented for deep integration into your own product | Only via the official **Sign in with ChatGPT** program (preview, client ID needed) or API keys | Low |
| **Google (Gemini)** | **Not used** in Framehand | — | — |

### 11.2 Anthropic
- Official legal page: OAuth is "intended exclusively for purchasers" of the plans. End users may sign in to "the unmodified Claude Code binary with their own Claude subscription." The binary "must not be modified."
- Prohibited for developers: offering "Claude.ai login into their own applications", routing plan credentials "on behalf of their users", and collecting/storing/intermediating Claude.ai tokens.
- Products (incl. Agent SDK) "should use API key authentication."
- Usage (support page dated 2026-10-30): with a plan login, `claude -p`, the Agent SDK and "third-party app usage" still draw from subscription limits. The June 15, 2026 change was paused. Since Oct 7, 2026, Max/Ultra/Team plans include monthly API credits that apply only when you run with an API key from a linked Console org.
- `--bare` mode ignores the plan login (API key only). Don't use it for plan mode.
- **Framehand rule:** spawn the unmodified `claude` binary, never read `~/.claude` credentials, never proxy its traffic, and keep usage human-paced.

### 11.3 OpenAI
- Codex supports two sign-ins: ChatGPT subscription or API key. `codex exec` reuses the saved CLI login.
- The **Codex App Server** is "the interface Codex uses to power rich clients", to "use … when you want a deep integration inside your own product." JetBrains, VS Code and Xcode use it. You identify your client via `clientInfo.name`. Some enterprise integrations may need to be on a "known clients list."
- Auth docs: access tokens are for "trusted scripts, schedulers, and private CI runners". Don't expose Codex execution in untrusted/public environments.
- **Sign in with ChatGPT (SIWC)** is the official way for third-party apps to use a user's plan. It's in preview (third-party sources say it launched around Sept 28–29, 2026), and the developer terms took effect **Nov 4, 2026**. It covers eligible Go, Plus, Pro and Business subscribers, and "app usage counts toward your existing plan limits." Users can set weekly caps per app. Joining needs a client ID request, and it's unclear whether small apps are accepted.
  - SIWC terms: don't "impersonate OpenAI, another application or entity"; tokens only "through OpenAI's supported sign-in flow"; users use their plan "without paying you or upgrading to a paid version of your application." Charging users for plan access is therefore not allowed.
- **Framehand rule:** use the **App Server** (not a reverse-engineered backend) with `clientInfo.name = "framehand"`. Never reuse Codex's OAuth client or tokens directly. For a commercial version, apply for SIWC or use API keys.

### 11.4 Google: excluded
Google/Gemini models are **not part of Framehand** (your decision, 2026-12-18). Reason on record: Gemini CLI terms call third-party access to its services a violation (possible account suspension), there are Dec 2026 user reports of bans for running the official CLI inside other apps, and Gemini CLI is reportedly being replaced by Antigravity CLI, whose terms ban third-party software outright. Don't add a Gemini driver unless this decision is reopened.

### 11.5 Who owns the videos (outputs)
- **OpenAI (consumer terms):** you own the Output, and OpenAI assigns its rights to you; outputs may not be unique. Business terms add no use of outputs to build competing models.
- **Anthropic:** the Commercial (API) terms assign output rights to the customer. Consumer (Pro/Max) terms reportedly have similar language conditioned on compliance, per a third-party summary that I couldn't confirm in Anthropic's own text.
- **Everywhere:** purely AI-generated material may not be protected by copyright (it depends on human authorship and the country). Your own footage, editing choices and prompts strengthen your claim. Music/SFX and your own uploads keep their own licenses (see P14).
- So publishing the videos commercially (YouTube, clients) is generally allowed by both providers. The risk sits in the inputs you use (licensed media, real people's likeness), not the provider terms.

### 11.6 Sources (legal)
- Anthropic legal & compliance: https://code.claude.com/docs/en/legal-and-compliance
- Anthropic Agent SDK with your plan: https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan
- Anthropic commercial terms: https://www.anthropic.com/legal/commercial-terms
- Anthropic consumer terms: https://www.anthropic.com/legal/consumer-terms
- Third-party summary of Claude output IP: https://terms.law/claude-output-ip/
- Codex auth: https://learn.chatgpt.com/docs/auth
- Codex App Server: https://learn.chatgpt.com/docs/app-server
- Sign in with ChatGPT docs: https://learn.chatgpt.com/docs/sign-in-with-chatgpt
- Sign in with ChatGPT terms: https://openai.com/policies/sign-in-with-chatgpt-terms
- OpenAI terms of use: https://openai.com/policies/row-terms-of-use/
- Third-party SIWC write-ups: https://www.buildmvpfast.com/blog/codex-usage-limits-sign-in-with-chatgpt-v0-notion-opencode-2026 , https://enjoy.dev/blog/chatgpt-subscription-other-apps/
- Gemini CLI ToS & privacy: https://github.com/google-gemini/gemini-cli/blob/HEAD/docs/resources/tos-privacy.md
- Gemini CLI ban discussion: https://github.com/google-gemini/gemini-cli/discussions/20632
- Antigravity terms coverage: https://groundtruth.day/news/googles-antigravity-terms-ban-third-party-clients-outright.html
- Gemini CLI → Antigravity transition analysis: https://codenote.net/en/posts/gemini-cli-oss-continuity-license-risk-antigravity/

### 11.7 Framehand's own license (decided 2026-12-20)
- Framehand is under the **PolyForm Noncommercial License 1.0.0**, copyright Özgün Mert Sahin. Personal and other non-commercial use is allowed; selling it or using it commercially is not. This replaced GPL-3.0.
- GPL code can't be combined with a no-commercial-use rule, so **no GPL library is linked or built into Framehand's own code**, in any crate or in the web UI. Permissive licenses, MPL-2.0 and dynamically linked LGPL are fine. Check every new dependency's license before adding it.
- **Exception: separate programs.** A GPL FFmpeg build (with x264/x265 for H.264/H.265 export) may ship as a sidecar program that Framehand starts and talks to over pipes. It is never linked in. The same applies to other GPL tools run as separate programs (for example Piper TTS with espeak-ng).
- If Framehand is ever shared, the FFmpeg download (and any other GPL sidecar) needs its GPL license notice and a link to its source code.
- Videos you make with Framehand are yours; this license covers the software, not its output.
- Not legal advice.

## 12. Open questions for later
- Project name/branding.
- Which TTS engine you want as the default (local free vs. cloud quality).
- Do you want OTIO/Premiere/Resolve XML export, so you can finish videos in Resolve?
- Rough hardware target (your GPU), which affects hardware encoding and preview quality.
- Do you also want an API-key mode later (if you ever share the app)?

## 13. Sources (research)
- Shotcut features: https://shotcut.org/features/
- DaVinci Resolve Edit page: https://www.blackmagicdesign.com/products/davinciresolve/edit
- Non-linear editing (Wikipedia): https://www.wikipedia.org/wiki/Nonlinear_video
- HitFilm trim tools: https://www.manula.com/manuals/fxhome/hitfilm-pro/7/en/topic/refining-your-edit
- Pitivi tour: https://pitivi.org/tour/
- OTIO timeline structure: https://opentimelineio.readthedocs.io/en/v0.15/tutorials/otio-timeline-structure.html
- OTIO core spec: https://sandflow.github.io/otio-core-specification
- OTIO repo: https://github.com/AcademySoftwareFoundation/OpenTimelineIO
- Best video MCP servers 2026: https://www.opus.pro/blog/best-mcp-servers-for-video
- Kinocut: https://github.com/KyaniteLabs/kinocut
- ChatCut FFmpeg MCP: https://chatcut.io/blog/ffmpeg-mcp
- Buffer AI video tools 2026: https://buffer.com/library/ai-video-tools/
- Descript vs CapCut: https://descript.com/blog/article/how-to-use-capcut-to-edit-videos
- GES docs: https://gstreamer.freedesktop.org/documentation/gst-editing-services/
- GES Rust crate: https://docs.rs/gstreamer-editing-services
- avio: https://docs.rs/crate/avio/0.18.0
- ez-ffmpeg: https://docs.rs/crate/ez-ffmpeg/latest
- Gausian editor: https://gitee.com/mirrors_trending/Gausian_native_editor
- Claude Code headless: https://code.claude.com/docs/en/headless
- Claude Code legal & compliance: https://code.claude.com/docs/en/legal-and-compliance
- Agent SDK with your Claude plan: https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan
- Codex non-interactive mode: https://developers.openai.com/codex/noninteractive
- Codex MCP approval issue: https://github.com/openai/codex/issues/24135
- Agent Client Protocol: https://zed.dev/acp
- Claude Code via ACP: https://zed.dev/blog/claude-code-via-acp
