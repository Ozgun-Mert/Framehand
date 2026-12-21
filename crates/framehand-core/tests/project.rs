use framehand_core::history::{Editor, Transaction};
use framehand_core::media::{MediaInfo, MediaKind};
use framehand_core::project::{ImportMode, Project};
use framehand_core::{Command, Format, Rational, TrackKind};

#[test]
fn create_open_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::create(dir.path(), "My Series!", Format::vertical_1080p30()).unwrap();
    assert!(p.root().ends_with("my-series"));
    for d in ["memory/characters", "media", "cache/proxies", "videos"] {
        assert!(p.root().join(d).is_dir(), "{d}");
    }
    let tl = p.create_video("Episode 1", None).unwrap();
    assert_eq!(tl.format.height, 1920);
    assert!(p
        .root()
        .join("videos")
        .join(&tl.id)
        .join("chat.jsonl")
        .is_file());

    let mut ed = Editor::new(tl);
    let txn = Transaction::user(
        "add track",
        vec![Command::AddTrack {
            id: None,
            kind: TrackKind::Video,
            name: None,
            index: None,
        }],
    );
    let applied = ed.apply(&txn).unwrap();
    p.save_timeline(ed.timeline()).unwrap();
    p.log_transaction(&ed.timeline().id, &txn, &applied)
        .unwrap();
    let cp = p.checkpoint(ed.timeline(), "after turn 1").unwrap();

    let reopened = Project::open(p.root()).unwrap();
    let vids = reopened.videos().unwrap();
    assert_eq!(vids.len(), 1);
    assert_eq!(vids[0].name, "Episode 1");
    let loaded = reopened.load_timeline(&vids[0].id).unwrap();
    assert_eq!(&loaded, ed.timeline());
    assert_eq!(reopened.checkpoints(&loaded.id).unwrap()[0].id, cp.id);
    assert_eq!(
        reopened.load_checkpoint(&loaded.id, &cp.id).unwrap(),
        loaded
    );
    let log = std::fs::read_to_string(
        p.root()
            .join("videos")
            .join(&loaded.id)
            .join("commands.jsonl"),
    )
    .unwrap();
    assert!(log.contains("\"add_track\""));

    // A second project with the same name gets its own folder.
    let p2 = Project::create(dir.path(), "My Series!", Format::vertical_1080p30()).unwrap();
    assert!(p2.root().ends_with("my-series-2"));
}

#[test]
fn import_and_search_media() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("Beach Sunset.mp4");
    std::fs::write(&src, b"not really a video").unwrap();
    let mut p = Project::create(dir.path(), "Proj", Format::landscape_1080p30()).unwrap();
    let info = MediaInfo {
        duration_secs: Some(12.5),
        width: Some(1920),
        height: Some(1080),
        ..Default::default()
    };
    let mut rec = p
        .import(&src, ImportMode::Copy, MediaKind::Video, info)
        .unwrap();
    assert!(p.media_path(&rec).is_file());
    assert!(rec.path.starts_with("media/"));
    rec.tags = vec!["ocean".into(), "golden-hour".into()];
    rec.license = Some("own".into());
    p.update_media(&rec).unwrap();
    let linked = p
        .import(
            &src,
            ImportMode::Link,
            MediaKind::Video,
            MediaInfo::default(),
        )
        .unwrap();
    assert!(linked.linked);

    assert_eq!(p.search_media("sunset").unwrap().len(), 2);
    assert_eq!(p.search_media("ocean golden").unwrap()[0].id, rec.id);
    assert!(p.search_media("mountain").unwrap().is_empty());
    // The index is a cache: deleting it and rebuilding gives the same answers.
    std::fs::remove_file(p.root().join("cache/index.sqlite")).unwrap();
    p.rebuild_index().unwrap();
    assert_eq!(p.search_media("ocean").unwrap().len(), 1);
}

#[test]
fn a_damaged_timeline_opens_at_the_edit_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::create(
        dir.path(),
        "Crash",
        Format::new(320, 180, Rational::fps(25)),
    )
    .unwrap();
    let mut tl = p.create_video("V", None).unwrap();
    let id = tl.id.clone();
    tl.name = "first".into();
    p.save_timeline(&tl).unwrap();
    tl.name = "second".into();
    p.save_timeline(&tl).unwrap();
    let file = p.root().join("videos").join(&id).join("timeline.json");
    // A half-written file, as after a power cut.
    std::fs::write(&file, b"{\"id\": \"vid").unwrap();
    let back = p.load_timeline(&id).unwrap();
    assert_eq!(back.name, "first");
    // The damaged file is kept, and the recovered one is saved again.
    let kept = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("timeline.damaged-")
        });
    assert!(kept);
    assert_eq!(p.load_timeline(&id).unwrap().name, "first");
}
