use framehand_core::commands::{Command, Edge, EditError, PlaceMode};
use framehand_core::history::{Editor, Transaction};
use framehand_core::ids::IdGen;
use framehand_core::time::{Range, Rational, RationalTime};
use framehand_core::timeline::*;
use serde_json::json;

fn clip(id: &str, src: i64, dur: i64) -> Item {
    Item::Clip(Clip {
        id: id.into(),
        name: None,
        media: "med_a".into(),
        source_in: RationalTime::new(src, Rational::fps(30)),
        effects: vec![],
        duration: dur,
        fit: Fit::Contain,
        transform: Transform::default(),
        volume: 1.0.into(),
        rev: 0,
    })
}

fn text(id: &str, dur: i64) -> Item {
    serde_json::from_value(json!({"type": "text", "id": id, "text": "Hi", "duration": dur}))
        .unwrap()
}

fn editor() -> Editor {
    let mut tl = Timeline::new("vid_t", "Test", Format::landscape_1080p30());
    tl.tracks.push(Track::new("trk_v1", TrackKind::Video, "V1"));
    tl.tracks.push(Track::new("trk_a1", TrackKind::Audio, "A1"));
    Editor::with_ids(tl, IdGen::seeded(42))
}

fn user(cmds: Vec<Command>) -> Transaction {
    Transaction::user("test", cmds)
}

fn place(track: &str, at: i64, item: Item) -> Command {
    Command::Place {
        track: track.into(),
        at,
        item,
        mode: PlaceMode::Overwrite,
    }
}

fn ranges(e: &Editor, track: usize) -> Vec<(String, i64, i64)> {
    e.timeline().tracks[track]
        .placed()
        .into_iter()
        .filter(|p| !p.item.is_gap())
        .map(|p| {
            (
                p.item.id().unwrap().to_string(),
                p.range.start,
                p.range.end(),
            )
        })
        .collect()
}

fn source_in(e: &Editor, id: &str) -> i64 {
    match e.timeline().item(id).unwrap() {
        Item::Clip(c) => c.source_in.frames,
        _ => panic!(),
    }
}

#[test]
fn place_overwrite_splits_and_trims() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, clip("clip_a", 0, 100))]))
        .unwrap();
    // Overwrite the middle: clip_a is split, the right part keeps its source offset.
    let r = e
        .apply(&user(vec![place("trk_v1", 40, text("text_x", 20))]))
        .unwrap();
    let rs = ranges(&e, 0);
    assert_eq!(rs.len(), 3);
    assert_eq!(rs[0], ("clip_a".into(), 0, 40));
    assert_eq!(rs[1], ("text_x".into(), 40, 60));
    let right = &rs[2].0;
    assert_eq!((rs[2].1, rs[2].2), (60, 100));
    assert_eq!(source_in(&e, right), 60);
    assert!(r.created.contains(right));
    assert!(r.changed.contains(&"clip_a".to_string()));
}

#[test]
fn place_insert_ripples() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 50, clip("clip_b", 0, 50)),
    ]))
    .unwrap();
    e.apply(&user(vec![Command::Place {
        track: "trk_v1".into(),
        at: 50,
        item: text("text_x", 10),
        mode: PlaceMode::Insert,
    }]))
    .unwrap();
    assert_eq!(
        ranges(&e, 0),
        vec![
            ("clip_a".into(), 0, 50),
            ("text_x".into(), 50, 60),
            ("clip_b".into(), 60, 110)
        ]
    );
}

#[test]
fn trim_split_delete() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 50, clip("clip_b", 100, 50)),
    ]))
    .unwrap();
    // Trim start of clip_b by 10 without ripple: starts at 60, source moves.
    e.apply(&user(vec![Command::Trim {
        id: "clip_b".into(),
        edge: Edge::Start,
        delta: 10,
        ripple: false,
    }]))
    .unwrap();
    assert_eq!(ranges(&e, 0)[1], ("clip_b".into(), 60, 100));
    assert_eq!(source_in(&e, "clip_b"), 110);
    // Extending clip_a's end into clip_b fails without ripple.
    let err = e.apply(&user(vec![Command::Trim {
        id: "clip_a".into(),
        edge: Edge::End,
        delta: 20,
        ripple: false,
    }]));
    assert!(matches!(err, Err(EditError::Invalid(m)) if m.contains("overlap clip_b")));
    // With ripple clip_b moves along.
    e.apply(&user(vec![Command::Trim {
        id: "clip_a".into(),
        edge: Edge::End,
        delta: 20,
        ripple: true,
    }]))
    .unwrap();
    assert_eq!(
        ranges(&e, 0),
        vec![("clip_a".into(), 0, 70), ("clip_b".into(), 80, 120)]
    );
    // Split and ripple-delete the first half.
    let r = e
        .apply(&user(vec![Command::Split {
            id: "clip_a".into(),
            at: 30,
        }]))
        .unwrap();
    let second = r.created[0].clone();
    assert_eq!(source_in(&e, &second), 30);
    e.apply(&user(vec![Command::Delete {
        id: "clip_a".into(),
        ripple: true,
    }]))
    .unwrap();
    assert_eq!(
        ranges(&e, 0),
        vec![(second, 0, 40), ("clip_b".into(), 50, 90)]
    );
}

#[test]
fn ripple_trim_start_keeps_position() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 50, clip("clip_b", 0, 50)),
    ]))
    .unwrap();
    e.apply(&user(vec![Command::Trim {
        id: "clip_a".into(),
        edge: Edge::Start,
        delta: 10,
        ripple: true,
    }]))
    .unwrap();
    assert_eq!(
        ranges(&e, 0),
        vec![("clip_a".into(), 0, 40), ("clip_b".into(), 40, 90)]
    );
    assert_eq!(source_in(&e, "clip_a"), 10);
    // Can't extend before the source start.
    let err = e.apply(&user(vec![Command::Trim {
        id: "clip_a".into(),
        edge: Edge::Start,
        delta: -20,
        ripple: true,
    }]));
    assert!(err.is_err());
}

#[test]
fn keyframes_follow_trims() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, text("text_a", 60))]))
        .unwrap();
    e.apply(&user(vec![
        Command::SetKeyframe {
            id: "text_a".into(),
            path: "/transform/opacity".into(),
            t: 0,
            value: json!(0.0),
            easing: Default::default(),
        },
        Command::SetKeyframe {
            id: "text_a".into(),
            path: "/transform/opacity".into(),
            t: 30,
            value: json!(1.0),
            easing: Default::default(),
        },
    ]))
    .unwrap();
    e.apply(&user(vec![Command::Trim {
        id: "text_a".into(),
        edge: Edge::Start,
        delta: 10,
        ripple: false,
    }]))
    .unwrap();
    let Item::Text(t) = e.timeline().item("text_a").unwrap() else {
        panic!()
    };
    // The fade still ends at absolute frame 30 → 20 frames into the trimmed item.
    assert_eq!(t.transform.opacity.at(20), 1.0);
    assert!((t.transform.opacity.at(5) - 0.5).abs() < 1e-9);
}

#[test]
fn set_prop_and_validation() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, text("text_a", 30))]))
        .unwrap();
    e.apply(&user(vec![Command::SetProp {
        id: "text_a".into(),
        path: "/style/color".into(),
        value: json!("#ff7a59"),
    }]))
    .unwrap();
    let bad = e.apply(&user(vec![Command::SetProp {
        id: "text_a".into(),
        path: "/style/color".into(),
        value: json!("orange"),
    }]));
    assert!(matches!(bad, Err(EditError::Invalid(m)) if m.contains("bad colour")));
    let prot = e.apply(&user(vec![Command::SetProp {
        id: "text_a".into(),
        path: "/duration".into(),
        value: json!(5),
    }]));
    assert!(prot.is_err());
    let audio = e.apply(&user(vec![place("trk_a1", 0, text("text_b", 30))]));
    assert!(matches!(audio, Err(EditError::Invalid(m)) if m.contains("audio tracks")));
}

#[test]
fn transactions_are_atomic_and_undoable() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, clip("clip_a", 0, 50))]))
        .unwrap();
    let before = e.timeline().clone();
    // Second command fails → nothing from the first is kept.
    let err = e.apply(&user(vec![
        Command::Move {
            id: "clip_a".into(),
            at: 100,
            track: None,
        },
        Command::Delete {
            id: "nope".into(),
            ripple: false,
        },
    ]));
    assert_eq!(err, Err(EditError::UnknownItem("nope".into())));
    assert_eq!(e.timeline(), &before);
    e.apply(&user(vec![Command::Move {
        id: "clip_a".into(),
        at: 100,
        track: None,
    }]))
    .unwrap();
    assert_eq!(ranges(&e, 0), vec![("clip_a".into(), 100, 150)]);
    assert_eq!(e.undo().as_deref(), Some("test"));
    assert_eq!(ranges(&e, 0), vec![("clip_a".into(), 0, 50)]);
    // Undo moves the revision forward so readers notice.
    assert!(e.timeline().rev > before.rev);
    e.redo();
    assert_eq!(ranges(&e, 0), vec![("clip_a".into(), 100, 150)]);
}

#[test]
fn stale_reads_are_rejected() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, clip("clip_a", 0, 50))]))
        .unwrap();
    let seen = e.timeline().item("clip_a").unwrap().rev();
    // The user changes the clip after the agent read it.
    e.apply(&user(vec![Command::SetProp {
        id: "clip_a".into(),
        path: "/volume".into(),
        value: json!(0.5),
    }]))
    .unwrap();
    let agent = Transaction::agent(
        "s1",
        "move",
        vec![Command::Move {
            id: "clip_a".into(),
            at: 10,
            track: None,
        }],
    )
    .expecting("clip_a", seen);
    match e.apply(&agent) {
        Err(EditError::ChangedSinceRead { id, .. }) => assert_eq!(id, "clip_a"),
        other => panic!("{other:?}"),
    }
    // Re-reading and retrying works.
    let fresh = e.timeline().item("clip_a").unwrap().rev();
    let agent = Transaction::agent(
        "s1",
        "move",
        vec![Command::Move {
            id: "clip_a".into(),
            at: 10,
            track: None,
        }],
    )
    .expecting("clip_a", fresh);
    assert!(e.apply(&agent).is_ok());
}

#[test]
fn transitions_survive_until_neighbours_part() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 50, clip("clip_b", 0, 50)),
    ]))
    .unwrap();
    let r = e
        .apply(&user(vec![Command::AddTransition {
            left: "clip_a".into(),
            kind: TransitionKind::Dissolve,
            duration: 10,
        }]))
        .unwrap();
    let tr = r.created[0].clone();
    assert_eq!(e.timeline().item_range(&tr), Some(Range::new(45, 10)));
    // Trimming keeps them touching (ripple) → transition stays.
    e.apply(&user(vec![Command::Trim {
        id: "clip_a".into(),
        edge: Edge::End,
        delta: -5,
        ripple: true,
    }]))
    .unwrap();
    assert!(e.timeline().item(&tr).is_some());
    // Moving clip_b away separates them → transition is dropped.
    e.apply(&user(vec![Command::Move {
        id: "clip_b".into(),
        at: 200,
        track: None,
    }]))
    .unwrap();
    assert!(e.timeline().item(&tr).is_none());
}

#[test]
fn locked_tracks_refuse_edits() {
    let mut e = editor();
    e.apply(&user(vec![place("trk_v1", 0, clip("clip_a", 0, 50))]))
        .unwrap();
    e.apply(&user(vec![Command::SetTrack {
        track: "trk_v1".into(),
        name: None,
        muted: None,
        hidden: None,
        locked: Some(true),
        volume: None,
    }]))
    .unwrap();
    let err = e.apply(&user(vec![Command::Delete {
        id: "clip_a".into(),
        ripple: false,
    }]));
    assert_eq!(err, Err(EditError::TrackLocked("trk_v1".into())));
}

#[test]
fn commands_round_trip_as_json() {
    let cmds = vec![
        Command::AddTrack {
            id: None,
            kind: TrackKind::Video,
            name: Some("Titles".into()),
            index: None,
        },
        Command::Trim {
            id: "clip_a".into(),
            edge: Edge::Start,
            delta: 3,
            ripple: true,
        },
        Command::SetProp {
            id: "x".into(),
            path: "/text".into(),
            value: json!("hello"),
        },
    ];
    let s = serde_json::to_string(&cmds).unwrap();
    assert!(s.contains(r#""op":"add_track""#));
    let back: Vec<Command> = serde_json::from_str(&s).unwrap();
    assert_eq!(back, cmds);
}

#[test]
fn summary_lists_items() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 60, text("text_b", 30)),
    ]))
    .unwrap();
    let s = framehand_core::summary::summary(e.timeline());
    assert!(s.contains("clip_a clip 0-50 (50f) media med_a"));
    assert!(s.contains("text_b text 60-90 (30f) \"Hi\""));
    assert_eq!(
        framehand_core::summary::empty_ranges(e.timeline()),
        vec![Range::new(50, 10)]
    );
}

#[test]
fn moving_an_item_changes_its_revision() {
    let mut e = editor();
    e.apply(&user(vec![
        place("trk_v1", 0, clip("clip_a", 0, 50)),
        place("trk_v1", 50, clip("clip_b", 0, 50)),
    ]))
    .unwrap();
    let a = e.timeline().item("clip_a").unwrap().rev();
    let b = e.timeline().item("clip_b").unwrap().rev();
    // Only clip_b moves; its content is the same but its place is not.
    let applied = e
        .apply(&user(vec![Command::Move {
            id: "clip_b".into(),
            at: 80,
            track: None,
        }]))
        .unwrap();
    assert_eq!(applied.changed, vec!["clip_b".to_string()]);
    assert_eq!(e.timeline().item("clip_a").unwrap().rev(), a);
    assert!(e.timeline().item("clip_b").unwrap().rev() > b);
}
