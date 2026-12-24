//! Chat sessions end to end with stand-ins for `claude` and `codex` that
//! speak their real protocols and call Framehand's real MCP server.
//! Run with `cargo test -p framehand-agents --features test-clis`.
#![cfg(feature = "test-clis")]

use framehand_agents::session::{ChatSession, ChatSetup};
use framehand_agents::{AgentError, AgentEvent, Cli};
use framehand_core::project::Project;
use framehand_core::{Format, Rational};
use std::path::{Path, PathBuf};

const FAKE: &str = env!("CARGO_BIN_EXE_fh-fake-cli");

fn project(dir: &Path) -> (PathBuf, String) {
    let mut p = Project::create(dir, "Agents", Format::new(320, 180, Rational::fps(25))).unwrap();
    let tl = p.create_video("Short", None).unwrap();
    // A track for the agent's title.
    let mut ws = framehand_tools::Workspace::open(p.root(), framehand_core::Author::User).unwrap();
    ws.call("edit", &serde_json::json!({"video": tl.id, "commands": [{"op": "add_track", "kind": "video", "name": "V1"}]}))
        .unwrap();
    (p.root().to_path_buf(), tl.id)
}

fn setup(root: &Path, video: &str, cli: Cli) -> ChatSetup {
    ChatSetup {
        project: root.into(),
        video: video.into(),
        cli,
        bin: FAKE.into(),
        model: Some("fake-model-a".into()),
        effort: None,
        mcp_command: FAKE.into(),
        mcp_prefix: vec!["mcp".into()],
        raw_log: None,
        remote: vec![],
        approver: None,
        config: None,
        web: true,
        asker: None,
    }
}

fn turn(s: &mut ChatSession, msg: &str) -> (Vec<AgentEvent>, Result<(), AgentError>) {
    let mut evs = vec![];
    let r = s.send(msg, false, &mut |e| evs.push(e.clone()));
    (evs, r)
}

#[test]
fn claude_chat_edits_the_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let (root, vid) = project(dir.path());
    let mut s = ChatSession::new(setup(&root, &vid, Cli::Claude));
    let (evs, r) = turn(&mut s, "Title: Hello there");
    r.unwrap();
    assert!(
        matches!(&evs[0], AgentEvent::Started { model: Some(m), tools, .. }
        if m == "fake-model-a" && tools.iter().any(|t| t == "mcp__framehand__text_add")),
        "{evs:?}"
    );
    assert!(evs.iter().any(
        |e| matches!(e, AgentEvent::ToolCall { name, framehand: true, .. } if name == "text_add")
    ));
    assert!(
        evs.iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { ok: true, .. })),
        "{evs:?}"
    );
    assert!(evs
        .iter()
        .any(|e| matches!(e, AgentEvent::TurnDone { usage: Some(_) })));
    assert!(evs
        .iter()
        .any(|e| matches!(e, AgentEvent::Checkpoint { .. })));
    // The image it made is now project media, with its prompt on record.
    let gen = evs
        .iter()
        .find_map(|e| match e {
            AgentEvent::Generated { media, .. } => Some(media.clone()),
            _ => None,
        })
        .expect("generated media imported");
    let p = Project::open(&root).unwrap();
    let rec = p.media_record(&gen).unwrap();
    assert_eq!(rec.generated.unwrap().prompt, "Title: Hello there");
    // The timeline really changed, through the MCP server.
    let tl = p.load_timeline(&vid).unwrap();
    assert!(serde_json::to_string(&tl).unwrap().contains("Hello there"));
    // Same CLI process for the next turn; the chat log has everything.
    let (evs2, r) = turn(&mut s, "Second title");
    r.unwrap();
    assert!(
        !evs2.iter().any(|e| matches!(e, AgentEvent::Started { .. })),
        "one process per chat"
    );
    let chat = p.chat(&vid).unwrap();
    assert_eq!(chat.iter().filter(|c| c["role"] == "user").count(), 2);
    assert!(chat.iter().any(|c| c["event"]["kind"] == "tool_call"));
    assert_eq!(
        p.checkpoints(&vid).unwrap().len(),
        3,
        "one before the first turn, then one after each"
    );
    // Every message knows the way back to before it.
    let before: Vec<&str> = chat
        .iter()
        .filter(|c| c["role"] == "user")
        .map(|c| c["before"].as_str().unwrap())
        .collect();
    assert_eq!(before, ["cp_0001", "cp_0002"]);
    let first = p.load_checkpoint(&vid, "cp_0001").unwrap();
    assert!(!serde_json::to_string(&first)
        .unwrap()
        .contains("Hello there"));
    // It named the video, which only had the start of the message as a name.
    assert_eq!(p.load_timeline(&vid).unwrap().name, "A short title");
}

#[test]
fn codex_chat_declines_other_approvals() {
    let dir = tempfile::tempdir().unwrap();
    let (root, vid) = project(dir.path());
    let mut s = ChatSession::new(setup(&root, &vid, Cli::Codex));
    let (evs, r) = turn(&mut s, "Title: From Codex");
    r.unwrap();
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::ToolCall { name, framehand: true, .. } if name == "text_add")), "{evs:?}");
    assert!(
        evs.iter().any(|e| matches!(
            e,
            AgentEvent::ApprovalRequested {
                approved: false,
                ..
            }
        )),
        "{evs:?}"
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e, AgentEvent::Text { text } if text.contains("decline"))),
        "{evs:?}"
    );
    let tl = Project::open(&root).unwrap().load_timeline(&vid).unwrap();
    assert!(serde_json::to_string(&tl)
        .unwrap()
        .contains("Title: From Codex"));
}

#[test]
fn a_crashed_cli_is_reported_and_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let (root, vid) = project(dir.path());
    let mut s = ChatSession::new(setup(&root, &vid, Cli::Claude));
    let (evs, r) = turn(&mut s, "crash please");
    assert!(r.is_err());
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
    assert!(!s.is_running());
    let (_, r) = turn(&mut s, "Back again");
    r.unwrap();
    // A missing CLI is a clear error, not a hang.
    let mut bad = setup(&root, &vid, Cli::Claude);
    bad.bin = dir.path().join("no-such-claude");
    let mut s = ChatSession::new(bad);
    let (_, r) = turn(&mut s, "hi");
    assert!(matches!(r, Err(AgentError::Spawn(..))), "{r:?}");
}

#[test]
fn stop_ends_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (root, vid) = project(dir.path());
    let mut s = ChatSession::new(setup(&root, &vid, Cli::Claude));
    turn(&mut s, "warm up").1.unwrap();
    let h = s.stop_handle();
    h.stop();
    // The process is gone, so the next send fails as stopped, then restarts.
    let (_, r) = turn(&mut s, "after stop");
    assert!(r.is_err());
    turn(&mut s, "and again").1.unwrap();
}

fn texts(evs: &[AgentEvent]) -> String {
    evs.iter()
        .filter_map(|e| match e {
            AgentEvent::Text { text } | AgentEvent::Notice { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// M9: the menu's models, effort levels and "More models" come from the CLIs.
#[test]
fn models_come_from_the_clis() {
    use framehand_agents::models;
    let dir = tempfile::tempdir().unwrap();
    let c = models::list(Cli::Claude, Path::new(FAKE), dir.path()).unwrap();
    let names: Vec<&str> = c.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Default (recommended)",
            "Fake Large 2.1",
            "Fake Small 2.0",
            "Fake Large 1.9"
        ]
    );
    assert_eq!(c[1].efforts, ["low", "medium", "high"]);
    assert!(c[2].efforts.is_empty(), "a model without effort levels");
    assert!(c[3].more && !c[1].more);
    // The account part of the answer goes nowhere.
    assert!(!format!("{c:?}").contains("example.com"));
    let x = models::list(Cli::Codex, Path::new(FAKE), dir.path()).unwrap();
    assert_eq!(x[0].name, "Fake A 6");
    assert_eq!(x[0].efforts, ["low", "high"]);
    assert!(x[1].more);
    let missing = dir.path().join("no-such-cli");
    assert!(models::list(Cli::Claude, &missing, dir.path()).is_err());
}

/// M9: the agent goes on with the same conversation after Stop, an app
/// restart, and a change of model or effort.
#[test]
fn the_conversation_goes_on() {
    for cli in [Cli::Claude, Cli::Codex] {
        let dir = tempfile::tempdir().unwrap();
        let (root, vid) = project(dir.path());
        let mut s = ChatSession::new(setup(&root, &vid, cli));
        let (evs, r) = turn(&mut s, "First thing");
        r.unwrap();
        assert!(texts(&evs).contains("remember 0 message(s), effort default"));

        // Stop in the middle of a turn.
        let h = s.stop_handle();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            h.stop();
        });
        let (evs, r) = turn(&mut s, "wait please");
        assert!(matches!(r, Err(AgentError::Stopped)), "{cli:?} {r:?}");
        t.join().unwrap();
        assert!(evs.iter().any(|e| matches!(e, AgentEvent::Stopped)));
        assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
        let (evs, r) = turn(&mut s, "continue");
        r.unwrap();
        assert!(
            texts(&evs).contains("remember 2 message(s)"),
            "{cli:?} {evs:?}"
        );
        assert!(!texts(&evs).contains("summary"));

        // The app restarts, with another model and effort.
        drop(s);
        let mut other = setup(&root, &vid, cli);
        other.model = Some("fake-model-b".into());
        other.effort = Some("high".into());
        let mut s = ChatSession::new(other);
        let (evs, r) = turn(&mut s, "after a restart");
        r.unwrap();
        assert!(
            texts(&evs).contains("remember 3 message(s), effort high"),
            "{cli:?} {evs:?}"
        );

        // The user restored the video meanwhile: the agent hears of it once.
        let p = Project::open(&root).unwrap();
        p.append_chat(
            &vid,
            &serde_json::json!({"role": "note", "text": "The user restored the video."}),
        )
        .unwrap();
        let (evs, _) = turn(&mut s, "go on");
        assert!(texts(&evs).contains("I got news"), "{evs:?}");
        let (evs, _) = turn(&mut s, "and on");
        assert!(!texts(&evs).contains("I got news"), "{evs:?}");

        // Memory that changed since reaches a session that goes on.
        framehand_core::memory::MemoryStore::new(p.root())
            .change(&[serde_json::from_value(
                serde_json::json!({"kind": "story", "value": "A new story."}),
            )
            .unwrap()])
            .unwrap();
        let (evs, _) = turn(&mut s, "with the new story");
        assert!(texts(&evs).contains("Memory changed"), "{evs:?}");
        let (evs, _) = turn(&mut s, "still");
        assert!(!texts(&evs).contains("Memory changed"), "{evs:?}");
    }
}

/// M9: a session that's gone, or the other CLI's, is replaced by a new one
/// that gets a summary, with one quiet line in the chat.
#[test]
fn a_lost_session_goes_on_from_a_summary() {
    for (cli, other) in [(Cli::Claude, Cli::Codex), (Cli::Codex, Cli::Claude)] {
        let dir = tempfile::tempdir().unwrap();
        let (root, vid) = project(dir.path());
        let mut s = ChatSession::new(setup(&root, &vid, cli));
        turn(&mut s, "First thing").1.unwrap();
        drop(s);
        let agent = Project::open(&root).unwrap().agent_dir(&vid);
        for e in std::fs::read_dir(&agent).unwrap().flatten() {
            if e.file_name().to_string_lossy().starts_with("fake-session-") {
                std::fs::remove_file(e.path()).unwrap();
            }
        }
        let mut s = ChatSession::new(setup(&root, &vid, cli));
        let (evs, r) = turn(&mut s, "continue");
        r.unwrap();
        let t = texts(&evs);
        assert!(
            t.contains("started a new session with a summary"),
            "{cli:?} {t}"
        );
        assert!(
            t.contains("remember 0 message(s)") && t.contains("I got a summary"),
            "{t}"
        );
        assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
        drop(s);

        let mut s = ChatSession::new(setup(&root, &vid, other));
        let (evs, r) = turn(&mut s, "your turn");
        r.unwrap();
        let t = texts(&evs);
        assert!(t.contains("took over with a summary"), "{t}");
        assert!(t.contains("I got a summary"), "{t}");
        let (evs, _) = turn(&mut s, "more");
        assert!(!texts(&evs).contains("summary"), "said once: {evs:?}");
    }
}

/// M7: a remote generation server's tools ask the user; a "no" or a server
/// that isn't turned on refuses them; built-in tools are always refused.
#[test]
fn remote_generation_tools_ask_the_user() {
    use framehand_agents::{higgsfield, ApprovalAsk, Approver};
    use std::sync::{Arc, Mutex};
    for cli in [Cli::Claude, Cli::Codex] {
        for (on, yes) in [(true, true), (true, false), (false, true)] {
            let dir = tempfile::tempdir().unwrap();
            let (root, vid) = project(dir.path());
            let asked: Arc<Mutex<Vec<ApprovalAsk>>> = Arc::default();
            let mut st = setup(&root, &vid, cli);
            if on {
                st.remote = vec![higgsfield()];
            }
            let a = asked.clone();
            st.approver = Some(Approver(Arc::new(move |ask: &ApprovalAsk| {
                a.lock().unwrap().push(ask.clone());
                yes
            })));
            let mut s = ChatSession::new(st);
            let (evs, r) = turn(&mut s, "Title: Fox\ngenerate a clip");
            r.unwrap();
            let asked = asked.lock().unwrap();
            let gen = evs.iter().find_map(|e| match e {
                AgentEvent::ApprovalRequested { what, approved }
                    if what.contains("generate_video") =>
                {
                    Some(*approved)
                }
                _ => None,
            });
            assert_eq!(gen, Some(on && yes), "{cli:?} on={on} yes={yes} {evs:?}");
            if on {
                assert_eq!(asked.len(), 1, "{cli:?}");
                assert_eq!(asked[0].server, "higgsfield");
                assert_eq!(asked[0].tool, "generate_video");
                assert_eq!(asked[0].input["prompt"], "a red fox at dawn");
            } else {
                assert!(asked.is_empty(), "{cli:?}: nothing to ask when it's off");
            }
        }
    }
}
