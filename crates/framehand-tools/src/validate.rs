//! Rule checks (plan 6.3 step 4): structure, the style kit, characters from
//! memory and safe areas. Loudness is measured separately (it needs a mix).

use framehand_core::media::{MediaKind, MediaRecord};
use framehand_core::memory::Memory;
use framehand_core::summary::empty_ranges;
use framehand_core::time::{convert_frames, timecode};
use framehand_core::timeline::{Fit, Item, Timeline, TrackKind};

/// Rough text box: Inter averages about 0.55 em per character.
fn text_box(x: &framehand_core::timeline::TextClip) -> (f64, f64) {
    let st = &x.style;
    let longest = x.text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
    let natural = longest * st.size * 0.55;
    let (w, lines) = match st.max_width {
        Some(mw) if natural > mw => (mw, (natural / mw).ceil()),
        _ => (natural, x.text.lines().count().max(1) as f64),
    };
    let pad = if st.background.is_some() {
        st.padding
    } else {
        0.0
    };
    (w + 2.0 * pad, lines * st.size * st.line_height + 2.0 * pad)
}

pub fn run(tl: &Timeline, media: &[MediaRecord], memory: &Memory) -> Vec<String> {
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
                    if t.kind == TrackKind::Video
                        && c.fit == Fit::Contain
                        && matches!(m.kind, MediaKind::Video | MediaKind::Image)
                    {
                        if let (Some(w), Some(h)) = (m.info.width, m.info.height) {
                            let a = w as f64 / h as f64;
                            let f = tl.format.width as f64 / tl.format.height as f64;
                            if (a - f).abs() / f > 0.05 {
                                issues.push(format!(
                                    "{}: {}x{} media in a {}x{} frame shows black bars; set /fit to cover if that's not wanted",
                                    c.id, w, h, tl.format.width, tl.format.height
                                ));
                            }
                        }
                    }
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
                    if x.text.trim().is_empty() {
                        issues.push(format!("{}: empty text", x.id));
                    }
                    // Safe area: the kit's margin, or 5% of each edge.
                    let (fw, fh) = (tl.format.width as f64, tl.format.height as f64);
                    let m = memory.style_kit.safe_margin.clamp(0.0, 0.3);
                    let (bw, bh) = text_box(x);
                    let s = x.transform.scale.at(0);
                    let p = x.transform.position.at(0);
                    let (hx, hy) = (bw * s / 2.0, bh * s / 2.0);
                    let (lx, ly) = (fw / 2.0 * (1.0 - 2.0 * m), fh / 2.0 * (1.0 - 2.0 * m));
                    if p[0].abs() + hx > lx || p[1].abs() + hy > ly {
                        issues.push(format!(
                            "{}: text (about {:.0}x{:.0}px at {:.0},{:.0}) may reach outside the safe area ({:.0}% margin); move it, shrink it or set /style/max_width",
                            x.id, bw * s, bh * s, p[0], p[1], m * 100.0
                        ));
                    }
                    let kit = &memory.style_kit;
                    if let Some(id) = &x.style_id {
                        if !kit.text_styles.contains_key(id) {
                            issues.push(format!(
                                "{}: style {id} is not in the style kit (memory v{})",
                                x.id, memory.version
                            ));
                        }
                    }
                    if !kit.is_empty() {
                        if !kit.has_font(&x.style.font) {
                            issues.push(format!(
                                "{}: font {} is not in the style kit",
                                x.id, x.style.font
                            ));
                        }
                        if !kit.has_color(&x.style.color) {
                            issues.push(format!(
                                "{}: colour {} is not in the style kit",
                                x.id, x.style.color
                            ));
                        }
                        if let Some(bg) = &x.style.background {
                            if !kit.has_color(bg) {
                                issues.push(format!(
                                    "{}: background {bg} is not in the style kit",
                                    x.id
                                ));
                            }
                        }
                    }
                }
                Item::Character(c) => match memory.characters.get(&c.character) {
                    None => issues.push(format!(
                        "{}: character {} is not in memory v{}",
                        c.id, c.character, memory.version
                    )),
                    Some(ch) => match &ch.rig {
                        None => issues.push(format!(
                            "{}: character {} has no SVG rig to draw",
                            c.id, c.character
                        )),
                        Some(rig) => {
                            if let Err(e) = rig.layers_for(&c.pose, None) {
                                issues.push(format!("{}: {e}", c.id));
                            }
                            let shapes =
                                c.mouth.iter().chain(c.mouth_cues.iter().map(|q| &q.shape));
                            for sh in shapes {
                                if !rig.mouths.contains_key(sh) {
                                    issues.push(format!(
                                        "{}: mouth shape {sh} is not in {}'s rig",
                                        c.id, c.character
                                    ));
                                    break;
                                }
                            }
                        }
                    },
                },
                _ => {}
            }
        }
    }
    issues
}
