//! Colour and effects (M5): clip effects, adjustment items over the tracks
//! below them, LUTs from the project's luts/ folder, and preview == export.
//! Needs ffmpeg and a GPU adapter; skips without them. `UPDATE_GOLDEN=1`
//! rewrites the golden PNGs.

use framehand_core::media::MediaRecord;
use framehand_core::Timeline;
use framehand_media::{probe, FrameReader, Preset, RgbaImage, Sidecar};
use framehand_render::{export, Compositor, ExportOptions, MediaSource, Mode};
use serde_json::json;
use std::path::{Path, PathBuf};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");

fn picture(dir: &Path) -> PathBuf {
    let (w, h) = (160u32, 90u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let k = ((y * w + x) * 4) as usize;
            let px = [(x * 255 / w) as u8, (y * 255 / h) as u8, 180, 255];
            data[k..k + 4].copy_from_slice(&px);
        }
    }
    let p = dir.join("ramp.png");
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

const INVERT: &str = "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";

/// Frames 0-9 plain, 10-19 greyscale, 20-29 under an adjustment item with an
/// inverting LUT and a vignette (the title above it stays as it is), 30-39
/// blurred and warmed.
fn timeline() -> Timeline {
    serde_json::from_value(json!({
        "id": "vid_fx", "name": "Effects", "format": {"width": 320, "height": 180, "fps": "25/1"},
        "tracks": [
            {"id": "v1", "kind": "video", "name": "V1", "items": [
                {"type": "clip", "id": "c_plain", "media": "m", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 10},
                {"type": "clip", "id": "c_grey", "media": "m", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 10,
                 "effects": [{"type": "color", "saturation": 0}]},
                {"type": "clip", "id": "c_under", "media": "m", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 10},
                {"type": "clip", "id": "c_blur", "media": "m", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 10,
                 "effects": [{"type": "blur", "radius": 8}, {"type": "color", "temperature": 1, "exposure": 0.5}]}
            ]},
            {"id": "v2", "kind": "video", "name": "Adjust", "items": [
                {"type": "gap", "duration": 20},
                {"type": "adjustment", "id": "adj", "duration": 10,
                 "effects": [{"type": "lut", "file": "invert.cube"}, {"type": "vignette", "amount": 0.8}]}
            ]},
            {"id": "v3", "kind": "video", "name": "Titles", "items": [
                {"type": "gap", "duration": 20},
                {"type": "shape", "id": "box", "duration": 10, "fill": "#ff0000",
                 "shape": {"kind": "rect", "width": 40, "height": 40}}
            ]}
        ]
    }))
    .unwrap()
}

struct Setup {
    dir: tempfile::TempDir,
    sc: Sidecar,
    media: Vec<(MediaRecord, PathBuf)>,
    comp: Compositor,
}

fn setup() -> Option<Setup> {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return None;
    };
    let comp = match Compositor::new() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("no GPU adapter ({e}); skipping");
            return None;
        }
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("luts")).unwrap();
    std::fs::write(dir.path().join("luts/invert.cube"), INVERT).unwrap();
    let img = picture(dir.path());
    let media = vec![record(&sc, "m", &img)];
    Some(Setup {
        dir,
        sc,
        media,
        comp,
    })
}

fn source(s: &Setup, mode: Mode) -> MediaSource {
    MediaSource::new(s.sc.clone(), mode, s.media.clone()).with_luts(s.dir.path().join("luts"))
}

fn px(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.width + x) * 4) as usize;
    img.data[i..i + 4].try_into().unwrap()
}

#[test]
fn effects_render_as_described() {
    let Some(mut s) = setup() else { return };
    let tl = timeline();
    let mut src = source(&s, Mode::Preview);
    let plain = s.comp.render_frame(&tl, 0, &mut src).unwrap();
    let grey = s.comp.render_frame(&tl, 10, &mut src).unwrap();
    let adj = s.comp.render_frame(&tl, 20, &mut src).unwrap();
    let blur = s.comp.render_frame(&tl, 30, &mut src).unwrap();

    // Greyscale: channels equal, and not black.
    for (x, y) in [(40, 90), (250, 120)] {
        let p = px(&grey, x, y);
        assert!(
            (p[0] as i32 - p[1] as i32).abs() <= 2 && (p[1] as i32 - p[2] as i32).abs() <= 2,
            "{p:?}"
        );
        assert!(p[0] > 20);
    }
    // Inverted under the adjustment (centre, where the vignette is weak).
    let (a, b) = (px(&plain, 160, 90), px(&adj, 170, 60));
    let a2 = px(&plain, 170, 60);
    assert!(
        (255 - a2[2] as i32 - b[2] as i32).abs() <= 6,
        "{a2:?} vs {b:?}"
    );
    let _ = a;
    // The red box is above the adjustment: still red, not inverted to cyan.
    let c = px(&adj, 160, 90);
    assert!(c[0] > 240 && c[1] < 15 && c[2] < 15, "{c:?}");
    // Vignette: corners darker than the inverted picture would be.
    let corner = px(&adj, 2, 2);
    let inv_corner = 255 - px(&plain, 2, 2)[2] as i32;
    assert!((corner[2] as i32) < inv_corner - 20, "{corner:?}");
    // Blur softens the picture's left edge against the black bars? The ramp
    // fills the frame, so compare neighbouring columns instead: blurred and
    // warmed means redder than plain.
    let (p, q) = (px(&plain, 160, 90), px(&blur, 160, 90));
    assert!(q[0] > p[0] && q[2] < p[2] + 10, "{p:?} {q:?}");

    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = vec![];
    for (name, img) in [("fx_grey", &grey), ("fx_adjust", &adj), ("fx_blur", &blur)] {
        let path = Path::new(GOLDEN).join(format!("{name}.png"));
        if update || !path.exists() {
            framehand_render::save_png(&path, img).unwrap();
            eprintln!("wrote {}", path.display());
            continue;
        }
        let g = framehand_render::load_png(&path).unwrap();
        let d = img
            .data
            .iter()
            .zip(&g.data)
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
            .sum::<u64>() as f64
            / img.data.len() as f64;
        eprintln!("{name}: mean diff {d:.3}");
        if d > 1.5 {
            failures.push(format!("{name}: mean diff {d:.3}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn effects_look_the_same_in_export() {
    let Some(mut s) = setup() else { return };
    let tl = timeline();
    let out = s.dir.path().join("fx.mkv");
    let mut exp = source(&s, Mode::Export);
    let opts = ExportOptions {
        preset: Preset::Lossless,
        range: None,
        short_side: None,
        hardware: Default::default(),
        loudness: None,
    };
    export(
        &mut s.comp,
        &tl,
        &mut exp,
        &s.sc,
        &out,
        &opts,
        &mut |_, _| true,
    )
    .unwrap();
    let mut reader = FrameReader::new(&s.sc, &out, tl.format.fps, (320, 180));
    let mut prev = source(&s, Mode::Preview);
    for f in [5, 15, 25, 35] {
        let p = s.comp.render_frame(&tl, f, &mut prev).unwrap();
        let e = reader.frame(f).unwrap();
        let max = p
            .data
            .iter()
            .zip(&e.data)
            .map(|(a, b)| (*a as i32 - *b as i32).abs())
            .max()
            .unwrap();
        assert!(max <= 1, "frame {f}: differs by {max}");
    }
}

#[test]
fn a_missing_lut_is_reported() {
    let Some(mut s) = setup() else { return };
    let mut tl = timeline();
    if let framehand_core::Item::Adjustment(a) = &mut tl.tracks[1].items[1] {
        a.effects[0] = serde_json::from_value(json!({"type": "lut", "file": "nope.cube"})).unwrap();
    }
    let mut src = source(&s, Mode::Preview);
    let e = s.comp.render_frame(&tl, 20, &mut src).unwrap_err();
    assert!(e.to_string().contains("nope.cube"), "{e}");
}
