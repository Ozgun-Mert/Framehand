//! Golden-frame tests (plan P10, M1 "done when"): the same JSON timeline
//! renders the same frames in preview and export, and matches stored goldens.
//!
//! Needs ffmpeg and a wgpu adapter (a software one is fine). Run with
//! `UPDATE_GOLDEN=1` to rewrite the golden PNGs after an intended change.

use framehand_core::media::{MediaInfo, MediaKind, MediaRecord};
use framehand_core::{Rational, Timeline};
use framehand_media::{probe, Encoder, FrameReader, Preset, RgbaImage, Sidecar};
use framehand_render::{export, Compositor, ExportOptions, MediaSource, Mode};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");

/// A video whose frames show their own index as stripes, plus a tone.
fn make_video(sc: &Sidecar, dir: &Path) -> PathBuf {
    let tone = dir.join("tone.wav");
    let ok = std::process::Command::new(&sc.ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=4",
            "-ac",
            "2",
        ])
        .arg(&tone)
        .status()
        .unwrap();
    assert!(ok.success());
    let out = dir.join("coded.mkv");
    let (w, h) = (192u32, 108u32);
    let mut enc = Encoder::start(
        sc,
        &out,
        (w, h),
        Rational::fps(25),
        Preset::Lossless,
        Some(&tone),
    )
    .unwrap();
    for i in 0..100u32 {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let k = ((y * w + x) * 4) as usize;
                let stripe = ((x + i * 3) / 12) % 2 == 0;
                let px = if stripe {
                    [40, 120 + (y as u8 / 2), 200]
                } else {
                    [230, 230 - (i as u8), 60]
                };
                buf[k..k + 3].copy_from_slice(&px);
                buf[k + 3] = 255;
            }
        }
        enc.push(&buf).unwrap();
    }
    enc.finish().unwrap()
}

fn make_image(dir: &Path) -> PathBuf {
    let (w, h) = (160u32, 120u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let k = ((y * w + x) * 4) as usize;
            let d = ((x as i32 - 80).pow(2) + (y as i32 - 60).pow(2)) as f32;
            let v = (255.0 * (1.0 - (d / 8000.0).min(1.0))) as u8;
            data[k..k + 4].copy_from_slice(&[v, 60, 255 - v, 255]);
        }
    }
    let p = dir.join("radial.png");
    framehand_render::save_png(
        &p,
        &RgbaImage {
            width: w,
            height: h,
            data,
        },
    )
    .unwrap();
    p
}

struct Fixture {
    _dir: tempfile::TempDir,
    sc: Sidecar,
    media: Vec<(MediaRecord, PathBuf)>,
    timeline: Timeline,
}

fn record(sc: &Sidecar, id: &str, path: &Path) -> (MediaRecord, PathBuf) {
    let p = probe(sc, path).unwrap();
    (
        MediaRecord {
            id: id.into(),
            name: id.into(),
            kind: p.kind,
            path: path.display().to_string(),
            linked: true,
            in_folder: false,
            stamp: None,
            info: p.info,
            license: Some("test".into()),
            tags: vec![],
            description: None,
            generated: None,
            web: None,
            watched: false,
            proxy: None,
            imported_at: 0,
        },
        path.to_path_buf(),
    )
}

fn fixture() -> Option<(Fixture, Compositor)> {
    let sc = match Sidecar::locate() {
        Ok(s) => s,
        Err(_) => {
            eprintln!("ffmpeg not found; skipping");
            return None;
        }
    };
    let comp = match Compositor::new() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("no GPU adapter ({e}); skipping");
            return None;
        }
    };
    eprintln!("adapter: {}", comp.gpu.describe());
    let dir = tempfile::tempdir().unwrap();
    let vid = make_video(&sc, dir.path());
    let img = make_image(dir.path());
    let svg = Path::new(FIXTURES).join("character.svg");
    let mut media = vec![record(&sc, "med_vid", &vid), record(&sc, "med_img", &img)];
    media.push((
        MediaRecord {
            kind: MediaKind::Svg,
            info: MediaInfo::default(),
            ..record(&sc, "med_img", &img).0
        },
        svg,
    ));
    media[2].0.id = "med_svg".into();
    let timeline: Timeline = serde_json::from_str(
        &std::fs::read_to_string(Path::new(FIXTURES).join("timeline.json")).unwrap(),
    )
    .unwrap();
    Some((
        Fixture {
            _dir: dir,
            sc,
            media,
            timeline,
        },
        comp,
    ))
}

/// Preview and export must match to within 1/255 on at most 1% of values
/// (see the atlas note in `compose.rs`).
fn assert_same(f: i64, a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    let mut max = 0;
    let mut n = 0usize;
    for (x, y) in a.iter().zip(b) {
        let d = (*x as i32 - *y as i32).abs();
        if d > 0 {
            n += 1;
            max = max.max(d);
        }
    }
    assert!(max <= 1, "frame {f}: values differ by up to {max}");
    assert!(
        (n as f64) < a.len() as f64 * 0.01,
        "frame {f}: {n} values differ"
    );
}

fn mean_abs_diff(a: &[u8], b: &[u8]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
        .sum::<u64>() as f64
        / a.len() as f64
}

const CHECK_FRAMES: [i64; 8] = [0, 9, 16, 44, 47, 52, 75, 89];

#[test]
fn preview_matches_export() {
    let Some((fx, mut comp)) = fixture() else {
        return;
    };
    let tl = &fx.timeline;
    let mut preview = MediaSource::new(fx.sc.clone(), Mode::Preview, fx.media.clone());
    let mut exp_src = MediaSource::new(fx.sc.clone(), Mode::Export, fx.media.clone());
    let out = fx._dir.path().join("export.mkv");
    let opts = ExportOptions {
        preset: Preset::Lossless,
        range: None,
        short_side: None,
        hardware: Default::default(),
        loudness: None,
    };
    let report = export(
        &mut comp,
        tl,
        &mut exp_src,
        &fx.sc,
        &out,
        &opts,
        &mut |_, _| true,
    )
    .unwrap();
    assert_eq!(report.frames, 90);
    let mut reader = FrameReader::new(&fx.sc, &out, tl.format.fps, (320, 180));
    for f in CHECK_FRAMES {
        let p = comp.render_frame(tl, f, &mut preview).unwrap();
        let e = reader.frame(f).unwrap();
        assert_same(f, &p.data, &e.data);
    }
    // The exported file has sound where the video clip plays.
    let pr = probe(&fx.sc, &out).unwrap();
    assert!(pr.info.has_audio());
}

#[test]
fn rendering_is_deterministic() {
    let Some((fx, mut comp)) = fixture() else {
        return;
    };
    let mut src = MediaSource::new(fx.sc.clone(), Mode::Preview, fx.media.clone());
    let a = comp.render_frame(&fx.timeline, 47, &mut src).unwrap();
    let b = comp.render_frame(&fx.timeline, 47, &mut src).unwrap();
    assert_same(47, &a.data, &b.data);
    // Without pictures (titles, shapes) rendering is bit-exact.
    let mut graphics = fx.timeline.clone();
    graphics.tracks.remove(0);
    let c = comp.render_frame(&graphics, 47, &mut src).unwrap();
    let d = comp.render_frame(&graphics, 47, &mut src).unwrap();
    assert!(c.data == d.data);
}

#[test]
fn golden_frames() {
    let Some((fx, mut comp)) = fixture() else {
        return;
    };
    let mut src = MediaSource::new(fx.sc.clone(), Mode::Preview, fx.media.clone());
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    // Different GPUs anti-alias slightly differently; real regressions are far larger.
    let tolerance: f64 = std::env::var("GOLDEN_TOLERANCE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.5);
    let mut failures = vec![];
    for f in CHECK_FRAMES {
        let img = comp.render_frame(&fx.timeline, f, &mut src).unwrap();
        let path = Path::new(GOLDEN).join(format!("frame_{f:04}.png"));
        if update || !path.exists() {
            framehand_render::save_png(&path, &img).unwrap();
            eprintln!("wrote {}", path.display());
            continue;
        }
        let golden = framehand_render::load_png(&path).unwrap();
        let d = mean_abs_diff(&img.data, &golden.data);
        eprintln!("frame {f}: mean diff {d:.3}");
        if d > tolerance {
            let actual = std::env::temp_dir().join(format!("framehand_actual_{f:04}.png"));
            framehand_render::save_png(&actual, &img).unwrap();
            failures.push(format!(
                "frame {f}: mean diff {d:.3} > {tolerance} (actual saved to {})",
                actual.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn h264_export_plays() {
    let Some((fx, mut comp)) = fixture() else {
        return;
    };
    let mut src = MediaSource::new(fx.sc.clone(), Mode::Export, fx.media.clone());
    let out = fx._dir.path().join("out.mp4");
    let opts = ExportOptions {
        preset: Preset::H264,
        range: Some(framehand_core::Range::new(30, 40)),
        short_side: None,
        hardware: Default::default(),
        loudness: None,
    };
    let r = export(
        &mut comp,
        &fx.timeline,
        &mut src,
        &fx.sc,
        &out,
        &opts,
        &mut |_, _| true,
    )
    .unwrap();
    assert_eq!(r.frames, 40);
    let p = probe(&fx.sc, &out).unwrap();
    assert_eq!((p.info.width, p.info.height), (Some(320), Some(180)));
    assert!(
        (p.info.duration_secs.unwrap() - 1.6).abs() < 0.1,
        "{:?}",
        p.info.duration_secs
    );
    assert!(p.info.has_audio());
}
