# M0 spikes

Small throwaway experiments that test the riskiest parts of the plan before the
real build (plan section 8, M0). Each one has a demo program and a
`FINDINGS.md` with what was measured and the choice it leads to.

| Spike | Plan | Program | Findings |
|---|---|---|---|
| (a) wgpu preview inside Tauri | P11 | `fh-spike-preview` | [tauri-preview/FINDINGS.md](tauri-preview/FINDINGS.md) |
| (b) FFmpeg sidecar decode/encode | P12 | `fh-spike-ffmpeg` | [ffmpeg-sidecar/FINDINGS.md](ffmpeg-sidecar/FINDINGS.md) |
| (c) claude/codex headless + MCP tool | P3, P4, P4c, P5 | `fh-spike-agent`, `fh-spike-mcp` | [agent-drivers/FINDINGS.md](agent-drivers/FINDINGS.md) |
| (d) vello/resvg text + SVG | P13 | `fh-spike-render` | [render-2d/FINDINGS.md](render-2d/FINDINGS.md) |

The spikes are a separate Cargo workspace so their heavy dependencies don't
slow down the main one. They are not part of the product and get deleted or
folded into `crates/` during M1.

## Getting the Windows programs

- From a pull request: the **Spikes** check uploads a `framehand-spikes-windows`
  artifact (on the run's Summary page) with every program plus `ffmpeg.exe`
  and `ffprobe.exe`.
- After merge: each Windows build pre-release under **Releases** contains them too.

Unzip into one folder and run the commands below from a terminal there
(PowerShell: prefix each with `.\`).

## What to run on your PC

1. **Preview** (no plan usage):
   - `fh-spike-preview` (stream mode). Try each size in the menu and note the
     "shown fps" and "render→screen" numbers in the top bar.
   - `fh-spike-preview --native` (native mode). Check whether the toolbar and
     the timeline stay visible on top of the animated preview, and note the fps.
     Resize the window and see if both still line up.
2. **FFmpeg**: `fh-spike-ffmpeg roundtrip`, then
   `fh-spike-ffmpeg probe <a phone video>` and `fh-spike-ffmpeg decode <same file>`.
3. **2D render**: `fh-spike-render out` and look at the three PNGs in `out\`.
   Note the vello timings and which GPU it names.
4. **Agents** (each uses a little of that CLI's plan, once):
   - `fh-spike-agent claude`
   - `fh-spike-agent codex`
   - `fh-spike-agent codex --image` and `fh-spike-agent claude --image`
   Each prints a short report and the path of a `raw.jsonl` log.

Send back the numbers and the four agent reports, and the written choices in
each `FINDINGS.md` get confirmed or changed.

## Building from source

```sh
cd spikes
cargo build --release --workspace
cargo test --workspace
```

Linux needs `libwebkit2gtk-4.1-dev` and friends for the Tauri spike (see
`.github/workflows/spikes.yml`).
