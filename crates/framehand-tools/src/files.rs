//! Looking at the user's files (plan/M10-AGENT.md section 4): list folders,
//! search in files and read them. The project's folder is open; any other
//! folder needs the user's yes once, and then everything in it can be read,
//! except files that look like passwords or keys. Nothing is ever written.

use super::*;
use crate::access::{check_grant, has_private_key, is_secret, mask, plain};
use framehand_core::folder::media_kind;
use framehand_core::project::STORE_DIR;
use std::io::Read;
use std::time::{Duration, Instant};

/// The most of a text file that's read.
const MAX_TEXT: u64 = 4 << 20;
/// PDF, Word and picture files up to this size.
const MAX_FILE: u64 = 60 << 20;
/// What one answer holds.
const LINES: usize = 400;
const CHARS: usize = 24_000;
const LIST: usize = 300;
const HITS: usize = 60;

/// Folders full of other people's code or built files: named, not opened.
fn noise(name: &str) -> bool {
    matches!(
        name,
        "node_modules"
            | ".git"
            | "target"
            | "dist"
            | "build"
            | ".next"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".cache"
            | ".svn"
            | ".hg"
            | STORE_DIR
    )
}

/// A file or folder the agent may look at.
pub(crate) struct Readable {
    /// Where it really is, links followed.
    pub path: PathBuf,
    /// How to name it to the agent: from the project's folder, or in full.
    pub name: String,
}

fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{} KB", n / 1024),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

fn skipped(name: &str) -> String {
    format!(
        "{name} was skipped: it looks like it holds passwords or keys, and those are never read"
    )
}

/// Text of a file, or None when it isn't text.
fn as_text(bytes: &[u8]) -> Option<String> {
    let wide = |le: bool| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => return Some(wide(true)),
        [0xfe, 0xff, ..] => return Some(wide(false)),
        _ => {}
    }
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None;
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// The words of a Word document, one paragraph per line.
fn docx_text(bytes: &[u8]) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let part = zip
        .by_name("word/document.xml")
        .map_err(|_| "it has no text in it".to_string())?;
    let mut xml = Vec::new();
    part.take(40 << 20)
        .read_to_end(&mut xml)
        .map_err(|e| e.to_string())?;
    Ok(xml_words(&String::from_utf8_lossy(&xml)))
}

/// The text of WordprocessingML: `w:t` runs, tabs, breaks and paragraphs.
fn xml_words(xml: &str) -> String {
    let mut out = String::new();
    let mut in_text = false;
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        if in_text {
            out.push_str(&crate::page::unescape(&rest[..i]));
        }
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        let name = tag
            .split([' ', '/'])
            .find(|p| !p.is_empty())
            .unwrap_or_default();
        let (closing, empty) = (tag.starts_with('/'), tag.ends_with('/'));
        match name {
            "w:t" => in_text = !closing && !empty,
            "w:tab" if !closing => out.push('\t'),
            "w:br" | "w:cr" if !closing => out.push('\n'),
            "w:p" if closing => out.push('\n'),
            _ => {}
        }
        rest = &rest[i + j + 1..];
    }
    out
}

/// The text of a PDF, page by page.
pub(crate) fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    // A broken PDF must not end the whole session.
    std::panic::catch_unwind(|| {
        let doc = lopdf::Document::load_mem(bytes).map_err(|e| e.to_string())?;
        if doc.is_encrypted() {
            return Err("it's locked with a password".to_string());
        }
        let mut out = String::new();
        for n in doc.get_pages().keys() {
            let text = doc.extract_text(&[*n]).unwrap_or_default();
            out.push_str(&format!("--- page {n} ---\n{}\n", text.trim()));
        }
        Ok(out)
    })
    .unwrap_or_else(|_| Err("it's damaged".into()))
}

impl Workspace {
    /// A path from the agent, if it may be read. A folder the user hasn't
    /// allowed yet is asked about with a card.
    pub(crate) fn readable(&mut self, path: &Path) -> ToolResult<Readable> {
        let folder = self.project.folder().to_path_buf();
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            folder.join(path)
        };
        let Ok(real) = std::fs::canonicalize(&full) else {
            return bad(format!("{} isn't there", path.display()));
        };
        let home = std::fs::canonicalize(&folder).unwrap_or(folder);
        if let Ok(rel) = real.strip_prefix(&home) {
            if rel.components().any(|c| c.as_os_str() == STORE_DIR) {
                return bad("that's Framehand's own folder; use the other tools for what's in it");
            }
            let name = rel.to_string_lossy().replace('\\', "/");
            if is_secret(rel) {
                return bad(skipped(&name));
            }
            return Ok(Readable { path: real, name });
        }
        if let Some(r) = self.in_allowed(&real)? {
            return Ok(r);
        }
        let want = if real.is_dir() {
            real.clone()
        } else {
            real.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        let want = check_grant(&want).map_err(ToolError::BadArgs)?;
        let name = plain(&want);
        let asked = self.ask_ok(
            "folder",
            &name,
            json!({"folder": name}),
            &format!("the user said no to {name}. Go on without it and don't ask again."),
        )?;
        // The app wrote the permission down when the user clicked Allow.
        match self.in_allowed(&real)? {
            Some(r) if asked.is_some() => Ok(r),
            _ => bad(format!(
                "{} is outside the project folder, and the user hasn't allowed that folder. They can: in Framehand, \"+\" in the message box, then \"Add a folder\".",
                plain(&real)
            )),
        }
    }

    /// The file, if it's in a folder the user allowed for this project.
    fn in_allowed(&self, real: &Path) -> ToolResult<Option<Readable>> {
        let Some(access) = self.access() else {
            return Ok(None);
        };
        for root in access.folders(self.project.folder()) {
            let Ok(root) = std::fs::canonicalize(&root) else {
                continue;
            };
            // Checked again: what the folder is may have changed since.
            if check_grant(&root).is_err() {
                continue;
            }
            if let Ok(rel) = real.strip_prefix(&root) {
                if is_secret(rel) {
                    return bad(skipped(&plain(real)));
                }
                return Ok(Some(Readable {
                    path: real.to_path_buf(),
                    name: plain(real),
                }));
            }
        }
        Ok(None)
    }

    pub(crate) fn files_list(&mut self, args: &Value) -> ToolResult<Output> {
        let at = self.readable(Path::new(opt_s(args, "folder").unwrap_or(".")))?;
        if !at.path.is_dir() {
            return bad(format!("{} is a file; read it with files_read", at.name));
        }
        let depth = arg(args, "depth")
            .and_then(Value::as_u64)
            .unwrap_or(2)
            .clamp(1, 5) as usize;
        let mut lines = vec![];
        let mut secrets = vec![];
        let mut more = false;
        walk(&at.path, depth, &mut |e| {
            if lines.len() >= LIST {
                more = true;
                return false;
            }
            match e {
                Entry::Folder(rel, closed) => lines.push(format!(
                    "{rel}/{}",
                    if closed { " (not opened)" } else { "" }
                )),
                Entry::File(rel, path) => {
                    let n = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    lines.push(format!("{rel} ({})", size(n)));
                }
                Entry::Secret(rel) => secrets.push(rel.to_string()),
            }
            true
        });
        let mut t = if at.name.is_empty() {
            "the project folder:".to_string()
        } else {
            format!("{}:", at.name)
        };
        if lines.is_empty() {
            t.push_str("\n(nothing to list)");
        }
        for l in &lines {
            t.push('\n');
            t.push_str(l);
        }
        if more {
            t.push_str("\n(there's more: list one of the folders, or use files_search)");
        }
        if !secrets.is_empty() {
            t.push_str(&format!(
                "\nskipped, because they look like passwords or keys: {}",
                secrets.join(", ")
            ));
        }
        Ok(Output::text(t))
    }

    pub(crate) fn files_search(&mut self, args: &Value) -> ToolResult<Output> {
        let query = s(args, "query")?.trim().to_lowercase();
        if query.is_empty() {
            return bad("query is empty");
        }
        let at = self.readable(Path::new(opt_s(args, "folder").unwrap_or(".")))?;
        if !at.path.is_dir() {
            return bad(format!("{} is a file; read it with files_read", at.name));
        }
        let ending = opt_s(args, "ending").map(|e| e.trim_start_matches(['*', '.']).to_lowercase());
        let end = Instant::now() + Duration::from_secs(20);
        let mut hits = vec![];
        let mut stopped = false;
        walk(&at.path, 20, &mut |e| {
            if hits.len() >= HITS || Instant::now() > end {
                stopped = true;
                return false;
            }
            let Entry::File(rel, path) = e else {
                return true;
            };
            let low = rel.to_lowercase();
            if ending
                .as_ref()
                .is_some_and(|x| !low.ends_with(&format!(".{x}")))
            {
                return true;
            }
            if low.contains(&query) {
                hits.push(rel.to_string());
            }
            if media_kind(path).is_some() {
                return true;
            }
            let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_TEXT);
            let text = small
                .then(|| std::fs::read(path).ok())
                .flatten()
                .and_then(|b| as_text(&b))
                .filter(|t| !has_private_key(t));
            let mut here = 0;
            for (i, line) in text.iter().flat_map(|t| t.lines()).enumerate() {
                if here < 5 && line.to_lowercase().contains(&query) {
                    here += 1;
                    let line: String = line.trim().chars().take(200).collect();
                    hits.push(format!("{rel}:{}: {}", i + 1, mask(&line)));
                }
            }
            true
        });
        hits.truncate(HITS);
        let mut t = if hits.is_empty() {
            "no matches".to_string()
        } else {
            hits.join("\n")
        };
        if stopped {
            t.push_str("\n(stopped here; search one folder or a longer phrase for the rest)");
        }
        Ok(Output::text(t))
    }

    pub(crate) fn files_read(&mut self, args: &Value) -> ToolResult<Output> {
        let at = self.readable(Path::new(s(args, "path")?))?;
        if at.path.is_dir() {
            return bad(format!("{} is a folder; use files_list", at.name));
        }
        let ext = at
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match media_kind(&at.path) {
            Some(MediaKind::Svg) | None => {}
            Some(kind) => return self.look_at(&at, kind),
        }
        let len = std::fs::metadata(&at.path).map(|m| m.len()).unwrap_or(0);
        let document = matches!(ext.as_str(), "pdf" | "docx");
        if len > MAX_FILE && document {
            return bad(format!("{} is too large to read ({})", at.name, size(len)));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&at.path)
            .and_then(|f| {
                f.take(if document { MAX_FILE } else { MAX_TEXT })
                    .read_to_end(&mut bytes)
            })
            .map_err(|e| ToolError::BadArgs(format!("{}: {e}", at.name)))?;
        let text = match ext.as_str() {
            "pdf" => pdf_text(&bytes),
            "docx" => docx_text(&bytes),
            _ => as_text(&bytes).ok_or_else(|| "it isn't a text file".to_string()),
        }
        .map_err(|e| ToolError::BadArgs(format!("can't read {}: {e}", at.name)))?;
        if has_private_key(&text) {
            return bad(skipped(&at.name));
        }
        let from = arg(args, "from")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .max(1) as usize;
        let mut t = format!("{} ({}), from line {from}:", at.name, size(len));
        t.push_str(&part(&mask(&text), from));
        Ok(Output::text(t))
    }

    /// Pictures as a small picture; video as stills and sound as its length,
    /// never the file itself (RULES 14).
    fn look_at(&mut self, at: &Readable, kind: MediaKind) -> ToolResult<Output> {
        let sc = self.sidecar()?;
        let info = framehand_media::probe(&sc, &at.path)?.info;
        let mut t = format!("{} ({}", at.name, format!("{kind:?}").to_lowercase());
        if let (Some(w), Some(h)) = (info.width, info.height) {
            t.push_str(&format!(", {w}x{h}"));
        }
        if let Some(d) = info.duration_secs.filter(|_| kind != MediaKind::Image) {
            t.push_str(&format!(", {}", fmt_secs(d)));
        }
        t.push(')');
        let mut out = Output::default();
        if kind == MediaKind::Image {
            let width = info.width.unwrap_or(800).clamp(16, 1000);
            out.images.push(Image {
                data: framehand_media::picture(&sc, &at.path, 0.0, width)?,
                mime: "image/jpeg",
            });
        } else {
            if let Some(d) = info.duration_secs.filter(|d| *d > 0.0 && info.has_video()) {
                out.images.push(self.sheet_of(&at.path, d)?);
                t.push_str("\nstills: 4x3, evenly spaced, left to right, top to bottom");
            }
            t.push_str(
                "\nTo use it, or to read the words spoken in it, bring it in with media_import first.",
            );
        }
        out.text = t;
        Ok(out)
    }

    /// Twelve evenly spaced stills in one small picture.
    pub(crate) fn sheet_of(&mut self, path: &Path, secs: f64) -> ToolResult<Image> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sc = self.sidecar()?;
        let tmp = std::env::temp_dir().join(format!(
            "framehand-look-{}-{}.jpg",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let made = framehand_media::contact_sheet(&sc, path, secs, 4, 3, 240, &tmp);
        let data = std::fs::read(&tmp);
        let _ = std::fs::remove_file(&tmp);
        made?;
        Ok(Image {
            data: data.map_err(|e| ToolError::BadArgs(e.to_string()))?,
            mime: "image/jpeg",
        })
    }
}

/// Lines from `from` on, as many as one answer holds.
pub(crate) fn part(text: &str, from: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for (i, line) in text.lines().enumerate().skip(from - 1) {
        if n >= LINES || out.len() > CHARS {
            out.push_str(&format!("\n(more follows: go on with from: {})", i + 1));
            return out;
        }
        n += 1;
        out.push('\n');
        if line.chars().count() > 2000 {
            out.extend(line.chars().take(2000));
            out.push_str(" (line cut)");
        } else {
            out.push_str(line);
        }
    }
    if n == 0 {
        out.push_str("\n(nothing here)");
    }
    out
}

enum Entry<'a> {
    /// Its path from the start, and whether it's named but not opened.
    Folder(&'a str, bool),
    File(&'a str, &'a Path),
    Secret(&'a str),
}

/// Go through a folder, nearest first, until `see` says to stop. Links are
/// left out, since they can lead anywhere.
fn walk(root: &Path, depth: usize, see: &mut dyn FnMut(Entry) -> bool) {
    let mut level = vec![(root.to_path_buf(), String::new())];
    let mut seen = 0;
    for d in 1..=depth {
        let mut next = vec![];
        for (dir, prefix) in level {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                seen += 1;
                let Ok(t) = e.file_type() else { continue };
                let name = e.file_name().to_string_lossy().into_owned();
                if name == STORE_DIR || !(t.is_dir() || t.is_file()) {
                    continue;
                }
                let rel = format!("{prefix}{name}");
                let path = e.path();
                let go_on = if is_secret(Path::new(&rel)) {
                    see(Entry::Secret(&rel))
                } else if t.is_dir() {
                    let closed = noise(&name) || d == depth;
                    if !closed {
                        next.push((path, format!("{rel}/")));
                    }
                    see(Entry::Folder(&rel, noise(&name)))
                } else {
                    see(Entry::File(&rel, &path))
                };
                if !go_on || seen > 50_000 {
                    return;
                }
            }
        }
        level = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_the_words_of_a_word_file() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            z.start_file(
                "word/document.xml",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(
                "<w:document><w:body><w:p><w:r><w:t xml:space=\"preserve\">Fast &amp; </w:t></w:r><w:r><w:t>easy</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t><w:tab/><w:t>line</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }
        let t = docx_text(buf.get_ref()).unwrap();
        assert_eq!(t, "Fast & easy\nSecond\tline\n");
        assert!(docx_text(b"no zip").is_err());
    }

    #[test]
    fn a_broken_pdf_is_an_error() {
        assert!(pdf_text(b"%PDF-1.4 nothing").is_err());
    }

    #[test]
    fn text_files_in_other_encodings() {
        assert_eq!(as_text(b"\xef\xbb\xbfhi").as_deref(), Some("hi"));
        assert_eq!(as_text(b"\xff\xfeh\0i\0").as_deref(), Some("hi"));
        assert_eq!(as_text(b"\x89PNG\0\0"), None);
    }

    #[test]
    fn long_files_come_in_parts() {
        let text = (1..=1000)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let p = part(&text, 1);
        assert!(p.contains("line 400") && !p.contains("line 401\n"));
        assert!(p.ends_with("from: 401)"), "{p}");
        assert!(part(&text, 990).ends_with("line 1000"));
        assert!(part(&text, 5000).contains("nothing here"));
    }
}
