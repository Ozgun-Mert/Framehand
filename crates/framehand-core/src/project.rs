//! On-disk project store (plan section 5): human-readable JSON folders are the
//! source of truth; a SQLite index in `cache/` speeds up search and can always
//! be rebuilt from the JSON.

use crate::history::{Applied, History, Transaction};
use crate::ids::IdGen;
use crate::media::{MediaKind, MediaRecord};
use crate::timeline::{Format, Timeline};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const PROJECT_SCHEMA: &str = "Framehand.Project.1";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("bad JSON in {path}: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("index error: {0}")]
    Index(#[from] rusqlite::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

fn io<T>(path: &Path, r: std::io::Result<T>) -> StoreResult<T> {
    r.map_err(|source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> StoreResult<T> {
    let bytes = io(path, std::fs::read(path))?;
    serde_json::from_slice(&bytes).map_err(|source| StoreError::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// Write via a temp file and rename, so a crash never leaves half a file.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> StoreResult<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|source| StoreError::Json {
        path: path.into(),
        source,
    })?;
    bytes.push(b'\n');
    if let Some(dir) = path.parent() {
        io(dir, std::fs::create_dir_all(dir))?;
    }
    let tmp = path.with_extension("tmp");
    {
        // Flush to disk before the rename, so a power cut can't leave an
        // empty file under the real name.
        let mut f = io(&tmp, std::fs::File::create(&tmp))?;
        io(&tmp, f.write_all(&bytes))?;
        io(&tmp, f.sync_all())?;
    }
    io(path, std::fs::rename(&tmp, path))
}

fn append_jsonl<T: Serialize>(path: &Path, value: &T) -> StoreResult<()> {
    let line = serde_json::to_string(value).map_err(|source| StoreError::Json {
        path: path.into(),
        source,
    })?;
    let mut f = io(
        path,
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path),
    )?;
    io(path, writeln!(f, "{line}"))
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `"My Series! 2"` → `"my-series-2"`.
pub fn slugify(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() {
        "project".into()
    } else {
        s
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub default_format: Format,
    pub created_at: u64,
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoEntry {
    pub id: String,
    pub name: String,
    pub duration: i64,
    pub rev: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckpointEntry {
    pub id: String,
    pub label: String,
    pub rev: u64,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckpointFile {
    label: String,
    created_at: u64,
    timeline: Timeline,
}

#[derive(Debug, Clone, Serialize)]
struct LogLine<'a> {
    at: u64,
    txn: &'a Transaction,
    result: &'a Applied,
}

/// How to bring a file into the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Copy into `media/` (the project folder is self-contained).
    Copy,
    /// Reference the file where it is.
    Link,
}

pub struct Project {
    root: PathBuf,
    file: ProjectFile,
    ids: IdGen,
}

impl Project {
    /// Create `<parent>/<slug>/` with the standard layout.
    pub fn create(parent: &Path, name: &str, format: Format) -> StoreResult<Self> {
        let base = slugify(name);
        let mut root = parent.join(&base);
        let mut n = 2;
        while root.exists() {
            root = parent.join(format!("{base}-{n}"));
            n += 1;
        }
        for d in [
            "memory/characters",
            "memory/recipes",
            "memory/history",
            "media",
            "cache/proxies",
            "cache/thumbs",
            "cache/analysis",
            "videos",
        ] {
            let p = root.join(d);
            io(&p, std::fs::create_dir_all(&p))?;
        }
        let mut ids = IdGen::default();
        let file = ProjectFile {
            schema: PROJECT_SCHEMA.into(),
            id: ids.next("prj", &HashSet::new()),
            name: name.into(),
            default_format: format,
            created_at: now_secs(),
            settings: Default::default(),
        };
        write_json_atomic(&root.join("project.json"), &file)?;
        write_json_atomic(&root.join("media/library.json"), &Vec::<MediaRecord>::new())?;
        let p = Self { root, file, ids };
        p.rebuild_index()?;
        Ok(p)
    }

    pub fn open(root: &Path) -> StoreResult<Self> {
        let file: ProjectFile = read_json(&root.join("project.json"))?;
        if file.schema != PROJECT_SCHEMA {
            return Err(StoreError::Invalid(format!(
                "unknown project schema {}",
                file.schema
            )));
        }
        Ok(Self {
            root: root.to_path_buf(),
            file,
            ids: IdGen::default(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn info(&self) -> &ProjectFile {
        &self.file
    }

    pub fn set_name(&mut self, name: &str) -> StoreResult<()> {
        self.file.name = name.into();
        write_json_atomic(&self.root.join("project.json"), &self.file)
    }

    /// Set one project setting (`project.json` → `settings`), e.g.
    /// `memory_auto_approve`.
    pub fn set_setting(&mut self, key: &str, value: serde_json::Value) -> StoreResult<()> {
        self.file.settings.insert(key.into(), value);
        write_json_atomic(&self.root.join("project.json"), &self.file)
    }

    /// The folder of a video. Ids that aren't plain Framehand ids (anything
    /// with a path separator or `..`) map to a folder that never exists, so a
    /// tool argument can't reach outside the project.
    fn video_dir(&self, id: &str) -> PathBuf {
        if crate::ids::is_valid_id(id) {
            self.root.join("videos").join(id)
        } else {
            self.root.join("videos").join("_not_a_video_")
        }
    }

    fn taken_ids(&self) -> StoreResult<HashSet<String>> {
        let mut s: HashSet<String> = self.videos()?.into_iter().map(|v| v.id).collect();
        s.extend(self.media()?.into_iter().map(|m| m.id));
        Ok(s)
    }

    // ---- videos ----

    pub fn create_video(&mut self, name: &str, format: Option<Format>) -> StoreResult<Timeline> {
        let taken = self.taken_ids()?;
        let id = self.ids.next("vid", &taken);
        let dir = self.video_dir(&id);
        for d in ["checkpoints", "renders"] {
            let p = dir.join(d);
            io(&p, std::fs::create_dir_all(&p))?;
        }
        io(
            &dir,
            std::fs::File::create(dir.join("chat.jsonl")).map(|_| ()),
        )?;
        let tl = Timeline::new(id, name, format.unwrap_or(self.file.default_format));
        self.save_timeline(&tl)?;
        Ok(tl)
    }

    pub fn videos(&self) -> StoreResult<Vec<VideoEntry>> {
        let dir = self.root.join("videos");
        let mut out = vec![];
        for e in io(&dir, std::fs::read_dir(&dir))?.flatten() {
            let p = e.path().join("timeline.json");
            if p.is_file() {
                let tl: Timeline = read_json(&p)?;
                out.push(VideoEntry {
                    duration: tl.duration(),
                    rev: tl.rev,
                    id: tl.id,
                    name: tl.name,
                });
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    pub fn load_timeline(&self, id: &str) -> StoreResult<Timeline> {
        let dir = self.video_dir(id);
        let p = dir.join("timeline.json");
        if !p.is_file() {
            return Err(StoreError::NotFound(format!("video {id}")));
        }
        match read_json(&p) {
            Ok(tl) => Ok(tl),
            // Crash safety (M6): a damaged timeline falls back to the copy
            // kept before the last save, then to the newest checkpoint. The
            // damaged file is kept beside it for inspection.
            Err(e) => {
                let recovered =
                    read_json::<Timeline>(&dir.join("timeline.bak.json")).or_else(|_| {
                        let cps = self.checkpoints(id)?;
                        let last = cps
                            .last()
                            .ok_or_else(|| StoreError::NotFound("checkpoint".into()))?;
                        self.load_checkpoint(id, &last.id)
                    });
                match recovered {
                    Ok(tl) => {
                        let _ = std::fs::rename(
                            &p,
                            dir.join(format!("timeline.damaged-{}.json", now_secs())),
                        );
                        self.save_timeline(&tl)?;
                        Ok(tl)
                    }
                    Err(_) => Err(e),
                }
            }
        }
    }

    pub fn save_timeline(&self, tl: &Timeline) -> StoreResult<()> {
        let dir = self.video_dir(&tl.id);
        let p = dir.join("timeline.json");
        // Keep the previous version: if the new write is ever damaged, the
        // video opens at the edit before it.
        if p.is_file() {
            let _ = std::fs::copy(&p, dir.join("timeline.bak.json"));
        }
        write_json_atomic(&p, tl)
    }

    /// The saved undo/redo history of a video (`history.json`), if any.
    pub fn load_history(&self, video: &str) -> StoreResult<Option<History>> {
        let p = self.video_dir(video).join("history.json");
        if !p.is_file() {
            return Ok(None);
        }
        // A damaged history only costs undo steps, never the timeline.
        Ok(read_json(&p).ok())
    }

    pub fn save_history(&self, video: &str, history: &History) -> StoreResult<()> {
        write_json_atomic(&self.video_dir(video).join("history.json"), history)
    }

    /// The folder agents work in for a video (`videos/<id>/agent/`): their
    /// working directory, where files they generate land (plan P4c).
    pub fn agent_dir(&self, video: &str) -> PathBuf {
        self.video_dir(video).join("agent")
    }

    /// Append one entry to a video's chat log (`chat.jsonl`, plan section 5).
    pub fn append_chat(&self, video: &str, entry: &serde_json::Value) -> StoreResult<()> {
        append_jsonl(&self.video_dir(video).join("chat.jsonl"), entry)
    }

    /// The chat log of a video, oldest first. Damaged lines are skipped.
    pub fn chat(&self, video: &str) -> StoreResult<Vec<serde_json::Value>> {
        let p = self.video_dir(video).join("chat.jsonl");
        if !p.is_file() {
            return Ok(vec![]);
        }
        let text = io(&p, std::fs::read_to_string(&p))?;
        Ok(text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect())
    }

    /// Append a transaction to the video's command log (`commands.jsonl`).
    pub fn log_transaction(
        &self,
        video: &str,
        txn: &Transaction,
        result: &Applied,
    ) -> StoreResult<()> {
        append_jsonl(
            &self.video_dir(video).join("commands.jsonl"),
            &LogLine {
                at: now_secs(),
                txn,
                result,
            },
        )
    }

    pub fn renders_dir(&self, video: &str) -> PathBuf {
        self.video_dir(video).join("renders")
    }

    // ---- checkpoints (plan P9: one per agent turn) ----

    pub fn checkpoint(&self, tl: &Timeline, label: &str) -> StoreResult<CheckpointEntry> {
        let dir = self.video_dir(&tl.id).join("checkpoints");
        io(&dir, std::fs::create_dir_all(&dir))?;
        let n = io(&dir, std::fs::read_dir(&dir))?.count() + 1;
        let id = format!("cp_{n:04}");
        let created_at = now_secs();
        write_json_atomic(
            &dir.join(format!("{id}.json")),
            &CheckpointFile {
                label: label.into(),
                created_at,
                timeline: tl.clone(),
            },
        )?;
        Ok(CheckpointEntry {
            id,
            label: label.into(),
            rev: tl.rev,
            created_at,
        })
    }

    pub fn checkpoints(&self, video: &str) -> StoreResult<Vec<CheckpointEntry>> {
        let dir = self.video_dir(video).join("checkpoints");
        let mut out = vec![];
        if dir.is_dir() {
            for e in io(&dir, std::fs::read_dir(&dir))?.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json") {
                    let f: CheckpointFile = read_json(&p)?;
                    let id = p.file_stem().unwrap().to_string_lossy().into_owned();
                    out.push(CheckpointEntry {
                        id,
                        label: f.label,
                        rev: f.timeline.rev,
                        created_at: f.created_at,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    pub fn load_checkpoint(&self, video: &str, id: &str) -> StoreResult<Timeline> {
        let p = self
            .video_dir(video)
            .join("checkpoints")
            .join(format!("{id}.json"));
        if !crate::ids::is_valid_id(id) {
            return Err(StoreError::NotFound(format!("checkpoint {id}")));
        }
        if !p.is_file() {
            return Err(StoreError::NotFound(format!("checkpoint {id}")));
        }
        Ok(read_json::<CheckpointFile>(&p)?.timeline)
    }

    // ---- media ----

    fn library_path(&self) -> PathBuf {
        self.root.join("media/library.json")
    }

    pub fn media(&self) -> StoreResult<Vec<MediaRecord>> {
        let p = self.library_path();
        if !p.is_file() {
            return Ok(vec![]);
        }
        read_json(&p)
    }

    pub fn media_record(&self, id: &str) -> StoreResult<MediaRecord> {
        self.media()?
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| StoreError::NotFound(format!("media {id}")))
    }

    /// Absolute path of a media file.
    pub fn media_path(&self, m: &MediaRecord) -> PathBuf {
        if m.linked {
            PathBuf::from(&m.path)
        } else {
            self.root.join(&m.path)
        }
    }

    /// Add a file to the library. `info` comes from probing (framehand-media).
    pub fn import(
        &mut self,
        file: &Path,
        mode: ImportMode,
        kind: MediaKind,
        info: crate::media::MediaInfo,
    ) -> StoreResult<MediaRecord> {
        if !file.is_file() {
            return Err(StoreError::NotFound(file.display().to_string()));
        }
        let taken = self.taken_ids()?;
        let id = self.ids.next("med", &taken);
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| id.clone());
        let (path, linked) = match mode {
            ImportMode::Link => {
                let abs = io(file, std::fs::canonicalize(file))?;
                (abs.to_string_lossy().into_owned(), true)
            }
            ImportMode::Copy => {
                let ext = file
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                let stem = slugify(
                    &file
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                );
                let rel = format!("media/{id}-{stem}{ext}");
                let dst = self.root.join(&rel);
                io(&dst, std::fs::copy(file, &dst))?;
                (rel, false)
            }
        };
        let rec = MediaRecord {
            id,
            name,
            kind,
            path,
            linked,
            info,
            license: None,
            tags: vec![],
            description: None,
            generated: None,
            proxy: None,
            imported_at: now_secs(),
        };
        let mut lib = self.media()?;
        lib.push(rec.clone());
        write_json_atomic(&self.library_path(), &lib)?;
        self.index_media(&rec)?;
        Ok(rec)
    }

    /// Replace a record (e.g. after making a proxy or adding tags).
    pub fn update_media(&self, rec: &MediaRecord) -> StoreResult<()> {
        let mut lib = self.media()?;
        let slot = lib
            .iter_mut()
            .find(|m| m.id == rec.id)
            .ok_or_else(|| StoreError::NotFound(format!("media {}", rec.id)))?;
        *slot = rec.clone();
        write_json_atomic(&self.library_path(), &lib)?;
        self.index_media(rec)
    }

    // ---- SQLite index ----

    fn index(&self) -> StoreResult<rusqlite::Connection> {
        let p = self.root.join("cache/index.sqlite");
        if let Some(d) = p.parent() {
            io(d, std::fs::create_dir_all(d))?;
        }
        let c = rusqlite::Connection::open(&p)?;
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS media (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL,
                tags TEXT NOT NULL, description TEXT NOT NULL, license TEXT,
                duration REAL, width INTEGER, height INTEGER
            );",
        )?;
        Ok(c)
    }

    fn index_media(&self, m: &MediaRecord) -> StoreResult<()> {
        self.index()?.execute(
            "INSERT OR REPLACE INTO media (id, name, kind, tags, description, license, duration, width, height)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                m.id,
                m.name,
                serde_json::to_value(m.kind).ok().and_then(|v| v.as_str().map(String::from)),
                m.tags.join(" "),
                m.description.clone().unwrap_or_default(),
                m.license,
                m.info.duration_secs,
                m.info.width,
                m.info.height,
            ],
        )?;
        Ok(())
    }

    /// Recreate the index from `media/library.json`.
    pub fn rebuild_index(&self) -> StoreResult<()> {
        self.index()?.execute("DELETE FROM media", [])?;
        for m in self.media()? {
            self.index_media(&m)?;
        }
        Ok(())
    }

    /// Media whose name, tags or description contain every word of `query`.
    pub fn search_media(&self, query: &str) -> StoreResult<Vec<MediaRecord>> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|w| format!("%{}%", w.to_lowercase()))
            .collect();
        let conn = self.index()?;
        let mut sql = String::from("SELECT id FROM media WHERE 1=1");
        for i in 0..words.len() {
            sql.push_str(&format!(
                " AND (lower(name) LIKE ?{n} OR lower(tags) LIKE ?{n} OR lower(description) LIKE ?{n} OR kind LIKE ?{n})",
                n = i + 1
            ));
        }
        sql.push_str(" ORDER BY name");
        let mut stmt = conn.prepare(&sql)?;
        let ids: Vec<String> = stmt
            .query_map(rusqlite::params_from_iter(words.iter()), |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let lib = self.media()?;
        Ok(ids
            .into_iter()
            .filter_map(|id| lib.iter().find(|m| m.id == id).cloned())
            .collect())
    }
}
