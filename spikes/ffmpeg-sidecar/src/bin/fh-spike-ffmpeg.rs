//! Spike demo: `fh-spike-ffmpeg roundtrip [--size 1920x1080] [--frames 240]`
//! encodes test frames, probes the file, decodes it back and reports speed
//! and accuracy. `fh-spike-ffmpeg probe <file>` and
//! `fh-spike-ffmpeg decode <file> [--frames N]` work on your own footage.

use anyhow::{bail, Result};
use spike_ffmpeg_sidecar::*;
use std::path::PathBuf;
use std::time::Instant;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sc = Sidecar::locate()?;
    println!("ffmpeg:  {}", sc.ffmpeg.display());
    println!("ffprobe: {}", sc.ffprobe.display());
    println!("version: {}", sc.version()?);
    match args.first().map(String::as_str) {
        Some("roundtrip") | None => roundtrip(&sc, &args),
        Some("probe") => {
            let path = PathBuf::from(args.get(1).cloned().unwrap_or_default());
            println!("{:#?}", sc.probe(&path)?);
            Ok(())
        }
        Some("decode") => {
            let path = PathBuf::from(args.get(1).cloned().unwrap_or_default());
            let n: u32 = arg(&args, "--frames")
                .and_then(|v| v.parse().ok())
                .unwrap_or(120);
            let p = sc.probe(&path)?;
            let v = p.video.ok_or_else(|| anyhow::anyhow!("no video stream"))?;
            let t = Instant::now();
            let frames = sc.decode_rgba(&path, 0.0, n, v.width, v.height)?;
            let secs = t.elapsed().as_secs_f64();
            println!(
                "decoded {} frames of {}x{} in {:.2}s ({:.1} fps)",
                frames.len(),
                v.width,
                v.height,
                secs,
                frames.len() as f64 / secs
            );
            Ok(())
        }
        Some(other) => bail!("unknown command {other}"),
    }
}

fn roundtrip(sc: &Sidecar, args: &[String]) -> Result<()> {
    let size = arg(args, "--size").unwrap_or_else(|| "1920x1080".into());
    let (w, h) = size
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .unwrap_or((1920u32, 1080u32));
    let n: u32 = arg(args, "--frames")
        .and_then(|v| v.parse().ok())
        .unwrap_or(240);
    let fps = Rational { num: 30, den: 1 };
    let out = std::env::temp_dir().join("framehand-spike-roundtrip.mp4");

    let t = Instant::now();
    let mut enc = sc.encoder(&out, w, h, fps)?;
    let codec = enc.codec;
    for i in 0..n {
        enc.push(&test_frame(w, h, i))?;
    }
    enc.finish()?;
    let enc_secs = t.elapsed().as_secs_f64();
    println!(
        "encoded {n} frames {w}x{h} with {codec} in {enc_secs:.2}s ({:.1} fps) -> {}",
        n as f64 / enc_secs,
        out.display()
    );

    let probe = sc.probe(&out)?;
    println!("probe: {probe:#?}");

    let t = Instant::now();
    let frames = sc.decode_rgba(&out, 0.0, n, w, h)?;
    let dec_secs = t.elapsed().as_secs_f64();
    println!(
        "decoded {} frames in {dec_secs:.2}s ({:.1} fps)",
        frames.len(),
        frames.len() as f64 / dec_secs
    );

    let mut order_ok = true;
    let mut worst = 0.0f64;
    for (i, f) in frames.iter().enumerate() {
        order_ok &= read_frame_index(f, w, h) == i as u32;
        worst = worst.max(mean_abs_diff(f, &test_frame(w, h, i as u32)));
    }
    println!("frame order exact: {order_ok}");
    println!("worst mean abs diff vs source: {worst:.2} (0..255)");

    // Seek check: decode one frame from the middle.
    let mid = n / 2;
    let seek = sc.decode_rgba(&out, mid as f64 / 30.0, 1, w, h)?;
    let got = seek.first().map(|f| read_frame_index(f, w, h));
    println!("seek to frame {mid}: got {got:?}");

    if !order_ok || frames.len() as u32 != n || got != Some(mid) {
        bail!("roundtrip check FAILED");
    }
    println!("roundtrip check OK");
    Ok(())
}
