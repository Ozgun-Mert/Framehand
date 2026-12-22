//! M6 tools: templates, OTIO export and playback proxies.

use framehand_core::history::Author;
use framehand_core::project::Project;
use framehand_core::{Format, Rational};
use framehand_tools::Workspace;
use serde_json::{json, Value};

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => o.text,
        Err(e) => panic!("{name} {args}: {e}"),
    }
}

fn setup() -> (tempfile::TempDir, std::path::PathBuf, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(
        dir.path(),
        "Polish",
        Format::new(320, 180, Rational::fps(25)),
    )
    .unwrap()
    .root()
    .to_path_buf();
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    let out = call(&mut ws, "video_create", json!({"name": "One"}));
    let video = out
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string();
    (dir, root, ws, video)
}

#[test]
fn templates_built_in_and_saved() {
    let (_d, root, mut ws, video) = setup();
    let list = call(&mut ws, "template_list", json!({}));
    assert!(
        list.contains("lower_third") && list.contains("title_card"),
        "{list}"
    );
    call(
        &mut ws,
        "template_apply",
        json!({"video": video, "template": "lower_third", "at": "1s"}),
    );
    let summary = call(&mut ws, "timeline_summary", json!({"video": video}));
    assert!(summary.contains("Name Surname"), "{summary}");
    assert!(summary.contains("trk_lower_third"), "{summary}");
    // Starts at 1s = frame 25.
    assert!(summary.contains(" 25-150 "), "{summary}");

    call(
        &mut ws,
        "template_save",
        json!({"video": video, "name": "My Intro", "description": "our intro"}),
    );
    assert!(root.join("templates/my-intro.json").is_file());
    let list = call(&mut ws, "template_list", json!({}));
    assert!(list.contains("my-intro: our intro"), "{list}");
    let out = call(&mut ws, "video_create", json!({"name": "Two"}));
    let two = out
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string();
    call(
        &mut ws,
        "template_apply",
        json!({"video": two, "template": "my-intro"}),
    );
    let s2 = call(&mut ws, "timeline_summary", json!({"video": two}));
    assert!(
        s2.contains("Name Surname") && s2.contains(" 25-150 "),
        "{s2}"
    );
    assert!(ws
        .call("template_apply", &json!({"video": two, "template": "nope"}))
        .is_err());
    assert!(ws
        .call(
            "template_save",
            &json!({"video": two, "name": "title_card"})
        )
        .is_err());
}

#[test]
fn otio_export_writes_a_timeline() {
    let (_d, _root, mut ws, video) = setup();
    call(
        &mut ws,
        "text_add",
        json!({"video": video, "text": "Hello", "at": 5, "duration": 20}),
    );
    let t = call(&mut ws, "export_otio", json!({"video": video}));
    let path = t.split_whitespace().find(|w| w.ends_with(".otio")).unwrap();
    let doc: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(doc["OTIO_SCHEMA"], "Timeline.1");
    let tracks = doc["tracks"]["children"].as_array().unwrap();
    let titles = tracks.iter().find(|t| t["name"] == "Titles").unwrap();
    assert_eq!(titles["children"][0]["OTIO_SCHEMA"], "Gap.1");
    assert_eq!(
        titles["children"][1]["metadata"]["framehand"]["text"],
        "Hello"
    );
}

#[test]
fn proxies_play_in_place_of_the_original() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    if framehand_render::Compositor::new().is_err() {
        eprintln!("no GPU adapter; skipping");
        return;
    }
    let (dir, root, mut ws, video) = setup();
    let src = dir.path().join("big.mp4");
    let ok = std::process::Command::new(&sc.ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25:duration=2",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&src)
        .status()
        .unwrap();
    assert!(ok.success());
    let t = call(
        &mut ws,
        "media_import",
        json!({"path": src, "license": "test"}),
    );
    let media = t
        .split_whitespace()
        .find(|w| w.starts_with("med_"))
        .unwrap()
        .to_string();
    call(
        &mut ws,
        "clip_add",
        json!({"video": video, "media": media, "at": 0}),
    );
    ws.set_use_proxies(false);
    let original = ws.frame_rgba(&video, 10, 320).unwrap();
    let t = call(
        &mut ws,
        "media_proxy",
        json!({"media": media, "height": 180, "wait": true}),
    );
    assert!(t.contains("proxy ready"), "{t}");
    let rec = Project::open(&root).unwrap().media_record(&media).unwrap();
    assert_eq!(
        rec.proxy.as_deref(),
        Some(format!("cache/proxies/{media}-180p.mp4").as_str())
    );
    ws.set_use_proxies(true);
    let proxied = ws.frame_rgba(&video, 10, 320).unwrap();
    assert_eq!(
        (proxied.width, proxied.height),
        (original.width, original.height)
    );
    // Same picture, slightly softer.
    let d: f64 = original
        .data
        .iter()
        .zip(&proxied.data)
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as f64)
        .sum::<f64>()
        / original.data.len() as f64;
    assert!(d < 12.0, "mean difference {d}");
    // Cached frames come back without rendering again.
    let again = ws.frame_rgba(&video, 10, 320).unwrap();
    assert!(again.data == proxied.data);
}
