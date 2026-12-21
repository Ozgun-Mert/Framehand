use crate::{MediaError, MediaResult, Sidecar};
use framehand_core::media::{kind_from_extension, MediaInfo, MediaKind};
use framehand_core::Rational;
use serde::Deserialize;
use std::path::Path;

/// What ffprobe found, plus the kind Framehand should treat it as.
#[derive(Debug, Clone)]
pub struct Probe {
    pub kind: MediaKind,
    pub info: MediaInfo,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    duration: Option<String>,
    format_name: Option<String>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    #[serde(default)]
    disposition: Option<serde_json::Value>,
}

/// Probe a file. SVG files are not probed (FFmpeg doesn't read them).
pub fn probe(sc: &Sidecar, path: &Path) -> MediaResult<Probe> {
    // Only files with a media extension. FFmpeg also reads plain text (as
    // "tty" art), which would let any file be shown as frames.
    let Some(ext_kind) = kind_from_extension(path) else {
        return Err(MediaError::Invalid(format!(
            "{} is not a video, audio, image or SVG file",
            path.display()
        )));
    };
    if ext_kind == MediaKind::Svg {
        return Ok(Probe {
            kind: MediaKind::Svg,
            info: MediaInfo::default(),
        });
    }
    let out = sc
        .command(&sc.ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()?;
    if !out.status.success() {
        return Err(MediaError::Tool {
            tool: "ffprobe",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    let raw: Raw =
        serde_json::from_slice(&out.stdout).map_err(|e| MediaError::Invalid(e.to_string()))?;
    let mut info = MediaInfo {
        duration_secs: raw
            .format
            .as_ref()
            .and_then(|f| f.duration.as_ref())
            .and_then(|d| d.parse().ok()),
        ..Default::default()
    };
    let mut has_video = false;
    for s in &raw.streams {
        let attached_pic = s
            .disposition
            .as_ref()
            .and_then(|d| d.get("attached_pic"))
            .and_then(|v| v.as_i64())
            == Some(1);
        match s.codec_type.as_deref() {
            Some("video") if !has_video && !attached_pic => {
                has_video = true;
                info.width = s.width;
                info.height = s.height;
                info.video_codec = s.codec_name.clone();
                let r = s.r_frame_rate.as_deref().and_then(Rational::parse);
                let a = s.avg_frame_rate.as_deref().and_then(Rational::parse);
                info.fps = r.or(a);
                info.vfr = match (r, a) {
                    (Some(r), Some(a)) => {
                        (r.num as u64 * a.den as u64) != (a.num as u64 * r.den as u64)
                    }
                    _ => false,
                };
            }
            Some("audio") if info.sample_rate.is_none() => {
                info.audio_codec = s.codec_name.clone();
                info.sample_rate = s.sample_rate.as_deref().and_then(|v| v.parse().ok());
                info.channels = s.channels;
            }
            _ => {}
        }
    }
    if raw
        .format
        .as_ref()
        .and_then(|f| f.format_name.as_deref())
        .is_some_and(|n| n.split(',').any(|f| matches!(f, "tty" | "data" | "bin")))
    {
        return Err(MediaError::Invalid(format!(
            "{} is not a media file",
            path.display()
        )));
    }
    let kind = ext_kind;
    if kind != MediaKind::Image && !has_video && info.sample_rate.is_none() {
        return Err(MediaError::Invalid(format!(
            "{} has no audio or video",
            path.display()
        )));
    }
    if kind == MediaKind::Image {
        info.duration_secs = None;
        info.fps = None;
        info.vfr = false;
    }
    Ok(Probe { kind, info })
}
