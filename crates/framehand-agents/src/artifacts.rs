//! Artifact collector (plan P4c): find media files a CLI produced, either in
//! its working folder or named in its event stream.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MEDIA_EXT: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "svg", "mp4", "mov", "webm", "wav", "mp3", "ogg",
];

pub fn is_media(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| MEDIA_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Every media file under `dir`, recursively.
pub fn snapshot(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if is_media(&p) {
                out.insert(p);
            }
        }
    }
    out
}

/// Media files present now that were not in `before`.
pub fn new_files(dir: &Path, before: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
    snapshot(dir).difference(before).cloned().collect()
}

/// Pull file paths with media extensions out of free text (event payloads).
pub fn paths_in_text(text: &str) -> Vec<PathBuf> {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | ')' | '<' | '>' | ',')
    })
    .map(|t| t.trim_end_matches(['.', ':', ';']))
    .filter(|t| t.contains('/') || t.contains('\\'))
    .map(PathBuf::from)
    .filter(|p| is_media(p))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_paths() {
        let v = paths_in_text("Saved the image to /tmp/out/hero.PNG and C:\\x\\clip.mp4.");
        assert_eq!(
            v,
            vec![
                PathBuf::from("/tmp/out/hero.PNG"),
                PathBuf::from("C:\\x\\clip.mp4")
            ]
        );
    }
}
