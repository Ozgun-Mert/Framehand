//! What the app itself remembers (plan M9 section 4): which folders are in the
//! sidebar, pins, what's open, finished videos you haven't looked at, and the
//! last model used. It lives in the app's own settings folder, not in projects.

use framehand_agents::Cli;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One video, across projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoRef {
    pub project: PathBuf,
    pub video: String,
}

/// A pick in the model menu. None means the CLI's own default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub cli: Cli,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    /// Folders the user added, newest first. Projects in the projects folder
    /// show by themselves.
    pub folders: Vec<PathBuf>,
    /// Projects removed from the sidebar. Their files stay.
    pub hidden: Vec<PathBuf>,
    pub pinned_projects: Vec<PathBuf>,
    pub pinned_videos: Vec<VideoRef>,
    /// Projects folded shut in the sidebar.
    pub closed: Vec<PathBuf>,
    /// Videos whose agent finished and that weren't opened since.
    pub unseen: Vec<VideoRef>,
    /// The model picked for a video, by [`key`].
    pub choices: BTreeMap<String, Choice>,
    /// The last model used, for new videos.
    pub last: Option<Choice>,
}

pub fn key(project: &Path, video: &str) -> String {
    format!("{}|{video}", project.display())
}

/// Add or take out one entry; a new one goes first.
pub fn set<T: PartialEq>(list: &mut Vec<T>, item: T, on: bool) {
    list.retain(|x| *x != item);
    if on {
        list.insert(0, item);
    }
}

impl Remembered {
    pub fn load(file: &Path) -> Self {
        std::fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Forget everything about a video that's gone.
    pub fn forget_video(&mut self, project: &Path, video: &str) {
        let gone = |v: &VideoRef| v.project == project && v.video == video;
        self.pinned_videos.retain(|v| !gone(v));
        self.unseen.retain(|v| !gone(v));
        self.choices.remove(&key(project, video));
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarVideo {
    pub id: String,
    pub name: String,
    /// Seconds since 1970 of the last edit or message; newest go first.
    pub touched: u64,
    pub pinned: bool,
    pub unseen: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarProject {
    pub path: PathBuf,
    pub name: String,
    pub pinned: bool,
    pub open: bool,
    /// The folder is gone (deleted, renamed or on a drive that isn't there).
    pub missing: bool,
    /// The format of the project's newest video, to start the next one with.
    pub aspect: String,
    pub fps: u32,
    pub videos: Vec<SidebarVideo>,
}
