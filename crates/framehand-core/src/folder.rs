//! The user's own folder as a project (M9, plan/M9-UI.md section 4): which
//! folders are allowed, which media files are in one, and the checks that keep
//! everything Framehand opens inside it.

use crate::media::{kind_from_extension, MediaKind, MediaRecord};
use crate::project::{StoreError, StoreResult, STORE_DIR};
use std::path::{Component, Path, PathBuf};

/// The scan stops after this many media files...
pub const MAX_FILES: usize = 2000;
/// ...or after looking at this many files and folders.
const MAX_ENTRIES: usize = 50_000;
/// Folders inside folders, at most.
const MAX_DEPTH: usize = 12;

/// A media file in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Path inside the folder, with `/` on every system.
    pub rel: String,
    pub kind: MediaKind,
}

#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub files: Vec<Found>,
    /// The scan stopped at its limit, so there are more files.
    pub more: bool,
}

/// Refuse folders that are too wide to be a project: a whole drive, the
/// Windows folder, the user's own folder or a folder above it.
pub fn check_folder(folder: &Path) -> StoreResult<()> {
    let (home, windows) = wide_places();
    check_folder_with(folder, home.as_deref(), windows.as_deref())
}

/// The same for a folder the user is asked to let agents read (M10).
pub fn check_shared(folder: &Path) -> StoreResult<()> {
    let (home, windows) = wide_places();
    check_wide(
        folder,
        home.as_deref(),
        windows.as_deref(),
        "be opened to the agent",
    )
}

/// The user's own folder and the Windows folder.
fn wide_places() -> (Option<PathBuf>, Option<PathBuf>) {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let windows = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(PathBuf::from);
    (home, windows)
}

pub(crate) fn check_folder_with(
    folder: &Path,
    home: Option<&Path>,
    windows: Option<&Path>,
) -> StoreResult<()> {
    check_wide(folder, home, windows, "be a project")
}

fn check_wide(
    folder: &Path,
    home: Option<&Path>,
    windows: Option<&Path>,
    what: &str,
) -> StoreResult<()> {
    let no = |why: String| Err(StoreError::Invalid(why));
    if !folder.is_dir() {
        return no("that folder doesn't exist".into());
    }
    let real = std::fs::canonicalize(folder).map_err(|source| StoreError::Io {
        path: folder.into(),
        source,
    })?;
    if real.parent().is_none() {
        return no(format!("a whole drive can't {what}. Pick a folder on it."));
    }
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    if let Some(w) = windows.and_then(canon) {
        if real.starts_with(&w) {
            return no(format!(
                "the Windows folder can't {what}. Pick another folder."
            ));
        }
    }
    if let Some(h) = home.and_then(canon) {
        if h.starts_with(&real) {
            return no(format!(
                "your whole user folder can't {what}. Pick a folder inside it."
            ));
        }
    }
    if real.components().any(|c| c.as_os_str() == STORE_DIR) {
        return no("that's Framehand's own folder. Pick the folder it is in.".into());
    }
    Ok(())
}

fn hidden(e: &std::fs::DirEntry) -> bool {
    e.file_name().to_string_lossy().starts_with('.') || marked_hidden(e)
}

/// Hidden or system files, as Windows marks them.
#[cfg(windows)]
fn marked_hidden(e: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    e.metadata()
        .is_ok_and(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn marked_hidden(_: &std::fs::DirEntry) -> bool {
    false
}

/// TypeScript code shares `.ts` and `.mts` with MPEG video. Video has the
/// byte 0x47 every 188 bytes (192 in `.mts`, after 4 more), so a look at the
/// start tells them apart.
fn code_not_video(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("ts") && !ext.eq_ignore_ascii_case("mts") {
        return false;
    }
    use std::io::Read;
    let mut b = Vec::with_capacity(200);
    let read = std::fs::File::open(p).and_then(|f| f.take(200).read_to_end(&mut b));
    let at = |i: usize| b.get(i) == Some(&0x47);
    read.is_err() || !((at(0) && at(188)) || (at(4) && at(196)))
}

/// What kind of media a file is, or None for anything else.
pub fn media_kind(p: &Path) -> Option<MediaKind> {
    kind_from_extension(p).filter(|_| !code_not_video(p))
}

/// Media files in the folder, by name, nearest folders first. Hidden folders,
/// `node_modules` and links are skipped, and files aren't read.
pub fn scan(folder: &Path) -> Scan {
    scan_up_to(folder, MAX_FILES, MAX_ENTRIES)
}

pub(crate) fn scan_up_to(folder: &Path, max_files: usize, max_entries: usize) -> Scan {
    let mut out = Scan::default();
    let mut seen = 0;
    let mut level = vec![(folder.to_path_buf(), String::new())];
    for _ in 0..=MAX_DEPTH {
        let mut next = vec![];
        for (dir, prefix) in level {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                seen += 1;
                if seen > max_entries {
                    out.more = true;
                    return out;
                }
                // `file_type` doesn't follow links, so a link is neither.
                let Ok(t) = e.file_type() else { continue };
                if hidden(&e) {
                    continue;
                }
                let Ok(name) = e.file_name().into_string() else {
                    continue;
                };
                let rel = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                if t.is_dir() {
                    if name != "node_modules" {
                        next.push((e.path(), rel));
                    }
                } else if t.is_file() {
                    if let Some(kind) = kind_from_extension(Path::new(&name)) {
                        if code_not_video(&e.path()) {
                            continue;
                        }
                        if out.files.len() == max_files {
                            out.more = true;
                            return out;
                        }
                        out.files.push(Found { rel, kind });
                    }
                }
            }
        }
        if next.is_empty() {
            return out;
        }
        level = next;
    }
    out.more = true;
    out
}

/// The id of a file in the folder. It comes from the path, so listing a
/// folder needs no writing and every process sees the same ids.
pub fn id_for(rel: &str) -> String {
    // FNV-1a, written out because ids must stay the same between versions.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in rel.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("med_f{:010x}", h & 0xff_ffff_ffff)
}

pub(crate) fn unread_record(f: &Found) -> MediaRecord {
    MediaRecord {
        id: id_for(&f.rel),
        name: f.rel.rsplit('/').next().unwrap_or(&f.rel).to_string(),
        kind: f.kind,
        path: f.rel.clone(),
        linked: false,
        in_folder: true,
        stamp: None,
        info: Default::default(),
        license: None,
        tags: vec![],
        description: None,
        generated: None,
        web: None,
        watched: false,
        proxy: None,
        imported_at: 0,
    }
}

/// The file a relative path names, only if it really is inside the folder:
/// no `..`, no absolute path or drive, and no link that leads out.
pub fn resolve(folder: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    // A backslash separates folders on Windows only, and is never stored.
    if rel.is_empty()
        || rel.contains('\\')
        || !p.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    // Windows reads "name:stream" and "C:name" specially.
    if cfg!(windows) && rel.contains(':') {
        return None;
    }
    let full = folder.join(p);
    match (std::fs::canonicalize(&full), std::fs::canonicalize(folder)) {
        (Ok(f), Ok(root)) => f.starts_with(&root).then_some(full),
        // Missing files keep their path, so the error names them.
        _ => Some(full),
    }
}

/// The path of an existing file inside the folder, or None when it's
/// somewhere else (or in Framehand's own subfolder).
pub fn relative(folder: &Path, file: &Path) -> Option<String> {
    let root = std::fs::canonicalize(folder).ok()?;
    let full = if file.is_absolute() {
        file.to_path_buf()
    } else {
        folder.join(file)
    };
    let real = std::fs::canonicalize(full).ok()?;
    let rel = real.strip_prefix(&root).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    let parts = parts?;
    if parts.is_empty() || parts[0] == STORE_DIR {
        return None;
    }
    Some(parts.join("/"))
}

/// Size and modification time of a file.
pub(crate) fn stamp(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((m.len(), t.as_secs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[test]
    fn scan_finds_media_and_skips_the_rest() {
        let d = tempfile::tempdir().unwrap();
        for f in [
            "talk.MP4",
            "logo.png",
            "notes.txt",
            "b roll/sea.mov",
            "node_modules/pkg/icon.png",
            ".git/x.png",
            ".framehand/media/a.png",
            "src/index.ts",
        ] {
            touch(d.path(), f);
        }
        let mut ts = vec![0u8; 400];
        (ts[0], ts[188]) = (0x47, 0x47);
        std::fs::write(d.path().join("tv.ts"), ts).unwrap();
        let s = scan(d.path());
        let names: Vec<&str> = s.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(names, ["logo.png", "talk.MP4", "tv.ts", "b roll/sea.mov"]);
        assert!(!s.more);
        let s = scan_up_to(d.path(), 2, 1000);
        assert_eq!(s.files.len(), 2);
        assert!(s.more, "the limit is reported");
        assert!(scan_up_to(d.path(), 100, 3).more);
    }

    #[test]
    fn nothing_outside_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("in");
        touch(&root, "a/clip.mp4");
        touch(d.path(), "secret.mp4");
        assert!(resolve(&root, "a/clip.mp4").is_some());
        for bad in [
            "",
            "../secret.mp4",
            "a/../../secret.mp4",
            "a/./../../secret.mp4",
            "/etc/passwd",
            "a\\..\\..\\secret.mp4",
            "\\\\server\\share\\x.mp4",
        ] {
            assert!(resolve(&root, bad).is_none(), "{bad}");
        }
        #[cfg(windows)]
        for bad in ["C:/x.mp4", "C:x.mp4", "D:/x.mp4", "clip.mp4:stream"] {
            assert!(resolve(&root, bad).is_none(), "{bad}");
        }
        assert_eq!(
            relative(&root, &root.join("a/clip.mp4")).as_deref(),
            Some("a/clip.mp4")
        );
        assert_eq!(
            relative(&root, Path::new("a/../a/clip.mp4")).as_deref(),
            Some("a/clip.mp4")
        );
        assert!(relative(&root, &d.path().join("secret.mp4")).is_none());
        assert!(relative(&root, Path::new("../secret.mp4")).is_none());
        touch(&root, ".framehand/x.mp4");
        assert!(relative(&root, &root.join(".framehand/x.mp4")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_folder_dont_work() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("in");
        touch(&root, "ok.mp4");
        touch(d.path(), "out/secret.mp4");
        std::os::unix::fs::symlink(d.path().join("out"), root.join("link")).unwrap();
        std::os::unix::fs::symlink(d.path().join("out/secret.mp4"), root.join("s.mp4")).unwrap();
        assert_eq!(scan(&root).files.len(), 1, "links aren't followed");
        assert!(resolve(&root, "link/secret.mp4").is_none());
        assert!(resolve(&root, "s.mp4").is_none());
        assert!(relative(&root, &root.join("s.mp4")).is_none());
    }

    #[test]
    fn wide_folders_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("Users/me");
        let win = d.path().join("Windows");
        for p in [&home.join("Videos/x"), &win.join("System32")] {
            std::fs::create_dir_all(p).unwrap();
        }
        let check = |p: &Path| check_folder_with(p, Some(&home), Some(&win));
        assert!(check(&home.join("Videos/x")).is_ok());
        assert!(check(&home).is_err(), "the user folder");
        assert!(check(&d.path().join("Users")).is_err(), "above it");
        assert!(check(&win).is_err());
        assert!(check(&win.join("System32")).is_err());
        assert!(check(&home.join("nope")).is_err());
        std::fs::create_dir_all(home.join("Videos/x/.framehand/media")).unwrap();
        assert!(check(&home.join("Videos/x/.framehand/media")).is_err());
        let drive = std::fs::canonicalize(d.path()).unwrap();
        let drive = drive.ancestors().last().unwrap();
        assert!(check(drive).is_err(), "a whole drive");
    }

    #[test]
    fn ids_are_stable() {
        assert_eq!(id_for("talk.mp4"), id_for("talk.mp4"));
        assert_ne!(id_for("talk.mp4"), id_for("b/talk.mp4"));
        assert!(crate::ids::is_valid_id(&id_for("b roll/sea.mov")));
    }
}
