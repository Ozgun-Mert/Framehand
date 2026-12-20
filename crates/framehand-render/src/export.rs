//! Export a timeline to a video file: render every frame with the
//! compositor, mix the audio with FFmpeg, and encode.

use crate::compose::Compositor;
use crate::source::FrameSource;
use crate::{RenderError, RenderResult};
use framehand_core::media::MediaKind;
use framehand_core::timeline::{Item, Timeline};
use framehand_media::{mix_audio, AudioPiece, Encoder, Preset, Sidecar};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOptions {
    pub preset: Preset,
    /// Render only this frame range (default: the whole timeline).
    #[serde(default)]
    pub range: Option<framehand_core::Range>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            preset: Preset::H264,
            range: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportReport {
    pub path: PathBuf,
    pub frames: u64,
    pub seconds: f64,
    pub codec: String,
    pub render_fps: f64,
}

/// Audio pieces for a timeline: every clip with sound on an unmuted track.
/// Video clips carry their own sound; muting a video track silences it.
/// Volume keyframes are applied from M3 (the audio engine); for now the value
/// at the clip start is used.
pub fn audio_plan(tl: &Timeline, src: &dyn FrameSource) -> Vec<AudioPiece> {
    let fps = tl.format.fps;
    let mut out = vec![];
    for track in tl.tracks.iter().filter(|t| !t.muted) {
        for p in track.placed() {
            let Item::Clip(c) = p.item else { continue };
            let Some(rec) = src.record(&c.media) else {
                continue;
            };
            if !rec.info.has_audio() || !matches!(rec.kind, MediaKind::Video | MediaKind::Audio) {
                continue;
            }
            let Some(path) = src.path(&c.media) else {
                continue;
            };
            out.push(AudioPiece {
                path,
                source_secs: c.source_in.secs(),
                at_secs: fps.frames_to_secs(p.range.start),
                duration_secs: fps.frames_to_secs(p.range.duration),
                gain: c.volume.at(0).max(0.0),
                envelope: gain_envelope(&c.volume, fps, p.range.duration),
            });
        }
    }
    out
}

/// Volume keyframes as (seconds, gain) points. Linear segments map directly;
/// held and eased segments are approximated with extra points.
pub fn gain_envelope(
    volume: &framehand_core::prop::Prop<f64>,
    fps: framehand_core::Rational,
    duration: framehand_core::Frames,
) -> Vec<(f64, f64)> {
    use framehand_core::prop::{Easing, Prop};
    let Prop::Animated { keyframes } = volume else {
        return vec![];
    };
    let secs = |f: framehand_core::Frames| fps.frames_to_secs(f);
    let mut pts: Vec<(f64, f64)> = vec![];
    for (i, k) in keyframes.iter().enumerate() {
        if k.t > duration {
            break;
        }
        pts.push((secs(k.t), k.v.max(0.0)));
        let Some(next) = keyframes.get(i + 1) else {
            continue;
        };
        match k.easing {
            Easing::Linear => {}
            Easing::Hold => {
                // Step just before the next keyframe.
                let t = secs(next.t) - 1e-4;
                pts.push((t.max(secs(k.t)), k.v.max(0.0)));
            }
            _ => {
                for j in 1..8 {
                    let f = k.t + (next.t - k.t) * j / 8;
                    pts.push((secs(f), volume.at(f).max(0.0)));
                }
            }
        }
    }
    pts
}

/// Render and encode. `progress(done, total)` returns false to cancel.
pub fn export(
    comp: &mut Compositor,
    tl: &Timeline,
    src: &mut dyn FrameSource,
    sc: &Sidecar,
    out: &Path,
    opts: &ExportOptions,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> RenderResult<ExportReport> {
    let range = opts
        .range
        .unwrap_or(framehand_core::Range::new(0, tl.duration()));
    if range.duration <= 0 {
        return Err(RenderError::Missing(
            "nothing to export: the timeline is empty".into(),
        ));
    }
    let fps = tl.format.fps;
    let tmp_audio = out.with_extension("audio.wav");
    let mut pieces = audio_plan(tl, src);
    // Shift pieces into the exported range.
    let offset = fps.frames_to_secs(range.start);
    for p in &mut pieces {
        p.at_secs -= offset;
        if p.at_secs < 0.0 {
            p.source_secs -= p.at_secs;
            p.duration_secs += p.at_secs;
            p.at_secs = 0.0;
        }
    }
    pieces.retain(|p| p.duration_secs > 0.0);
    mix_audio(
        sc,
        &pieces,
        fps.frames_to_secs(range.duration),
        tl.format.sample_rate,
        &tmp_audio,
    )?;

    let size = (tl.format.width, tl.format.height);
    let started = Instant::now();
    let result = (|| {
        let mut enc = Encoder::start(sc, out, size, fps, opts.preset, Some(&tmp_audio))?;
        let total = range.duration as u64;
        for (i, f) in (range.start..range.end()).enumerate() {
            if !progress(i as u64, total) {
                return Err(RenderError::Cancelled);
            }
            let img = comp.render_frame(tl, f, src)?;
            enc.push(&img.data)?;
        }
        progress(total, total);
        let codec = enc.codec.to_string();
        enc.finish()?;
        Ok(codec)
    })();
    let _ = std::fs::remove_file(&tmp_audio);
    let codec = result?;
    let seconds = started.elapsed().as_secs_f64();
    Ok(ExportReport {
        path: out.to_path_buf(),
        frames: range.duration as u64,
        seconds,
        codec,
        render_fps: range.duration as f64 / seconds.max(1e-6),
    })
}
