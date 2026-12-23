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

/// M9: any folder as a project, with the user's media used in place.
#[test]
fn a_users_folder_as_a_project() {
    use framehand_core::project::NamedBy;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("formsynced");
    std::fs::create_dir_all(folder.join("clips")).unwrap();
    std::fs::write(folder.join("clips/talk.mp4"), b"not really").unwrap();
    std::fs::write(folder.join("notes.txt"), b"hi").unwrap();
    let format = Format::new(1920, 1080, Rational::fps(30));
    assert!(!Project::is_project(&folder));
    let mut p = Project::create_in_folder(&folder, "formsynced", format).unwrap();
    assert!(Project::is_project(&folder));
    assert!(Project::create_in_folder(&folder, "again", format).is_err());
    // Everything Framehand makes is in one subfolder.
    let top: std::collections::BTreeSet<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        top.iter().collect::<Vec<_>>(),
        [".framehand", "clips", "notes.txt"]
    );
    assert_eq!(p.root(), folder.join(".framehand"));

    // Listing reads nothing and writes nothing.
    let (all, more) = p.all_media().unwrap();
    assert!(!more && all.len() == 1 && all[0].is_unread());
    assert_eq!(all[0].path, "clips/talk.mp4");
    assert!(p.media().unwrap().is_empty());
    let rec = p.media_record(&all[0].id).unwrap();
    assert!(p.needs_reading(&rec));
    assert_eq!(p.media_path(&rec), folder.join("clips/talk.mp4"));
    assert_eq!(p.search_media("talk video").unwrap().len(), 1);

    // Used once, it's in the library under the same id, still in place.
    let kept = p.keep_folder_media(&rec).unwrap();
    assert_eq!(kept.id, rec.id);
    assert_eq!(p.all_media().unwrap().0.len(), 1);
    assert!(!p.needs_reading(&kept));
    std::fs::write(folder.join("clips/talk.mp4"), b"a new take").unwrap();
    std::fs::write(folder.join("clips/talk.mp4"), b"a longer new take").unwrap();
    assert!(p.needs_reading(&kept), "a replaced file is read again");

    // A damaged or hostile library can't point outside the folder.
    let mut bad = kept.clone();
    for path in ["../secret.mp4", "/etc/passwd"] {
        bad.path = path.into();
        assert!(!p.media_path(&bad).exists(), "{path}");
    }

    // Opened by the folder or by its subfolder; moving the folder is fine.
    let v = p.create_video("First words", None).unwrap().id;
    let moved = dir.path().join("moved");
    std::fs::rename(&folder, &moved).unwrap();
    for at in [moved.clone(), moved.join(".framehand")] {
        let p = Project::open(&at).unwrap();
        assert_eq!(p.folder(), moved);
        assert!(p.has_video(&v));
        assert!(p.media_path(&p.media().unwrap()[0]).is_file());
    }

    // Names: kept through undo and restore, and the user's wins.
    let p = Project::open(&moved).unwrap();
    let old = p.load_timeline(&v).unwrap();
    p.rename_video(&v, "Launch teaser", NamedBy::Agent).unwrap();
    p.save_timeline(&old).unwrap();
    assert_eq!(p.load_timeline(&v).unwrap().name, "Launch teaser");
    assert_eq!(p.videos().unwrap()[0].name, "Launch teaser");
    assert_eq!(p.named_by(&v), Some(NamedBy::Agent));
    assert!(p.rename_video(&v, "  ", NamedBy::User).is_err());
    assert!(p.rename_video("vid_nope", "x", NamedBy::User).is_err());

    // A checkpoint before a turn reuses the newest when nothing changed.
    let tl = p.load_timeline(&v).unwrap();
    let a = p.checkpoint_now(&tl, "before 1").unwrap();
    let b = p.checkpoint_now(&tl, "before 2").unwrap();
    assert_eq!(a.id, b.id);
    let mut tl2 = tl.clone();
    tl2.rev += 1;
    assert_ne!(p.checkpoint_now(&tl2, "before 3").unwrap().id, a.id);
}

#[test]
fn projects_made_before_m9_keep_their_layout() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(
        dir.path(),
        "Old one",
        Format::new(1920, 1080, Rational::fps(30)),
    )
    .unwrap();
    assert_eq!(p.root(), p.folder());
    std::fs::write(p.root().join("stray.mp4"), b"x").unwrap();
    assert!(p.all_media().unwrap().0.is_empty(), "no scan");
    assert!(!p.root().join(".framehand").exists());
}

/// Several agents of one project add media at the same time.
#[test]
fn the_library_survives_many_writers() {
    use framehand_core::media::{MediaInfo, MediaKind};
    use framehand_core::project::ImportMode;
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(
        dir.path(),
        "Busy",
        Format::new(1920, 1080, Rational::fps(30)),
    )
    .unwrap()
    .root()
    .to_path_buf();
    let file = dir.path().join("a.png");
    std::fs::write(&file, b"x").unwrap();
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let mut p = Project::open(&root).unwrap();
                for _ in 0..5 {
                    p.import(
                        &file,
                        ImportMode::Copy,
                        MediaKind::Image,
                        MediaInfo::default(),
                    )
                    .unwrap();
                }
            });
        }
    });
    let lib = Project::open(&root).unwrap().media().unwrap();
    assert_eq!(lib.len(), 30);
    let ids: std::collections::HashSet<_> = lib.iter().map(|m| &m.id).collect();
    assert_eq!(ids.len(), 30, "no two files share an id");
}
