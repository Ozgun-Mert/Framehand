//! Compact text views of a timeline for agents (plan 6.1 `timeline.summary`):
//! one line per item, IDs first, times in frames and timecode.

use crate::time::{timecode, Frames, Range};
use crate::timeline::{Item, SvgSource, Timeline};
use std::fmt::Write;

/// The whole timeline as a short table.
pub fn summary(tl: &Timeline) -> String {
    let f = &tl.format;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "video {} \"{}\" {}x{} {}fps rev {} length {} ({})",
        tl.id,
        tl.name,
        f.width,
        f.height,
        f.fps,
        tl.rev,
        tl.duration(),
        timecode(tl.duration(), f.fps)
    );
    for (ti, t) in tl.tracks.iter().enumerate().rev() {
        let flags: Vec<&str> = [
            (t.muted, "muted"),
            (t.hidden, "hidden"),
            (t.locked, "locked"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, n)| *n)
        .collect();
        let _ = writeln!(
            s,
            "track {} {:?} \"{}\" #{ti}{}",
            t.id,
            t.kind,
            t.name,
            if flags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", flags.join(","))
            }
        );
        for p in t.placed() {
            if p.item.is_gap() {
                continue;
            }
            let _ = writeln!(s, "  {}", item_line(p.item, p.range, tl));
        }
        for pt in t.transitions() {
            let tr = pt.transition;
            let _ = writeln!(
                s,
                "  {} {:?} at {} ({} before, {} after) rev {}",
                tr.id, tr.kind, pt.at, tr.in_offset, tr.out_offset, tr.rev
            );
        }
    }
    for m in &tl.markers {
        let _ = writeln!(s, "marker {} at {} \"{}\"", m.id, m.frame, m.label);
    }
    s
}

fn span(r: Range) -> String {
    format!("{}-{} ({}f)", r.start, r.end(), r.duration)
}

fn short(text: &str, n: usize) -> String {
    let one_line = text.replace('\n', " / ");
    if one_line.chars().count() <= n {
        one_line
    } else {
        format!("{}…", one_line.chars().take(n).collect::<String>())
    }
}

/// One line describing an item at its range.
pub fn item_line(item: &Item, range: Range, _tl: &Timeline) -> String {
    let anim = |a: bool| if a { " animated" } else { "" };
    let t = item.transform();
    let animated = t.is_some_and(|t| {
        t.position.is_animated()
            || t.scale.is_animated()
            || t.rotation.is_animated()
            || t.opacity.is_animated()
    });
    let rev = item.rev();
    let id = item.id().unwrap_or("-");
    let fx = |e: &[crate::effect::Effect]| {
        if e.is_empty() {
            String::new()
        } else {
            format!(
                " fx[{}]",
                e.iter().map(|e| e.label()).collect::<Vec<_>>().join(", ")
            )
        }
    };
    match item {
        Item::Clip(c) => format!(
            "{id} clip {} media {} from {}@{}{}{} rev {rev}",
            span(range),
            c.media,
            c.source_in.frames,
            c.source_in.rate,
            fx(&c.effects),
            anim(animated)
        ),
        Item::Text(x) => format!(
            "{id} text {} \"{}\" {} {}px{} rev {rev}",
            span(range),
            short(&x.text, 40),
            x.style.font,
            x.style.size,
            anim(animated)
        ),
        Item::Shape(x) => format!(
            "{id} shape {} {:?}{} rev {rev}",
            span(range),
            x.shape,
            anim(animated)
        ),
        Item::Svg(x) => format!(
            "{id} svg {} {}{} rev {rev}",
            span(range),
            match &x.source {
                SvgSource::Inline(m) => format!("inline {}B", m.len()),
                SvgSource::Media(m) => format!("media {m}"),
            },
            anim(animated)
        ),
        Item::Character(x) => format!(
            "{id} character {} {} pose {}{}{} rev {rev}",
            span(range),
            x.character,
            x.pose,
            if x.mouth_cues.is_empty() {
                String::new()
            } else {
                format!(" lip-sync {} cues", x.mouth_cues.len())
            },
            anim(animated)
        ),
        Item::Adjustment(x) => format!(
            "{id} adjustment {}{} rev {rev}",
            span(range),
            fx(&x.effects)
        ),
        Item::Gap(_) | Item::Transition(_) => format!("{id} {}", item.kind()),
    }
}

/// Items overlapping `range`, one line each.
pub fn in_range(tl: &Timeline, range: Range) -> String {
    let mut s = String::new();
    for t in &tl.tracks {
        for p in t.placed() {
            if !p.item.is_gap() && p.range.overlaps(range) {
                let _ = writeln!(s, "{} {}", t.id, item_line(p.item, p.range, tl));
            }
        }
    }
    s
}

/// Frames where nothing is on any visible video track, as ranges.
pub fn empty_ranges(tl: &Timeline) -> Vec<Range> {
    let len = tl.duration();
    let mut covered = vec![false; len.max(0) as usize];
    for t in tl
        .tracks
        .iter()
        .filter(|t| t.kind == crate::timeline::TrackKind::Video && !t.hidden)
    {
        for p in t.placed() {
            if p.item.is_gap() {
                continue;
            }
            for f in p.range.start.max(0)..p.range.end().min(len) {
                covered[f as usize] = true;
            }
        }
    }
    let mut out = vec![];
    let mut start: Option<Frames> = None;
    for (f, c) in covered.iter().enumerate() {
        match (c, start) {
            (false, None) => start = Some(f as Frames),
            (true, Some(s)) => {
                out.push(Range::new(s, f as Frames - s));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push(Range::new(s, len - s));
    }
    out
}
