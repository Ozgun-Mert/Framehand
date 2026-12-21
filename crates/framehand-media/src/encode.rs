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

/// Who encodes H.264 and H.265: the CPU (x264/x265) or a graphics card's
/// encoder. `Auto` picks the first card encoder that passes a tiny test
/// encode on this PC, else the CPU, so one build works on NVIDIA, AMD and
/// Intel machines alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hardware {
    #[default]
    Auto,
    Cpu,
    /// NVIDIA NVENC.
    Nvenc,
    /// AMD AMF.
    Amf,
    /// Intel Quick Sync.
    Qsv,
}

impl Hardware {
    pub const CARDS: [Hardware; 3] = [Hardware::Nvenc, Hardware::Amf, Hardware::Qsv];

    pub fn label(self) -> &'static str {
        match self {
            Hardware::Auto => "automatic",
            Hardware::Cpu => "CPU",
            Hardware::Nvenc => "NVIDIA NVENC",
            Hardware::Amf => "AMD AMF",
            Hardware::Qsv => "Intel Quick Sync",
        }
    }

    /// FFmpeg encoder names for H.264 and H.265.
    pub fn encoders(self) -> Option<(&'static str, &'static str)> {
        match self {
            Hardware::Nvenc => Some(("h264_nvenc", "hevc_nvenc")),
            Hardware::Amf => Some(("h264_amf", "hevc_amf")),
            Hardware::Qsv => Some(("h264_qsv", "hevc_qsv")),
            Hardware::Auto | Hardware::Cpu => None,
        }
    }
}

/// Card encoders that work on this PC, by a tiny test encode each (cached
/// for the life of the process).
pub fn working_hardware(sc: &Sidecar) -> Vec<Hardware> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<std::collections::HashMap<PathBuf, Vec<Hardware>>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().expect("cache").get(&sc.ffmpeg) {
        return v.clone();
    }
    let found: Vec<Hardware> = Hardware::CARDS
        .into_iter()
        .filter(|hw| {
            let (enc, _) = hw.encoders().expect("card");
            sc.has_encoder(enc)
                && sc
                    .ffmpeg()
                    .args([
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=black:s=256x256:r=25:d=0.2",
                        "-frames:v",
                        "3",
                        "-pix_fmt",
                        "nv12",
                        "-c:v",
                        enc,
                        "-f",
                        "null",
                        "-",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
        })
        .collect();
    cache
        .lock()
        .expect("cache")
        .insert(sc.ffmpeg.clone(), found.clone());
    found
}

/// The encoder to use for a wish: `Auto` becomes the first working card or
/// the CPU; a named card that doesn't work here falls back to the CPU.
pub fn resolve_hardware(sc: &Sidecar, want: Hardware) -> Hardware {
    let found = working_hardware(sc);
    match want {
        Hardware::Cpu => Hardware::Cpu,
        Hardware::Auto => found.first().copied().unwrap_or(Hardware::Cpu),
        card if found.contains(&card) => card,
        _ => Hardware::Cpu,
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
        Self::start_with(sc, out, size, fps, preset, audio, Hardware::Cpu)
    }

    /// Like `start`, with H.264/H.265 on `hw` (already resolved; `Auto` is
    /// treated as the CPU here).
    pub fn start_with(
        sc: &Sidecar,
        out: &Path,
        size: (u32, u32),
        fps: Rational,
        preset: Preset,
        audio: Option<&Path>,
        hw: Hardware,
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
        let card = hw.encoders();
        let codec = match preset {
            Preset::H264 | Preset::H265 if card.is_some() => {
                let (h264, hevc) = card.expect("card");
                let (enc, q) = if preset == Preset::H264 {
                    (h264, "19")
                } else {
                    (hevc, "23")
                };
                cmd.args(["-c:v", enc, "-pix_fmt", "nv12"]);
                match hw {
                    Hardware::Nvenc => {
                        cmd.args(["-preset", "p5", "-rc", "vbr", "-cq", q, "-b:v", "0"])
                    }
                    Hardware::Amf => {
                        cmd.args(["-quality", "quality", "-rc", "cqp", "-qp_i", q, "-qp_p", q])
                    }
                    _ => cmd.args(["-global_quality", q]),
                };
                if preset == Preset::H265 {
                    cmd.args(["-tag:v", "hvc1"]);
                }
                cmd.args([
                    "-colorspace",
                    "bt709",
                    "-color_primaries",
                    "bt709",
                    "-color_trc",
                    "bt709",
                ]);
                enc
            }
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
