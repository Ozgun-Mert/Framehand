//! Project memory on disk: versions, snapshots and proposals (plan P7, P8).

use framehand_core::memory::{MemoryChange, MemoryKind, MemoryStore, ProposalStatus};
use framehand_core::project::Project;
use framehand_core::Format;
use serde_json::json;

fn change(kind: MemoryKind, id: &str, value: serde_json::Value) -> MemoryChange {
    MemoryChange {
        kind,
        id: id.into(),
        value,
    }
}

#[test]
fn versions_keep_old_memory() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "S", Format::landscape_1080p30()).unwrap();
    let store = MemoryStore::new(p.root());
    assert_eq!(store.version().unwrap(), 0);
    let v1 = store
        .change(&[
            change(
                MemoryKind::Character,
                "mira",
                json!({"name": "Mira", "look": {"palette": ["#123456"]}}),
            ),
            change(MemoryKind::Story, "", json!("Mira finds a map.")),
        ])
        .unwrap();
    assert_eq!(v1, 1);
    let v2 = store
        .change(&[change(
            MemoryKind::Character,
            "mira",
            json!({"name": "Mira", "look": {"palette": ["#ff0000"]}}),
        )])
        .unwrap();
    assert_eq!(v2, 2);
    // Old episodes read v1 exactly as it was.
    let old = store.at(1).unwrap();
    assert_eq!(old.characters["mira"].look.palette, vec!["#123456"]);
    assert_eq!(old.story, "Mira finds a map.");
    let now = store.current().unwrap();
    assert_eq!(now.version, 2);
    assert_eq!(now.characters["mira"].look.palette, vec!["#ff0000"]);
    // The editable files are there, as the plan lays out.
    for f in [
        "memory/characters/mira.json",
        "memory/style-kit.json",
        "memory/story.md",
        "memory/history/v2.json",
    ] {
        assert!(p.root().join(f).is_file(), "{f}");
    }
    // Removing a character, and a hand edit committed as a version.
    store
        .change(&[change(
            MemoryKind::Character,
            "mira",
            serde_json::Value::Null,
        )])
        .unwrap();
    assert!(!p.root().join("memory/characters/mira.json").exists());
    std::fs::write(p.root().join("memory/story.md"), "Edited by hand.").unwrap();
    let v = store.commit(store.current().unwrap()).unwrap();
    assert_eq!(store.at(v).unwrap().story, "Edited by hand.");
}

#[test]
fn proposals_wait_for_a_decision() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "S", Format::landscape_1080p30()).unwrap();
    let store = MemoryStore::new(p.root());
    let kit = json!({"fonts": ["Inter"], "colors": {"brand": "#ff8800"}});
    let a = store
        .propose(change(MemoryKind::StyleKit, "", kit), "brand", "agent-1")
        .unwrap();
    assert_eq!(a.status, ProposalStatus::Pending);
    assert_eq!(store.version().unwrap(), 0);
    assert_eq!(store.accept(&a.id).unwrap(), 1);
    assert!(store.accept(&a.id).is_err(), "can't accept twice");
    assert!(store.current().unwrap().style_kit.has_color("#FF8800"));
    let b = store
        .propose(
            change(MemoryKind::Facts, "", json!({"city": "Linz"})),
            "",
            "agent-1",
        )
        .unwrap();
    store.reject(&b.id).unwrap();
    assert_eq!(
        store.proposal(&b.id).unwrap().status,
        ProposalStatus::Rejected
    );
    assert_eq!(store.version().unwrap(), 1);
    // Invalid changes are refused when proposed, not when accepted.
    assert!(store
        .propose(
            change(MemoryKind::StyleKit, "", json!({"colors": {"x": "blue"}})),
            "",
            "a"
        )
        .is_err());
    assert!(store
        .propose(
            change(MemoryKind::Character, "", json!({"name": "No id"})),
            "",
            "a"
        )
        .is_err());
}
