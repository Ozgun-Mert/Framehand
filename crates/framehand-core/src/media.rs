//! Media records: what Framehand knows about each imported file.
//! Probing and processing live in `framehand-media`; this is the data.

use crate::time::Rational;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Svg,
}

/// Probe results, kept with the record so agents never need the file itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Exact frame rate of the video stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<Rational>,
    /// Variable frame rate suspected (nominal and average rates differ).
    #[serde(default)]
    pub vfr: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
}

impl MediaInfo {
    pub fn has_video(&self) -> bool {
        self.width.is_some()
    }

    pub fn has_audio(&self) -> bool {
        self.sample_rate.is_some()
    }
}

/// Where something from the web came from (M10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebSource {
    /// The page that was pictured, or the file's own address.
    pub address: String,
    /// The page a downloaded file was offered on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Seconds since the Unix epoch.
    pub at: u64,
}

/// How a generated item was made (plan P4b), so it's reused, not re-generated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Generated {
    pub prompt: String,
    pub model: String,
    #[serde(default)]
    pub character_ids: Vec<String>,
    /// The service that made it, e.g. "higgsfield" (M7). None for the
    /// model's own built-in generation or Framehand's voices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The service's id for the generation, to find it there again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaRecord {
    pub id: String,
    pub name: String,
    pub kind: MediaKind,
    /// Path inside the project (`media/...`) when copied, absolute when
    /// linked, or inside the user's folder (with `/`) when `in_folder`.
    pub path: String,
    /// True when the file was linked in place rather than copied.
    #[serde(default)]
    pub linked: bool,
    /// One of the user's own files, used where it is in the project folder (M9).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_folder: bool,
    /// Size and time of an `in_folder` file when its details were read, to
    /// notice when the user replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<(u64, u64)>,
    #[serde(default)]
    pub info: MediaInfo,
    /// License of the asset (plan P14), e.g. "own", "CC0", "royalty-free: <pack>".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<Generated>,
    /// The web page or address it's from (M10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebSource>,
    /// An agent watched it as an example, so it may be someone else's: the
    /// user is asked before pieces of it are used (M10).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    /// Low-resolution copy for smooth playback, relative to the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// Seconds since the Unix epoch.
    pub imported_at: u64,
}

impl MediaRecord {
    /// Found in the user's folder, but its details weren't read yet.
    pub fn is_unread(&self) -> bool {
        self.in_folder && self.imported_at == 0
    }
}

/// Guess the kind from a file extension.
pub fn kind_from_extension(path: &std::path::Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mts" | "m2ts" | "ts" | "mxf" | "mpg"
        | "mpeg" | "3gp" | "wmv" | "flv" => MediaKind::Video,
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" | "aif" | "aiff" | "wma" => {
            MediaKind::Audio
        }
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif" | "tiff" => MediaKind::Image,
        "svg" => MediaKind::Svg,
        _ => return None,
    })
}
