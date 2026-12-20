//! Tool-layer tests: every tool answers, edits are atomic and undoable,
//! conflicting edits fail, and (with FFmpeg and a GPU adapter) a captioned
//! vertical short is cut, checked and exported from a talking clip.

use framehand_core::history::Author;
use framehand_core::project::Project;
use framehand_core::{Format, Rational};
use framehand_tools::{specs, ToolError, Workspace};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn agent() -> Author {
    Author::Agent {
        session: "test".into(),
    }
}

fn project(dir: &Path) -> PathBuf {
    Project::create(dir, "Tool test", Format::new(640, 360, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf()
}

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => o.text,
        Err(e) => panic!("{name} {args}: {e}"),
    }
}

/// The video id from "created video vid_xxx ...".
fn new_video(ws: &mut Workspace, format: &str) -> String {
    let t = call(
        ws,
        "video_create",
        json!({"name": "Short", "format": format}),
    );
    t.split_whitespace().nth(2).unwrap().to_string()
}

/// The first id after "created: " in an edit report.
fn created(report: &str) -> String {
    let line = report
        .lines()
        .find(|l| l.starts_with("created: ") && !l.starts_with("created: track "))
        .unwrap_or_else(|| panic!("nothing created in: {report}"));
    line["created: ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn specs_are_valid_mcp_tools() {
    let all = specs::all();
    assert!(all.len() >= 30);
    let mut names = std::collections::HashSet::new();
    for s in &all {
        assert!(names.insert(s.name), "duplicate tool {}", s.name);
        assert!(
            !s.name.is_empty()
                && s.name.len() <= 64
                && s.name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "bad tool name {}",
            s.name
        );
        assert_eq!(s.schema["type"], "object", "{}", s.name);
        assert!(!s.description.is_empty());
    }
}

#[test]
fn every_tool_is_handled() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    let mut ws = Workspace::open(&root, agent()).unwrap();
    for s in specs::all() {
        // Missing arguments are fine; an unknown tool is not.
        if let Err(ToolError::UnknownTool(n)) = ws.call(s.name, &json!({})) {
            panic!("tool {n} is listed but not handled");
        }
    }
    assert!(matches!(
        ws.call("nope", &json!({})),
        Err(ToolError::UnknownTool(_))
    ));
}

#[test]
fn edits_undo_and_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    let mut ws = Workspace::open(&root, agent()).unwrap();
    let vid = new_video(&mut ws, "landscape");

    let r = call(
        &mut ws,
        "text_add",
        json!({"video": vid, "text": "Hello", "at": 0, "duration": "2s"}),
    );
    let title = created(&r);
    assert!(title.starts_with("text_"), "{r}");

    let r = call(
        &mut ws,
        "captions_add",
        json!({"video": vid, "segments": [
            {"text": "first line", "start": "0s", "end": "1.5s"},
            {"text": "second line", "start": "1.5s", "end": "3s"}
        ]}),
    );
    assert_eq!(r.matches("created: text_").count(), 2, "{r}");

    let sum = call(&mut ws, "timeline_summary", json!({"video": vid}));
    assert!(
        sum.contains("Hello") && sum.contains("second line"),
        "{sum}"
    );

    // Undo removes the captions in one step, redo brings them back.
    let u = call(&mut ws, "undo", json!({"video": vid}));
    assert!(u.starts_with("undo:"), "{u}");
    let sum = call(&mut ws, "timeline_summary", json!({"video": vid}));
    assert!(!sum.contains("second line"), "{sum}");
    call(&mut ws, "redo", json!({"video": vid}));
    let sum = call(&mut ws, "timeline_summary", json!({"video": vid}));
    assert!(sum.contains("second line"), "{sum}");

    // The agent read the title at this revision...
    let got = call(
        &mut ws,
        "timeline_get",
        json!({"video": vid, "ids": [title]}),
    );
    let items: Value = serde_json::from_str(&got).unwrap();
    let rev = items[0]["item"]["rev"].as_u64().unwrap();

    // ...then the user moves it from another process (the app, the CLI).
    let mut user = Workspace::open(&root, Author::User).unwrap();
    call(
        &mut user,
        "item_move",
        json!({"video": vid, "id": title, "at": "1s"}),
    );

    // The agent's edit based on the old read fails clearly.
    let err = ws
        .call(
            "prop_set",
            &json!({"video": vid, "id": title, "path": "/text", "value": "Hi", "expect_rev": rev}),
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("changed"),
        "unexpected error: {err}"
    );
    // Without a stale read it works, and sees the user's move.
    call(
        &mut ws,
        "prop_set",
        json!({"video": vid, "id": title, "path": "/text", "value": "Hi"}),
    );
    let sum = call(&mut ws, "timeline_summary", json!({"video": vid}));
    assert!(sum.contains("\"Hi\""), "{sum}");

    // Undo history is saved with the video, so a new process can undo too.
    drop(ws);
    let mut ws = Workspace::open(&root, agent()).unwrap();
    let u = call(&mut ws, "undo", json!({"video": vid}));
    assert!(u.contains("prop_set") || u.contains("text"), "{u}");
    assert!(!call(&mut ws, "timeline_summary", json!({"video": vid})).contains("\"Hi\""));
    call(&mut ws, "redo", json!({"video": vid}));

    // A bad command in a batch leaves everything as it was.
    let before = call(&mut ws, "timeline_summary", json!({"video": vid}));
    assert!(ws
        .call(
            "edit",
            &json!({"video": vid, "commands": [
                {"op": "rename", "id": title, "name": "kept?"},
                {"op": "delete", "id": "clip_nope"}
            ]}),
        )
        .is_err());
    assert_eq!(
        before,
        call(&mut ws, "timeline_summary", json!({"video": vid}))
    );

    // Checkpoints and restore.
    let cp = call(
        &mut ws,
        "checkpoint",
        json!({"video": vid, "label": "turn 1"}),
    );
    let cp_id = cp.split_whitespace().nth(1).unwrap().to_string();
    call(&mut ws, "item_delete", json!({"video": vid, "id": title}));
    assert!(!call(&mut ws, "timeline_summary", json!({"video": vid})).contains("\"Hi\""));
    call(
        &mut ws,
        "checkpoint_restore",
        json!({"video": vid, "id": cp_id}),
    );
    assert!(call(&mut ws, "timeline_summary", json!({"video": vid})).contains("\"Hi\""));
    let list = call(&mut ws, "checkpoint_list", json!({"video": vid}));
    assert!(
        list.contains("turn 1") && list.contains("before restore"),
        "{list}"
    );

    // Reframing to vertical changes the format.
    let r = call(
        &mut ws,
        "format_reframe",
        json!({"video": vid, "aspect": "9:16"}),
    );
    assert!(r.contains("1080x1920"), "{r}");
    let v = call(&mut ws, "validate_run", json!({"video": vid}));
    assert!(!v.is_empty());
}

fn ffmpeg_ok(sc: &framehand_media::Sidecar, args: &[&str]) {
    let st = std::process::Command::new(&sc.ffmpeg)
        .args(["-v", "error", "-y"])
        .args(args)
        .status()
        .unwrap();
    assert!(st.success(), "ffmpeg {args:?}");
}

/// The M2 "done when" path, scripted: a 36 s talking clip with three long
/// pauses becomes a captioned vertical short of about 30 s.
#[test]
fn captioned_short_from_a_clip() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("talk.mp4");
    // Speech-like tone with pauses at 9-11 s, 19-21 s and 29-31 s.
    let tone = "sine=frequency=220:duration=36,volume='if(between(t,9,11)+between(t,19,21)+between(t,29,31),0,1)':eval=frame";
    ffmpeg_ok(
        &sc,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=36",
            "-f",
            "lavfi",
            "-i",
            tone,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            src.to_str().unwrap(),
        ],
    );

    let root = project(dir.path());
    let mut ws = Workspace::open(&root, agent()).unwrap();
    let vid = new_video(&mut ws, "landscape");
    let imp = call(
        &mut ws,
        "media_import",
        json!({"path": src, "license": "own", "tags": ["talk"]}),
    );
    let med = imp.split_whitespace().nth(1).unwrap().to_string();
    assert!(med.starts_with("med_"), "{imp}");
    assert!(call(&mut ws, "media_search", json!({"query": "talk"})).contains(&med));

    let r = call(&mut ws, "clip_add", json!({"video": vid, "media": med}));
    let clip = created(&r);
    let r = call(
        &mut ws,
        "cut_remove_silences",
        json!({"video": vid, "id": clip, "min_silence": 1.0}),
    );
    assert!(r.contains("removed 3"), "{r}");

    call(
        &mut ws,
        "format_reframe",
        json!({"video": vid, "aspect": "9:16"}),
    );
    // Keep the test quick: render the vertical short small.
    call(
        &mut ws,
        "edit",
        json!({"video": vid, "label": "small", "commands": [{"op": "set_format", "width": 180, "height": 320}]}),
    );
    let segs: Vec<Value> = (0..6)
        .map(|i| json!({"text": format!("Line {}", i + 1), "start": format!("{}s", i * 5), "end": format!("{}s", i * 5 + 5)}))
        .collect();
    call(
        &mut ws,
        "captions_add",
        json!({"video": vid, "segments": segs, "style": {"size": 18}}),
    );
    call(
        &mut ws,
        "text_add",
        json!({"video": vid, "text": "M2 test", "at": 0, "duration": "3s", "position": [0, -100], "style": {"size": 22}}),
    );

    let sum = call(&mut ws, "timeline_summary", json!({"video": vid}));
    eprintln!("{sum}");
    let tl = ws.project().load_timeline(&vid).unwrap();
    let secs = tl.duration() as f64 / tl.format.fps.as_f64();
    assert!((29.0..=31.5).contains(&secs), "duration {secs}s\n{sum}");

    let v = call(&mut ws, "validate_run", json!({"video": vid}));
    eprintln!("validate: {v}");

    let frames = match ws.call(
        "render_frames",
        &json!({"video": vid, "times": ["1s", "20s"], "width": 180}),
    ) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("no GPU adapter ({e}); skipping the render part");
            return;
        }
    };
    assert_eq!(frames.images.len(), 2);
    assert!(frames.images.iter().all(|i| i.data.starts_with(b"\x89PNG")));
    let sheet = ws
        .call("render_contact_sheet", &json!({"video": vid}))
        .unwrap();
    assert_eq!(sheet.images.len(), 1);

    let out = call(
        &mut ws,
        "render_export",
        json!({"video": vid, "preset": "h264", "wait": true}),
    );
    eprintln!("{out}");
    let file = std::fs::read_dir(ws.project().renders_dir(&vid))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "mp4"))
        .expect("an mp4 in renders/");
    let info = framehand_media::probe(&sc, &file).unwrap().info;
    let d = info.duration_secs.unwrap();
    assert!((d - secs).abs() < 0.2, "exported {d}s vs timeline {secs}s");
    assert_eq!((info.width, info.height), (Some(180), Some(320)));
    assert!(info.has_audio());
}
