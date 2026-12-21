use crate::sidecar::ts;
use crate::{MediaError, MediaResult, Sidecar};
use framehand_core::Rational;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};

/// A decoded picture, straight (not premultiplied) RGBA.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0; (width * height * 4) as usize],
        }
    }
}

/// Seek target for source frame `index`: half a frame early, so the first
/// frame at or after it is exactly `index` despite timebase rounding.
fn seek_secs(index: i64, rate: Rational) -> f64 {
    ((index as f64) - 0.5).max(0.0) * rate.den as f64 / rate.num as f64
}

fn spawn(sc: &Sidecar, path: &Path, seek: f64, frames: Option<u32>) -> MediaResult<Child> {
    let mut cmd = sc.ffmpeg();
    if seek > 0.0 {
        cmd.args(["-ss", &ts(seek)]);
    }
    // passthrough: one output frame per decoded frame, no drops or repeats.
    cmd.arg("-i")
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-sn", "-fps_mode", "passthrough"]);
    if let Some(n) = frames {
        cmd.args(["-frames:v", &n.to_string()]);
    }
    // Full-range conversion with an exact scaler keeps decodes repeatable.
    cmd.args([
        "-sws_flags",
        "bicubic+accurate_rnd+full_chroma_int",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ]);
    Ok(cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?)
}

fn read_frame(out: &mut ChildStdout, len: usize) -> MediaResult<Option<Vec<u8>>> {
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = out.read(&mut buf[got..])?;
        if n == 0 {
            return if got == 0 {
                Ok(None)
            } else {
                Err(MediaError::Invalid("truncated frame".into()))
            };
        }
        got += n;
    }
    Ok(Some(buf))
}

fn finish(mut child: Child) -> MediaResult<()> {
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let status = child.wait()?;
    if !status.success() && !err.is_empty() {
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: err,
        });
    }
    Ok(())
}

/// Decode source frame `index` (at `rate`) of a video, native size.
pub fn decode_frame(
    sc: &Sidecar,
    path: &Path,
    index: i64,
    rate: Rational,
    size: (u32, u32),
) -> MediaResult<RgbaImage> {
    let mut child = spawn(sc, path, seek_secs(index, rate), Some(1))?;
    let mut out = child.stdout.take().expect("stdout");
    let frame = read_frame(&mut out, (size.0 * size.1 * 4) as usize)?;
    drop(out);
    finish(child)?;
    frame
        .map(|data| RgbaImage {
            width: size.0,
            height: size.1,
            data,
        })
        .ok_or_else(|| MediaError::Invalid(format!("no frame {index} in {}", path.display())))
}

/// Decode a still image.
pub fn decode_image(sc: &Sidecar, path: &Path, size: (u32, u32)) -> MediaResult<RgbaImage> {
    decode_frame(sc, path, 0, Rational::fps(1), size)
}

/// Sequential reader for export: keeps one FFmpeg process open and walks
/// forward frame by frame. Asking for an earlier frame, or one far ahead,
/// restarts it at that frame.
pub struct FrameReader {
    sc: Sidecar,
    path: PathBuf,
    rate: Rational,
    size: (u32, u32),
    child: Option<(Child, ChildStdout)>,
    /// Index of the frame most recently read, and its pixels.
    current: Option<(i64, RgbaImage)>,
    /// Index of the next frame the process will deliver.
    next_index: i64,
    /// Restart instead of reading forward when the gap is larger than this.
    pub max_skip: i64,
    eof: bool,
}

impl FrameReader {
    pub fn new(sc: &Sidecar, path: &Path, rate: Rational, size: (u32, u32)) -> Self {
        Self {
            sc: sc.clone(),
            path: path.to_path_buf(),
            rate,
            size,
            child: None,
            current: None,
            next_index: 0,
            max_skip: 90,
            eof: false,
        }
    }

    fn restart(&mut self, index: i64) -> MediaResult<()> {
        self.stop();
        let mut child = spawn(&self.sc, &self.path, seek_secs(index, self.rate), None)?;
        let out = child.stdout.take().expect("stdout");
        self.child = Some((child, out));
        self.next_index = index;
        self.eof = false;
        Ok(())
    }

    /// Source frame `index`. Past the end of the media, the last frame is held.
    pub fn frame(&mut self, index: i64) -> MediaResult<&RgbaImage> {
        let index = index.max(0);
        if let Some((cur, _)) = &self.current {
            if *cur == index || (self.eof && index > *cur) {
                return Ok(&self.current.as_ref().unwrap().1);
            }
        }
        if self.child.is_none()
            || index < self.next_index
            || index - self.next_index > self.max_skip
        {
            self.restart(index)?;
        }
        let len = (self.size.0 * self.size.1 * 4) as usize;
        while self.next_index <= index {
            let (_, out) = self.child.as_mut().expect("running");
            match read_frame(out, len)? {
                Some(data) => {
                    self.current = Some((
                        self.next_index,
                        RgbaImage {
                            width: self.size.0,
                            height: self.size.1,
                            data,
                        },
                    ));
                    self.next_index += 1;
                }
                None => {
                    self.eof = true;
                    if let Some((c, _)) = self.child.take() {
                        finish(c)?;
                    }
                    break;
                }
            }
        }
        self.current
            .as_ref()
            .map(|(_, img)| img)
            .ok_or_else(|| MediaError::Invalid(format!("no frames in {}", self.path.display())))
    }

    fn stop(&mut self) {
        if let Some((mut c, _)) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for FrameReader {
    fn drop(&mut self) {
        self.stop();
    }
}
