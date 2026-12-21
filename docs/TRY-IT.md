# Trying Framehand

What you can run today, from the Windows build zip (`framehand-app.exe`,
`framehand.exe`, `fh-render.exe`, `ffmpeg.exe` and `ffprobe.exe` sit together) or from
`cargo build --release`. Rendering needs a GPU; Windows' software adapter
(WARP) is not supported.

## 1. The renderer (M1)

```sh
fh-render info                 # which GPU adapter Framehand uses
fh-render demo demo-project    # builds a small project and exports demo.mp4
```

## 2. The framehand CLI (M2)

```sh
framehand init --name "My channel" --in C:\Videos
set FRAMEHAND_PROJECT=C:\Videos\my-channel
framehand tools                                  # every tool, one line each
framehand tools clip_add                         # one tool's arguments
framehand video_create --name "First short" --format vertical
framehand media_import --path C:\clips\talk.mp4 --license own
framehand timeline_summary --video vid_xxx
framehand render_frames --video vid_xxx --times "[\"1s\",\"5s\"]"
framehand render_export --video vid_xxx --preset h264
```

Each change is one undo step (`framehand undo --video vid_xxx`). Exports land
in `<project>\videos\<id>\renders\`, images from `render_frames` in
`<project>\cache\cli\`.

## 3. Claude Code or Codex in a terminal (the M2 test)

Add Framehand's MCP server once per project:

```sh
claude mcp add framehand -- C:\path\to\framehand.exe mcp --project C:\Videos\my-channel
```

For Codex, add to `~/.codex/config.toml`:

```toml
[mcp_servers.framehand]
command = 'C:\path\to\framehand.exe'
args = ["mcp", "--project", 'C:\Videos\my-channel']
```

Then ask, for example: "Use the framehand tools. Import C:\clips\talk.mp4,
make a 30 second vertical short from it with captions and a title, check a
few frames, and export it."

Captions come from text the agent writes (`captions_add` takes timed
segments). Speech-to-text (whisper) arrives in M3, so for now the agent can
caption what it knows or what you tell it the clip says.

## 4. Project memory, characters, voices and music (M3)

Memory keeps a series consistent: characters, the style kit, editing style,
story, facts and recipes, stored as JSON in `<project>\memory\`. Each change
makes a new version, and every video keeps the version it was made with until
it is moved (`memory_pin`), so old episodes always render the same.

You set memory up yourself (the app's memory screen comes in M4):

```sh
framehand memory set style_kit --file kit.json
framehand memory set character --id blob --file blob.json
framehand memory set recipe --id short --file short.json
framehand memory show
```

When an agent wants to keep a change ("make the brand colour blue from now
on"), it proposes it. You decide:

```sh
framehand memory proposals
framehand memory accept prop_xxx      # or: framehand memory reject prop_xxx
```

Example files are in `docs/examples/`. A character's rig is a set of SVG
layers of the same size, poses that list layers, and mouth shapes
(`closed`, `open`, optional `wide`) for lip-sync.

Agents then use ids: `text_add` and `captions_add` take the kit's styles,
`character_place` draws a character in a pose, `voice_tts` speaks with the
character's voice and moves its mouth, `music_add` lays licensed music under
the video and lowers it under speech, `validate_run` checks against the kit,
and `deep_check_run` shows frames next to the character references.

### Captions (whisper)

`captions_generate` transcribes the video on your PC. The first time, it
downloads the speech model (`ggml-base.bin`, about 148 MB) to
`%LOCALAPPDATA%\Framehand\models`. You can also put the file there yourself.

### Voices (Kokoro)

Kokoro runs as its own program, `kokoro-tts`, because part of it is GPL.
Install it once (it needs Python), and put its two model files,
`kokoro-v1.0.onnx` and `voices-v1.0.bin`, in one folder:

```sh
pip install kokoro-tts
set FRAMEHAND_KOKORO_DIR=C:\kokoro        :: the folder with the model files
```

Framehand runs `kokoro-tts <text file> <out.wav> --voice <voice> --speed <n>`.
If your version takes other arguments, set `FRAMEHAND_KOKORO_ARGS`, for
example `{text_file} {out} --voice {voice} --speed {speed}`.

### Music

Import music with its license and tags, for example
`framehand media_import --path C:\music\calm.mp3 --license "CC0" --tags "[\"music\",\"calm\"]"`.
Music without a license on record is refused.

## 5. The desktop app (M4)

Each Windows build has the app two ways: an installer (`...-setup.exe`) and
`framehand-app.exe` in the zip. Both carry FFmpeg, so nothing else needs
installing for editing. Each pull request's checks also make a debug
installer you can try before merging (under the run's Artifacts).

Before you start, install Claude Code and/or Codex and sign in to each once in
a terminal (`claude`, `codex`). Framehand runs those programs as you; it never
sees your login. Settings shows whether it found them.

1. Open `framehand-app.exe`. Projects live in `Documents\Framehand` (change it
   in Settings).
2. Make a project, then a video in it. The video opens in its chat.
3. Pick Claude Code or Codex and, if you like, a model. Leave the model empty
   for the CLI's default. Type what you want, for example:
   "Make a 6 second title card that says Framehand, orange on black."
4. Each tool call shows in the chat as it runs, and the preview on the right
   updates when the agent changes the video. Drag the slider to look around.
5. After every agent turn Framehand saves a checkpoint. Restore one, or use
   Undo and Redo, to go back.
6. Tick "Deep check" before sending to have the agent look over the finished
   video before it says it's done.
7. When an agent suggests a change to project memory (a character, the style
   kit), it waits on the project page and in the chat's side panel until you
   accept or reject it. Tick "Accept the agent's memory changes without asking
   me" on the project page to skip that.

Stop ends the agent's turn. A turn's usage (cost or tokens, as the CLI reports
it) shows at the end of the turn. Only Framehand's own tools are allowed for
the agent; anything else it asks to do is declined and shown in the chat.

"Open in editor" switches to the manual editor (section 6).

## 6. The manual editor (M5)

Open a video and press "Open in editor". Everything you do there is the same
edit an agent would make, one undo step each, so the agent and you can work
on the same video. "Agent" docks the chat on the right to watch it edit live.

- **Media:** "Import" copies files into the project; type the license first
  (it's recorded with each file). Click a file to see it in the source
  monitor, mark in and out, then "Overwrite" or "Insert" at the playhead on the
  selected track. You can also drag a file onto the timeline.
- **Timeline:** drag a clip to move it (also to another track of the same
  kind), drag an edge to trim it (hold Shift to ripple), click the ruler to
  move the playhead. Ctrl+scroll zooms. H hides a video track, M mutes an
  audio track, L locks a track.
- **Keys:** Space play/pause, J/K/L back/stop/forward, Left/Right one frame
  (Shift: one second), S split at the playhead, Delete (Shift+Delete closes
  the gap), Ctrl+Z / Ctrl+Shift+Z.
- **Inspector:** text, colours, volume, fit, position, scale, rotation and
  opacity. The diamond sets a keyframe at the playhead; once a value has
  keyframes, changing it adds one.
- **Colour:** exposure, contrast, saturation, temperature and tint, LUTs
  (`.cube`, "Import LUT"), blur and vignette on the selected clip. "Add
  adjustment item" grades everything below it for its time span. The
  histogram, waveform and vectorscope follow the playhead.
- **Mixer:** a fader and mute per track.
- **Export:** YouTube 1080p and 4K, Shorts/Reels/TikTok, a small 720p file,
  H.265, a ProRes master and lossless. Exports run in the background; "Show
  in folder" opens the file when it's done.
- **Captions** in the top bar transcribes the video with whisper. The first
  time, it downloads the speech model (about 150 MB), so it needs internet once.
