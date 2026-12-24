//! What the user set for a video's chat (M10): Plan or Make, and whether the
//! agent may use the internet. Kept in the app's settings folder and read at
//! every call, so a change takes effect at the agent's next step.

use crate::access::project_key;
use framehand_core::project::write_json_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches {
    /// Plan mode: look, ask and write a plan, but change nothing.
    #[serde(default)]
    pub plan: bool,
    #[serde(default = "yes")]
    pub web: bool,
}

fn yes() -> bool {
    true
}

impl Default for Switches {
    /// New videos start in Make with the internet on.
    fn default() -> Self {
        Self {
            plan: false,
            web: true,
        }
    }
}

/// `switches.json` in the app's settings folder.
#[derive(Debug, Clone)]
pub struct SwitchStore {
    file: PathBuf,
}

impl SwitchStore {
    pub fn new(config: &Path) -> Self {
        Self {
            file: config.join("switches.json"),
        }
    }

    fn load(&self) -> BTreeMap<String, Switches> {
        std::fs::read(&self.file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn key(project: &Path, video: &str) -> String {
        format!("{}|{video}", project_key(project))
    }

    pub fn get(&self, project: &Path, video: &str) -> Switches {
        self.load()
            .get(&Self::key(project, video))
            .copied()
            .unwrap_or_default()
    }

    /// Only the app calls this, on the user's click. None forgets the video.
    pub fn set(&self, project: &Path, video: &str, s: Option<Switches>) -> Result<(), String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.load();
        match s {
            Some(s) => all.insert(Self::key(project, video), s),
            None => all.remove(&Self::key(project, video)),
        };
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        write_json_atomic(&self.file, &all).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_per_video() {
        let d = tempfile::tempdir().unwrap();
        let store = SwitchStore::new(d.path());
        let p = d.path();
        assert_eq!(store.get(p, "vid_1"), Switches::default());
        let plan = Switches {
            plan: true,
            web: false,
        };
        store.set(p, "vid_1", Some(plan)).unwrap();
        assert_eq!(store.get(p, "vid_1"), plan);
        assert_eq!(store.get(p, "vid_2"), Switches::default());
        store.set(p, "vid_1", None).unwrap();
        assert_eq!(store.get(p, "vid_1"), Switches::default());
    }
}
