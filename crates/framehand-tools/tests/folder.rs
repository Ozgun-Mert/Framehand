//! M9: any folder as a project. The user's media is used in place, agents
//! can't leave the folder, and sound found in it needs the user's word.

use framehand_core::project::Project;
use framehand_core::{Author, Format, Rational};
use framehand_tools::Workspace;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn agent(root: &Path) -> Workspace {
    let a = Author::Agent {
        session: "test".into(),
    };
    Workspace::open(root, a).unwrap().fenced()
}

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    ws.call(name, &args)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .text
}

fn fails(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => panic!("{name} should fail, but: {}", o.text),
        Err(e) => e.to_string(),
    }
}

fn vid(report: &str) -> String {
    report
        .split_whitespace()
        .find(|w| w.starts_with("vid_"))
        .unwrap()
        .to_string()
}

/// A folder with a picture, a sound and something that isn't media, and a
/// file next to it that agents must not reach. None without FFmpeg.
fn folder(dir: &Path) -> Option<PathBuf> {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return None;
    };
    let folder = dir.join("my channel");
    std::fs::create_dir_all(folder.join("music")).unwrap();
    let make = |src: &str, out: PathBuf, extra: &[&str]| {
        let st = std::process::Command::new(&sc.ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", src])
            .args(extra)
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success(), "{}", out.display());
    };
    make(
        "testsrc2=size=64x36:rate=1:duration=1",
        folder.join("logo.png"),
        &["-frames:v", "1"],
    );
    make(
        "sine=frequency=220:duration=2",
        folder.join("music/calm.wav"),
        &[],
    );
    std::fs::copy(folder.join("logo.png"), dir.join("private.png")).unwrap();
    std::fs::write(folder.join("notes.txt"), "hello").unwrap();
    std::fs::write(folder.join("app.ts"), "export const x = 1;").unwrap();
    Project::create_in_folder(
        &folder,
        "My channel",
        Format::new(320, 180, Rational::fps(25)),
    )
    .unwrap();
    Some(folder)
}

#[test]
fn media_in_the_folder_is_used_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = folder(dir.path()) else {
        return;
    };
    let mut ws = agent(&root);
    let v = vid(&call(&mut ws, "video_create", json!({"name": "One"})));
    let list = call(&mut ws, "media_list", json!({}));
    assert_eq!(list.lines().count(), 2, "{list}");
    assert!(list.contains("\"logo.png\" (not looked at yet)"), "{list}");
    assert!(call(&mut ws, "project_overview", json!({})).contains("2 media item(s)"));
    let logo = list
        .lines()
        .find(|l| l.contains("logo.png"))
        .and_then(|l| l.split_whitespace().next())
        .unwrap()
        .to_string();

    // First use reads it; the file stays where it is and nothing is copied.
    call(
        &mut ws,
        "clip_add",
        json!({"video": v, "media": logo, "duration": 25}),
    );
    let p = Project::open(&root).unwrap();
    let rec = p.media_record(&logo).unwrap();
    assert!(rec.in_folder && !rec.is_unread());
    assert_eq!((rec.info.width, rec.info.height), (Some(64), Some(36)));
    assert_eq!(p.media_path(&rec), root.join("logo.png"));
    let copies = std::fs::read_dir(p.root().join("media"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .count();
    assert_eq!(copies, 0);
    // Importing a file of the folder is the same item, not a copy.
    let r = call(&mut ws, "media_import", json!({"path": "logo.png"}));
    assert!(r.contains(&logo), "{r}");
    // A clip that arrives through `edit` is read too.
    std::fs::copy(root.join("logo.png"), root.join("two.png")).unwrap();
    let two = framehand_core::folder::id_for("two.png");
    call(
        &mut ws,
        "edit",
        json!({"video": v, "commands": [{"op": "place", "track": "trk_v1", "at": 50, "item":
            {"type": "clip", "id": "", "media": two, "source_in": {"frames": 0, "rate": "25"}, "duration": 10}}]}),
    );
    assert!(!p.media_record(&two).unwrap().is_unread());
}

#[test]
fn agents_stay_inside_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = folder(dir.path()) else {
        return;
    };
    let mut ws = agent(&root);
    let outside = dir.path().join("private.png");
    std::fs::write(dir.path().join("look.cube"), "LUT_3D_SIZE 2\n").unwrap();
    for path in [
        outside.to_string_lossy().into_owned(),
        "../private.png".into(),
        format!("{}/music/../../private.png", root.display()),
    ] {
        for link in [false, true] {
            let e = fails(&mut ws, "media_import", json!({"path": path, "link": link}));
            assert!(e.contains("outside the project folder"), "{path}: {e}");
        }
    }
    let e = fails(&mut ws, "lut_import", json!({"path": "../look.cube"}));
    assert!(e.contains("outside the project folder"), "{e}");
    // A link in the folder that leads out of it is outside too.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("innocent.png")).unwrap();
        let e = fails(&mut ws, "media_import", json!({"path": "innocent.png"}));
        assert!(e.contains("outside the project folder"), "{e}");
        assert!(!call(&mut ws, "media_list", json!({})).contains("innocent"));
    }
    // The user adds files from anywhere; those are copied in.
    let mut user = Workspace::open(&root, Author::User).unwrap();
    let r = call(&mut user, "media_import", json!({"path": outside}));
    assert!(r.contains("private.png"), "{r}");
    assert!(Project::open(&root)
        .unwrap()
        .media()
        .unwrap()
        .iter()
        .any(|m| !m.in_folder && !m.linked && m.name == "private.png"));
}

#[test]
fn sound_from_the_folder_waits_for_a_license() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = folder(dir.path()) else {
        return;
    };
    let mut ws = agent(&root);
    let v = vid(&call(&mut ws, "video_create", json!({"name": "One"})));
    let song = framehand_core::folder::id_for("music/calm.wav");
    let add = json!({"video": v, "media": song});
    // The agent can't answer for the user, whatever it says it is.
    call(
        &mut ws,
        "media_import",
        json!({"path": "music/calm.wav", "license": "CC0"}),
    );
    let e = fails(&mut ws, "clip_add", add.clone());
    assert!(e.contains("asking them"), "{e}");
    fails(&mut ws, "clip_add", add.clone());
    let mut user = Workspace::open(&root, Author::User).unwrap();
    let asks = user.license_asks();
    assert_eq!(asks.len(), 1, "asked once");
    assert_eq!((asks[0].name.as_str(), &asks[0].video), ("calm.wav", &v));

    // A no holds until the user says otherwise.
    user.license_answer(&song, None).unwrap();
    assert!(user.license_asks().is_empty());
    let e = fails(&mut ws, "clip_add", add.clone());
    assert!(e.contains("doesn't want"), "{e}");
    assert!(user.license_asks().is_empty(), "not asked again");

    // A call that waits goes on as soon as the user answers.
    std::fs::remove_file(root.join(".framehand/media/license-asks.json")).unwrap();
    let mut ws = agent(&root).with_ask_wait(Duration::from_secs(20));
    let t = std::thread::spawn(move || call(&mut ws, "clip_add", add));
    while user.license_asks().is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }
    user.license_answer(&song, Some("my own")).unwrap();
    assert!(t.join().unwrap().contains("created"));
    assert!(user.license_asks().is_empty());
    let rec = Project::open(&root).unwrap().media_record(&song).unwrap();
    assert_eq!(rec.license.as_deref(), Some("my own"));
}

#[test]
fn an_agents_title_gives_way_to_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(
        dir.path(),
        "Names",
        Format::new(320, 180, Rational::fps(25)),
    )
    .unwrap();
    let root = p.root().to_path_buf();
    let mut ws = agent(&root);
    let mut user = Workspace::open(&root, Author::User).unwrap();
    let v = vid(&call(
        &mut ws,
        "video_create",
        json!({"name": "make me a teaser for"}),
    ));
    let name = |n: &str| json!({"video": v, "name": n});
    call(&mut ws, "video_rename", name("Launch teaser"));
    call(
        &mut ws,
        "text_add",
        json!({"video": v, "text": "Hi", "at": 0, "duration": 25}),
    );
    call(&mut ws, "undo", json!({"video": v}));
    let now = || {
        Project::open(&root)
            .unwrap()
            .load_timeline(&v)
            .unwrap()
            .name
    };
    assert_eq!(now(), "Launch teaser", "undo leaves the name alone");
    call(&mut user, "video_rename", name("My teaser"));
    let r = call(&mut ws, "video_rename", name("Better teaser"));
    assert!(r.contains("kept \"My teaser\""), "{r}");
    assert_eq!(now(), "My teaser");
}

/// The chat's list of plain words for steps (app/src/chat/steps.json) has
/// every tool, so a new tool can't leak its name into the chat (M9 3.4).
#[test]
fn the_chat_has_words_for_every_tool() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src/chat/steps.json");
    let words: std::collections::BTreeMap<String, String> =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let tools: Vec<&str> = framehand_tools::specs::all()
        .iter()
        .map(|s| s.name)
        .collect();
    for t in &tools {
        assert!(words.contains_key(*t), "add {t} to app/src/chat/steps.json");
    }
    for w in words.keys() {
        assert!(tools.contains(&w.as_str()), "{w} is no tool any more");
    }
}
