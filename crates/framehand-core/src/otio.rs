//! OpenTimelineIO export (plan 10.2, M6), so a video can be finished in
//! DaVinci Resolve, Premiere or anything else that reads `.otio`.
//!
//! Media clips become OTIO clips with external references to their files.
//! Framehand's own items (titles, shapes, SVG, characters, adjustment items)
//! have no OTIO equivalent; they become clips with a generator reference that
//! carries the item, so nothing is lost on a round trip through Framehand and
//! other editors see a placeholder of the right length.

use crate::media::MediaRecord;
use crate::time::{convert_frames, Rational};
use crate::timeline::{Item, Timeline, TrackKind, TransitionKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn rt(value: f64, rate: f64) -> Value {
    json!({"OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": value})
}

fn range(start: f64, dur: f64, rate: f64) -> Value {
    json!({"OTIO_SCHEMA": "TimeRange.1", "start_time": rt(start, rate), "duration": rt(dur, rate)})
}

fn rate_f(r: Rational) -> f64 {
    r.num as f64 / r.den as f64
}

/// `file:` URL for an absolute path (forward slashes, spaces and other
/// unsafe bytes percent-encoded).
pub fn file_url(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/'); // C:/... on Windows
    }
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The timeline as an OTIO document. `media` gives each media id's record
/// and absolute path.
pub fn to_otio(tl: &Timeline, media: &dyn Fn(&str) -> Option<(MediaRecord, PathBuf)>) -> Value {
    let fps = tl.format.fps;
    let r = rate_f(fps);
    let mut tracks = vec![];
    for track in &tl.tracks {
        let mut children = vec![];
        for item in &track.items {
            let child = match item {
                Item::Gap(g) => json!({
                    "OTIO_SCHEMA": "Gap.1", "name": "", "metadata": {}, "effects": [], "markers": [],
                    "source_range": range(0.0, g.duration as f64, r),
                }),
                Item::Transition(t) => json!({
                    "OTIO_SCHEMA": "Transition.1",
                    "name": t.id,
                    "transition_type": match t.kind {
                        TransitionKind::Dissolve => "SMPTE_Dissolve",
                        TransitionKind::DipToBlack => "Custom_Transition",
                    },
                    "in_offset": rt(t.in_offset as f64, r),
                    "out_offset": rt(t.out_offset as f64, r),
                    "metadata": {"framehand": item},
                }),
                Item::Clip(c) => {
                    let found = media(&c.media);
                    let src_rate = c.source_in.rate;
                    let sr = rate_f(src_rate);
                    let dur_src = convert_frames(c.duration, fps, src_rate).max(1);
                    let reference = match &found {
                        Some((rec, path)) => json!({
                            "OTIO_SCHEMA": "ExternalReference.1",
                            "name": rec.name,
                            "target_url": file_url(path),
                            "available_range": rec.info.duration_secs.map(|d| range(0.0, (d * sr).round(), sr)),
                            "metadata": {"framehand": {"media": rec.id, "license": rec.license}},
                        }),
                        None => {
                            json!({"OTIO_SCHEMA": "MissingReference.1", "name": c.media, "metadata": {}})
                        }
                    };
                    json!({
                        "OTIO_SCHEMA": "Clip.2",
                        "name": c.name.clone().or_else(|| found.as_ref().map(|f| f.0.name.clone())).unwrap_or_else(|| c.id.clone()),
                        "source_range": range(c.source_in.frames as f64, dur_src as f64, sr),
                        "media_references": {"DEFAULT_MEDIA": reference},
                        "active_media_reference_key": "DEFAULT_MEDIA",
                        "effects": [], "markers": [],
                        "metadata": {"framehand": item},
                    })
                }
                other => json!({
                    "OTIO_SCHEMA": "Clip.2",
                    "name": format!("{} {}", other.kind(), other.id().unwrap_or("")),
                    "source_range": range(0.0, other.duration() as f64, r),
                    "media_references": {"DEFAULT_MEDIA": {
                        "OTIO_SCHEMA": "GeneratorReference.1",
                        "name": other.kind(),
                        "generator_kind": format!("framehand_{}", other.kind()),
                        "parameters": {},
                        "available_range": range(0.0, other.duration() as f64, r),
                        "metadata": {},
                    }},
                    "active_media_reference_key": "DEFAULT_MEDIA",
                    "effects": [], "markers": [],
                    "metadata": {"framehand": other},
                }),
            };
            children.push(child);
        }
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": track.name,
            "kind": if track.kind == TrackKind::Video { "Video" } else { "Audio" },
            "children": children,
            "source_range": null,
            "effects": [], "markers": [],
            "enabled": !(track.muted || track.hidden),
            "metadata": {"framehand": {"id": track.id, "volume": track.volume, "locked": track.locked}},
        }));
    }
    let markers: Vec<Value> = tl
        .markers
        .iter()
        .map(|m| json!({
            "OTIO_SCHEMA": "Marker.2", "name": m.label, "color": "GREEN", "comment": "",
            "marked_range": range(m.frame as f64, 0.0, r), "metadata": {"framehand": {"id": m.id}},
        }))
        .collect();
    json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": tl.name,
        "global_start_time": rt(0.0, r),
        "metadata": {"framehand": {
            "video": tl.id, "rev": tl.rev, "memory_version": tl.memory_version,
            "format": tl.format,
        }},
        "tracks": {
            "OTIO_SCHEMA": "Stack.1", "name": "tracks", "children": tracks,
            "source_range": null, "effects": [], "markers": markers, "metadata": {},
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{MediaInfo, MediaKind};

    #[test]
    fn exports_tracks_clips_gaps_transitions_and_generators() {
        let tl: Timeline = serde_json::from_value(json!({
            "id": "vid_1", "name": "Short", "rev": 7, "format": {"width": 1920, "height": 1080, "fps": "25/1"},
            "tracks": [
                {"id": "v1", "kind": "video", "name": "V1", "items": [
                    {"type": "clip", "id": "c1", "media": "m1", "source_in": {"frames": 60, "rate": "50/1"}, "duration": 50},
                    {"type": "transition", "id": "t1", "in_offset": 5, "out_offset": 5},
                    {"type": "clip", "id": "c2", "media": "gone", "source_in": {"frames": 0, "rate": "25/1"}, "duration": 25}
                ]},
                {"id": "v2", "kind": "video", "name": "Titles", "hidden": true, "items": [
                    {"type": "gap", "duration": 10},
                    {"type": "text", "id": "x1", "text": "Hello", "duration": 30}
                ]}
            ],
            "markers": [{"id": "mk_1", "frame": 12, "label": "beat"}]
        }))
        .unwrap();
        let rec = MediaRecord {
            id: "m1".into(),
            name: "My Clip.mp4".into(),
            kind: MediaKind::Video,
            path: "x".into(),
            linked: false,
            in_folder: false,
            stamp: None,
            info: MediaInfo {
                duration_secs: Some(10.0),
                ..Default::default()
            },
            license: Some("own".into()),
            tags: vec![],
            description: None,
            generated: None,
            web: None,
            watched: false,
            proxy: None,
            imported_at: 0,
        };
        let o = to_otio(&tl, &|id| {
            (id == "m1").then(|| (rec.clone(), PathBuf::from("/home/me/My Clip.mp4")))
        });
        assert_eq!(o["OTIO_SCHEMA"], "Timeline.1");
        let v1 = &o["tracks"]["children"][0];
        assert_eq!(v1["kind"], "Video");
        let c1 = &v1["children"][0];
        assert_eq!(c1["OTIO_SCHEMA"], "Clip.2");
        // 50 timeline frames at 25 fps are 100 source frames at 50 fps.
        assert_eq!(c1["source_range"]["duration"]["value"], 100.0);
        assert_eq!(c1["source_range"]["start_time"]["value"], 60.0);
        assert_eq!(
            c1["media_references"]["DEFAULT_MEDIA"]["target_url"],
            "file:///home/me/My%20Clip.mp4"
        );
        assert_eq!(v1["children"][1]["transition_type"], "SMPTE_Dissolve");
        assert_eq!(
            v1["children"][2]["media_references"]["DEFAULT_MEDIA"]["OTIO_SCHEMA"],
            "MissingReference.1"
        );
        let v2 = &o["tracks"]["children"][1];
        assert_eq!(v2["enabled"], false);
        assert_eq!(v2["children"][0]["OTIO_SCHEMA"], "Gap.1");
        let text = &v2["children"][1];
        assert_eq!(
            text["media_references"]["DEFAULT_MEDIA"]["generator_kind"],
            "framehand_text"
        );
        assert_eq!(text["metadata"]["framehand"]["text"], "Hello");
        assert_eq!(o["tracks"]["markers"][0]["name"], "beat");
        assert_eq!(
            file_url(Path::new("C:\\Users\\Me\\a b.mov")),
            "file:///C:/Users/Me/a%20b.mov"
        );
    }
}
