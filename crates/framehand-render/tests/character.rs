//! Golden frames for code-drawn characters (plan 6.4): a rig drawn in a pose
//! with mouth cues, the same in preview and export, matching stored PNGs.

use framehand_core::memory::Memory;
use framehand_core::Timeline;
use framehand_media::Sidecar;
use framehand_render::{Compositor, MediaSource, Mode};
use serde_json::json;
use std::path::Path;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");

fn layer(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" viewBox=\"0 0 100 100\">{body}</svg>")
}

fn memory() -> Memory {
    serde_json::from_value(json!({
        "version": 1,
        "characters": {"pip": {
            "id": "pip", "name": "Pip",
            "rig": {
                "width": 100, "height": 100,
                "layers": [
                    {"name": "head", "svg": layer("<circle cx='50' cy='50' r='45' fill='#3cb371'/>")},
                    {"name": "eyes", "svg": layer("<circle cx='35' cy='40' r='6' fill='#fff'/><circle cx='65' cy='40' r='6' fill='#fff'/>")},
                    {"name": "brows", "svg": layer("<rect x='25' y='25' width='20' height='4' fill='#222'/><rect x='55' y='25' width='20' height='4' fill='#222'/>")},
                    {"name": "closed", "svg": layer("<rect x='35' y='68' width='30' height='4' fill='#222'/>")},
                    {"name": "open", "svg": layer("<ellipse cx='50' cy='70' rx='14' ry='10' fill='#611'/>")}
                ],
                "poses": {"idle": ["head", "eyes"], "frown": ["head", "eyes", "brows"]},
                "mouths": {"closed": "closed", "open": "open"},
                "default_pose": "idle"
            }
        }}
    }))
    .unwrap()
}

fn timeline() -> Timeline {
    serde_json::from_value(json!({
        "id": "vid_chr", "name": "chars",
        "format": {"width": 160, "height": 90, "fps": "25/1"},
        "memory_version": "v1",
        "tracks": [{"id": "trk_v1", "kind": "video", "name": "V1", "items": [
            {"type": "shape", "id": "shape_bg", "shape": {"kind": "rect", "width": 160, "height": 90}, "fill": "#202040", "duration": 20},
        ]}, {"id": "trk_c", "kind": "video", "name": "C", "items": [
            {"type": "character", "id": "chr_a", "character": "pip", "pose": "idle", "mouth": "closed",
             "mouth_cues": [{"at": 5, "shape": "open"}, {"at": 10, "shape": "closed"}],
             "duration": 12, "transform": {"position": [-35, 0], "scale": 0.8}},
            {"type": "character", "id": "chr_b", "character": "pip", "pose": "frown", "duration": 8,
             "transform": {"position": [35, 0], "scale": 0.6, "rotation": 10}}
        ]}]
    }))
    .unwrap()
}

#[test]
fn character_frames() {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let mut comp = match Compositor::new() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("no GPU adapter ({e}); skipping");
            return;
        }
    };
    let tl = timeline();
    let mem = memory();
    let mut prev = MediaSource::new(sc.clone(), Mode::Preview, vec![]).with_memory(&mem);
    let mut exp = MediaSource::new(sc, Mode::Export, vec![]).with_memory(&mem);
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    for f in [2i64, 7, 15] {
        let a = comp.render_frame(&tl, f, &mut prev).unwrap();
        let b = comp.render_frame(&tl, f, &mut exp).unwrap();
        assert_eq!(a.data, b.data, "frame {f}: preview and export differ");
        let path = Path::new(GOLDEN).join(format!("character_{f:04}.png"));
        if update || !path.exists() {
            framehand_render::save_png(&path, &a).unwrap();
            eprintln!("wrote {}", path.display());
            continue;
        }
        let g = framehand_render::load_png(&path).unwrap();
        let d: f64 = a
            .data
            .iter()
            .zip(&g.data)
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as f64)
            .sum::<f64>()
            / a.data.len() as f64;
        assert!(
            d <= 1.5,
            "frame {f}: mean diff {d:.3} from the golden frame"
        );
    }
    // The mouth opens between frames 5 and 10: dark red at the mouth.
    let open = comp.render_frame(&tl, 7, &mut prev).unwrap();
    let closed = comp.render_frame(&tl, 2, &mut prev).unwrap();
    // Below the closed-mouth line, inside the open mouth: rig y 76 -> 45 + 26 * 0.8.
    let px = |img: &framehand_media::RgbaImage, x: u32, y: u32| {
        let i = ((y * img.width + x) * 4) as usize;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    };
    let (mx, my) = (45, 45 + 21);
    let o = px(&open, mx, my);
    let c = px(&closed, mx, my);
    assert!(o[0] > 70 && o[1] < 40, "open mouth {o:?}");
    assert!(c[1] > 120, "closed mouth shows the head colour {c:?}");
    // A missing character is a clear error.
    let mut empty = MediaSource::new(Sidecar::locate().unwrap(), Mode::Preview, vec![]);
    let e = comp.render_frame(&tl, 2, &mut empty).unwrap_err();
    assert!(e.to_string().contains("character pip"), "{e}");
}
