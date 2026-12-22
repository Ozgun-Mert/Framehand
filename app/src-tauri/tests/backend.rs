//! The app's backend without a window. The chat test drives a fake Claude
//! Code (`fh-fake-cli` from framehand-agents, built with `--features
//! test-clis`) that reaches Framehand through this app's own `mcp` mode.
//! Point FRAMEHAND_TEST_FAKE_CLI at it; without it that test skips.

use framehand_agents::{AgentEvent, Cli};
use framehand_app::backend::Backend;
use std::path::PathBuf;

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

    let v = b.create_video(&p, "First", None).unwrap();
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
    let Some(fake) = std::env::var_os("FRAMEHAND_TEST_FAKE_CLI") else {
        eprintln!("skipping: set FRAMEHAND_TEST_FAKE_CLI to fh-fake-cli");
        return;
    };
    std::env::set_var("FRAMEHAND_CLAUDE", &fake);
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    let p = b.create_project("Chat", "landscape", 30).unwrap();
    let v = b.create_video(&p, "Talk", None).unwrap();

    let mut events = vec![];
    b.send(&p, &v, Cli::Claude, None, "Hello app", false, &mut |e| {
        events.push(e.clone())
    })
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
    assert_eq!(b.checkpoints(&p, &v).unwrap().len(), 1);
    assert_eq!(b.chat_history(&p, &v).unwrap()[0]["text"], "Hello app");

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
}

#[test]
fn editor_monitor_sound_scopes_and_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let b = backend(tmp.path());
    let p = b.create_project("Ed", "landscape", 25).unwrap();
    let v = b.create_video(&p, "Cut", None).unwrap();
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
    assert!(b.media(&p).unwrap().as_array().unwrap().is_empty());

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
