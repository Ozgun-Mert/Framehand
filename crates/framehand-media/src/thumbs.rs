use crate::sidecar::ts;
use crate::{MediaError, MediaResult, Sidecar};
use framehand_core::Rational;
use std::ffi::OsStr;
use std::path::Path;

/// One JPEG frame at `secs`, `width` pixels wide.
pub fn thumbnail(sc: &Sidecar, src: &Path, secs: f64, width: u32, out: &Path) -> MediaResult<()> {
    let seek = ts(secs);
    let vf = format!("scale={width}:-2");
    sc.run_ffmpeg(&[
        OsStr::new("-y"),
        OsStr::new("-ss"),
        OsStr::new(&seek),
        OsStr::new("-i"),
        src.as_os_str(),
        OsStr::new("-frames:v"),
        OsStr::new("1"),
        OsStr::new("-vf"),
        OsStr::new(&vf),
        OsStr::new("-q:v"),
        OsStr::new("4"),
        out.as_os_str(),
    ])
}

/// One frame at `secs` as JPEG bytes, `width` pixels wide, for the app's media
/// bin. Nothing is written to disk.
pub fn picture(sc: &Sidecar, src: &Path, secs: f64, width: u32) -> MediaResult<Vec<u8>> {
    let mut cmd = sc.ffmpeg();
    if secs > 0.0 {
        cmd.args(["-ss", &ts(secs)]);
    }
    let out = cmd
        .arg("-i")
        .arg(src)
        .args(["-map", "0:v:0", "-frames:v", "1"])
        .args(["-vf", &format!("scale={width}:-2")])
        .args(["-q:v", "4", "-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
        .output()?;
    if out.stdout.is_empty() {
        return Err(MediaError::Invalid(format!(
            "no picture at {secs:.2}s in {}",
            src.display()
        )));
    }
    Ok(out.stdout)
}

/// A grid of `cols`x`rows` evenly spaced frames in one JPEG (plan P6: agents
/// see small images, never raw video).
pub fn contact_sheet(
    sc: &Sidecar,
    src: &Path,
    duration_secs: f64,
    cols: u32,
    rows: u32,
    tile_width: u32,
    out: &Path,
) -> MediaResult<()> {
    let n = (cols * rows).max(1) as f64;
    let step = (duration_secs / n).max(0.001);
    let vf = format!(
        "fps=1/{step:.6},scale={tile_width}:-2,drawtext=text='%{{pts\\:hms}}':x=4:y=4:fontcolor=white:fontsize=14:box=1:boxcolor=black@0.5,tile={cols}x{rows}"
    );
    let plain = format!("fps=1/{step:.6},scale={tile_width}:-2,tile={cols}x{rows}");
    let base = |vf: &str| {
        sc.run_ffmpeg(&[
            OsStr::new("-y"),
            OsStr::new("-i"),
            src.as_os_str(),
            OsStr::new("-vf"),
            OsStr::new(vf),
            OsStr::new("-frames:v"),
            OsStr::new("1"),
            OsStr::new("-q:v"),
            OsStr::new("4"),
            out.as_os_str(),
        ])
    };
    // drawtext needs a font; builds without fontconfig fall back to no labels.
    base(&vf).or_else(|_| base(&plain))
}

/// A video from numbered pictures, such as "%05d.jpg" from 0 (M10). With a
/// size, pictures of different sizes are fitted into it.
pub fn stills_to_video(
    sc: &Sidecar,
    pattern: &Path,
    fps: u32,
    size: Option<(u32, u32)>,
    out: &Path,
) -> MediaResult<()> {
    let fit = match size {
        Some((w, h)) => format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
        ),
        None => "crop=trunc(iw/2)*2:trunc(ih/2)*2".into(),
    };
    // Even sizes, and the colours of the pictures.
    let vf = format!("{fit},scale=out_color_matrix=bt709:out_range=tv");
    let codec: &[&str] = if sc.has_encoder("libx264") {
        &["-c:v", "libx264", "-preset", "fast", "-crf", "16"]
    } else {
        &["-c:v", "mpeg4", "-q:v", "2"]
    };
    let fps = fps.to_string();
    let mut args = vec![
        OsStr::new("-y"),
        OsStr::new("-framerate"),
        OsStr::new(&fps),
        OsStr::new("-i"),
        pattern.as_os_str(),
        OsStr::new("-vf"),
        OsStr::new(&vf),
        OsStr::new("-colorspace"),
        OsStr::new("bt709"),
        OsStr::new("-color_primaries"),
        OsStr::new("bt709"),
        OsStr::new("-color_trc"),
        OsStr::new("bt709"),
        OsStr::new("-pix_fmt"),
        OsStr::new("yuv420p"),
    ];
    args.extend(codec.iter().map(OsStr::new));
    args.push(out.as_os_str());
    sc.run_ffmpeg(&args)
}

/// A playback proxy (plan 10.1): constant frame rate, `height` pixels tall,
/// H.264 with frequent keyframes for scrubbing. Variable-frame-rate phone
/// footage becomes constant here.
pub fn make_proxy(
    sc: &Sidecar,
    src: &Path,
    fps: Rational,
    height: u32,
    out: &Path,
) -> MediaResult<()> {
    let vf = format!("fps={}/{},scale=-2:{height}", fps.num, fps.den);
    let codec = if sc.has_encoder("libx264") {
        "libx264"
    } else {
        "mpeg4"
    };
    sc.run_ffmpeg(&[
        OsStr::new("-y"),
        OsStr::new("-i"),
        src.as_os_str(),
        OsStr::new("-vf"),
        OsStr::new(&vf),
        OsStr::new("-c:v"),
        OsStr::new(codec),
        OsStr::new("-g"),
        OsStr::new("10"),
        OsStr::new("-pix_fmt"),
        OsStr::new("yuv420p"),
        OsStr::new("-c:a"),
        OsStr::new("aac"),
        OsStr::new("-b:a"),
        OsStr::new("128k"),
        out.as_os_str(),
    ])
}
