//! Edit commands (plan P9, 6.1). Every change to a timeline is a [`Command`];
//! the UI, the in-app agent and external agents all use the same ones.
//!
//! Commands are applied through [`crate::history::Editor`], which groups them
//! into transactions (one undo step each) and stamps item revisions.

use crate::ids::IdGen;
use crate::prop::Easing;
use crate::time::{Frames, Range};
use crate::timeline::{Item, Marker, Timeline, Track, TrackKind, Transition, TransitionKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum EditError {
    #[error("no item with id {0}")]
    UnknownItem(String),
    #[error("no track with id {0}")]
    UnknownTrack(String),
    #[error("track {0} is locked")]
    TrackLocked(String),
    #[error(
        "{id} was changed since you read it (expected rev {expected}, now {actual}); read it again"
    )]
    ChangedSinceRead {
        id: String,
        expected: u64,
        actual: u64,
    },
    #[error("{0}")]
    Invalid(String),
}

pub type EditResult<T> = Result<T, EditError>;

fn invalid<T>(msg: impl Into<String>) -> EditResult<T> {
    Err(EditError::Invalid(msg.into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceMode {
    /// Replace whatever is under the new item.
    #[default]
    Overwrite,
    /// Push everything at and after the position later.
    Insert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Start,
    End,
}

// `Place` carries a whole item. Commands are short-lived and few, so the
// size difference doesn't matter and boxing would only make them harder to build.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    /// Add a track (on top of the stack unless `index` says otherwise).
    AddTrack {
        /// Id for the new track; generated when absent.
        #[serde(default)]
        id: Option<String>,
        kind: TrackKind,
        #[serde(default)]
        name: Option<String>,
        /// Position in the stack (0 = bottom). Default: on top.
        #[serde(default)]
        index: Option<usize>,
    },
    RemoveTrack {
        track: String,
    },
    SetTrack {
        track: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        muted: Option<bool>,
        #[serde(default)]
        hidden: Option<bool>,
        #[serde(default)]
        locked: Option<bool>,
        /// Mixer fader, linear gain (0..=4).
        #[serde(default)]
        volume: Option<f64>,
    },
    /// Put an item on a track at `at`. Leave its `id` empty to get a new one.
    Place {
        track: String,
        at: Frames,
        item: Item,
        #[serde(default)]
        mode: PlaceMode,
    },
    /// Move an item to a new start (and optionally another track), overwriting
    /// what is there. Its old place becomes a gap.
    Move {
        id: String,
        at: Frames,
        #[serde(default)]
        track: Option<String>,
    },
    /// Change an item's start or end by `delta` frames (positive = later).
    /// With `ripple`, later items on the track shift to close or open space.
    Trim {
        id: String,
        edge: Edge,
        delta: Frames,
        #[serde(default)]
        ripple: bool,
    },
    /// Cut an item in two at absolute frame `at`.
    Split {
        id: String,
        at: Frames,
    },
    /// Remove an item, leaving a gap, or closing it with `ripple`.
    Delete {
        id: String,
        #[serde(default)]
        ripple: bool,
    },
    /// Set a property by JSON pointer, e.g. `/transform/opacity` or `/text`.
    SetProp {
        id: String,
        path: String,
        value: Value,
    },
    /// Add or replace a keyframe on a property, at frame `t` from the item start.
    SetKeyframe {
        id: String,
        path: String,
        t: Frames,
        value: Value,
        #[serde(default)]
        easing: Easing,
    },
    /// Add a transition at the cut after item `left`.
    AddTransition {
        left: String,
        #[serde(default)]
        kind: TransitionKind,
        duration: Frames,
    },
    AddMarker {
        frame: Frames,
        label: String,
    },
    Rename {
        name: String,
    },
    /// Change the frame size (e.g. 1920x1080 to 1080x1920 for a vertical
    /// short). The frame rate can't change: every position is in frames.
    SetFormat {
        width: u32,
        height: u32,
    },
    /// Pin the video to a project memory version (`"v3"`), or unpin it.
    PinMemory {
        version: Option<String>,
    },
}

/// What a command did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Effects {
    pub created: Vec<String>,
    pub removed: Vec<String>,
}

/// One non-gap, non-transition item at an absolute start.
#[derive(Debug, Clone)]
struct Slot {
    start: Frames,
    item: Item,
}

impl Slot {
    fn range(&self) -> Range {
        Range::new(self.start, self.item.duration())
    }
}

/// A track flattened to absolute positions, which makes edits simple; it is
/// turned back into items + gaps afterwards.
struct Layout {
    slots: Vec<Slot>,
    /// (left id, right id, transition)
    transitions: Vec<(String, String, Transition)>,
}

impl Layout {
    fn from_track(track: &Track) -> Self {
        let slots = track
            .placed()
            .into_iter()
            .filter(|p| !p.item.is_gap())
            .map(|p| Slot {
                start: p.range.start,
                item: p.item.clone(),
            })
            .collect();
        let transitions = track
            .transitions()
            .into_iter()
            .filter_map(|pt| {
                Some((
                    pt.left?.id()?.to_string(),
                    pt.right?.id()?.to_string(),
                    pt.transition.clone(),
                ))
            })
            .collect();
        Self { slots, transitions }
    }

    /// Rebuild track items. Transitions survive only while their two items
    /// still touch and are long enough.
    fn into_items(mut self) -> EditResult<Vec<Item>> {
        self.slots.sort_by_key(|s| s.start);
        let mut items = Vec::new();
        let mut at = 0;
        for w in self.slots.windows(2) {
            if w[0].range().end() > w[1].start {
                return invalid(format!(
                    "items {} and {} overlap",
                    w[0].item.id().unwrap_or("?"),
                    w[1].item.id().unwrap_or("?")
                ));
            }
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.start < 0 {
                return invalid(format!(
                    "{} would start before 0",
                    slot.item.id().unwrap_or("?")
                ));
            }
            if slot.start > at {
                items.push(Item::Gap(crate::timeline::Gap {
                    duration: slot.start - at,
                }));
            }
            items.push(slot.item.clone());
            at = slot.range().end();
            if let Some(next) = self.slots.get(i + 1) {
                if next.start == at {
                    let (l, r) = (slot.item.id(), next.item.id());
                    if let Some((_, _, t)) = self
                        .transitions
                        .iter()
                        .find(|(a, b, _)| Some(a.as_str()) == l && Some(b.as_str()) == r)
                    {
                        if t.in_offset <= slot.item.duration()
                            && t.out_offset <= next.item.duration()
                        {
                            items.push(Item::Transition(t.clone()));
                        }
                    }
                }
            }
        }
        Ok(items)
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.item.id() == Some(id))
    }

    /// Make `range` empty, trimming or splitting what overlaps it.
    fn clear(&mut self, range: Range, ctx: &mut Ctx) -> EditResult<()> {
        let mut out = Vec::with_capacity(self.slots.len() + 1);
        for slot in std::mem::take(&mut self.slots) {
            let r = slot.range();
            if !r.overlaps(range) {
                out.push(slot);
            } else if range.start <= r.start && r.end() <= range.end() {
                ctx.effects.removed.extend(slot.item.id().map(String::from));
            } else if r.start < range.start && r.end() > range.end() {
                let (left, right) = split_item(&slot.item, range.start - r.start, ctx)?;
                let mut right = right;
                trim_front(&mut right, range.end() - range.start, ctx.fps)?;
                out.push(Slot {
                    start: r.start,
                    item: left,
                });
                out.push(Slot {
                    start: range.end(),
                    item: right,
                });
            } else if r.start < range.start {
                let mut item = slot.item;
                item.set_duration(range.start - r.start);
                out.push(Slot {
                    start: r.start,
                    item,
                });
            } else {
                let mut item = slot.item;
                trim_front(&mut item, range.end() - r.start, ctx.fps)?;
                out.push(Slot {
                    start: range.end(),
                    item,
                });
            }
        }
        self.slots = out;
        Ok(())
    }

    /// Open `len` frames of space at `at`, splitting an item that spans it.
    fn open(&mut self, at: Frames, len: Frames, ctx: &mut Ctx) -> EditResult<()> {
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.start < at && s.range().end() > at)
        {
            let slot = self.slots.remove(i);
            let (l, r) = split_item(&slot.item, at - slot.start, ctx)?;
            self.slots.push(Slot {
                start: slot.start,
                item: l,
            });
            self.slots.push(Slot { start: at, item: r });
        }
        for s in &mut self.slots {
            if s.start >= at {
                s.start += len;
            }
        }
        Ok(())
    }

    /// Shift everything starting at or after `from` by `delta`.
    fn shift_after(&mut self, from: Frames, delta: Frames, except: Option<&str>) {
        for s in &mut self.slots {
            if s.start >= from && s.item.id() != except {
                s.start += delta;
            }
        }
    }
}

/// Shared state while applying one command.
pub(crate) struct Ctx<'a> {
    pub fps: crate::time::Rational,
    pub ids: &'a mut IdGen,
    pub taken: HashSet<String>,
    pub effects: Effects,
}

impl Ctx<'_> {
    fn new_id(&mut self, prefix: &str) -> String {
        let id = self.ids.next(prefix, &self.taken);
        self.taken.insert(id.clone());
        self.effects.created.push(id.clone());
        id
    }
}

/// Shift keyframe times inside an item's properties by `delta`.
fn shift_keyframes(item: &mut Item, delta: Frames) -> EditResult<()> {
    fn walk(v: &mut Value, delta: Frames) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Array(kfs)) = map.get_mut("keyframes") {
                    for k in kfs {
                        if let Some(t) = k.get("t").and_then(Value::as_i64) {
                            k["t"] = Value::from(t + delta);
                        }
                    }
                }
                for (_, child) in map.iter_mut() {
                    walk(child, delta);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|c| walk(c, delta)),
            _ => {}
        }
    }
    if delta == 0 {
        return Ok(());
    }
    let mut v = serde_json::to_value(&*item).map_err(|e| EditError::Invalid(e.to_string()))?;
    walk(&mut v, delta);
    *item = serde_json::from_value(v).map_err(|e| EditError::Invalid(e.to_string()))?;
    Ok(())
}

/// Remove `n` frames from the front of an item, keeping the rest in place in
/// time: media source and keyframes move with it.
fn trim_front(item: &mut Item, n: Frames, fps: crate::time::Rational) -> EditResult<()> {
    let d = item.duration();
    if n <= 0 || n >= d {
        return invalid(format!(
            "can't cut {n} frames from the front of a {d}-frame item"
        ));
    }
    item.set_duration(d - n);
    if let Item::Clip(c) = item {
        c.source_in = c.source_in.offset(n, fps);
    }
    shift_keyframes(item, -n)
}

/// Split at `offset` frames from the item start; the right part gets a new id.
fn split_item(item: &Item, offset: Frames, ctx: &mut Ctx) -> EditResult<(Item, Item)> {
    let d = item.duration();
    if offset <= 0 || offset >= d {
        return invalid(format!("split point {offset} is outside the item (0..{d})"));
    }
    let mut left = item.clone();
    left.set_duration(offset);
    let mut right = item.clone();
    trim_front(&mut right, offset, ctx.fps)?;
    right.set_id(ctx.new_id(item.id_prefix()));
    Ok((left, right))
}

fn json_pointer_set(root: &mut Value, path: &str, value: Value) -> EditResult<()> {
    let parts: Vec<String> = path
        .strip_prefix('/')
        .ok_or_else(|| EditError::Invalid(format!("path must start with '/': {path}")))?
        .split('/')
        .map(|p| p.replace("~1", "/").replace("~0", "~"))
        .collect();
    let (last, parents) = parts.split_last().expect("non-empty");
    let mut cur = root;
    for p in parents {
        cur = match cur {
            Value::Object(m) => m
                .entry(p.clone())
                .or_insert_with(|| Value::Object(Default::default())),
            Value::Array(a) => p
                .parse::<usize>()
                .ok()
                .and_then(|i| a.get_mut(i))
                .ok_or_else(|| EditError::Invalid(format!("bad index {p} in {path}")))?,
            _ => return invalid(format!("{path}: {p} is not an object")),
        };
    }
    match cur {
        Value::Object(m) => {
            m.insert(last.clone(), value);
        }
        Value::Array(a) => {
            let i: usize = last
                .parse()
                .map_err(|_| EditError::Invalid(format!("bad index in {path}")))?;
            *a.get_mut(i)
                .ok_or_else(|| EditError::Invalid(format!("index out of range in {path}")))? =
                value;
        }
        _ => return invalid(format!("{path}: parent is not an object")),
    }
    Ok(())
}

const PROTECTED: &[&str] = &["/id", "/type", "/rev", "/duration"];

fn check_track_unlocked(tl: &Timeline, ti: usize) -> EditResult<()> {
    let t = &tl.tracks[ti];
    if t.locked {
        Err(EditError::TrackLocked(t.id.clone()))
    } else {
        Ok(())
    }
}

fn track_index(tl: &Timeline, id: &str) -> EditResult<usize> {
    tl.tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| EditError::UnknownTrack(id.into()))
}

fn locate(tl: &Timeline, id: &str) -> EditResult<(usize, usize)> {
    tl.locate(id)
        .ok_or_else(|| EditError::UnknownItem(id.into()))
}

fn edit_layout<T>(
    tl: &mut Timeline,
    ti: usize,
    f: impl FnOnce(&mut Layout) -> EditResult<T>,
) -> EditResult<T> {
    check_track_unlocked(tl, ti)?;
    let mut layout = Layout::from_track(&tl.tracks[ti]);
    let out = f(&mut layout)?;
    tl.tracks[ti].items = layout.into_items()?;
    Ok(out)
}

fn check_item(item: &Item, kind: TrackKind) -> EditResult<()> {
    if item.is_gap() || matches!(item, Item::Transition(_)) {
        return invalid("place a clip, text, shape, svg or adjustment item (gaps and transitions are made by other commands)");
    }
    if item.duration() <= 0 {
        return invalid("duration must be at least 1 frame");
    }
    if kind == TrackKind::Audio && !matches!(item, Item::Clip(_)) {
        return invalid("audio tracks hold media clips only");
    }
    validate_item(item)
}

/// Structural checks on one item (keyframes ordered, colours parse).
pub fn validate_item(item: &Item) -> EditResult<()> {
    let mut problems = vec![];
    if let Some(t) = item.transform() {
        for (name, r) in [
            ("position", t.position.check()),
            ("scale", t.scale.check()),
            ("rotation", t.rotation.check()),
            ("opacity", t.opacity.check()),
        ] {
            if let Err(e) = r {
                problems.push(format!("{name}: {e}"));
            }
        }
    }
    let mut colors = vec![];
    match item {
        Item::Text(t) => {
            colors.push(&t.style.color);
            colors.extend(t.style.background.as_ref());
            if t.style.size <= 0.0 {
                problems.push("text size must be positive".into());
            }
        }
        Item::Shape(s) => {
            colors.extend(s.fill.as_ref());
            colors.extend(s.stroke.as_ref());
        }
        Item::Clip(c) => {
            if let Err(e) = c.volume.check() {
                problems.push(format!("volume: {e}"));
            }
            for (i, e) in c.effects.iter().enumerate() {
                if let Err(e) = e.check() {
                    problems.push(format!("effects/{i}: {e}"));
                }
            }
        }
        Item::Adjustment(a) => {
            for (i, e) in a.effects.iter().enumerate() {
                if let Err(e) = e.check() {
                    problems.push(format!("effects/{i}: {e}"));
                }
            }
        }
        _ => {}
    }
    for c in colors {
        if crate::timeline::parse_color(c).is_none() {
            problems.push(format!("bad colour {c:?} (use #rrggbb or #rrggbbaa)"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        invalid(problems.join("; "))
    }
}

/// Apply one command to `tl`. Revisions are stamped by the editor afterwards.
pub(crate) fn apply(tl: &mut Timeline, cmd: &Command, ctx: &mut Ctx) -> EditResult<()> {
    match cmd {
        Command::AddTrack {
            id,
            kind,
            name,
            index,
        } => {
            let id = match id {
                Some(id) if ctx.taken.contains(id) => {
                    return invalid(format!("id {id} is already used"))
                }
                Some(id) if !crate::ids::is_valid_id(id) => {
                    return invalid(format!("bad id {id:?}"))
                }
                Some(id) => {
                    ctx.taken.insert(id.clone());
                    ctx.effects.created.push(id.clone());
                    id.clone()
                }
                None => ctx.new_id("trk"),
            };
            let n = tl.tracks.iter().filter(|t| t.kind == *kind).count() + 1;
            let name = name.clone().unwrap_or_else(|| match kind {
                TrackKind::Video => format!("V{n}"),
                TrackKind::Audio => format!("A{n}"),
            });
            let at = index.unwrap_or(tl.tracks.len()).min(tl.tracks.len());
            tl.tracks.insert(at, Track::new(id, *kind, name));
        }
        Command::RemoveTrack { track } => {
            let ti = track_index(tl, track)?;
            check_track_unlocked(tl, ti)?;
            let t = tl.tracks.remove(ti);
            ctx.effects.removed.push(t.id);
        }
        Command::SetTrack {
            track,
            name,
            muted,
            hidden,
            locked,
            volume,
        } => {
            let ti = track_index(tl, track)?;
            if let Some(v) = volume {
                if !(0.0..=4.0).contains(v) {
                    return invalid("track volume must be between 0 and 4");
                }
            }
            let t = &mut tl.tracks[ti];
            if let Some(v) = volume {
                t.volume = *v;
            }
            if let Some(n) = name {
                t.name = n.clone();
            }
            if let Some(v) = muted {
                t.muted = *v;
            }
            if let Some(v) = hidden {
                t.hidden = *v;
            }
            if let Some(v) = locked {
                t.locked = *v;
            }
        }
        Command::Place {
            track,
            at,
            item,
            mode,
        } => {
            let ti = track_index(tl, track)?;
            check_item(item, tl.tracks[ti].kind)?;
            if *at < 0 {
                return invalid("position must be >= 0");
            }
            let mut item = item.clone();
            match item.id() {
                Some(id) if !id.is_empty() => {
                    if ctx.taken.contains(id) {
                        return invalid(format!("id {id} is already used"));
                    }
                    ctx.taken.insert(id.to_string());
                    ctx.effects.created.push(id.to_string());
                }
                _ => {
                    let id = ctx.new_id(item.id_prefix());
                    item.set_id(id);
                }
            }
            let d = item.duration();
            edit_layout(tl, ti, |l| {
                match mode {
                    PlaceMode::Overwrite => l.clear(Range::new(*at, d), ctx)?,
                    PlaceMode::Insert => l.open(*at, d, ctx)?,
                }
                l.slots.push(Slot { start: *at, item });
                Ok(())
            })?;
        }
        Command::Move { id, at, track } => {
            let (ti, _) = locate(tl, id)?;
            let to = match track {
                Some(t) => track_index(tl, t)?,
                None => ti,
            };
            if *at < 0 {
                return invalid("position must be >= 0");
            }
            let item = edit_layout(tl, ti, |l| {
                let i = l
                    .position(id)
                    .ok_or_else(|| EditError::Invalid(format!("{id} can't be moved")))?;
                Ok(l.slots.remove(i).item)
            })?;
            check_item(&item, tl.tracks[to].kind)?;
            let d = item.duration();
            edit_layout(tl, to, |l| {
                l.clear(Range::new(*at, d), ctx)?;
                l.slots.push(Slot { start: *at, item });
                Ok(())
            })?;
        }
        Command::Trim {
            id,
            edge,
            delta,
            ripple,
        } => {
            let (ti, _) = locate(tl, id)?;
            edit_layout(tl, ti, |l| {
                let i = l
                    .position(id)
                    .ok_or_else(|| EditError::Invalid(format!("{id} can't be trimmed")))?;
                let r = l.slots[i].range();
                match (edge, *ripple) {
                    (Edge::End, _) => {
                        let nd = r.duration + delta;
                        if nd <= 0 {
                            return invalid(format!("{id} would be {nd} frames long"));
                        }
                        if *ripple {
                            l.shift_after(r.end(), *delta, Some(id));
                        } else if *delta > 0 {
                            if let Some(o) = l.slots.iter().find(|s| {
                                s.item.id() != Some(id)
                                    && s.range().overlaps(Range::new(r.end(), *delta))
                            }) {
                                return invalid(format!(
                                    "{id} would overlap {}; trim with ripple or make room first",
                                    o.item.id().unwrap_or("?")
                                ));
                            }
                        }
                        l.slots[i].item.set_duration(nd);
                    }
                    (Edge::Start, false) => {
                        if *delta > 0 {
                            trim_front(&mut l.slots[i].item, *delta, ctx.fps)?;
                        } else {
                            extend_front(&mut l.slots[i].item, -*delta, ctx)?;
                            if let Some(o) = l.slots.iter().find(|s| {
                                s.item.id() != Some(id)
                                    && s.range().overlaps(Range::new(r.start + delta, -delta))
                            }) {
                                return invalid(format!(
                                    "{id} would overlap {}; make room first",
                                    o.item.id().unwrap_or("?")
                                ));
                            }
                        }
                        l.slots[i].start += delta;
                    }
                    (Edge::Start, true) => {
                        // Ripple: the item keeps its start; later items follow.
                        if *delta > 0 {
                            trim_front(&mut l.slots[i].item, *delta, ctx.fps)?;
                        } else {
                            extend_front(&mut l.slots[i].item, -*delta, ctx)?;
                        }
                        l.shift_after(r.end(), -delta, Some(id));
                    }
                }
                Ok(())
            })?;
        }
        Command::Split { id, at } => {
            let (ti, _) = locate(tl, id)?;
            edit_layout(tl, ti, |l| {
                let i = l
                    .position(id)
                    .ok_or_else(|| EditError::Invalid(format!("{id} can't be split")))?;
                let slot = l.slots.remove(i);
                let (a, b) = split_item(&slot.item, at - slot.start, ctx)?;
                l.slots.push(Slot {
                    start: slot.start,
                    item: a,
                });
                l.slots.push(Slot {
                    start: *at,
                    item: b,
                });
                Ok(())
            })?;
        }
        Command::Delete { id, ripple } => {
            let (ti, ii) = locate(tl, id)?;
            if let Item::Transition(_) = tl.tracks[ti].items[ii] {
                check_track_unlocked(tl, ti)?;
                tl.tracks[ti].items.remove(ii);
            } else {
                edit_layout(tl, ti, |l| {
                    let i = l.position(id).expect("located");
                    let slot = l.slots.remove(i);
                    if *ripple {
                        l.shift_after(slot.range().end(), -slot.item.duration(), None);
                    }
                    Ok(())
                })?;
            }
            ctx.effects.removed.push(id.clone());
        }
        Command::SetProp { id, path, value } => {
            if PROTECTED.iter().any(|p| path == p) {
                return invalid(format!(
                    "{path} can't be set directly (use trim, split or move)"
                ));
            }
            let (ti, ii) = locate(tl, id)?;
            check_track_unlocked(tl, ti)?;
            let item = &mut tl.tracks[ti].items[ii];
            let mut v =
                serde_json::to_value(&*item).map_err(|e| EditError::Invalid(e.to_string()))?;
            json_pointer_set(&mut v, path, value.clone())?;
            let new: Item = serde_json::from_value(v)
                .map_err(|e| EditError::Invalid(format!("{path}: {e}")))?;
            validate_item(&new)?;
            *item = new;
        }
        Command::SetKeyframe {
            id,
            path,
            t,
            value,
            easing,
        } => {
            let (ti, ii) = locate(tl, id)?;
            check_track_unlocked(tl, ti)?;
            let item = &mut tl.tracks[ti].items[ii];
            let mut v =
                serde_json::to_value(&*item).map_err(|e| EditError::Invalid(e.to_string()))?;
            let current = v.pointer(path).cloned().unwrap_or(Value::Null);
            let mut prop: crate::prop::Prop<Value> = if current.is_null() {
                crate::prop::Prop::Static(value.clone())
            } else {
                serde_json::from_value(current).map_err(|e| EditError::Invalid(e.to_string()))?
            };
            prop.set_keyframe(*t, value.clone(), *easing);
            json_pointer_set(&mut v, path, serde_json::to_value(prop).expect("prop"))?;
            let new: Item = serde_json::from_value(v)
                .map_err(|e| EditError::Invalid(format!("{path}: {e}")))?;
            validate_item(&new)?;
            *item = new;
        }
        Command::AddTransition {
            left,
            kind,
            duration,
        } => {
            if *duration < 2 {
                return invalid("transition needs at least 2 frames");
            }
            let (ti, _) = locate(tl, left)?;
            check_track_unlocked(tl, ti)?;
            let track = &tl.tracks[ti];
            let placed = track.placed();
            let li = placed
                .iter()
                .position(|p| p.item.id() == Some(left))
                .ok_or_else(|| EditError::Invalid(format!("{left} can't take a transition")))?;
            let right = placed
                .get(li + 1)
                .filter(|p| !p.item.is_gap())
                .ok_or_else(|| {
                    EditError::Invalid(format!("nothing directly after {left} to transition into"))
                })?;
            let (in_offset, out_offset) = (duration / 2, duration - duration / 2);
            if in_offset > placed[li].item.duration() || out_offset > right.item.duration() {
                return invalid("transition is longer than the clips it joins");
            }
            if track
                .transitions()
                .iter()
                .any(|t| t.left.and_then(Item::id) == Some(left))
            {
                return invalid(format!("{left} already has a transition after it"));
            }
            let insert_at = right.index;
            let id = ctx.new_id("tr");
            tl.tracks[ti].items.insert(
                insert_at,
                Item::Transition(Transition {
                    id,
                    kind: *kind,
                    in_offset,
                    out_offset,
                    rev: 0,
                }),
            );
        }
        Command::AddMarker { frame, label } => {
            let id = ctx.new_id("mk");
            tl.markers.push(Marker {
                id,
                frame: *frame,
                label: label.clone(),
            });
            tl.markers.sort_by_key(|m| m.frame);
        }
        Command::Rename { name } => tl.name = name.clone(),
        Command::SetFormat { width, height } => {
            if *width < 16 || *height < 16 || *width > 8192 || *height > 8192 {
                return invalid("frame size must be between 16 and 8192 pixels");
            }
            if width % 2 == 1 || height % 2 == 1 {
                return invalid("width and height must be even (H.264 needs it)");
            }
            tl.format.width = *width;
            tl.format.height = *height;
        }
        Command::PinMemory { version } => {
            if let Some(v) = version {
                if crate::memory::parse_version(v).is_none() {
                    return invalid(format!("bad memory version {v} (use v1, v2...)"));
                }
            }
            tl.memory_version = version.clone();
        }
    }
    Ok(())
}

/// Grow an item at its start by `n` frames (media clips need source room).
fn extend_front(item: &mut Item, n: Frames, ctx: &mut Ctx) -> EditResult<()> {
    if let Item::Clip(c) = item {
        let moved = c.source_in.offset(-n, ctx.fps);
        if moved.frames < 0 {
            return invalid(format!("{} has no source media before its in point", c.id));
        }
        c.source_in = moved;
    }
    item.set_duration(item.duration() + n);
    shift_keyframes(item, n)
}
