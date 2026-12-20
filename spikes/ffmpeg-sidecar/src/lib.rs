//! Spike: drive bundled `ffmpeg` / `ffprobe` binaries as child processes.
//!
//! Frames cross the process boundary as raw RGBA over pipes, which avoids
//! linking FFmpeg into the Rust binary (the Windows pain point in plan P12).

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

#[cfg(windows)]
const EXE: &str = ".exe";
#[cfg(not(windows))]
const EXE: &str = "";

/// Paths to the two sidecar binaries.
#[derive(Debug, Clone)]
pub struct Sidecar {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Sidecar {
    /// Find the binaries: `FRAMEHAND_FFMPEG_DIR`, then the folder of the
    /// running executable (the bundled-sidecar layout), then `PATH`.
    pub fn locate() -> Result<Self> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::var_os("FRAMEHAND_FFMPEG_DIR") {
            dirs.push(PathBuf::from(d));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(d) = exe.parent() {
                dirs.push(d.to_path_buf());
            }
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        let find = |name: &str| {
            dirs.iter()
                .map(|d| d.join(format!("{name}{EXE}")))
                .find(|p| p.is_file())
        };
        let ffmpeg = find("ffmpeg").ok_or_else(|| anyhow!("ffmpeg not found"))?;
        let ffprobe = find("ffprobe").ok_or_else(|| anyhow!("ffprobe not found"))?;
        Ok(Self { ffmpeg, ffprobe })
    }

    fn cmd(&self, bin: &Path) -> Command {
        #[allow(unused_mut)]
        let mut c = Command::new(bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    }

    /// `ffmpeg -version` first line.
    pub fn version(&self) -> Result<String> {
        let out = self.cmd(&self.ffmpeg).arg("-version").output()?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string())
    }

    /// True if this ffmpeg build has the named encoder (e.g. `libx264`).
    pub fn has_encoder(&self, name: &str) -> Result<bool> {
        let out = self
            .cmd(&self.ffmpeg)
            .args(["-hide_banner", "-encoders"])
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text
            .lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name)))
    }

    /// Probe a media file with ffprobe's JSON output.
    pub fn probe(&self, path: &Path) -> Result<Probe> {
        let out = self
            .cmd(&self.ffprobe)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output()
            .context("running ffprobe")?;
        if !out.status.success() {
            bail!("ffprobe failed: {}", String::from_utf8_lossy(&out.stderr));
        }
        let raw: RawProbe = serde_json::from_slice(&out.stdout)?;
        Probe::from_raw(raw)
    }

    /// Decode `count` frames starting at `start_secs`, scaled to `w`x`h`, as RGBA.
    pub fn decode_rgba(
        &self,
        path: &Path,
        start_secs: f64,
        count: u32,
        w: u32,
        h: u32,
    ) -> Result<Vec<Vec<u8>>> {
        let mut child = self
            .cmd(&self.ffmpeg)
            .args(["-v", "error", "-ss", &format!("{start_secs:.6}"), "-i"])
            .arg(path)
            .args([
                "-frames:v",
                &count.to_string(),
                "-vf",
                &format!("scale={w}:{h}:flags=bicubic"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("spawning ffmpeg decoder")?;
        let mut stdout = child.stdout.take().expect("piped stdout");
        let frame_len = (w * h * 4) as usize;
        let mut frames = Vec::new();
        loop {
            let mut buf = vec![0u8; frame_len];
            match stdout.read_exact(&mut buf) {
                Ok(()) => frames.push(buf),
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.into()),
            }
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!(
                "ffmpeg decode failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(frames)
    }

    /// Start an H.264 MP4 encoder that takes RGBA frames on stdin.
    pub fn encoder(&self, out: &Path, w: u32, h: u32, fps: Rational) -> Result<Encoder> {
        let codec = if self.has_encoder("libx264")? {
            "libx264"
        } else {
            "mpeg4"
        };
        let mut child = self
            .cmd(&self.ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{w}x{h}"),
                "-r",
                &format!("{}/{}", fps.num, fps.den),
                "-i",
                "pipe:0",
                "-c:v",
                codec,
                "-pix_fmt",
                "yuv420p",
            ])
            .args(if codec == "libx264" {
                vec!["-crf", "16", "-preset", "veryfast"]
            } else {
                vec!["-q:v", "2"]
            })
            .args(["-movflags", "+faststart"])
            .arg(out)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("spawning ffmpeg encoder")?;
        let stdin = child.stdin.take();
        Ok(Encoder {
            child,
            stdin,
            frame_len: (w * h * 4) as usize,
            codec,
        })
    }
}

/// A running encoder process.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    frame_len: usize,
    pub codec: &'static str,
}

impl Encoder {
    pub fn push(&mut self, rgba: &[u8]) -> Result<()> {
        if rgba.len() != self.frame_len {
            bail!("frame is {} bytes, expected {}", rgba.len(), self.frame_len);
        }
        self.stdin
            .as_mut()
            .ok_or_else(|| anyhow!("encoder closed"))?
            .write_all(rgba)?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let out = self.child.wait_with_output()?;
        if !out.status.success() {
            bail!(
                "ffmpeg encode failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(())
    }
}

/// An exact frame rate such as 30000/1001.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rational {
    pub num: u32,
    pub den: u32,
}

impl Rational {
    pub fn parse(s: &str) -> Option<Self> {
        let (n, d) = s.split_once('/')?;
        let (num, den) = (n.parse().ok()?, d.parse().ok()?);
        (den != 0).then_some(Self { num, den })
    }
}

#[derive(Debug, Clone)]
pub struct Probe {
    pub duration_secs: Option<f64>,
    pub video: Option<VideoStream>,
    pub audio: Option<AudioStream>,
}

#[derive(Debug, Clone)]
pub struct VideoStream {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: Option<String>,
    pub r_frame_rate: Option<Rational>,
    pub avg_frame_rate: Option<Rational>,
    /// True when the nominal and average frame rates differ, which is the usual
    /// sign of variable-frame-rate phone footage (plan 10.1).
    pub likely_vfr: bool,
}

#[derive(Debug, Clone)]
pub struct AudioStream {
    pub codec: String,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
}

#[derive(Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
}

impl Probe {
    fn from_raw(raw: RawProbe) -> Result<Self> {
        let mut video = None;
        let mut audio = None;
        for s in raw.streams {
            match s.codec_type.as_deref() {
                Some("video") if video.is_none() => {
                    let r = s.r_frame_rate.as_deref().and_then(Rational::parse);
                    let a = s.avg_frame_rate.as_deref().and_then(Rational::parse);
                    let likely_vfr = match (r, a) {
                        (Some(r), Some(a)) => {
                            (r.num as u64 * a.den as u64) != (a.num as u64 * r.den as u64)
                        }
                        _ => false,
                    };
                    video = Some(VideoStream {
                        codec: s.codec_name.unwrap_or_default(),
                        width: s.width.unwrap_or(0),
                        height: s.height.unwrap_or(0),
                        pix_fmt: s.pix_fmt,
                        r_frame_rate: r,
                        avg_frame_rate: a,
                        likely_vfr,
                    });
                }
                Some("audio") if audio.is_none() => {
                    audio = Some(AudioStream {
                        codec: s.codec_name.unwrap_or_default(),
                        sample_rate: s.sample_rate.and_then(|v| v.parse().ok()),
                        channels: s.channels,
                    });
                }
                _ => {}
            }
        }
        Ok(Self {
            duration_secs: raw
                .format
                .and_then(|f| f.duration)
                .and_then(|d| d.parse().ok()),
            video,
            audio,
        })
    }
}

/// A deterministic test frame: moving gradient plus a frame-number bar code,
/// so decoded frames can be matched back to the frame that made them.
pub fn test_frame(w: u32, h: u32, index: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let bar = y < h / 8;
            let (r, g, b) = if bar {
                // 16 cells encode the frame index in binary.
                let cell = x * 16 / w;
                let on = (index >> (15 - cell)) & 1 == 1;
                if on {
                    (255, 255, 255)
                } else {
                    (0, 0, 0)
                }
            } else {
                (
                    ((x + index * 4) % 256) as u8,
                    (y * 255 / h) as u8,
                    ((index * 8) % 256) as u8,
                )
            };
            buf[i..i + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    buf
}

/// Read back the frame index written by [`test_frame`].
pub fn read_frame_index(rgba: &[u8], w: u32, h: u32) -> u32 {
    let y = h / 16;
    (0..16).fold(0u32, |acc, cell| {
        let x = cell * w / 16 + w / 32;
        let i = ((y * w + x) * 4) as usize;
        acc << 1 | u32::from(rgba[i] > 127)
    })
}

/// Mean absolute difference per channel, 0..255.
pub fn mean_abs_diff(a: &[u8], b: &[u8]) -> f64 {
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
        .sum();
    sum as f64 / a.len().max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_parses() {
        assert_eq!(
            Rational::parse("30000/1001"),
            Some(Rational {
                num: 30000,
                den: 1001
            })
        );
        assert_eq!(Rational::parse("0/0"), None);
    }

    #[test]
    fn frame_index_survives_without_codec() {
        let f = test_frame(320, 180, 1234);
        assert_eq!(read_frame_index(&f, 320, 180), 1234);
    }

    #[test]
    fn roundtrip_through_ffmpeg() {
        let Ok(sc) = Sidecar::locate() else {
            eprintln!("ffmpeg not found, skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("fh-spike-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("roundtrip.mp4");
        let (w, h) = (320, 180);
        let fps = Rational { num: 30, den: 1 };
        let mut enc = sc.encoder(&out, w, h, fps).unwrap();
        for i in 0..30 {
            enc.push(&test_frame(w, h, i)).unwrap();
        }
        enc.finish().unwrap();
        let p = sc.probe(&out).unwrap();
        let v = p.video.unwrap();
        assert_eq!((v.width, v.height), (w, h));
        assert_eq!(v.r_frame_rate, Some(fps));
        let frames = sc.decode_rgba(&out, 0.0, 30, w, h).unwrap();
        assert_eq!(frames.len(), 30);
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(read_frame_index(f, w, h), i as u32, "frame order");
        }
        assert!(mean_abs_diff(&frames[10], &test_frame(w, h, 10)) < 6.0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
