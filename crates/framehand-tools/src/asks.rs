//! Questions that wait for the user (M10). Agents' tools run in their own
//! process, so a question and its answer are small files in the app's
//! settings folder: the app shows the question as a card in the video's chat
//! and writes the answer. Only the app writes answers, and none is ever read
//! from a project's folder.

use crate::access::project_key;
use framehand_core::project::{now_secs, write_json_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    /// The project's folder as the app names it, and the video whose chat
    /// shows the card.
    pub project: PathBuf,
    pub video: String,
    /// What the card is: folder, address, download, questions, watch, rights.
    pub kind: String,
    /// The same question asked again has the same key.
    pub key: String,
    pub data: Value,
    pub at: u64,
}

/// What came of waiting.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Answer(Value),
    /// Taken back: the turn was stopped or the video deleted.
    Gone,
    /// Nobody answered in this time. The question stays.
    Later,
}

#[derive(Debug, Clone)]
pub struct Asks {
    dir: PathBuf,
}

fn good_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Asks {
    pub fn new(config: &Path) -> Self {
        Self {
            dir: config.join("asks"),
        }
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn answer_file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.answer"))
    }

    fn all(&self) -> Vec<Ask> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return vec![];
        };
        let mut v: Vec<Ask> = rd
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
            .collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    /// Questions nobody answered yet, oldest first.
    pub fn list(&self) -> Vec<Ask> {
        let mut v = self.all();
        v.retain(|a| !self.answer_file(&a.id).exists());
        v
    }

    /// Ask something. The same question that's still there is used again, so
    /// an answer that came between two calls isn't lost.
    pub fn open(
        &self,
        project: &Path,
        video: &str,
        kind: &str,
        key: &str,
        data: Value,
    ) -> std::io::Result<Ask> {
        let me = project_key(project);
        if let Some(a) = self.all().into_iter().find(|a| {
            project_key(&a.project) == me && a.video == video && a.kind == kind && a.key == key
        }) {
            return Ok(a);
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let a = Ask {
            id: format!(
                "ask_{nanos:x}_{:x}_{:x}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ),
            project: project.into(),
            video: video.into(),
            kind: kind.into(),
            key: key.into(),
            data,
            at: now_secs(),
        };
        std::fs::create_dir_all(&self.dir)?;
        write_json_atomic(&self.file(&a.id), &a).map_err(std::io::Error::other)?;
        Ok(a)
    }

    pub fn get(&self, id: &str) -> Option<Ask> {
        if !good_id(id) {
            return None;
        }
        serde_json::from_slice(&std::fs::read(self.file(id)).ok()?).ok()
    }

    /// The user's answer. Only the app calls this.
    pub fn answer(&self, id: &str, answer: &Value) -> Result<(), String> {
        if self.get(id).is_none() || self.answer_file(id).exists() {
            return Err("that question isn't waiting any more".into());
        }
        write_json_atomic(&self.answer_file(id), answer).map_err(|e| e.to_string())
    }

    /// The answer so far, taking the question away once it's there.
    pub fn check(&self, id: &str) -> Reply {
        if let Some(v) = std::fs::read(self.answer_file(id))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            self.drop_ask(id);
            return Reply::Answer(v);
        }
        if self.file(id).exists() {
            Reply::Later
        } else {
            Reply::Gone
        }
    }

    /// Wait for the answer; None waits as long as it takes.
    pub fn wait(&self, id: &str, limit: Option<Duration>) -> Reply {
        let start = Instant::now();
        loop {
            match self.check(id) {
                Reply::Later => {}
                r => return r,
            }
            if limit.is_some_and(|l| start.elapsed() >= l) {
                return Reply::Later;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn drop_ask(&self, id: &str) {
        if good_id(id) {
            let _ = std::fs::remove_file(self.file(id));
            let _ = std::fs::remove_file(self.answer_file(id));
        }
    }

    /// Take back what a video's chat waits for (Stop, or the turn ended).
    pub fn clear(&self, project: &Path, video: &str) {
        let me = project_key(project);
        for a in self.all() {
            if project_key(&a.project) == me && a.video == video {
                self.drop_ask(&a.id);
            }
        }
    }

    /// Take back everything: nothing waits when the app starts.
    pub fn clear_all(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_question_waits_for_its_answer() {
        let d = tempfile::tempdir().unwrap();
        let asks = Asks::new(d.path());
        let p = Path::new("p");
        let ask = |key: &str| {
            asks.open(p, "vid_1", "folder", key, json!({"x": 1}))
                .unwrap()
        };
        let a = ask("one");
        assert_eq!(ask("one").id, a.id, "asked once");
        assert_ne!(ask("two").id, a.id);
        assert_eq!(asks.list().len(), 2);
        let short = Some(Duration::from_millis(1));
        assert_eq!(asks.wait(&a.id, short), Reply::Later);

        asks.answer(&a.id, &json!({"allow": true})).unwrap();
        assert!(asks.answer(&a.id, &json!(1)).is_err(), "answered already");
        assert_eq!(asks.list().len(), 1);
        // Answered between two calls: the same question finds the answer.
        let again = ask("one");
        assert_eq!(
            asks.wait(&again.id, short),
            Reply::Answer(json!({"allow": true}))
        );
        assert_ne!(ask("one").id, a.id, "a new question after that");

        let b = asks.list()[0].id.clone();
        asks.clear(p, "vid_2");
        assert_eq!(asks.list().len(), 2, "another video's stay");
        asks.clear(p, "vid_1");
        assert_eq!(asks.wait(&b, None), Reply::Gone);
        assert!(asks.answer("../x", &json!(1)).is_err());
    }
}
