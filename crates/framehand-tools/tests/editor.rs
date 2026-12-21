//! M5 tools the editor and agents share: effects, adjustment items, LUTs,
//! the track mixer and export presets.

use framehand_core::history::Author;
use framehand_core::project::Project;
use framehand_core::{Format, Item, Rational};
use framehand_tools::Workspace;
use serde_json::{json, Value};

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => o.text,
        Err(e) => panic!("{name} {args}: {e}"),
    }
}

fn fails(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => panic!("{name} should fail, got {}", o.text),
        Err(e) => e.to_string(),
    }
}

const INVERT: &str = "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";

#[test]
fn effects_adjustments_luts_and_the_mixer() {
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(dir.path(), "Edit", Format::new(320, 180, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    let out = call(&mut ws, "video_create", json!({"name": "Cut"}));
    let video = out
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string();

    // A LUT that isn't imported yet is refused with what to do.
    let e = fails(
        &mut ws,
        "adjustment_add",
        json!({"video": video, "at": 0, "duration": "2s", "effects": [{"type": "lut", "file": "invert.cube"}]}),
    );
    assert!(e.contains("lut_import"), "{e}");
    let cube = dir.path().join("invert.cube");
    std::fs::write(&cube, INVERT).unwrap();
    let t = call(&mut ws, "lut_import", json!({"path": cube}));
    assert!(t.contains("invert.cube"), "{t}");
    std::fs::write(dir.path().join("bad.cube"), "LUT_3D_SIZE 3\n0 0 0\n").unwrap();
    fails(
        &mut ws,
        "lut_import",
        json!({"path": dir.path().join("bad.cube")}),
    );

    let t = call(
        &mut ws,
        "adjustment_add",
        json!({"video": video, "at": 0, "duration": "2s", "effects": [{"type": "lut", "file": "invert.cube"}]}),
    );
    assert!(t.contains("created"), "{t}");
    let tl = Project::open(&root).unwrap().load_timeline(&video).unwrap();
    let adj_track = tl.tracks.last().unwrap();
    assert_eq!(adj_track.id, "trk_adj");
    let Some(Item::Adjustment(a)) = adj_track.items.first() else {
        panic!("{:?}", adj_track.items)
    };
    let adj = a.id.clone();
    assert_eq!(a.duration, 50);

    call(
        &mut ws,
        "effect_add",
        json!({"video": video, "id": adj, "effect": {"type": "vignette", "amount": 0.5}}),
    );
    call(
        &mut ws,
        "effect_add",
        json!({"video": video, "id": adj, "index": 0, "effect": {"type": "color", "exposure": 1}}),
    );
    let e = fails(
        &mut ws,
        "effect_add",
        json!({"video": video, "id": adj, "effect": {"type": "sparkles"}}),
    );
    assert!(e.contains("Types"), "{e}");
    // Keyframe an effect's number like any property.
    call(
        &mut ws,
        "keyframe_set",
        json!({"video": video, "id": adj, "path": "/effects/0/exposure", "t": "1s", "value": 0}),
    );
    let summary = call(&mut ws, "timeline_summary", json!({"video": video}));
    assert!(
        summary.contains("fx[color, lut invert.cube, vignette]"),
        "{summary}"
    );
    call(
        &mut ws,
        "effect_remove",
        json!({"video": video, "id": adj, "index": 1}),
    );
    let summary = call(&mut ws, "timeline_summary", json!({"video": video}));
    assert!(summary.contains("fx[color, vignette]"), "{summary}");
    // Text can't take effects.
    let t = call(
        &mut ws,
        "text_add",
        json!({"video": video, "text": "Hi", "at": 0, "duration": "1s"}),
    );
    let text_id = t
        .split_whitespace()
        .find(|w| w.starts_with("text_"))
        .unwrap()
        .trim_end_matches(',')
        .to_string();
    fails(
        &mut ws,
        "effect_add",
        json!({"video": video, "id": text_id, "effect": {"type": "blur", "radius": 2}}),
    );

    // Mixer fader.
    call(
        &mut ws,
        "track_set",
        json!({"video": video, "track": "trk_a1", "volume": 0.5, "muted": true}),
    );
    let tl = Project::open(&root).unwrap().load_timeline(&video).unwrap();
    let a1 = tl.tracks.iter().find(|t| t.id == "trk_a1").unwrap();
    assert_eq!((a1.volume, a1.muted), (0.5, true));
    fails(
        &mut ws,
        "track_set",
        json!({"video": video, "track": "trk_a1", "volume": 9}),
    );
    // One undo step per call.
    call(&mut ws, "undo", json!({"video": video}));
    let tl = Project::open(&root).unwrap().load_timeline(&video).unwrap();
    assert_eq!(
        tl.tracks.iter().find(|t| t.id == "trk_a1").unwrap().volume,
        1.0
    );

    let presets = call(&mut ws, "export_presets", json!({}));
    assert!(
        presets.contains("shorts") && presets.contains("youtube_1080p"),
        "{presets}"
    );
    let e = fails(
        &mut ws,
        "render_export",
        json!({"video": video, "preset": "vhs"}),
    );
    assert!(e.contains("youtube_1080p"), "{e}");
}

#[test]
fn export_preset_sets_the_file_size() {
    if framehand_media::Sidecar::locate().is_err() || framehand_render::Compositor::new().is_err() {
        eprintln!("needs ffmpeg and a GPU adapter; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(dir.path(), "Exp", Format::new(320, 180, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    let out = call(&mut ws, "video_create", json!({"name": "Clip"}));
    let video = out
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string();
    call(
        &mut ws,
        "text_add",
        json!({"video": video, "text": "Size", "at": 0, "duration": 10}),
    );
    let t = call(
        &mut ws,
        "render_export",
        json!({"video": video, "preset": "web_720p", "wait": true}),
    );
    let path = t.split_whitespace().find(|w| w.ends_with(".mp4")).unwrap();
    assert!(path.contains("web_720p"), "{t}");
    let sc = framehand_media::Sidecar::locate().unwrap();
    let p = framehand_media::probe(&sc, std::path::Path::new(path)).unwrap();
    assert_eq!((p.info.width, p.info.height), (Some(1280), Some(720)));
}

/// Tool arguments can't reach files outside the project or read files that
/// aren't media (security review, Dec 2026).
#[test]
fn tool_arguments_stay_inside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(dir.path(), "Safe", Format::new(320, 180, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf();
    // A timeline outside the project that a "../" id would point at.
    let outside = dir.path().join("evil");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("timeline.json"), "{}").unwrap();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    for id in ["../../evil", "..", "vid_1/../../x", "C:\\temp"] {
        let e = fails(&mut ws, "timeline_get", json!({"video": id}));
        assert!(e.contains("not found") || e.contains("video"), "{e}");
    }
    let secret = dir.path().join("notes.txt");
    std::fs::write(&secret, "a private note").unwrap();
    let e = fails(&mut ws, "media_import", json!({"path": secret}));
    assert!(e.contains("not a video"), "{e}");
    let e = fails(&mut ws, "lut_import", json!({"path": secret}));
    assert!(e.contains(".cube"), "{e}");
}

/// M7: generated media comes in with its prompt, model and source recorded,
/// and only from public https addresses.
#[test]
fn generated_media_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(dir.path(), "Gen", Format::new(320, 180, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    for url in [
        "http://cdn.example.com/a.mp4",
        "https://127.0.0.1/a.mp4",
        "https://localhost/x.png",
    ] {
        let e = fails(
            &mut ws,
            "generation_import",
            json!({"url": url, "prompt": "fox", "model": "m"}),
        );
        assert!(e.contains("https") || e.contains("public"), "{e}");
    }
    // A generated picture already on disk (the download itself needs the web).
    let png = dir.path().join("fox.png");
    std::fs::write(
        &png,
        framehand_tools::png_bytes(&framehand_media::RgbaImage::new(4, 4)),
    )
    .unwrap();
    let t = match ws.import_generated(
        &png,
        &json!({"characters": ["mira"], "job": "job_42"}),
        "a red fox at dawn",
        "soul",
        "higgsfield",
    ) {
        Ok(o) => o.text,
        Err(e) if e.to_string().contains("ffmpeg") || e.to_string().contains("ffprobe") => {
            eprintln!("skipping: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    assert!(t.contains("imported"), "{t}");
    let p = Project::open(&root).unwrap();
    let rec = p.media().unwrap().pop().unwrap();
    let g = rec.generated.unwrap();
    assert_eq!(g.prompt, "a red fox at dawn");
    assert_eq!(g.model, "soul");
    assert_eq!(g.source.as_deref(), Some("higgsfield"));
    assert_eq!(g.job.as_deref(), Some("job_42"));
    assert_eq!(g.character_ids, vec!["mira".to_string()]);
    assert!(rec.tags.iter().any(|t| t == "generated"));
    assert!(rec.license.unwrap().contains("higgsfield"));
}

/// M8: a vertical copy of a wide video follows the person across the frame.
#[test]
fn reframe_follows_the_person() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // A skin-coloured "person" walking from left to right over 4 seconds.
    let clip = dir.path().join("walk.mp4");
    let ok = sc
        .command(&sc.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x465a6e:s=640x360:r=25:d=4",
            "-f",
            "lavfi",
            "-i",
            "color=c=0xe0ac8c:s=60x200:r=25:d=4",
            "-filter_complex",
            "[0][1]overlay=x='40+t*130':y=100",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let root = Project::create(
        dir.path(),
        "Reframe",
        Format::new(1920, 1080, Rational::fps(25)),
    )
    .unwrap()
    .root()
    .to_path_buf();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    let out = call(
        &mut ws,
        "video_create",
        json!({"name": "Wide", "format": "landscape"}),
    );
    let video = out
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string();
    let t = call(&mut ws, "media_import", json!({"path": clip}));
    let media = t
        .split_whitespace()
        .find(|w| w.starts_with("med_"))
        .unwrap()
        .to_string();
    call(
        &mut ws,
        "clip_add",
        json!({"video": video, "media": media, "track": "trk_v1", "at": 0}),
    );
    let t = call(&mut ws, "reframe_vertical", json!({"video": video}));
    let vert = t
        .split_whitespace()
        .find(|w| w.starts_with("vid_") && *w != video)
        .unwrap()
        .trim_end_matches(':')
        .to_string();
    let p = Project::open(&root).unwrap();
    let tl = p.load_timeline(&vert).unwrap();
    assert_eq!((tl.format.width, tl.format.height), (1080, 1920));
    let c = tl
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .find_map(|i| match i {
            Item::Clip(c) => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    // The person moves right, so the picture slides left (x decreases).
    let first = c.transform.position.at(0)[0];
    let last = c.transform.position.at(c.duration - 1)[0];
    assert!(first > 300.0, "starts on the left: {first}");
    assert!(last < -300.0, "ends on the right: {last}");
    // The original stays wide.
    assert_eq!(p.load_timeline(&video).unwrap().format.width, 1920);
}
