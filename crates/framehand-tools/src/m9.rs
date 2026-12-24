//! M9: any folder as a project (plan/M9-UI.md section 4). The user's media is
//! used in place and read only when needed, agents stay inside the folder, the
//! user is asked about the license of sound found in it, and a video can be
//! renamed.

use super::*;
use framehand_core::project::{write_json_atomic, NamedBy};
use serde::{Deserialize, Serialize};

/// Files of the folder that nobody used yet are listed up to here; the rest
/// is found with `media_search`, so a big folder doesn't flood the agent.
const LIST_UNREAD: usize = 60;

/// Sound from the user's folder that waits for them to say what it is
/// (RULES 16), in `media/license-asks.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LicenseAsk {
    pub media: String,
    pub name: String,
    /// The video an agent wanted it for.
    pub video: String,
    /// The user said not to use it. Kept, so they are asked only once.
    #[serde(default)]
    pub refused: bool,
}

fn no_license(m: &MediaRecord) -> bool {
    m.license.as_deref().unwrap_or("").trim().is_empty()
}

impl Workspace {
    /// Keep this session inside the project's folder: it can't bring in files
    /// from elsewhere. On for every agent that comes in through MCP.
    pub fn fenced(mut self) -> Self {
        self.fenced = true;
        self
    }

    /// How long a call may wait for the user to answer in the app before it
    /// tells the agent to go on without.
    pub fn with_ask_wait(mut self, wait: std::time::Duration) -> Self {
        self.ask_wait = wait;
        self
    }

    /// A media record with its details read. Files of the user's folder are
    /// read on first use, and again when the user replaced them.
    pub fn media(&mut self, id: &str) -> ToolResult<MediaRecord> {
        let mut rec = self.project.media_record(id)?;
        if !self.project.needs_reading(&rec) {
            return Ok(rec);
        }
        let path = self.project.media_path(&rec);
        if !path.is_file() {
            // Gone since: what's known about it still helps.
            return if rec.is_unread() {
                bad(format!("{} isn't in the project folder", rec.path))
            } else {
                Ok(rec)
            };
        }
        let sc = self.sidecar()?;
        let p = framehand_media::probe(&sc, &path)?;
        rec.info = p.info;
        rec.kind = p.kind;
        if rec.proxy.take().is_some() || rec.stamp.is_some() {
            // Made from the file that was there before.
            let _ = std::fs::remove_file(self.transcript_path(&rec.id));
        }
        Ok(self.project.keep_folder_media(&rec)?)
    }

    pub(crate) fn transcript_path(&self, id: &str) -> PathBuf {
        self.project
            .root()
            .join("cache")
            .join("analysis")
            .join(format!("{id}.transcript.json"))
    }

    /// Clips can also arrive through `edit`: read the files they use.
    pub(crate) fn keep_used_media(&mut self, tl: &Timeline) -> ToolResult<()> {
        if !self.project.is_folder_project() {
            return Ok(());
        }
        let lib = self.project.media()?;
        let mut missing: Vec<String> = vec![];
        for item in tl.tracks.iter().flat_map(|t| &t.items) {
            if let Item::Clip(c) = item {
                if !lib.iter().any(|m| m.id == c.media) && !missing.contains(&c.media) {
                    missing.push(c.media.clone());
                }
            }
        }
        for id in missing {
            match self.media(&id) {
                Ok(_) | Err(ToolError::Store(StoreError::NotFound(_))) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub(crate) fn media_list(&mut self) -> ToolResult<Output> {
        let (all, more) = self.project.all_media()?;
        if all.is_empty() {
            return Ok(Output::text(if self.project.is_folder_project() {
                "no video, sound or picture files in the project folder"
            } else {
                "no media yet; use media_import"
            }));
        }
        Ok(Output::text(media_lines(&all, more, LIST_UNREAD)))
    }

    /// Where an agent may take a file from: the project's folder, and folders
    /// the user allowed (M10).
    pub(crate) fn check_fence(&mut self, path: &Path) -> ToolResult<()> {
        if !self.fenced || self.project.path_in_folder(path).is_some() {
            return Ok(());
        }
        self.readable(path).map(|_| ())
    }

    /// A file already in the user's folder is used where it is.
    pub(crate) fn import_in_place(&mut self, path: &Path) -> ToolResult<Option<MediaRecord>> {
        if !self.project.is_folder_project() {
            return Ok(None);
        }
        match self.project.path_in_folder(path) {
            Some(rel) => {
                let lib = self.project.media()?;
                let id = lib
                    .iter()
                    .find(|m| m.in_folder && m.path == rel)
                    .map(|m| m.id.clone())
                    .unwrap_or_else(|| framehand_core::folder::id_for(&rel));
                Ok(Some(self.media(&id)?))
            }
            None => Ok(None),
        }
    }

    pub(crate) fn video_rename(&mut self, args: &Value) -> ToolResult<Output> {
        let (video, name) = (s(args, "video")?, s(args, "name")?);
        let by = match self.author {
            Author::User => NamedBy::User,
            Author::Agent { .. } => NamedBy::Agent,
        };
        if by == NamedBy::Agent && self.project.named_by(video) == Some(NamedBy::User) {
            let now = self.project.load_timeline(video)?.name;
            return Ok(Output::text(format!(
                "kept \"{now}\": the user picked that name"
            )));
        }
        self.project.rename_video(video, name, by)?;
        self.editors.remove(video);
        Ok(Output::text(format!(
            "named \"{}\"",
            self.project.load_timeline(video)?.name
        )))
    }

    // ---- licenses of sound found in the folder ----

    fn asks_path(&self) -> PathBuf {
        self.project.root().join("media").join("license-asks.json")
    }

    fn all_asks(&self) -> Vec<LicenseAsk> {
        std::fs::read(self.asks_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Sound that waits for the user to say whether it may be used.
    pub fn license_asks(&self) -> Vec<LicenseAsk> {
        let mut v = self.all_asks();
        v.retain(|a| !a.refused);
        v
    }

    /// The user's answer: the license to record, or None for "don't use it".
    pub fn license_answer(&mut self, media: &str, license: Option<&str>) -> ToolResult<()> {
        let mut asks = self.all_asks();
        match license.map(str::trim).filter(|l| !l.is_empty()) {
            Some(l) => {
                let mut rec = self.media(media)?;
                rec.license = Some(l.into());
                self.project.update_media(&rec)?;
                asks.retain(|a| a.media != media);
            }
            None => {
                for a in asks.iter_mut().filter(|a| a.media == media) {
                    a.refused = true;
                }
            }
        }
        write_json_atomic(&self.asks_path(), &asks)?;
        Ok(())
    }

    /// Sound from the user's folder, or that they attached in the app, needs a
    /// license on record before its first use. An agent's call asks the user in
    /// the app and waits a little.
    pub(crate) fn need_license(
        &mut self,
        rec: MediaRecord,
        video: &str,
    ) -> ToolResult<MediaRecord> {
        // What an agent copied from an allowed folder is the user's too.
        let copied = self.fenced && rec.generated.is_none();
        let theirs = rec.in_folder || copied || !self.ask_wait.is_zero();
        if !theirs || rec.kind != MediaKind::Audio || !no_license(&rec) {
            return Ok(rec);
        }
        let refused = format!(
            "the user doesn't want {} (\"{}\") used. Pick something else.",
            rec.id, rec.name
        );
        if self.author == Author::User {
            return bad(format!(
                "\"{}\" has no license on record. Say what it is first (RULES 16).",
                rec.name
            ));
        }
        let mut asks = self.all_asks();
        match asks.iter().find(|a| a.media == rec.id) {
            Some(a) if a.refused => return bad(refused),
            Some(_) => {}
            None => {
                asks.push(LicenseAsk {
                    media: rec.id.clone(),
                    name: rec.name.clone(),
                    video: video.into(),
                    refused: false,
                });
                write_json_atomic(&self.asks_path(), &asks)?;
            }
        }
        let end = std::time::Instant::now() + self.ask_wait;
        while std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let now = self.project.media_record(&rec.id)?;
            if !no_license(&now) {
                return Ok(now);
            }
            if self
                .all_asks()
                .iter()
                .any(|a| a.media == rec.id && a.refused)
            {
                return bad(refused);
            }
        }
        bad(format!(
            "{} (\"{}\") has no license on record, and the user hasn't said yet whether it may be used; Framehand is asking them. Go on without it, tell them it waits for their answer, and add it once they've answered.",
            rec.id, rec.name
        ))
    }
}

/// The library first, then files nobody used yet up to a limit.
pub(crate) fn media_lines(list: &[MediaRecord], more: bool, unread: usize) -> String {
    let mut lines = vec![];
    let mut left = 0;
    let mut shown = 0;
    for m in list {
        if !m.is_unread() {
            lines.push(media_line(m));
        } else if shown < unread {
            shown += 1;
            lines.push(format!(
                "{} {} \"{}\" (not looked at yet)",
                m.id,
                format!("{:?}", m.kind).to_lowercase(),
                m.path
            ));
        } else {
            left += 1;
        }
    }
    if left > 0 || more {
        lines.push(format!(
            "{} more file(s) in the folder{}; find them with media_search",
            left,
            if more {
                ", and the folder has more than Framehand lists"
            } else {
                ""
            }
        ));
    }
    lines.join("\n")
}
