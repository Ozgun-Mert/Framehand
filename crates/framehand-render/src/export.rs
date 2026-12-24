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
    /// Scale so the shorter side has this many pixels, keeping the shape
    /// (1080 for a 1080p file whether the video is wide or tall). Default:
    /// the video's own size.
    #[serde(default)]
    pub short_side: Option<u32>,
    /// CPU or a graphics card's encoder for H.264/H.265 (default: automatic).
    #[serde(default)]
    pub hardware: framehand_media::Hardware,
    /// Bring the sound to this many LUFS (true peak -1 dBTP); None keeps
    /// the mix as it is.
    #[serde(default)]
    pub loudness: Option<f64>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            preset: Preset::H264,
            range: None,
            short_side: None,
            hardware: Default::default(),
            loudness: None,
        }
    }
}

/// Output size for a frame size and an optional short side, rounded to even.
pub fn output_size(frame: (u32, u32), short_side: Option<u32>) -> (u32, u32) {
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    match short_side {
        None => frame,
        Some(s) => {
            let (w, h) = (frame.0 as f64, frame.1 as f64);
            let k = s as f64 / w.min(h);
            (even(w * k), even(h * k))
        }
    }
}

/// A named export preset for the export panel and agents.
#[derive(Debug, Clone, Serialize)]
pub struct NamedPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub preset: Preset,
    pub short_side: Option<u32>,
    /// The frame shape it's meant for, if any ("vertical").
    pub shape: Option<&'static str>,
    /// Longest video the platform takes, in seconds (M8, checked Dec 2026).
    pub max_secs: Option<u32>,
    /// Loudness the sound is brought to, in LUFS (M8).
    pub loudness: Option<f64>,
}

/// Export presets (plan 10.1: YouTube, Shorts/Reels/TikTok, H.264/H.265).
pub fn named_presets() -> Vec<NamedPreset> {
    let p = |id, label, preset, short_side, shape| NamedPreset {
        id,
        label,
        preset,
        short_side,
        shape,
        max_secs: None,
        loudness: None,
    };
    // Platforms (M8): size, longest upload and -14 LUFS, where YouTube
    // normalizes and the others play well. Limits checked December 2026.
    let platform = |id, label, short_side, shape, max_secs| NamedPreset {
        id,
        label,
        preset: Preset::H264,
        short_side: Some(short_side),
        shape: Some(shape),
        max_secs: Some(max_secs),
        loudness: Some(-14.0),
    };
    vec![
        platform(
            "youtube_1080p",
            "YouTube 1080p",
            1080,
            "landscape",
            12 * 3600,
        ),
        platform("youtube_4k", "YouTube 4K", 2160, "landscape", 12 * 3600),
        platform(
            "youtube_shorts",
            "YouTube Shorts 1080x1920",
            1080,
            "vertical",
            180,
        ),
        platform("tiktok", "TikTok 1080x1920", 1080, "vertical", 3600),
        platform(
            "instagram_reels",
            "Instagram Reels 1080x1920",
            1080,
            "vertical",
            1200,
        ),
        platform(
            "instagram_feed",
            "Instagram feed 1080x1350 (4:5)",
            1080,
            "portrait",
            3600,
        ),
        platform(
            "instagram_story",
            "Instagram Story 1080x1920",
            1080,
            "vertical",
            60,
        ),
        p(
            "shorts",
            "Shorts, Reels, TikTok 1080x1920 (H.264)",
            Preset::H264,
            Some(1080),
            Some("vertical"),
        ),
        p(
            "web_720p",
            "Small web file 720p (H.264)",
            Preset::H264,
            Some(720),
            None,
        ),
        p(
            "h265",
            "Smaller file, own size (H.265)",
            Preset::H265,
            None,
            None,
        ),
        p(
            "prores",
            "ProRes 422 HQ master, own size",
            Preset::Prores,
            None,
            None,
        ),
        p("h264", "H.264, own size", Preset::H264, None, None),
        p(
            "lossless",
            "Lossless (PNG in MKV)",
            Preset::Lossless,
            None,
            None,
        ),
    ]
}

/// The shape of a frame: "vertical" (9:16 and taller than 4:5), "portrait"
/// (about 4:5), "square" or "landscape".
pub fn frame_shape(w: u32, h: u32) -> &'static str {
    let r = w as f64 / h as f64;
    if r > 1.05 {
        "landscape"
    } else if r > 0.95 {
        "square"
    } else if r > 0.7 {
        "portrait"
    } else {
        "vertical"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportReport {
    /// Loudness before the platform's level was applied, in LUFS.
    pub loudness_before: Option<f64>,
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
                // The track fader multiplies the clip's own volume.
                gain: c.volume.at(0).max(0.0) * track.volume,
                envelope: gain_envelope(&c.volume, fps, p.range.duration)
                    .into_iter()
                    .map(|(t, g)| (t, g * track.volume))
                    .collect(),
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
    let loudness_before = match opts.loudness {
        Some(target) => framehand_media::normalize_loudness(
            sc,
            &tmp_audio,
            target,
            -1.0,
            tl.format.sample_rate,
        )?
        .map(|n| n.before),
        None => None,
    };

    let size = output_size((tl.format.width, tl.format.height), opts.short_side);
    // Encode under a temporary name and rename at the end, so a crash or a
    // cancel never leaves a broken file that looks finished (M6).
    let partial = out.with_file_name(format!(
        "{}.part.{}",
        out.file_stem().and_then(|s| s.to_str()).unwrap_or("export"),
        out.extension().and_then(|s| s.to_str()).unwrap_or("mp4")
    ));
    let started = Instant::now();
    let result = (|| {
        let hw = match opts.preset {
            Preset::H264 | Preset::H265 => framehand_media::resolve_hardware(sc, opts.hardware),
            _ => framehand_media::Hardware::Cpu,
        };
        let mut enc =
            Encoder::start_with(sc, &partial, size, fps, opts.preset, Some(&tmp_audio), hw)?;
        let total = range.duration as u64;
        for (i, f) in (range.start..range.end()).enumerate() {
            if !progress(i as u64, total) {
                return Err(RenderError::Cancelled);
            }
            let img = comp.render_frame_sized(tl, f, src, size)?;
            enc.push(&img.data)?;
        }
        progress(total, total);
        let codec = enc.codec.to_string();
        enc.finish()?;
        Ok(codec)
    })();
    let _ = std::fs::remove_file(&tmp_audio);
    let codec = match result {
        Ok(c) => {
            std::fs::rename(&partial, out)?;
            c
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            return Err(e);
        }
    };
    let seconds = started.elapsed().as_secs_f64();
    Ok(ExportReport {
        loudness_before,
        path: out.to_path_buf(),
        frames: range.duration as u64,
        seconds,
        codec,
        render_fps: range.duration as f64 / seconds.max(1e-6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::FrameSource;
    use framehand_core::media::{MediaInfo, MediaRecord};
    use framehand_media::RgbaImage;
    use std::sync::Arc;

    struct Src(MediaRecord);
    impl FrameSource for Src {
        fn record(&self, id: &str) -> Option<&MediaRecord> {
            (id == self.0.id).then_some(&self.0)
        }
        fn picture(&mut self, _: &str, _: i64) -> RenderResult<Arc<RgbaImage>> {
            unreachable!()
        }
        fn svg(&mut self, _: &str) -> RenderResult<Arc<String>> {
            unreachable!()
        }
        fn path(&self, _: &str) -> Option<PathBuf> {
            Some("song.wav".into())
        }
    }

    #[test]
    fn track_fader_scales_clip_volume() {
        let tl: Timeline = serde_json::from_value(serde_json::json!({
            "id": "v", "name": "v", "format": {"width": 64, "height": 36, "fps": "25/1"},
            "tracks": [
                {"id": "a1", "kind": "audio", "name": "A1", "volume": 0.5, "items": [
                    {"type": "clip", "id": "c", "media": "m", "source_in": {"frames": 0, "rate": "25/1"},
                     "duration": 50, "volume": {"keyframes": [{"t": 0, "v": 1.0}, {"t": 25, "v": 0.0}]}}
                ]},
                {"id": "a2", "kind": "audio", "name": "A2", "muted": true, "items": [
                    {"type": "clip", "id": "d", "media": "m", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 50}
                ]}
            ]
        }))
        .unwrap();
        let src = Src(MediaRecord {
            id: "m".into(),
            name: "m".into(),
            kind: MediaKind::Audio,
            path: "song.wav".into(),
            linked: true,
            in_folder: false,
            stamp: None,
            info: MediaInfo {
                sample_rate: Some(48_000),
                ..Default::default()
            },
            license: None,
            tags: vec![],
            description: None,
            generated: None,
            web: None,
            watched: false,
            proxy: None,
            imported_at: 0,
        });
        let plan = audio_plan(&tl, &src);
        assert_eq!(plan.len(), 1, "the muted track is left out");
        assert_eq!(plan[0].gain, 0.5);
        assert_eq!(plan[0].envelope.first(), Some(&(0.0, 0.5)));
    }
}
