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
