# Trying Framehand

What you can run today, from the Windows build zip (`framehand.exe`,
`fh-render.exe`, `ffmpeg.exe` and `ffprobe.exe` sit together) or from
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
