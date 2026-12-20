//! Basic checks (plan 6.3 step 4). The full rule checks against the style
//! kit and memory arrive with M3; these catch structural problems.

use framehand_core::media::{MediaKind, MediaRecord};
use framehand_core::summary::empty_ranges;
use framehand_core::time::{convert_frames, timecode};
use framehand_core::timeline::{Item, Timeline, TrackKind};

pub fn run(tl: &Timeline, media: &[MediaRecord]) -> Vec<String> {
    let mut issues = vec![];
    let fps = tl.format.fps;
    if tl.duration() == 0 {
        issues.push("the timeline is empty".to_string());
        return issues;
    }
    for r in empty_ranges(tl) {
        issues.push(format!(
            "black frames {}-{} ({}, {} frames): nothing on any visible video track",
            r.start,
            r.end(),
            timecode(r.start, fps),
            r.duration
        ));
    }
    for t in &tl.tracks {
        for p in t.placed() {
            match p.item {
                Item::Clip(c) => {
                    let Some(m) = media.iter().find(|m| m.id == c.media) else {
                        issues.push(format!(
                            "{}: media {} is missing from the project",
                            c.id, c.media
                        ));
                        continue;
                    };
                    if t.kind == TrackKind::Audio && !m.info.has_audio() {
                        issues.push(format!(
                            "{}: on an audio track but {} has no sound",
                            c.id, m.id
                        ));
                    }
                    if m.kind == MediaKind::Video {
                        if let (Some(d), Some(rate)) = (m.info.duration_secs, m.info.fps) {
                            let media_frames = rate.secs_to_frames(d);
                            let used = c.source_in.frames
                                + convert_frames(c.duration, fps, c.source_in.rate);
                            if used > media_frames + 1 {
                                issues.push(format!(
                                    "{}: runs {} frames past the end of {} (the last frame is held)",
                                    c.id,
                                    convert_frames(used - media_frames, c.source_in.rate, fps),
                                    m.id
                                ));
                            }
                        }
                    }
                }
                Item::Text(x) => {
                    // Rough width estimate: Inter averages about 0.55 em per character.
                    let longest =
                        x.text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
                    let est = longest * x.style.size * 0.55;
                    let limit = tl.format.width as f64 * 0.9;
                    if x.style.max_width.is_none() && est > limit {
                        issues.push(format!(
                            "{}: text may be wider than the title-safe area (about {est:.0}px of {limit:.0}px); set /style/max_width or a smaller size",
                            x.id
                        ));
                    }
                    if x.text.trim().is_empty() {
                        issues.push(format!("{}: empty text", x.id));
                    }
                }
                _ => {}
            }
        }
    }
    issues
}
