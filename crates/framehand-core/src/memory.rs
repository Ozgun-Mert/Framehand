//! Project memory (plan P7, P8, 5, 6.4): structured data with ids, versioned.
//!
//! On disk under `memory/`, as the plan lays out:
//!
//! ```text
//! characters/<id>.json  style-kit.json  editing-style.json
//! story.md  facts.json  recipes/<id>.json
//! version.json          the current version number
//! history/v<N>.json     a full snapshot per version (old videos render the same)
//! proposals/<id>.json   changes agents proposed, waiting for the user
//! ```
//!
//! Every accepted change makes a new version. A video pins the version it was
//! made with (`Timeline::memory_version`), and tools read memory at that pin.

use crate::project::{read_json, write_json_atomic, StoreError, StoreResult};
use crate::timeline::TextStyle;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A character card (plan 6.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub personality: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
    #[serde(default)]
    pub look: Look,
    /// Code-drawn character: layered SVG parts, poses and mouth shapes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<Rig>,
    /// Media ids of reference sheets (for deep checks and image models).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// TTS engine id (for example `kokoro` or `openai`).
    pub engine: String,
    /// The engine's voice name.
    pub voice: String,
    #[serde(default = "one")]
    pub speed: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// `#rrggbb` colours that belong to the character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outfit: String,
}

/// An SVG rig: every layer is a whole SVG document of the rig's size, drawn
/// in order. A pose lists the layers to show; a mouth shape names one layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rig {
    pub width: f64,
    pub height: f64,
    pub layers: Vec<RigLayer>,
    /// Pose name to the layers shown, bottom first.
    pub poses: BTreeMap<String, Vec<String>>,
    /// Mouth shape (`closed`, `open`, ...) to the layer drawn on top of the pose.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mouths: BTreeMap<String, String>,
    #[serde(default = "default_pose")]
    pub default_pose: String,
}

fn default_pose() -> String {
    "idle".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigLayer {
    pub name: String,
    pub svg: String,
}

impl Rig {
    /// Layers to draw for a pose and mouth shape, bottom first.
    pub fn layers_for(&self, pose: &str, mouth: Option<&str>) -> Result<Vec<&RigLayer>, String> {
        let names = self
            .poses
            .get(pose)
            .ok_or_else(|| format!("no pose {pose}; poses: {}", self.pose_names()))?;
        let mut out = vec![];
        for n in names {
            out.push(self.layer(n)?);
        }
        if let Some(m) = mouth {
            let layer = self.mouths.get(m).ok_or_else(|| {
                format!(
                    "no mouth shape {m}; shapes: {}",
                    self.mouths.keys().cloned().collect::<Vec<_>>().join(", ")
                )
            })?;
            out.push(self.layer(layer)?);
        }
        Ok(out)
    }

    fn layer(&self, name: &str) -> Result<&RigLayer, String> {
        self.layers
            .iter()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("rig has no layer {name}"))
    }

    pub fn pose_names(&self) -> String {
        self.poses.keys().cloned().collect::<Vec<_>>().join(", ")
    }

    /// Check that every pose and mouth names a layer that exists.
    pub fn check(&self) -> Result<(), String> {
        if self.layers.is_empty() {
            return Err("rig has no layers".into());
        }
        if !self.poses.contains_key(&self.default_pose) {
            return Err(format!("default pose {} is not a pose", self.default_pose));
        }
        for (p, names) in &self.poses {
            for n in names {
                self.layer(n).map_err(|e| format!("pose {p}: {e}"))?;
            }
        }
        for (m, n) in &self.mouths {
            self.layer(n).map_err(|e| format!("mouth {m}: {e}"))?;
        }
        Ok(())
    }
}

/// The brand / style kit: the only fonts, colours and text styles agents use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleKit {
    /// Font families allowed (embedded or project fonts).
    #[serde(default)]
    pub fonts: Vec<String>,
    /// Named colours, `#rrggbb[aa]`.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// Named text styles, used by id: `brand.caption.default`.
    #[serde(default)]
    pub text_styles: BTreeMap<String, TextStyle>,
    /// Style ids used when a tool is given none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_style: Option<String>,
    /// Logo media id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// Fraction of the frame kept clear at each edge for text (caption safe area).
    #[serde(default = "default_safe")]
    pub safe_margin: f64,
}

fn default_safe() -> f64 {
    0.05
}

impl StyleKit {
    /// Is this colour one of the kit's colours (alpha ignored)?
    pub fn has_color(&self, c: &str) -> bool {
        let base = |s: &str| {
            s.trim()
                .to_ascii_lowercase()
                .chars()
                .take(7)
                .collect::<String>()
        };
        let c = base(c);
        self.colors.values().any(|k| base(k) == c)
            || self.text_styles.values().any(|s| {
                base(&s.color) == c || s.background.as_deref().map(base) == Some(c.clone())
            })
    }

    pub fn has_font(&self, f: &str) -> bool {
        self.fonts.iter().any(|k| k.eq_ignore_ascii_case(f))
            || self
                .text_styles
                .values()
                .any(|s| s.font.eq_ignore_ascii_case(f))
    }

    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty() && self.colors.is_empty() && self.text_styles.is_empty()
    }
}

/// A reusable step list for a kind of video (plan 6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    /// `short-form`, `explainer`, `story-episode`, `footage-edit` or your own.
    #[serde(default)]
    pub video_type: String,
    /// `landscape`, `vertical` or `square`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    pub steps: Vec<String>,
    /// Anything else the recipe sets (target length, music mood...).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub settings: Value,
}

/// All of a project's memory at one version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub version: u64,
    #[serde(default)]
    pub characters: BTreeMap<String, Character>,
    #[serde(default)]
    pub style_kit: StyleKit,
    /// Pacing, cut rhythm, transition set, music mood, hook structure.
    #[serde(default)]
    pub editing_style: Value,
    /// Plot so far (prose).
    #[serde(default)]
    pub story: String,
    /// Locations, props, running jokes, episode list...
    #[serde(default)]
    pub facts: Value,
    #[serde(default)]
    pub recipes: BTreeMap<String, Recipe>,
}

/// The kinds of memory an agent can read or propose to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Character,
    StyleKit,
    EditingStyle,
    Story,
    Facts,
    Recipe,
}

impl MemoryKind {
    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(Value::String(s.replace('-', "_"))).ok()
    }

    /// Kinds that hold many entries by id.
    pub fn keyed(self) -> bool {
        matches!(self, MemoryKind::Character | MemoryKind::Recipe)
    }
}

/// One change to memory. `value: null` removes a character or recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryChange {
    pub kind: MemoryKind,
    /// Character or recipe id; empty for the other kinds.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Accepted { version: u64 },
    Rejected,
}

/// A change an agent asked for (plan 6.1 `memory.propose_update`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub change: MemoryChange,
    /// Why, in the agent's words, shown to the user.
    #[serde(default)]
    pub reason: String,
    /// Who proposed it (agent session).
    pub by: String,
    pub created_at: u64,
    pub status: ProposalStatus,
}

impl Memory {
    /// Apply a change in memory (not on disk). Validates what it can.
    pub fn apply(&mut self, c: &MemoryChange) -> Result<(), String> {
        let bad = |e: serde_json::Error| format!("{:?}: {e}", c.kind);
        match c.kind {
            MemoryKind::Character => {
                if c.id.is_empty() {
                    return Err("a character change needs an id".into());
                }
                if c.value.is_null() {
                    self.characters
                        .remove(&c.id)
                        .ok_or_else(|| format!("no character {}", c.id))?;
                    return Ok(());
                }
                let mut v = c.value.clone();
                v["id"] = Value::String(c.id.clone());
                let ch: Character = serde_json::from_value(v).map_err(bad)?;
                if let Some(r) = &ch.rig {
                    r.check().map_err(|e| format!("character {}: {e}", c.id))?;
                }
                self.characters.insert(c.id.clone(), ch);
            }
            MemoryKind::Recipe => {
                if c.id.is_empty() {
                    return Err("a recipe change needs an id".into());
                }
                if c.value.is_null() {
                    self.recipes
                        .remove(&c.id)
                        .ok_or_else(|| format!("no recipe {}", c.id))?;
                    return Ok(());
                }
                let mut v = c.value.clone();
                v["id"] = Value::String(c.id.clone());
                let r: Recipe = serde_json::from_value(v).map_err(bad)?;
                self.recipes.insert(c.id.clone(), r);
            }
            MemoryKind::StyleKit => {
                let kit: StyleKit = serde_json::from_value(c.value.clone()).map_err(bad)?;
                for (k, s) in &kit.text_styles {
                    if crate::timeline::parse_color(&s.color).is_none() {
                        return Err(format!("text style {k}: bad colour {}", s.color));
                    }
                }
                for (k, col) in &kit.colors {
                    if crate::timeline::parse_color(col).is_none() {
                        return Err(format!("colour {k}: bad value {col}"));
                    }
                }
                self.style_kit = kit;
            }
            MemoryKind::EditingStyle => self.editing_style = c.value.clone(),
            MemoryKind::Facts => self.facts = c.value.clone(),
            MemoryKind::Story => {
                self.story = c.value.as_str().ok_or("the story is text")?.to_string();
            }
        }
        Ok(())
    }

    /// The JSON for one kind (and id), for `memory_get`.
    pub fn get(&self, kind: MemoryKind, id: &str) -> Result<Value, String> {
        let to = |v: &dyn erased::Ser| v.json();
        Ok(match kind {
            MemoryKind::Character if id.is_empty() => to(&self.characters),
            MemoryKind::Character => to(self
                .characters
                .get(id)
                .ok_or_else(|| format!("no character {id}"))?),
            MemoryKind::Recipe if id.is_empty() => to(&self.recipes),
            MemoryKind::Recipe => to(self
                .recipes
                .get(id)
                .ok_or_else(|| format!("no recipe {id}"))?),
            MemoryKind::StyleKit => to(&self.style_kit),
            MemoryKind::EditingStyle => self.editing_style.clone(),
            MemoryKind::Story => Value::String(self.story.clone()),
            MemoryKind::Facts => self.facts.clone(),
        })
    }

    /// A few lines for the agent: what memory holds, with ids.
    pub fn summary(&self) -> String {
        let mut t = format!("memory v{}", self.version);
        if self.characters.is_empty() {
            t.push_str("\ncharacters: none");
        }
        for c in self.characters.values() {
            let rig = c
                .rig
                .as_ref()
                .map(|r| format!(" rig poses: {}", r.pose_names()))
                .unwrap_or_default();
            let voice = c
                .voice
                .as_ref()
                .map(|v| format!(" voice {}:{}", v.engine, v.voice))
                .unwrap_or_default();
            t.push_str(&format!("\ncharacter {} \"{}\"{rig}{voice}", c.id, c.name));
        }
        let k = &self.style_kit;
        if k.is_empty() {
            t.push_str("\nstyle kit: empty");
        } else {
            t.push_str(&format!(
                "\nstyle kit: fonts {}; colours {}; text styles {}",
                k.fonts.join(", "),
                k.colors.keys().cloned().collect::<Vec<_>>().join(", "),
                k.text_styles.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
            if let Some(c) = &k.caption_style {
                t.push_str(&format!("; captions use {c}"));
            }
            if let Some(c) = &k.title_style {
                t.push_str(&format!("; titles use {c}"));
            }
        }
        for r in self.recipes.values() {
            t.push_str(&format!(
                "\nrecipe {} \"{}\" ({}, {} steps)",
                r.id,
                r.name,
                r.video_type,
                r.steps.len()
            ));
        }
        if !self.editing_style.is_null() {
            t.push_str("\nediting style: set (memory_get editing_style)");
        }
        if !self.story.trim().is_empty() {
            t.push_str(&format!(
                "\nstory: {} words (memory_get story)",
                self.story.split_whitespace().count()
            ));
        }
        if !self.facts.is_null() {
            t.push_str("\nfacts: set (memory_get facts)");
        }
        t
    }
}

/// Tiny helper so `get` can serialise different types the same way.
mod erased {
    pub trait Ser {
        fn json(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Ser for T {
        fn json(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or_default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct VersionFile {
    version: u64,
}

/// The `memory/` folder of a project.
pub struct MemoryStore {
    dir: PathBuf,
}

impl MemoryStore {
    pub fn new(project_root: &Path) -> Self {
        Self {
            dir: project_root.join("memory"),
        }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    pub fn version(&self) -> StoreResult<u64> {
        let f = self.p("version.json");
        if !f.is_file() {
            return Ok(0);
        }
        Ok(read_json::<VersionFile>(&f)?.version)
    }

    /// The current memory, read from the editable files.
    pub fn current(&self) -> StoreResult<Memory> {
        let mut m = Memory {
            version: self.version()?,
            ..Default::default()
        };
        for (sub, keyed) in [("characters", true), ("recipes", false)] {
            let d = self.p(sub);
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut files: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .collect();
            files.sort();
            for f in files {
                if keyed {
                    let c: Character = read_json(&f)?;
                    m.characters.insert(c.id.clone(), c);
                } else {
                    let r: Recipe = read_json(&f)?;
                    m.recipes.insert(r.id.clone(), r);
                }
            }
        }
        let opt = |name: &str| -> StoreResult<Option<Value>> {
            let f = self.p(name);
            if f.is_file() {
                Ok(Some(read_json(&f)?))
            } else {
                Ok(None)
            }
        };
        if let Some(v) = opt("style-kit.json")? {
            m.style_kit = serde_json::from_value(v).map_err(|source| StoreError::Json {
                path: self.p("style-kit.json"),
                source,
            })?;
        }
        m.editing_style = opt("editing-style.json")?.unwrap_or(Value::Null);
        m.facts = opt("facts.json")?.unwrap_or(Value::Null);
        let story = self.p("story.md");
        if story.is_file() {
            m.story = std::fs::read_to_string(&story).map_err(|source| StoreError::Io {
                path: story.clone(),
                source,
            })?;
        }
        Ok(m)
    }

    /// Memory as it was at `version` (0 = before any memory existed).
    pub fn at(&self, version: u64) -> StoreResult<Memory> {
        if version == 0 {
            return Ok(Memory::default());
        }
        let f = self.p(&format!("history/v{version}.json"));
        if !f.is_file() {
            return Err(StoreError::NotFound(format!("memory version v{version}")));
        }
        read_json(&f)
    }

    /// Save `m` as the next version: the editable files plus a snapshot.
    pub fn commit(&self, mut m: Memory) -> StoreResult<u64> {
        let version = self.version()? + 1;
        m.version = version;
        let write_set = |sub: &str, items: Vec<(String, Value)>| -> StoreResult<()> {
            let d = self.p(sub);
            std::fs::create_dir_all(&d).map_err(|source| StoreError::Io {
                path: d.clone(),
                source,
            })?;
            let keep: Vec<String> = items.iter().map(|(id, _)| format!("{id}.json")).collect();
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.ends_with(".json") && !keep.contains(&name) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            for (id, v) in items {
                write_json_atomic(&d.join(format!("{id}.json")), &v)?;
            }
            Ok(())
        };
        let ser = |v: &dyn erased::Ser| v.json();
        write_set(
            "characters",
            m.characters
                .iter()
                .map(|(k, v)| (k.clone(), ser(v)))
                .collect(),
        )?;
        write_set(
            "recipes",
            m.recipes.iter().map(|(k, v)| (k.clone(), ser(v))).collect(),
        )?;
        write_json_atomic(&self.p("style-kit.json"), &m.style_kit)?;
        write_json_atomic(&self.p("editing-style.json"), &m.editing_style)?;
        write_json_atomic(&self.p("facts.json"), &m.facts)?;
        let story = self.p("story.md");
        std::fs::write(&story, &m.story).map_err(|source| StoreError::Io {
            path: story.clone(),
            source,
        })?;
        write_json_atomic(&self.p(&format!("history/v{version}.json")), &m)?;
        write_json_atomic(&self.p("version.json"), &VersionFile { version })?;
        Ok(version)
    }

    /// Apply changes and commit them as one new version.
    pub fn change(&self, changes: &[MemoryChange]) -> StoreResult<u64> {
        let mut m = self.current()?;
        for c in changes {
            m.apply(c).map_err(StoreError::Invalid)?;
        }
        self.commit(m)
    }

    pub fn proposals(&self) -> StoreResult<Vec<Proposal>> {
        let d = self.p("proposals");
        let Ok(rd) = std::fs::read_dir(&d) else {
            return Ok(vec![]);
        };
        let mut out: Vec<Proposal> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .map(|p| read_json(&p))
            .collect::<StoreResult<_>>()?;
        out.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        Ok(out)
    }

    /// Record a proposal. The change is checked against current memory first,
    /// so the user is never asked to accept something that can't apply.
    pub fn propose(&self, change: MemoryChange, reason: &str, by: &str) -> StoreResult<Proposal> {
        self.current()?
            .apply(&change)
            .map_err(StoreError::Invalid)?;
        let taken: std::collections::HashSet<String> =
            self.proposals()?.into_iter().map(|p| p.id).collect();
        let id = crate::ids::IdGen::default().next("prop", &taken);
        let p = Proposal {
            id,
            change,
            reason: reason.into(),
            by: by.into(),
            created_at: crate::project::now_secs(),
            status: ProposalStatus::Pending,
        };
        self.save_proposal(&p)?;
        Ok(p)
    }

    fn save_proposal(&self, p: &Proposal) -> StoreResult<()> {
        write_json_atomic(&self.p(&format!("proposals/{}.json", p.id)), p)
    }

    pub fn proposal(&self, id: &str) -> StoreResult<Proposal> {
        let f = self.p(&format!("proposals/{id}.json"));
        if !f.is_file() {
            return Err(StoreError::NotFound(format!("proposal {id}")));
        }
        read_json(&f)
    }

    /// Accept a pending proposal: a new memory version. Returns the version.
    pub fn accept(&self, id: &str) -> StoreResult<u64> {
        let mut p = self.proposal(id)?;
        if p.status != ProposalStatus::Pending {
            return Err(StoreError::Invalid(format!("proposal {id} is not pending")));
        }
        let v = self.change(std::slice::from_ref(&p.change))?;
        p.status = ProposalStatus::Accepted { version: v };
        self.save_proposal(&p)?;
        Ok(v)
    }

    pub fn reject(&self, id: &str) -> StoreResult<()> {
        let mut p = self.proposal(id)?;
        if p.status != ProposalStatus::Pending {
            return Err(StoreError::Invalid(format!("proposal {id} is not pending")));
        }
        p.status = ProposalStatus::Rejected;
        self.save_proposal(&p)
    }
}

/// Parse a pin like `"v3"` (or `"3"`).
pub fn parse_version(s: &str) -> Option<u64> {
    s.trim().trim_start_matches('v').parse().ok()
}
