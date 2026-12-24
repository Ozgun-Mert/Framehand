//! Media service (plan section 4) over a bundled FFmpeg/ffprobe sidecar
//! (plan P12, M0 spike b). FFmpeg is a separate program and is never linked
//! in (plan 11.7).
//!
//! Frames cross the process boundary as raw RGBA. Source frames are addressed
//! by index at the media's own rate, so single-frame decodes (preview) and
//! sequential reads (export) pick exactly the same frames (plan P10).

mod audio;
mod decode;
mod encode;
mod probe;
mod sidecar;
mod thumbs;
mod watch;

pub use audio::{
    decode_audio_mono, detect_silences, loudness, mix_audio, normalize_loudness, peaks, AudioPiece,
    Loudness, Normalized,
};
pub use decode::{decode_frame, decode_image, FrameReader, RgbaImage};
pub use encode::{resolve_hardware, working_hardware, Encoder, Hardware, Preset};
pub use probe::{probe, Probe};
pub use sidecar::{find_program, Sidecar};
pub use thumbs::{contact_sheet, make_proxy, picture, stills_to_video, thumbnail};
pub use watch::{small_frames, still_sheet, Crop, SMALL};

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("ffmpeg/ffprobe not found: put them next to Framehand, on PATH, or set FRAMEHAND_FFMPEG_DIR")]
    NotFound,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{tool} failed: {stderr}")]
    Tool { tool: &'static str, stderr: String },
    #[error("{0}")]
    Invalid(String),
}

pub type MediaResult<T> = Result<T, MediaError>;
