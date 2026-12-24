//! `video_watch` (plan/M10-AGENT.md section 5.1): how a video is made, as a
//! breakdown the agent can learn from: cuts, pace, words and stills. Either a
//! video in the project, or a link that the user plays in the site's own
//! player while the app takes small pictures and the sound of that window.
//! Nothing is downloaded, and what was taken is deleted after the breakdown.

use super::*;
use crate::cards::Card;
use crate::web::{clean, Reach};
use framehand_media::{small_frames, still_sheet, stills_to_video, Crop, SMALL};
use framehand_speech::stt::Segment;

/// Grey frames a second that cuts are looked for in.
const LOOK: u32 = 10;
/// Pictures a second of a video that's played in the app.
pub const PICTURES: u32 = 5;
/// The longest video that's watched, in seconds.
pub const LONGEST: f64 = 20.0 * 60.0;
/// The most stills in one breakdown.
const STILLS: usize = 20;

/// Where the app keeps what it takes of a played video until it's been read.
pub fn place(config: &Path, ask: &str) -> PathBuf {
    config.join("watch").join(ask)
}

/// Bytes of one grey frame.
const N: usize = SMALL.0 * SMALL.1;

/// How much each frame differs from the one before, 0 to 255, over the part
/// of the picture that moves at all.
fn changes(frames: &[u8], moving: &[bool]) -> Vec<f64> {
    let count = moving.iter().filter(|m| **m).count().max(1) as f64;
    let (all, _) = frames.as_chunks::<N>();
    all.windows(2)
        .map(|w| {
            let sum: u64 = (0..N)
                .filter(|i| moving[*i])
                .map(|i| w[0][i].abs_diff(w[1][i]) as u64)
                .sum();
            sum as f64 / count
        })
        .collect()
}

/// The part of the picture that changes: around a player, the page doesn't.
fn moving(frames: &[u8]) -> Vec<bool> {
    let (all, _) = frames.as_chunks::<N>();
    let mut sum = vec![0u64; N];
    for w in all.windows(2) {
        for (s, (a, b)) in sum.iter_mut().zip(w[0].iter().zip(&w[1])) {
            *s += a.abs_diff(*b) as u64;
        }
    }
    let steps = all.len().saturating_sub(1).max(1) as f64;
    let m: Vec<bool> = sum.iter().map(|s| *s as f64 / steps > 0.35).collect();
    // Hardly anything moves: look at all of it.
    if m.iter().filter(|x| **x).count() < N / 50 {
        return vec![true; N];
    }
    m
}

/// The smallest box around what moves.
fn around(moving: &[bool]) -> Crop {
    let (w, h) = SMALL;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        // One blinking dot doesn't make a line of the player.
        if moving[y * w..(y + 1) * w].iter().filter(|m| **m).count() >= 4 {
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
        }
    }
    for x in 0..w {
        if (0..h).filter(|y| moving[y * w + x]).count() >= 4 {
            x0 = x0.min(x);
            x1 = x1.max(x + 1);
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let (fw, fh) = (w as f64, h as f64);
    [
        x0 as f64 / fw,
        y0 as f64 / fh,
        (x1 - x0) as f64 / fw,
        (y1 - y0) as f64 / fh,
    ]
}

/// Frames that start a new shot: a jump that stands out from its neighbours.
fn cuts(change: &[f64]) -> Vec<usize> {
    let mut out: Vec<usize> = vec![];
    for (i, c) in change.iter().enumerate() {
        let from = i.saturating_sub(5);
        let to = (i + 6).min(change.len());
        let mut near: Vec<f64> = (from..to).filter(|j| *j != i).map(|j| change[j]).collect();
        near.sort_by(f64::total_cmp);
        let usual = near.get(near.len() / 2).copied().unwrap_or(0.0);
        let top = near.last().copied().unwrap_or(0.0);
        let far = out.last().is_none_or(|l| i + 1 - l >= 3);
        if *c > 8.0 && *c > 3.0 * (usual + 1.0) && *c >= top * 0.35 && far {
            out.push(i + 1);
        }
    }
    out
}

/// When to take stills: soon after each shot starts, more in long shots.
fn still_times(starts: &[f64], end: f64) -> Vec<f64> {
    let mut t: Vec<f64> = starts
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let e = starts.get(i + 1).copied().unwrap_or(end);
            s + ((e - s) / 2.0).min(0.5)
        })
        .collect();
    if t.len() > STILLS {
        let n = t.len();
        t = (0..STILLS).map(|i| t[i * n / STILLS]).collect();
    }
    while t.len() < STILLS.min((end / 1.5).ceil() as usize) {
        let mut edges = t.clone();
        edges.push(end);
        let gap = |i: usize| edges[i + 1] - edges[i];
        let Some(i) = (0..t.len()).max_by(|a, b| gap(*a).total_cmp(&gap(*b))) else {
            break;
        };
        if gap(i) < 1.0 {
            break;
        }
        t.insert(i + 1, edges[i] + gap(i) / 2.0);
    }
    t
}

/// Where a played video really starts: with its first sound. Before it, the
/// page is loading or waits for play.
fn first_sound(samples: &[f32], rate: usize) -> Option<f64> {
    let step = rate / 10;
    let i = samples
        .chunks(step.max(1))
        .position(|c| c.iter().any(|s| s.abs() > 0.004))?;
    Some((i as f64 / 10.0 - 0.3).max(0.0))
}

/// "0:23.4".
fn clock(secs: f64) -> String {
    let tenths = (secs.max(0.0) * 10.0).round() as u64;
    format!(
        "{}:{:02}.{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

fn short(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.into();
    }
    let cut: String = text.chars().take(most).collect();
    format!("{}...", cut.trim_end())
}

/// What's known before the breakdown.
struct Seen<'a> {
    name: &'a str,
    video: &'a Path,
    /// Start of the video in the file, for one that was played in the app.
    from: f64,
    secs: f64,
    size: Option<(u32, u32)>,
    /// None when there's no sound; an error when it couldn't be read.
    words: Option<Result<Vec<Segment>, String>>,
    played: bool,
}

impl Workspace {
    pub(crate) fn video_watch(&mut self, args: &Value) -> ToolResult<Output> {
        match (opt_s(args, "media"), opt_s(args, "link")) {
            (Some(m), None) => self.watch_media(m),
            (None, Some(l)) => self.watch_link(l),
            _ => bad("give media (a video in the project) or link (one the user sent)"),
        }
    }

    fn watch_media(&mut self, id: &str) -> ToolResult<Output> {
        let mut rec = self.media(id)?;
        let secs = rec.info.duration_secs.unwrap_or(0.0);
        if rec.kind != MediaKind::Video || secs <= 0.0 {
            return bad(format!("{} isn't a video", rec.id));
        }
        if secs > LONGEST {
            return bad(format!(
                "{} is longer than 20 minutes; look at parts of it with media_inspect and media_transcribe",
                rec.id
            ));
        }
        let words = rec.info.has_audio().then(|| {
            self.transcript_of(&rec, None)
                .map(|t| t.segments)
                .map_err(|e| e.to_string())
        });
        let path = self.project.media_path(&rec);
        let out = self.breakdown(Seen {
            name: &rec.name,
            video: &path,
            from: 0.0,
            secs,
            size: rec.info.width.zip(rec.info.height),
            words,
            played: false,
        })?;
        // Pieces of it are only used once the user says they may be.
        if !rec.watched && rec.generated.is_none() && rec.web.is_none() {
            rec.watched = true;
            self.project.update_media(&rec)?;
        }
        Ok(out)
    }

    fn watch_link(&mut self, link: &str) -> ToolResult<Output> {
        self.web_on()?;
        let link = clean(link, self.link.reach).map_err(ToolError::BadArgs)?;
        if !self.user_wrote(&link) {
            return bad("only links the user sent in this chat can be watched. Ask them for the link, or for the video as a file.");
        }
        if !cfg!(windows) && self.link.reach == Reach::Public {
            return bad("links can only be watched on Windows for now. Ask the user to add the video as a file, then give its media id.");
        }
        let data = json!({"link": link, "from": page::host(&link)});
        let seen = match self.ask_card("watch", &link, data)? {
            Card::Nobody => return bad("a link can only be watched in Framehand's own chat"),
            Card::Answer(v) if v["allow"] == true => v,
            Card::Answer(_) => {
                return bad("the user doesn't want to play that video. Go on without it, or ask for it as a file.")
            }
        };
        // The app names its own folder; nothing else is opened or deleted.
        let config = self.link.config.clone().unwrap_or_default();
        let ask = s(&seen, "seen")?;
        if !ask.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return bad("what was watched can't be found");
        }
        let dir = place(&config, ask);
        let out = self.watched_link(&dir, &link, b(&seen, "sound"));
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    fn watched_link(&mut self, dir: &Path, link: &str, sound: bool) -> ToolResult<Output> {
        let sc = self.sidecar()?;
        let video = dir.join("seen.mp4");
        stills_to_video(
            &sc,
            &dir.join("%05d.jpg"),
            PICTURES,
            Some((960, 600)),
            &video,
        )?;
        let secs = framehand_media::probe(&sc, &video)?
            .info
            .duration_secs
            .unwrap_or(0.0);
        let wav = dir.join("sound.wav");
        let mut from = 0.0;
        let words = if sound {
            let heard = framehand_media::decode_audio_mono(&sc, &wav, None, 16_000)?;
            match first_sound(&heard, 16_000) {
                Some(t) if t < secs => {
                    from = t;
                    let range = Some((from, secs - from));
                    Some(
                        self.transcribe_file(&wav, range, None)
                            .map(|t| t.segments)
                            .map_err(|e| e.to_string()),
                    )
                }
                _ => None,
            }
        } else {
            Some(Err("the window's sound couldn't be recorded".into()))
        };
        self.breakdown(Seen {
            name: link,
            video: &video,
            from,
            secs: secs - from,
            size: None,
            words,
            played: true,
        })
    }

    fn breakdown(&mut self, v: Seen) -> ToolResult<Output> {
        let sc = self.sidecar()?;
        let fps = if v.played { PICTURES } else { LOOK };
        let mut frames = small_frames(&sc, v.video, fps)?;
        let skip = ((v.from * fps as f64) as usize * N).min(frames.len());
        frames.drain(..skip);
        if frames.len() < 2 * N {
            return bad("there was too little of the video to look at");
        }
        let part = moving(&frames);
        let crop = if v.played {
            around(&part)
        } else {
            [0.0, 0.0, 1.0, 1.0]
        };
        let mut starts = vec![0.0];
        starts.extend(
            cuts(&changes(&frames, &part))
                .iter()
                .map(|f| *f as f64 / fps as f64)
                .filter(|t| *t < v.secs),
        );
        let shots = starts.len();
        let end = |i: usize| starts.get(i + 1).copied().unwrap_or(v.secs);

        let mut t = format!("{}: {}", v.name, clock(v.secs));
        if let Some((w, h)) = v.size {
            t.push_str(&format!(", {w}x{h}"));
        }
        t.push_str(&format!(
            "\n{} cuts, a shot lasts {:.1}s on average",
            shots - 1,
            v.secs / shots as f64
        ));
        if v.played {
            t.push_str("\n(watched while the user played it, so times are within about 0.2s, and an ad or the page itself may be at the start or end)");
        }
        let words = match &v.words {
            None => {
                t.push_str("\nno sound");
                vec![]
            }
            Some(Err(e)) => {
                t.push_str(&format!("\nwords: not known ({e})"));
                vec![]
            }
            Some(Ok(s)) if s.is_empty() => {
                t.push_str("\nnobody speaks");
                vec![]
            }
            Some(Ok(s)) => {
                let count: usize = s.iter().map(|x| x.text.split_whitespace().count()).sum();
                let spoken: f64 = s.iter().map(|x| x.end - x.start).sum();
                t.push_str(&format!(
                    "\nspeech for {:.0}% of the time, {:.0} words a minute while speaking",
                    (100.0 * spoken / v.secs).min(100.0),
                    count as f64 * 60.0 / spoken.max(1.0)
                ));
                s.clone()
            }
        };
        let said = |a: f64, b: f64| -> String {
            let w: Vec<&str> = words
                .iter()
                .filter(|s| s.start >= a && s.start < b)
                .map(|s| s.text.trim())
                .collect();
            w.join(" ")
        };
        let early = starts.iter().filter(|s| **s > 0.0 && **s < 3.0).count();
        t.push_str(&format!("\nhook, the first 3 seconds: {early} cuts"));
        let first = said(0.0, 3.0);
        if !first.is_empty() {
            t.push_str(&format!(", says \"{}\"", short(&first, 160)));
        }
        t.push_str("\n\nshots:");
        for (i, s) in starts.iter().enumerate().take(80) {
            t.push_str(&format!(
                "\n{} {} {:.1}s",
                i + 1,
                clock(*s),
                end(i) - s
            ));
            let w = said(*s, end(i));
            if !w.is_empty() {
                t.push_str(&format!(" \"{}\"", short(&w, 160)));
            }
        }
        if shots > 80 {
            t.push_str(&format!("\n({} more)", shots - 80));
        }

        // Stills of the shots, to see the look and the text on screen.
        let times = still_times(&starts, v.secs);
        let shape = match v.size {
            Some((w, h)) => w as f64 / h.max(1) as f64,
            None => 1.6 * crop[2] / crop[3],
        };
        let (cell, cols) = if shape < 0.8 {
            ((180, 320), 7)
        } else if shape < 1.2 {
            ((220, 220), 5)
        } else {
            ((288, 162), 4)
        };
        let dir = crate::shots::waiting_room()?;
        let at: Vec<f64> = times.iter().map(|x| x + v.from).collect();
        let sheet = still_sheet(&sc, v.video, &at, crop, cell, cols, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let list: Vec<String> = times.iter().map(|x| clock(*x)).collect();
        t.push_str(&format!(
            "\n\nstills, {cols} in a row, left to right, top to bottom: {}\nLearn from how it's made; its pictures, words and music belong to someone else.",
            list.join(" ")
        ));
        Ok(Output {
            text: t,
            images: vec![Image {
                data: sheet?,
                mime: "image/jpeg",
            }],
        })
    }

    /// A video that was watched to learn from may be someone else's: the user
    /// says once whether pieces of it may be used, and that stays with it.
    pub(crate) fn need_rights(&mut self, mut rec: MediaRecord) -> ToolResult<MediaRecord> {
        if self.author == Author::User || !unsettled(&rec) {
            return Ok(rec);
        }
        let ok = self.ask_ok(
            "rights",
            &rec.id,
            json!({"media": rec.id, "name": rec.name}),
            "the user doesn't want pieces of that video used. Make something of your own instead.",
        )?;
        if ok.is_none() {
            return bad(format!(
                "\"{}\" was watched as an example. Whether pieces of it may be used is asked in Framehand's own chat.",
                rec.name
            ));
        }
        rec.license = Some("the user has the rights".into());
        self.project.update_media(&rec)?;
        Ok(rec)
    }

    /// The same for clips that arrive through `edit` and other tools, which
    /// can't ask halfway.
    pub(crate) fn check_rights(&self, commands: &[Command]) -> ToolResult<()> {
        if self.author == Author::User {
            return Ok(());
        }
        let used = serde_json::to_string(commands).unwrap_or_default();
        let lib = self.project.media()?;
        match lib
            .iter()
            .find(|m| unsettled(m) && used.contains(&format!("\"{}\"", m.id)))
        {
            Some(m) => bad(format!(
                "\"{}\" was watched as an example. Add the first piece of it with clip_add, which asks the user whether it may be used.",
                m.name
            )),
            None => Ok(()),
        }
    }
}

fn unsettled(m: &MediaRecord) -> bool {
    m.watched && m.license.as_deref().unwrap_or("").trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of one pattern after another, each moving a little.
    fn film(shots: &[(u8, usize)], inside: fn(usize, usize) -> bool) -> Vec<u8> {
        let mut out = vec![];
        for (shade, frames) in shots {
            for f in 0..*frames {
                for y in 0..SMALL.1 {
                    for x in 0..SMALL.0 {
                        let v = shade.wrapping_add(((x + f) % 6) as u8);
                        out.push(if inside(x, y) { v } else { 255 });
                    }
                }
            }
        }
        out
    }

    #[test]
    fn cuts_are_found_where_shots_change() {
        let f = film(&[(20, 20), (90, 15), (30, 4), (160, 30)], |_, _| true);
        let m = moving(&f);
        assert_eq!(cuts(&changes(&f, &m)), [20, 35, 39]);
        // One long shot that moves has none.
        let f = film(&[(50, 60)], |_, _| true);
        assert!(cuts(&changes(&f, &moving(&f))).is_empty());
    }

    #[test]
    fn the_player_is_found_on_the_page() {
        let f = film(&[(20, 20), (120, 20)], |x, y| {
            (16..48).contains(&x) && (9..27).contains(&y)
        });
        let m = moving(&f);
        assert_eq!(around(&m), [0.25, 0.25, 0.5, 0.5]);
        assert_eq!(cuts(&changes(&f, &m)), [20]);
    }

    #[test]
    fn stills_cover_every_shot_and_long_ones_more() {
        let t = still_times(&[0.0, 2.0, 3.0], 12.0);
        assert_eq!(t[0], 0.5);
        assert!(t.contains(&2.5) && t.contains(&3.5));
        assert_eq!(t.len(), 8);
        assert!(t.windows(2).all(|w| w[0] < w[1]) && t[7] < 12.0);
        let many: Vec<f64> = (0..90).map(|i| i as f64).collect();
        assert_eq!(still_times(&many, 90.0).len(), STILLS);
    }

    #[test]
    fn a_played_video_starts_with_its_sound() {
        let mut s = vec![0.0f32; 32_000];
        s.extend(vec![0.2; 16_000]);
        assert_eq!(first_sound(&s, 16_000), Some(1.7));
        assert_eq!(first_sound(&s[..32_000], 16_000), None);
    }
}
