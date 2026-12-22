use crate::{MediaError, MediaResult, Sidecar};
use framehand_core::Rational;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};

/// Export presets. H.264/H.265 use x264/x265 from the GPL FFmpeg sidecar
/// (plan 11.7); hardware encoders come in M6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// H.264 MP4, CRF 18. Plays everywhere.
    H264,
    /// H.265 MP4, CRF 22. Smaller files.
    H265,
    /// Lossless RGBA (PNG in Matroska). For tests and intermediates.
    Lossless,
    /// ProRes 422 HQ in QuickTime, for finishing in another editor.
    Prores,
}

impl Preset {
    pub fn extension(self) -> &'static str {
        match self {
            Preset::H264 | Preset::H265 => "mp4",
            Preset::Lossless => "mkv",
            Preset::Prores => "mov",
        }
    }
}

/// Encodes RGBA frames fed one at a time, optionally muxing an audio file.
pub struct Encoder {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    frame_len: usize,
    pub out: PathBuf,
    pub codec: &'static str,
    frames: u64,
}

impl Encoder {
    pub fn start(
        sc: &Sidecar,
        out: &Path,
        size: (u32, u32),
        fps: Rational,
        preset: Preset,
        audio: Option<&Path>,
    ) -> MediaResult<Self> {
        if (size.0 % 2 == 1 || size.1 % 2 == 1) && preset != Preset::Lossless {
            return Err(MediaError::Invalid(
                "width and height must be even for H.264, H.265 and ProRes".into(),
            ));
        }
        let mut cmd = sc.ffmpeg();
        cmd.args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", size.0, size.1),
        ])
        .args(["-r", &format!("{}/{}", fps.num, fps.den), "-i", "pipe:0"]);
        if let Some(a) = audio {
            cmd.arg("-i")
                .arg(a)
                .args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        let codec = match preset {
            Preset::H264 if sc.has_encoder("libx264") => {
                cmd.args([
                    "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
                ]);
                cmd.args([
                    "-colorspace",
                    "bt709",
                    "-color_primaries",
                    "bt709",
                    "-color_trc",
                    "bt709",
                ]);
                "libx264"
            }
            Preset::H265 if sc.has_encoder("libx265") => {
                cmd.args([
                    "-c:v", "libx265", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p",
                    "-tag:v", "hvc1",
                ]);
                "libx265"
            }
            Preset::H264 | Preset::H265 => {
                cmd.args(["-c:v", "mpeg4", "-q:v", "2", "-pix_fmt", "yuv420p"]);
                "mpeg4"
            }
            Preset::Lossless => {
                cmd.args(["-c:v", "png", "-pix_fmt", "rgba"]);
                "png"
            }
            Preset::Prores => {
                cmd.args([
                    "-c:v",
                    "prores_ks",
                    "-profile:v",
                    "3",
                    "-pix_fmt",
                    "yuv422p10le",
                ]);
                "prores_ks"
            }
        };
        if audio.is_some() {
            if matches!(preset, Preset::Lossless | Preset::Prores) {
                cmd.args(["-c:a", "pcm_s16le"]);
            } else {
                cmd.args(["-c:a", "aac", "-b:a", "192k"]);
            }
            cmd.arg("-shortest");
        }
        if !matches!(preset, Preset::Lossless) {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(out);
        let mut child = cmd.stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdin = child.stdin.take();
        Ok(Self {
            child: Some(child),
            stdin,
            frame_len: (size.0 * size.1 * 4) as usize,
            out: out.to_path_buf(),
            codec,
            frames: 0,
        })
    }

    pub fn push(&mut self, rgba: &[u8]) -> MediaResult<()> {
        if rgba.len() != self.frame_len {
            return Err(MediaError::Invalid(format!(
                "frame is {} bytes, expected {}",
                rgba.len(),
                self.frame_len
            )));
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| MediaError::Invalid("encoder closed".into()))?;
        if let Err(e) = stdin.write_all(rgba) {
            // FFmpeg died; surface its message rather than a broken pipe.
            drop(self.stdin.take());
            let mut err = String::new();
            if let Some(mut s) = self.child.as_mut().and_then(|c| c.stderr.take()) {
                let _ = s.read_to_string(&mut err);
            }
            return Err(if err.is_empty() {
                e.into()
            } else {
                MediaError::Tool {
                    tool: "ffmpeg",
                    stderr: err,
                }
            });
        }
        self.frames += 1;
        Ok(())
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn finish(mut self) -> MediaResult<PathBuf> {
        drop(self.stdin.take());
        let child = self
            .child
            .take()
            .ok_or_else(|| MediaError::Invalid("encoder already finished".into()))?;
        let result = child.wait_with_output()?;
        if !result.status.success() {
            return Err(MediaError::Tool {
                tool: "ffmpeg",
                stderr: String::from_utf8_lossy(&result.stderr).into(),
            });
        }
        Ok(self.out.clone())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
