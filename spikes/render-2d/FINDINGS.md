# Spike (d): text and SVG with resvg and vello

**Question.** Can Framehand draw code-made characters (SVG) and titles well,
and which renderer should the compositor use (plan P13)?

**What it does.** Renders `assets/character.svg` (a small SVG character plus two
lines of text) at 1280x720 with **resvg** (CPU) and with **vello** (GPU, via
`vello_svg`), and draws native vello glyphs from the bundled Inter font. Prints
timings and the pixel difference, and writes `resvg.png`, `vello-svg.png`,
`vello-text.png`.

## Results

Cloud container. There is no GPU, so vello ran on Mesa's software Vulkan
(llvmpipe); its times here say nothing about a real GPU.

| Renderer | Time per 1280x720 frame |
|---|---|
| resvg (CPU), SVG + text | 5.6 ms |
| vello on llvmpipe, same SVG | 110 ms (software GPU) |
| vello on llvmpipe, native text | 6.6 ms |
| resvg vs vello, mean pixel difference | 0.11 of 255 |

Both outputs look the same by eye. Text comes from one embedded font, so it
doesn't depend on which fonts a machine has.

## Choice

- **vello for the compositor** (preview and export), on the same wgpu device
  as the preview. It keeps titles, captions and characters on the GPU next to
  video frames, which the one-compositor rule (P10) needs.
- **resvg as the CPU reference** for golden-frame tests in CI (no GPU there)
  and as a fallback renderer. The two agree to within 0.11/255, so golden
  tests can compare against resvg with a small tolerance.
- **Text layout with a real shaper** (parley) in M1; the spike only used
  advance widths, which skips kerning and ligatures.
- Always embed project fonts (style kit) and never fall back to system fonts,
  so renders match across machines.

Waiting on your PC: vello timings on your GPU (`fh-spike-render out`).

Caveat: `vello_svg` 0.12 uses `usvg` 0.48 while `resvg` 0.51 uses `usvg` 0.51,
so the two parse SVG with different versions. M1 should pin one.
