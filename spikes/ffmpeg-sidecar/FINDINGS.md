# Spike (b): FFmpeg as a sidecar process

**Question.** Can Framehand probe, decode and encode through bundled
`ffmpeg`/`ffprobe` binaries instead of linking FFmpeg (plan P12)?

**What it does.** `Sidecar::locate()` finds the binaries (env
`FRAMEHAND_FFMPEG_DIR`, next to the program, then `PATH`). Probe uses
ffprobe's JSON. Decode pipes raw RGBA frames out of `ffmpeg` with seeking and
scaling. Encode pipes raw RGBA in and writes H.264 MP4 (`libx264`, falls back
to `mpeg4` if a build lacks it). A test frame carries its own frame number as a
bar code, so the round trip checks order and seeking exactly.

## Results

Cloud container (4 vCPU, no GPU), FFmpeg 6.1, 1920x1080:

| Step | Result |
|---|---|
| Encode 240 frames (libx264, veryfast, CRF 16) | 3.7 s, 65 fps |
| Decode 240 frames to RGBA | 1.9 s, 124 fps |
| Frame order after round trip | exact |
| Mean pixel error after round trip | 0.94 of 255 |
| Seek to frame 120 | lands on frame 120 |
| Probe (size, rational fps, codec, VFR hint) | correct |

Windows: the **Spikes** CI job runs the same round trip on `windows-latest`
with FFmpeg from Chocolatey. Your PC run is still wanted for real footage.

## Choice

**Use the sidecar for M1** (probe, proxies, thumbnails, export). It needs no
linking, works the same on Windows and Linux, and is fast enough for export.
Ship `ffmpeg.exe`/`ffprobe.exe` next to the app. Scrubbing decode may need
`ffmpeg-next` later (plan P12); that decision waits for M5.

Notes for M1:
- Frame rate comes back as an exact rational (`30000/1001`), so it maps
  straight onto the plan's rational time.
- Variable-frame-rate phone footage shows up as `r_frame_rate != avg_frame_rate`;
  M1 converts such clips to constant frame rate proxies on import.
- On Windows the child process is started with `CREATE_NO_WINDOW` so no console
  window flashes up.
