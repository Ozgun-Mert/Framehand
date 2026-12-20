# Spike (a): wgpu preview inside a Tauri 2 window

**Question.** How should the GPU-rendered preview appear inside the Tauri
webview UI (plan P11)?

Both options from the plan are built into one program:

- **Stream mode** (option b, default): a background thread renders with wgpu
  into an offscreen texture, reads it back, and the webview fetches the newest
  frame as raw RGBA over a custom protocol (`fhframe://`) and draws it into a
  `<canvas>`.
- **Native mode** (option a, `--native`): wgpu renders straight into the
  window. The UI is two child webviews (toolbar on top, timeline below)
  placed around the preview area with Tauri's multi-webview API.

Both draw the same animated test pattern with a sweeping white line, so
dropped frames and tearing are easy to see. Live numbers show in the UI.

## Results

Cloud container: no GPU (software Vulkan) and a virtual X11 display, so
numbers are only a floor.

| Mode | 1280x720 result |
|---|---|
| Stream | works: renderer 58 fps, **shown 28 fps**, render→screen 33 ms, fetch 29 ms per frame, 104 MB/s |
| Native (Linux/X11) | wgpu draws, but **covers the toolbar and timeline webviews** |

So on Linux, a surface on the main window paints over the GTK webviews. On
Windows the webviews are separate child windows (WebView2), which may stay on
top; that is the key thing to check on your PC.

## Choice (to confirm on your PC)

- If native mode on Windows keeps the toolbar and timeline visible and holds
  60 fps: **use native mode for the editor preview**, and stream mode only for
  small previews (the chat screen's live thumbnail).
- If the UI gets covered on Windows too: next step is to render into a
  separate child window placed over the preview area, or keep stream mode and
  send smaller frames (JPEG or half size) to cut the 8 MB per 1080p frame.

Raw RGBA over the custom protocol costs about 3.7 MB per 720p frame and
8.3 MB per 1080p frame, so stream mode at full 1080p 30 fps needs ~250 MB/s
between Rust and the webview. Your PC numbers decide whether that holds.
