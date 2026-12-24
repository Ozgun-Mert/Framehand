//! What a video looks like over time, without the video itself (M10): small
//! grey frames to find cuts in, and chosen stills in one picture.

use crate::sidecar::{ts, Sidecar};
use crate::{MediaError, MediaResult};
use std::path::Path;

/// Width and height of the grey frames.
pub const SMALL: (usize, usize) = (64, 36);

/// The whole video as grey frames of `SMALL` size, `fps` a second, one after
/// another.
pub fn small_frames(sc: &Sidecar, path: &Path, fps: u32) -> MediaResult<Vec<u8>> {
    let vf = format!("fps={fps},scale={}:{}:flags=area", SMALL.0, SMALL.1);
    let out = sc
        .ffmpeg()
        .arg("-i")
        .arg(path)
        .args([
            "-map", "0:v:0", "-vf", &vf, "-pix_fmt", "gray", "-f", "rawvideo", "pipe:1",
        ])
        .output()?;
    if !out.status.success() {
        return Err(failed(&out.stderr));
    }
    Ok(out.stdout)
}

fn failed(stderr: &[u8]) -> MediaError {
    MediaError::Tool {
        tool: "ffmpeg",
        stderr: String::from_utf8_lossy(stderr).into(),
    }
}

/// Which part of the picture to show: x, y, width and height, 0 to 1.
pub type Crop = [f64; 4];

/// Stills at these times in one JPEG, left to right, top to bottom.
pub fn still_sheet(
    sc: &Sidecar,
    path: &Path,
    times: &[f64],
    crop: Crop,
    cell: (u32, u32),
    cols: u32,
    dir: &Path,
) -> MediaResult<Vec<u8>> {
    let [x, y, w, h] = crop;
    let (cw, ch) = cell;
    let vf = format!(
        "crop=iw*{w:.4}:ih*{h:.4}:iw*{x:.4}:ih*{y:.4},\
         scale={cw}:{ch}:force_original_aspect_ratio=decrease,\
         pad={cw}:{ch}:(ow-iw)/2:(oh-ih)/2,setsar=1"
    );
    for (i, t) in times.iter().enumerate() {
        let out = sc
            .ffmpeg()
            .args(["-y", "-ss", &ts(*t), "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-vf", &vf, "-q:v", "3"])
            .arg(dir.join(format!("still{i:03}.jpg")))
            .output()?;
        if !out.status.success() {
            return Err(failed(&out.stderr));
        }
    }
    let rows = (times.len() as u32).div_ceil(cols.max(1)).max(1);
    let tile = format!("tile={cols}x{rows}:padding=4:color=white");
    let out = sc
        .ffmpeg()
        .arg("-i")
        .arg(dir.join("still%03d.jpg"))
        .args([
            "-vf",
            &tile,
            "-frames:v",
            "1",
            "-q:v",
            "4",
            "-f",
            "mjpeg",
            "pipe:1",
        ])
        .output()?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(failed(&out.stderr));
    }
    Ok(out.stdout)
}
