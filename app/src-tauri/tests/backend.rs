//! The app's backend without a window. The chat test drives a fake Claude
//! Code (`fh-fake-cli` from framehand-agents, built with `--features
//! test-clis`) that reaches Framehand through this app's own `mcp` mode.
//! Point FRAMEHAND_TEST_FAKE_CLI at it; without it that test skips.

use framehand_agents::{AgentEvent, Cli};
use framehand_app::backend::{name_from, Backend, Message};
use framehand_app::sidebar::{Choice, VideoRef};
use std::path::{Path, PathBuf};

fn say(text: &str) -> Message {
    Message {
        cli: Cli::Claude,
        model: None,
        effort: None,
        text: text.into(),
        deep_check: false,
        files: vec![],
    }
}

/// The fake Claude Code, or None to skip.
fn fake_claude() -> bool {
    match std::env::var_os("FRAMEHAND_TEST_FAKE_CLI") {
        Some(f) => {
            std::env::set_var("FRAMEHAND_CLAUDE", f);
            true
        }
        None => {
            eprintln!("skipping: set FRAMEHAND_TEST_FAKE_CLI to fh-fake-cli");
            false
        }
    }
}

fn backend(tmp: &std::path::Path) -> Backend {
    let b = Backend::new(
        &tmp.join("config"),
        PathBuf::from(env!("CARGO_BIN_EXE_framehand-app")),
    );
    b.set_projects_dir(tmp.join("projects")).unwrap();
    b
}

#[test]
fn projects_videos_and_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    assert!(b.projects().unwrap().is_empty());
    assert!(b.create_project("  ", "landscape", 30).is_err());
    let p = b.create_project("Demo", "vertical", 25).unwrap();
    let list = b.projects().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].format, "1080x1920 25fps");

    let v = b.create_video(&p, "First", None, None).unwrap();
    assert!(v.starts_with("vid_"), "{v}");
    let s = b.video_state(&p, &v).unwrap();
    assert_eq!((s.width, s.height, s.frames), (1080, 1920, 0));
    assert!(s.rev > 0);

    let o = b.overview(&p).unwrap();
    assert_eq!(o["videos"].as_array().unwrap().len(), 1);
    assert_eq!(o["auto_approve"], false);
    b.set_auto_approve(&p, true).unwrap();
    assert_eq!(b.overview(&p).unwrap()["auto_approve"], true);
    assert!(b.proposals(&p).unwrap().as_array().unwrap().is_empty());
    assert!(b.history(&p, &v, "restore", None).is_err());

    // The projects folder setting survives a restart.
    let again = Backend::new(&tmp.path().join("config"), PathBuf::from("x"));
    assert_eq!(again.settings().projects_dir, tmp.path().join("projects"));
}

#[test]
fn chat_edits_through_the_apps_own_mcp_mode() {
    if !fake_claude() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    let p = b.create_project("Chat", "landscape", 30).unwrap();
    let v = b.create_video(&p, "Talk", None, None).unwrap();

    let mut events = vec![];
    b.send(&p, &v, &say("Hello app"), &mut |e| events.push(e.clone()))
        .unwrap();
    assert!(
        events.iter().any(
            |e| matches!(e, AgentEvent::ToolCall { name, framehand: true, .. } if name == "text_add")
        ),
        "{events:?}"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, AgentEvent::Checkpoint { .. })));
    let s = b.video_state(&p, &v).unwrap();
    assert!(s.summary.contains("Hello app"), "{}", s.summary);
    assert!(s.frames > 0);
    assert_eq!(b.checkpoints(&p, &v).unwrap().len(), 2);
    let first = b.chat_history(&p, &v).unwrap()[0].clone();
    assert_eq!(first["text"], "Hello app");

    // The small live preview.
    match b.preview(&p, &v, 0, 320) {
        Ok(url) => assert!(url.starts_with("data:image/png;base64,"), "{url:.40}"),
        Err(e) if e.to_lowercase().contains("adapter") || e.to_lowercase().contains("gpu") => {
            eprintln!("preview skipped: {e}")
        }
        Err(e) => panic!("preview failed: {e}"),
    }

    // The user can undo the agent's edit from the app.
    b.history(&p, &v, "undo", None).unwrap();
    assert!(!b.video_state(&p, &v).unwrap().summary.contains("Hello app"));
    b.history(&p, &v, "redo", None).unwrap();
    assert!(b.video_state(&p, &v).unwrap().summary.contains("Hello app"));

    // Or go back to before a message. The chat stays, with a line about it.
    b.restore_before(&p, &v, first["before"].as_str().unwrap(), "Hello app")
        .unwrap();
    assert!(!b.video_state(&p, &v).unwrap().summary.contains("Hello app"));
    let log = b.chat_history(&p, &v).unwrap();
    assert_eq!(log.last().unwrap()["role"], "note");
    assert_eq!(log.last().unwrap()["restored"], "Hello app");
    // Undo brings back what the restore replaced.
    b.history(&p, &v, "undo", None).unwrap();
    assert!(b.video_state(&p, &v).unwrap().summary.contains("Hello app"));
}

fn png(at: &Path) {
    // A 1x1 picture.
    let img = framehand_media::RgbaImage {
        width: 1,
        height: 1,
        data: vec![255, 0, 0, 255],
    };
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, framehand_tools::png_bytes(&img)).unwrap();
}

#[test]
fn first_names_come_from_the_message() {
    assert_eq!(name_from("Make a teaser"), "Make a teaser");
    assert_eq!(
        name_from("\n  Make a six second title card that says Framehand, orange on black"),
        "Make a six second title card that says…"
    );
    assert_eq!(name_from(" \n "), "New video");
    assert!(name_from(&"x".repeat(500)).chars().count() <= 60);
}

/// M9: pick a folder, type a request, get a video; and what the sidebar shows.
#[test]
fn folders_new_videos_and_the_sidebar() {
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    let old = b.create_project("Old one", "landscape", 25).unwrap();
    let folder = tmp.path().join("videos").join("formsynced");
    png(&folder.join("logo.png"));

    // Picking a folder makes nothing yet.
    let pick = b.pick_folder(&folder).unwrap();
    assert!(!pick.is_project);
    assert_eq!(pick.name, "formsynced");
    assert!(!folder.join(".framehand").exists());
    assert!(b.pick_folder(&tmp.path().join("nope")).is_err());

    let v = b
        .new_video(&folder, "Make a short teaser", "vertical", 60)
        .unwrap();
    let s = b.video_state(&folder, &v.video).unwrap();
    assert_eq!((s.width, s.height, s.fps), (1080, 1920, 60.0));
    assert_eq!(s.name, "Make a short teaser");
    assert!(b.pick_folder(&folder).unwrap().is_project);
    // The file of the folder is there, and nothing was copied.
    let media = b.media(&folder).unwrap();
    assert_eq!(media["files"][0]["path"], "logo.png");
    assert_eq!(media["more"], false);

    // The next video starts with the same format.
    let list = b.sidebar().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(
        (list[0].name.as_str(), &list[0].path),
        ("formsynced", &folder)
    );
    assert_eq!((list[0].aspect.as_str(), list[0].fps), ("vertical", 60));
    assert_eq!(list[1].path, old, "older projects show by themselves");

    b.rename_video(&folder, &v.video, "Teaser").unwrap();
    assert!(b.rename_video(&folder, &v.video, " ").is_err());
    b.rename_project(&folder, "FormSynced").unwrap();
    b.pin_video(v.clone(), true);
    b.pin_project(&old, true);
    b.open_project(&folder, false);
    let list = b.sidebar().unwrap();
    assert_eq!(list[0].path, old, "pinned projects go first");
    let mine = &list[1];
    assert_eq!((mine.name.as_str(), mine.open), ("FormSynced", false));
    assert_eq!(
        (mine.videos[0].name.as_str(), mine.videos[0].pinned),
        ("Teaser", true)
    );

    // Kept between runs.
    let again = Backend::new(&tmp.path().join("config"), PathBuf::from("x"));
    assert!(again.sidebar().unwrap()[1].videos[0].pinned);

    // Removing a project from the sidebar touches no file; adding its folder
    // brings it back.
    b.remove_project(&folder);
    b.remove_project(&old);
    assert!(b.sidebar().unwrap().is_empty());
    assert!(folder.join(".framehand/project.json").is_file());
    b.add_folder(&folder, "landscape", 30).unwrap();
    b.add_folder(&old, "landscape", 30).unwrap();
    let list = b.sidebar().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].videos.len(), 1);

    // A folder that went away stays listed as missing.
    std::fs::rename(&folder, tmp.path().join("videos").join("moved")).unwrap();
    assert!(b.sidebar().unwrap()[0].missing);
}

/// Deleting moves the video to the Recycle Bin (the trash on Linux, kept in
/// the test's own folder there).
#[cfg(target_os = "linux")]
#[test]
fn delete_moves_the_video_to_the_trash() {
    let tmp = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    std::env::set_var("XDG_DATA_HOME", tmp.path().join("data"));
    let b = backend(tmp.path());
    let p = b.create_project("Bin", "landscape", 25).unwrap();
    let v = b.create_video(&p, "Gone", None, None).unwrap();
    let kept = b.create_video(&p, "Kept", None, None).unwrap();
    let at = |video: &str| VideoRef {
        project: p.clone(),
        video: video.into(),
    };
    b.pin_video(at(&v), true);
    let dir = b.folder_of(&p, Some(&v)).unwrap();
    b.delete_video(&p, &v).unwrap();
    assert!(!dir.exists());
    let videos = &b.sidebar().unwrap()[0].videos;
    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0].id, kept);
    assert!(b.delete_video(&p, &v).is_err(), "gone already");
    assert!(b.delete_video(&p, "../..").is_err());
    let trashed = tmp.path().join("data/Trash/files").join(&v);
    assert!(trashed.join("timeline.json").is_file(), "can be restored");
}

#[test]
fn files_added_to_a_message() {
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    if framehand_media::Sidecar::locate().is_err() {
        eprintln!("ffmpeg not found; skipping");
        return;
    }
    let folder = tmp.path().join("mine");
    png(&folder.join("in.png"));
    png(&tmp.path().join("out.png"));
    b.add_folder(&folder, "landscape", 30).unwrap();
    let files = b
        .attach(
            &folder,
            &[folder.join("in.png"), tmp.path().join("out.png")],
        )
        .unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(
        (files[0].name.as_str(), files[0].kind.as_str()),
        ("in.png", "image")
    );
    let media = b.media(&folder).unwrap();
    let find = |name: &str| {
        media["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(find("in.png")["in_folder"], true, "used in place");
    assert!(find("out.png")["path"]
        .as_str()
        .unwrap()
        .starts_with("media/"));
    // The bin's small picture, however big the file is.
    let id = find("in.png")["id"].as_str().unwrap().to_string();
    let small = b.media_frame(&folder, &id, 0.0, 96).unwrap();
    assert!(small.starts_with("data:image/jpeg;base64,"));
    let e = b
        .attach(&folder, &[tmp.path().join("notes.txt")])
        .unwrap_err();
    assert!(e.starts_with("notes.txt"), "{e}");
    // A pasted picture has no path of its own.
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD
        .encode(std::fs::read(tmp.path().join("out.png")).unwrap());
    assert!(b.keep_pasted("evil.exe", &data).is_err());
    let p = b.keep_pasted("../../image.png", &data).unwrap();
    assert!(p.starts_with(tmp.path().join("config").join("pasted")));
    assert_eq!(
        b.attach(&folder, std::slice::from_ref(&p)).unwrap()[0].name,
        "image.png"
    );
    assert!(!p.exists(), "it moved into the project");
}

/// M9: the menu's list comes from the CLI and is kept for the next start.
#[test]
fn models_are_kept_between_starts() {
    if !fake_claude() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    assert!(b.models()[0].models.is_empty() && b.models()[0].installed);
    let now = b.refresh_models();
    assert_eq!(now[0].models[1].name, "Fake Large 2.1");
    let again = Backend::new(&tmp.path().join("config"), PathBuf::from("x"));
    assert_eq!(again.models()[0].models.len(), now[0].models.len());
    for e in walk(&tmp.path().join("config")) {
        let text = String::from_utf8_lossy(&std::fs::read(&e).unwrap()).into_owned();
        assert!(
            !text.contains("example.com"),
            "{}: account kept",
            e.display()
        );
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

/// M9: two videos work at the same time, each with its own state, and one can
/// be stopped alone.
#[test]
fn two_videos_at_once() {
    use std::sync::Arc;
    use std::time::Duration;
    if !fake_claude() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let b = Arc::new(backend(tmp.path()));
    let p = b.create_project("Both", "landscape", 25).unwrap();
    let ids: Vec<String> = ["One", "Two"]
        .iter()
        .map(|n| b.create_video(&p, n, None, None).unwrap())
        .collect();
    let threads: Vec<_> = ids
        .iter()
        .map(|v| {
            let (b, p, v) = (b.clone(), p.clone(), v.clone());
            std::thread::spawn(move || b.send(&p, &v, &say("wait please"), &mut |_| {}))
        })
        .collect();
    let until = |n: usize| {
        for _ in 0..200 {
            if b.running().len() == n {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{:?}", b.running());
    };
    until(2);
    // Both are past their first words, so both really work at once.
    for v in &ids {
        for _ in 0..200 {
            let log = b.chat_history(&p, v).unwrap();
            if log.iter().any(|e| e["event"]["kind"] == "text") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    assert_eq!(b.running().len(), 2);
    let e = b.send(&p, &ids[0], &say("again"), &mut |_| {}).unwrap_err();
    assert!(e.contains("busy"), "{e}");
    b.stop(&p, &ids[0]);
    until(1);
    assert_eq!(b.running()[0].video, ids[1]);
    b.stop(&p, &ids[1]);
    until(0);
    for t in threads {
        assert_eq!(t.join().unwrap().unwrap_err(), "stopped");
    }
    // Finished and not looked at yet, until it's opened.
    let unseen = |b: &Backend| {
        b.sidebar().unwrap()[0]
            .videos
            .iter()
            .filter(|v| v.unseen)
            .count()
    };
    assert_eq!(unseen(&b), 2);
    b.seen(VideoRef {
        project: p.clone(),
        video: ids[0].clone(),
    });
    assert_eq!(unseen(&b), 1);

    // The pick is kept per video; new ones start with the last used.
    let pick = Choice {
        cli: Cli::Claude,
        model: Some("fake-large".into()),
        effort: Some("high".into()),
    };
    b.set_choice(Some(&p), Some(&ids[1]), pick.clone());
    assert_eq!(b.choice(&p, &ids[0]).unwrap().model, None);
    assert_eq!(b.choice(&p, &ids[1]), Some(pick.clone()));
    assert_eq!(b.choice(&p, "vid_new"), Some(pick));
}

#[test]
fn editor_monitor_sound_scopes_and_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    let p = b.create_project("Ed", "landscape", 25).unwrap();
    let v = b.create_video(&p, "Cut", None, None).unwrap();
    b.tool(
        &p,
        "text_add",
        serde_json::json!({"video": v, "text": "Hi", "at": 0, "duration": 25}),
    )
    .unwrap();
    let tl = b.timeline(&p, &v).unwrap();
    let text = tl["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["items"].as_array().unwrap().iter())
        .find(|i| i["type"] == "text")
        .unwrap()
        .clone();
    let id = text["id"].as_str().unwrap().to_string();
    let rev = text["rev"].as_u64().unwrap();

    // Edits from the editor are commands, with the revision it saw.
    let out = b
        .edit(
            &p,
            &v,
            serde_json::json!([{"op": "move", "id": id, "at": 10}]),
            Some(serde_json::json!({id.clone(): rev})),
            Some("move title".into()),
        )
        .unwrap();
    assert!(out.contains("ok"), "{out}");
    // A stale revision is refused, so an agent's change isn't overwritten.
    let e = b
        .edit(
            &p,
            &v,
            serde_json::json!([{"op": "move", "id": id, "at": 0}]),
            Some(serde_json::json!({id.clone(): rev})),
            None,
        )
        .unwrap_err();
    assert!(e.to_lowercase().contains("changed"), "{e}");
    assert!(b.presets().as_array().unwrap().len() >= 6);
    assert!(b.luts(&p).unwrap().is_empty());
    assert!(b.media(&p).unwrap()["files"].as_array().unwrap().is_empty());

    match b.frame_raw(&p, &v, 12, 320) {
        Ok(raw) => {
            let w = u32::from_le_bytes(raw[0..4].try_into().unwrap());
            let h = u32::from_le_bytes(raw[4..8].try_into().unwrap());
            assert_eq!((w, h), (320, 180));
            assert_eq!(raw.len(), 8 + 320 * 180 * 4);
            let s = b.scopes(&p, &v, 12).unwrap();
            assert_eq!(s["histogram"]["luma"].as_array().unwrap().len(), 256);
            assert!(s["waveform"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png"));
        }
        Err(e) if e.to_lowercase().contains("gpu") || e.contains("ffmpeg") => {
            eprintln!("monitor skipped: {e}")
        }
        Err(e) => panic!("{e}"),
    }
    match b.preview_mix(&p, &v) {
        Ok(wav) => assert_eq!(&wav[0..4], b"RIFF"),
        Err(e) if e.contains("ffmpeg") => eprintln!("sound skipped: {e}"),
        Err(e) => panic!("{e}"),
    }
}

/// M7: a Higgsfield call waits for the user's answer in the app; Stop says no.
#[test]
fn approvals_wait_for_the_user() {
    use framehand_agents::ApprovalAsk;
    use std::sync::{mpsc, Arc};
    let tmp = tempfile::tempdir().unwrap();
    let b = Arc::new(backend(tmp.path()));
    // Not chosen yet: agents get no Higgsfield.
    assert!(!b.settings().higgsfield_on());
    assert!(b.set_higgsfield_mode("maybe").is_err());
    assert!(b.set_higgsfield_mode("auto").unwrap().higgsfield_on());
    assert!(!b.set_higgsfield_mode("off").unwrap().higgsfield_on());
    let s = b.set_higgsfield_mode("ask").unwrap();
    assert!(s.higgsfield_on() && s.higgsfield_mode == "ask");
    let (tx, rx) = mpsc::channel();
    b.approvals.set_notify(move |v| tx.send(v).unwrap());
    let ask = ApprovalAsk {
        server: "higgsfield".into(),
        tool: "generate_video".into(),
        input: serde_json::json!({"prompt": "fox"}),
    };
    for allow in [true, false] {
        let (b2, a2) = (b.clone(), ask.clone());
        let t = std::thread::spawn(move || b2.approvals.ask("chat", "vid_1", &a2));
        let shown = rx.recv().unwrap();
        assert_eq!(shown["tool"], "generate_video");
        assert_eq!(shown["input"]["prompt"], "fox");
        b.approvals
            .answer(shown["id"].as_u64().unwrap(), allow)
            .unwrap();
        assert_eq!(t.join().unwrap(), allow);
    }
    // Stop answers no for that chat.
    let (b2, a2) = (b.clone(), ask.clone());
    let t = std::thread::spawn(move || b2.approvals.ask("chat", "vid_1", &a2));
    let shown = rx.recv().unwrap();
    b.approvals.deny_chat("chat");
    assert!(!t.join().unwrap());
    assert!(b
        .approvals
        .answer(shown["id"].as_u64().unwrap(), true)
        .is_err());
}

/// Wait for the next card, answer it, and give it back.
fn answer(b: &Backend, reply: serde_json::Value) -> framehand_tools::asks::Ask {
    for _ in 0..400 {
        if let Some(a) = b.asks().into_iter().next() {
            b.answer_ask(&a.id, &reply).unwrap();
            return a;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("nothing was asked");
}

/// M10: the agent's questions and the folder it needs are cards in the chat.
#[test]
fn cards_are_answered_in_the_chat() {
    if !fake_claude() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let b = std::sync::Arc::new(backend(tmp.path()));
    let p = b.create_project("Cards", "landscape", 25).unwrap();
    let v = b.create_video(&p, "One", None, None).unwrap();
    let other = tmp.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("README.md"), "FormSynced").unwrap();
    std::fs::write(other.join(".env"), "KEY=1").unwrap();
    let send = |text: String| {
        let (b, p, v) = (b.clone(), p.clone(), v.clone());
        std::thread::spawn(move || {
            let mut said = String::new();
            let r = b.send(&p, &v, &say(&text), &mut |e| {
                if let AgentEvent::Text { text } = e {
                    said.push_str(text);
                    said.push('\n');
                }
            });
            (said, r)
        })
    };

    let t = send("Please ask me".into());
    let a = answer(&b, serde_json::json!({"answers": {"How long?": "20 s"}}));
    assert_eq!((a.kind.as_str(), &a.project), ("questions", &p));
    assert_eq!(a.data["questions"][0]["header"], "Length");
    let (said, r) = t.join().unwrap();
    r.unwrap();
    assert!(said.contains("You picked 20 s."), "{said}");

    let look = format!("look at {}", other.display());
    let t = send(look.clone());
    let a = answer(&b, serde_json::json!({"allow": true}));
    assert_eq!(a.kind, "folder");
    let (said, r) = t.join().unwrap();
    r.unwrap();
    assert!(said.contains("true:") && said.contains("README.md"), "{said}");
    assert!(!said.contains("KEY=1"), "{said}");
    let allowed = b.allowed_folders(&p);
    assert_eq!(allowed.len(), 1);

    // Taken back, it's asked again; Stop takes the card away.
    b.disallow_folder(&p, &allowed[0]).unwrap();
    let t = send(look);
    for _ in 0..400 {
        if !b.asks().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(b.asks().len(), 1);
    b.stop(&p, &v);
    assert_eq!(t.join().unwrap().1.unwrap_err(), "stopped");
    assert!(b.asks().is_empty() && b.allowed_folders(&p).is_empty());
    assert!(b.allow_folder(&p, tmp.path().ancestors().last().unwrap()).is_err());

    // Copying a project never carries permissions: they aren't in it.
    b.allow_folder(&p, &other).unwrap();
    let inside = walk(&p).into_iter().any(|f| {
        std::fs::read_to_string(&f).is_ok_and(|t| t.contains("\"folders\"") && t.contains("other"))
    });
    assert!(!inside);
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}
