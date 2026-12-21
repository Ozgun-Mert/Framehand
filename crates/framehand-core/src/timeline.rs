//! The timeline model (plan section 5), inspired by OpenTimelineIO:
//! `Timeline → tracks (a stack, bottom first) → items`.
//!
//! Items in a track are laid end to end; `Gap` items make space. A
//! `Transition` takes no track time: it borrows `in_offset` frames before the
//! cut and `out_offset` after it from its two neighbours.

use crate::prop::Prop;
use crate::time::{Frames, Range, Rational, RationalTime};
use serde::{Deserialize, Serialize};

pub const TIMELINE_SCHEMA: &str = "Framehand.Timeline.1";

fn schema_default() -> String {
    TIMELINE_SCHEMA.to_string()
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    #[serde(default = "schema_default")]
    pub schema: String,
    pub id: String,
    pub name: String,
    pub format: Format,
    /// Project memory version this video is pinned to (plan P8); used from M3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_version: Option<String>,
    /// Bottom track first; later tracks draw on top.
    pub tracks: Vec<Track>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Bumped on every change; items record the revision that last changed them.
    #[serde(default)]
    pub rev: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub fps: Rational,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
}

fn default_sample_rate() -> u32 {
    48_000
}

impl Format {
    pub const fn new(width: u32, height: u32, fps: Rational) -> Self {
        Self {
            width,
            height,
            fps,
            sample_rate: 48_000,
        }
    }

    /// 1920x1080 at 30 fps.
    pub const fn landscape_1080p30() -> Self {
        Self::new(1920, 1080, Rational::fps(30))
    }

    /// 1080x1920 at 30 fps (Shorts, Reels, TikTok).
    pub const fn vertical_1080p30() -> Self {
        Self::new(1080, 1920, Rational::fps(30))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    pub frame: Frames,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    pub name: String,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Linear gain for the track's sound (the mixer fader), 1 = unchanged.
    #[serde(default = "one_f", skip_serializing_if = "is_one")]
    pub volume: f64,
}

fn one_f() -> f64 {
    1.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}

/// Anything that can sit in a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    Clip(Clip),
    Gap(Gap),
    Transition(Transition),
    Text(TextClip),
    Shape(ShapeClip),
    Svg(SvgClip),
    Character(CharacterClip),
    Adjustment(AdjustmentClip),
}

/// Placement and look shared by visual items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Offset of the item's anchor from the frame centre, in pixels.
    #[serde(default = "zero2")]
    pub position: Prop<[f64; 2]>,
    /// Uniform scale, 1 = natural size.
    #[serde(default = "one")]
    pub scale: Prop<f64>,
    /// Degrees clockwise.
    #[serde(default = "zero")]
    pub rotation: Prop<f64>,
    /// 0..=1.
    #[serde(default = "one")]
    pub opacity: Prop<f64>,
}

fn zero() -> Prop<f64> {
    Prop::Static(0.0)
}
fn one() -> Prop<f64> {
    Prop::Static(1.0)
}
fn zero2() -> Prop<[f64; 2]> {
    Prop::Static([0.0, 0.0])
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: zero2(),
            scale: one(),
            rotation: zero(),
            opacity: one(),
        }
    }
}

/// How media is sized into the frame before the transform applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Whole picture visible, letterboxed if needed.
    #[default]
    Contain,
    /// Fill the frame, cropping overflow.
    Cover,
    /// Stretch to the frame size.
    Stretch,
    /// Native pixel size.
    None,
}

/// A piece of imported media (video, image or audio).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub media: String,
    /// Where in the source this clip starts, at the source's own rate.
    pub source_in: RationalTime,
    /// Length on the timeline, in timeline frames.
    pub duration: Frames,
    #[serde(default)]
    pub fit: Fit,
    #[serde(default)]
    pub transform: Transform,
    /// Linear gain, 1 = unchanged.
    #[serde(default = "one")]
    pub volume: Prop<f64>,
    /// Colour and effects on this clip's picture, applied in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::effect::Effect>,
    #[serde(default)]
    pub rev: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub duration: Frames,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Dissolve,
    DipToBlack,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub id: String,
    #[serde(default)]
    pub kind: TransitionKind,
    /// Frames borrowed before the cut.
    pub in_offset: Frames,
    /// Frames borrowed after the cut.
    pub out_offset: Frames,
    #[serde(default)]
    pub rev: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    /// Font family name; must be a font the project provides (embedded fonts only).
    #[serde(default = "default_font")]
    pub font: String,
    /// Pixels.
    #[serde(default = "default_size")]
    pub size: f64,
    /// 100..=900.
    #[serde(default = "default_weight")]
    pub weight: u16,
    /// `#rrggbb` or `#rrggbbaa`.
    #[serde(default = "white")]
    pub color: String,
    #[serde(default)]
    pub align: Align,
    /// Wrap width in pixels; no wrapping when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    /// Background box colour behind the text, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Padding around the text inside the background box, in pixels.
    #[serde(default = "default_padding")]
    pub padding: f64,
    /// Line height as a multiple of the font size.
    #[serde(default = "default_line_height")]
    pub line_height: f64,
}

fn default_font() -> String {
    "Inter".into()
}
fn default_size() -> f64 {
    64.0
}
fn default_weight() -> u16 {
    400
}
fn white() -> String {
    "#ffffff".into()
}
fn default_padding() -> f64 {
    16.0
}
fn default_line_height() -> f64 {
    1.2
}

impl Default for TextStyle {
    fn default() -> Self {
        serde_json::from_str("{}").expect("defaults")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextClip {
    pub id: String,
    pub text: String,
    pub duration: Frames,
    #[serde(default)]
    pub style: TextStyle,
    /// The style kit text style this was made from (for rule checks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_id: Option<String>,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub rev: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    Rect {
        width: f64,
        height: f64,
        #[serde(default)]
        radius: f64,
    },
    Ellipse {
        width: f64,
        height: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeClip {
    pub id: String,
    pub shape: Shape,
    pub duration: Frames,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    #[serde(default)]
    pub stroke_width: f64,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub rev: u64,
}

/// Vector art: inline SVG markup or an imported `.svg` media item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SvgSource {
    Inline(String),
    Media(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SvgClip {
    pub id: String,
    pub source: SvgSource,
    pub duration: Frames,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub rev: u64,
}

/// A character from project memory, drawn from its SVG rig (plan 6.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterClip {
    pub id: String,
    /// Character id in project memory.
    pub character: String,
    pub pose: String,
    /// Mouth shape when no cue applies; none draws the pose alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth: Option<String>,
    /// Mouth changes over time (lip-flap), in frames from the item's start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mouth_cues: Vec<MouthCue>,
    pub duration: Frames,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub rev: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouthCue {
    pub at: Frames,
    pub shape: String,
}

impl CharacterClip {
    /// Mouth shape at a frame relative to the item's start.
    pub fn mouth_at(&self, f: Frames) -> Option<&str> {
        self.mouth_cues
            .iter()
            .rev()
            .find(|c| c.at <= f)
            .map(|c| c.shape.as_str())
            .or(self.mouth.as_deref())
    }
}

/// Effects and colour applied to the picture of every track below it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdjustmentClip {
    pub id: String,
    pub duration: Frames,
    #[serde(default)]
    pub effects: Vec<crate::effect::Effect>,
    #[serde(default)]
    pub rev: u64,
}

impl Item {
    pub fn id(&self) -> Option<&str> {
        match self {
            Item::Clip(c) => Some(&c.id),
            Item::Gap(_) => None,
            Item::Transition(t) => Some(&t.id),
            Item::Text(t) => Some(&t.id),
            Item::Shape(s) => Some(&s.id),
            Item::Svg(s) => Some(&s.id),
            Item::Character(c) => Some(&c.id),
            Item::Adjustment(a) => Some(&a.id),
        }
    }

    /// Track time this item occupies (0 for transitions).
    pub fn duration(&self) -> Frames {
        match self {
            Item::Clip(c) => c.duration,
            Item::Gap(g) => g.duration,
            Item::Transition(_) => 0,
            Item::Text(t) => t.duration,
            Item::Shape(s) => s.duration,
            Item::Svg(s) => s.duration,
            Item::Character(c) => c.duration,
            Item::Adjustment(a) => a.duration,
        }
    }

    pub fn set_duration(&mut self, d: Frames) {
        match self {
            Item::Clip(c) => c.duration = d,
            Item::Gap(g) => g.duration = d,
            Item::Transition(_) => {}
            Item::Text(t) => t.duration = d,
            Item::Shape(s) => s.duration = d,
            Item::Svg(s) => s.duration = d,
            Item::Character(c) => c.duration = d,
            Item::Adjustment(a) => a.duration = d,
        }
    }

    pub fn rev(&self) -> u64 {
        match self {
            Item::Clip(c) => c.rev,
            Item::Gap(_) => 0,
            Item::Transition(t) => t.rev,
            Item::Text(t) => t.rev,
            Item::Shape(s) => s.rev,
            Item::Svg(s) => s.rev,
            Item::Character(c) => c.rev,
            Item::Adjustment(a) => a.rev,
        }
    }

    pub fn set_rev(&mut self, r: u64) {
        match self {
            Item::Clip(c) => c.rev = r,
            Item::Gap(_) => {}
            Item::Transition(t) => t.rev = r,
            Item::Text(t) => t.rev = r,
            Item::Shape(s) => s.rev = r,
            Item::Svg(s) => s.rev = r,
            Item::Character(c) => c.rev = r,
            Item::Adjustment(a) => a.rev = r,
        }
    }

    pub fn set_id(&mut self, id: String) {
        match self {
            Item::Clip(c) => c.id = id,
            Item::Gap(_) => {}
            Item::Transition(t) => t.id = id,
            Item::Text(t) => t.id = id,
            Item::Shape(s) => s.id = id,
            Item::Svg(s) => s.id = id,
            Item::Character(c) => c.id = id,
            Item::Adjustment(a) => a.id = id,
        }
    }

    /// Short kind name used in summaries and ID prefixes.
    pub fn kind(&self) -> &'static str {
        match self {
            Item::Clip(_) => "clip",
            Item::Gap(_) => "gap",
            Item::Transition(_) => "transition",
            Item::Text(_) => "text",
            Item::Shape(_) => "shape",
            Item::Svg(_) => "svg",
            Item::Character(_) => "character",
            Item::Adjustment(_) => "adjustment",
        }
    }

    pub fn id_prefix(&self) -> &'static str {
        match self {
            Item::Clip(_) => "clip",
            Item::Gap(_) => "gap",
            Item::Transition(_) => "tr",
            Item::Text(_) => "text",
            Item::Shape(_) => "shape",
            Item::Svg(_) => "svg",
            Item::Character(_) => "chr",
            Item::Adjustment(_) => "adj",
        }
    }

    pub fn transform(&self) -> Option<&Transform> {
        match self {
            Item::Clip(c) => Some(&c.transform),
            Item::Text(t) => Some(&t.transform),
            Item::Shape(s) => Some(&s.transform),
            Item::Svg(s) => Some(&s.transform),
            Item::Character(c) => Some(&c.transform),
            _ => None,
        }
    }

    pub fn is_gap(&self) -> bool {
        matches!(self, Item::Gap(_))
    }
}

/// An item with its absolute position on the track.
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub index: usize,
    pub range: Range,
    pub item: &'a Item,
}

/// A transition with the ids of the two items it joins.
#[derive(Debug, Clone, Copy)]
pub struct PlacedTransition<'a> {
    pub index: usize,
    /// The cut point.
    pub at: Frames,
    pub transition: &'a Transition,
    pub left: Option<&'a Item>,
    pub right: Option<&'a Item>,
}

impl Track {
    pub fn new(id: impl Into<String>, kind: TrackKind, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            name: name.into(),
            items: vec![],
            muted: false,
            hidden: false,
            locked: false,
            volume: 1.0,
        }
    }

    /// Every non-transition item with its absolute range (gaps included).
    pub fn placed(&self) -> Vec<Placed<'_>> {
        let mut at = 0;
        let mut out = Vec::with_capacity(self.items.len());
        for (index, item) in self.items.iter().enumerate() {
            if let Item::Transition(_) = item {
                continue;
            }
            let d = item.duration();
            out.push(Placed {
                index,
                range: Range::new(at, d),
                item,
            });
            at += d;
        }
        out
    }

    pub fn transitions(&self) -> Vec<PlacedTransition<'_>> {
        let mut at = 0;
        let mut out = vec![];
        for (index, item) in self.items.iter().enumerate() {
            match item {
                Item::Transition(t) => out.push(PlacedTransition {
                    index,
                    at,
                    transition: t,
                    left: self.items[..index]
                        .iter()
                        .rev()
                        .find(|i| !matches!(i, Item::Transition(_))),
                    right: self.items[index + 1..]
                        .iter()
                        .find(|i| !matches!(i, Item::Transition(_))),
                }),
                other => at += other.duration(),
            }
        }
        out
    }

    /// Total track length in frames.
    pub fn duration(&self) -> Frames {
        self.items.iter().map(Item::duration).sum()
    }

    /// The non-gap item covering `frame`, if any.
    pub fn item_at(&self, frame: Frames) -> Option<Placed<'_>> {
        self.placed()
            .into_iter()
            .find(|p| !p.item.is_gap() && p.range.contains(frame))
    }
}

impl Timeline {
    pub fn new(id: impl Into<String>, name: impl Into<String>, format: Format) -> Self {
        Self {
            schema: TIMELINE_SCHEMA.into(),
            id: id.into(),
            name: name.into(),
            format,
            memory_version: None,
            tracks: vec![],
            markers: vec![],
            rev: 0,
        }
    }

    /// Length of the longest track.
    pub fn duration(&self) -> Frames {
        self.tracks.iter().map(Track::duration).max().unwrap_or(0)
    }

    pub fn track(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: &str) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// Track index and item index of an item id.
    pub fn locate(&self, id: &str) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(ti, t)| {
            t.items
                .iter()
                .position(|i| i.id() == Some(id))
                .map(|ii| (ti, ii))
        })
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.locate(id).map(|(t, i)| &self.tracks[t].items[i])
    }

    /// Absolute range of an item (transitions report the frames they cover).
    pub fn item_range(&self, id: &str) -> Option<Range> {
        let (ti, ii) = self.locate(id)?;
        let track = &self.tracks[ti];
        if let Item::Transition(t) = &track.items[ii] {
            let pt = track.transitions().into_iter().find(|p| p.index == ii)?;
            return Some(Range::new(pt.at - t.in_offset, t.in_offset + t.out_offset));
        }
        track
            .placed()
            .into_iter()
            .find(|p| p.index == ii)
            .map(|p| p.range)
    }

    /// Every id in use: tracks, items and markers.
    pub fn all_ids(&self) -> std::collections::HashSet<String> {
        let mut s = std::collections::HashSet::new();
        s.insert(self.id.clone());
        for t in &self.tracks {
            s.insert(t.id.clone());
            for i in &t.items {
                if let Some(id) = i.id() {
                    s.insert(id.to_string());
                }
            }
        }
        for m in &self.markers {
            s.insert(m.id.clone());
        }
        s
    }

    /// Media ids referenced by clips and SVG items.
    pub fn media_refs(&self) -> std::collections::BTreeSet<String> {
        let mut s = std::collections::BTreeSet::new();
        for t in &self.tracks {
            for i in &t.items {
                match i {
                    Item::Clip(c) => {
                        s.insert(c.media.clone());
                    }
                    Item::Svg(SvgClip {
                        source: SvgSource::Media(m),
                        ..
                    }) => {
                        s.insert(m.clone());
                    }
                    _ => {}
                }
            }
        }
        s
    }
}

/// Parse `#rgb`, `#rrggbb` or `#rrggbbaa` into RGBA bytes.
pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        3 => {
            let n = |i: usize| {
                u8::from_str_radix(h.get(i..i + 1)?, 16)
                    .ok()
                    .map(|v| v * 17)
            };
            Some([n(0)?, n(1)?, n(2)?, 255])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Timeline {
        let json = r##"{
          "id": "vid_demo", "name": "Demo",
          "format": {"width": 1920, "height": 1080, "fps": "30/1"},
          "tracks": [
            {"id": "trk_v1", "kind": "video", "name": "V1", "items": [
              {"type": "clip", "id": "clip_a01", "media": "med_1", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 60},
              {"type": "transition", "id": "tr_1", "in_offset": 10, "out_offset": 10},
              {"type": "clip", "id": "clip_a02", "media": "med_1", "source_in": {"frames": 50, "rate": "25/1"}, "duration": 90}
            ]},
            {"id": "trk_t1", "kind": "video", "name": "Titles", "items": [
              {"type": "gap", "duration": 30},
              {"type": "text", "id": "text_1", "text": "Hello", "duration": 45,
               "transform": {"opacity": {"keyframes": [{"t": 0, "v": 0}, {"t": 15, "v": 1}]}}}
            ]}
          ]
        }"##;
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn layout() {
        let t = sample();
        assert_eq!(t.duration(), 150);
        assert_eq!(t.item_range("clip_a02"), Some(Range::new(60, 90)));
        assert_eq!(t.item_range("tr_1"), Some(Range::new(50, 20)));
        assert_eq!(t.item_range("text_1"), Some(Range::new(30, 45)));
        assert_eq!(t.tracks[1].item_at(10).map(|p| p.index), None);
        assert_eq!(t.tracks[1].item_at(40).unwrap().item.id(), Some("text_1"));
        let tr = &t.tracks[0].transitions()[0];
        assert_eq!(tr.left.unwrap().id(), Some("clip_a01"));
        assert_eq!(tr.right.unwrap().id(), Some("clip_a02"));
    }

    #[test]
    fn round_trip_json() {
        let t = sample();
        let s = serde_json::to_string_pretty(&t).unwrap();
        assert!(s.contains("Framehand.Timeline.1"));
        let back: Timeline = serde_json::from_str(&s).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_color("#ff7a59"), Some([255, 122, 89, 255]));
        assert_eq!(parse_color("#00000080"), Some([0, 0, 0, 128]));
        assert_eq!(parse_color("red"), None);
    }
}
