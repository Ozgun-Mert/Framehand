//! M8 tools: search footage by what's said, platform export presets and
//! auto vertical crop.

use super::*;
use framehand_core::Rational;
use framehand_media::RgbaImage;
use framehand_speech::stt;

/// Lower-case words without punctuation, for matching speech.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// One place in a media file where the words are said.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub media: String,
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub score: usize,
}

/// Find the query in a transcript. A phrase in quotes must appear as is;
/// otherwise every word must be said within a few consecutive segments.
pub fn search_transcript(media: &str, t: &stt::Transcript, query: &str) -> Vec<Hit> {
    let phrase =
        query.trim().starts_with('"') && query.trim().ends_with('"') && query.trim().len() > 2;
    let q = words(query);
    if q.is_empty() {
        return vec![];
    }
    let segs: Vec<Vec<String>> = t.segments.iter().map(|s| words(&s.text)).collect();
    let matches = |from: usize, len: usize| -> Option<usize> {
        let w: Vec<&String> = segs[from..from + len].iter().flatten().collect();
        let ok = if phrase {
            w.windows(q.len())
                .any(|win| win.iter().zip(&q).all(|(a, b)| *a == b))
        } else {
            q.iter().all(|qw| {
                w.iter()
                    .any(|x| *x == qw || (qw.len() > 3 && x.starts_with(qw.as_str())))
            })
        };
        ok.then(|| w.iter().filter(|x| q.contains(x)).count())
    };
    let mut hits = Vec::new();
    let mut i = 0;
    while i < segs.len() {
        // The shortest window of up to three segments from here.
        let found = (1..=3.min(segs.len() - i)).find_map(|len| matches(i, len).map(|sc| (len, sc)));
        match found {
            Some((mut len, mut score)) => {
                // Drop leading segments the match doesn't need.
                while len > 1 {
                    match matches(i + 1, len - 1) {
                        Some(sc) => {
                            i += 1;
                            len -= 1;
                            score = sc;
                        }
                        None => break,
                    }
                }
                let s = &t.segments[i..i + len];
                hits.push(Hit {
                    media: media.to_string(),
                    start: s[0].start,
                    end: s[len - 1].end.max(s[0].start + 0.3),
                    text: s
                        .iter()
                        .map(|x| x.text.trim())
                        .collect::<Vec<_>>()
                        .join(" "),
                    score,
                });
                i += len;
            }
            None => i += 1,
        }
    }
    hits
}

/// What is said in a short recording (voice prompts in the chat, M8). It needs
/// no project, so it also works in a new video's message box (M9).
pub fn transcribe_voice(path: &Path) -> ToolResult<String> {
    let sc = Sidecar::locate()?;
    Ok(m3::transcribe(&sc, path, None, None)?.text())
}

impl Workspace {
    fn cached_transcript(&self, id: &str) -> Option<stt::Transcript> {
        let p = self.transcript_path(id);
        serde_json::from_slice(&std::fs::read(p).ok()?).ok()
    }

    /// Search every clip's speech (plan M8). Clips without a transcript are
    /// transcribed first only with `transcribe: true` (it takes a while).
    pub(crate) fn footage_search(&mut self, args: &Value) -> ToolResult<Output> {
        let query = s(args, "query")?;
        if words(query).is_empty() {
            return bad("give some words to look for");
        }
        let transcribe = b(args, "transcribe");
        let limit = arg(args, "limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 100) as usize;
        let mut hits = Vec::new();
        let mut missing = Vec::new();
        for mut rec in self.project.all_media()?.0 {
            if rec.is_unread() && matches!(rec.kind, MediaKind::Video | MediaKind::Audio) {
                if !transcribe {
                    missing.push(rec.id.clone());
                    continue;
                }
                // A file that can't be read is no reason to find nothing.
                match self.media(&rec.id) {
                    Ok(r) => rec = r,
                    Err(_) => continue,
                }
            }
            if !rec.info.has_audio() {
                continue;
            }
            let t = match self.cached_transcript(&rec.id) {
                Some(t) => t,
                None if transcribe => self.transcript_of(&rec, None)?,
                None => {
                    missing.push(rec.id.clone());
                    continue;
                }
            };
            hits.extend(search_transcript(&rec.id, &t, query));
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.media.cmp(&b.media))
                .then(a.start.total_cmp(&b.start))
        });
        let total = hits.len();
        let mut out = if total == 0 {
            format!("nothing found for {query:?}")
        } else {
            format!("{total} place(s) where {query:?} is said (media seconds):")
        };
        for h in hits.iter().take(limit) {
            let text: String = h.text.chars().take(120).collect();
            out.push_str(&format!(
                "\n{} {:.2}-{:.2} \"{text}\"",
                h.media, h.start, h.end
            ));
        }
        if total > limit {
            out.push_str(&format!("\n... {} more", total - limit));
        }
        if !missing.is_empty() {
            out.push_str(&format!(
                "\nnot searched yet (no transcript): {}. Pass transcribe: true to transcribe them first.",
                missing
                    .iter()
                    .take(20)
                    .cloned()
                    .chain((missing.len() > 20).then(|| "...".to_string()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(Output::text(out))
    }
}

// ---- auto vertical crop (reframe) ----

/// Where the person is across a small frame, as a fraction of its width
/// (0 = left, 1 = right), and how sure the guess is (share of pixels).
/// Skin-coloured pixels count fully and pixels that moved since `prev` count
/// half; the strongest region wins, so one person is followed, not the
/// average of the frame. None when nothing stands out.
pub fn subject_x(img: &RgbaImage, prev: Option<&RgbaImage>) -> Option<(f64, f64)> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w < 8 || h < 8 {
        return None;
    }
    let same = prev.filter(|p| p.width == img.width && p.height == img.height);
    let mut cols = vec![0f64; w];
    for y in 0..h {
        for (x, col) in cols.iter_mut().enumerate() {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                img.data[i] as f64,
                img.data[i + 1] as f64,
                img.data[i + 2] as f64,
            );
            let cb = 128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b;
            let cr = 128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b;
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let mut v = 0.0;
            if (77.0..=127.0).contains(&cb) && (137.0..=173.0).contains(&cr) && luma > 40.0 {
                v += 1.0;
            }
            if let Some(p) = same {
                let pl = 0.299 * p.data[i] as f64
                    + 0.587 * p.data[i + 1] as f64
                    + 0.114 * p.data[i + 2] as f64;
                if (luma - pl).abs() > 25.0 {
                    v += 0.5;
                }
            }
            *col += v;
        }
    }
    let total: f64 = cols.iter().sum();
    let share = total / (w * h) as f64;
    if share < 0.005 {
        return None;
    }
    // Smooth over a tenth of the width and take the strongest region.
    let r = (w / 20).max(1);
    let smooth: Vec<f64> = (0..w)
        .map(|x| cols[x.saturating_sub(r)..(x + r + 1).min(w)].iter().sum())
        .collect();
    let peak = (0..w).max_by(|a, b| smooth[*a].total_cmp(&smooth[*b]))?;
    let span = (w * 3 / 20).max(2);
    let (lo, hi) = (peak.saturating_sub(span), (peak + span + 1).min(w));
    let mass: f64 = cols[lo..hi].iter().sum();
    if mass <= 0.0 {
        return None;
    }
    let cx = (lo..hi).map(|x| (x as f64 + 0.5) * cols[x]).sum::<f64>() / mass;
    Some((cx / w as f64, share))
}

/// A copy about 160 pixels wide (nearest pixel), enough to find a person.
fn small(img: &RgbaImage) -> RgbaImage {
    let k = (img.width / 160).max(1);
    let (w, h) = (img.width / k, img.height / k);
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y * k) * img.width + x * k) * 4) as usize;
            data.extend_from_slice(&img.data[i..i + 4]);
        }
    }
    RgbaImage {
        width: w,
        height: h,
        data,
    }
}

/// Smooth a followed path: fill gaps, take the median of five, then keep a
/// keyframe only where the crop has to move (more than `dead` of the width).
/// Input and output are (frame, centre 0..1).
pub fn crop_path(samples: &[(i64, Option<f64>)], dead: f64) -> Vec<(i64, f64)> {
    let mut last = samples.iter().find_map(|s| s.1).unwrap_or(0.5);
    let filled: Vec<(i64, f64)> = samples
        .iter()
        .map(|(t, x)| {
            if let Some(x) = x {
                last = *x;
            }
            (*t, last)
        })
        .collect();
    let med: Vec<(i64, f64)> = (0..filled.len())
        .map(|i| {
            let mut win: Vec<f64> = filled[i.saturating_sub(2)..(i + 3).min(filled.len())]
                .iter()
                .map(|p| p.1)
                .collect();
            win.sort_by(f64::total_cmp);
            (filled[i].0, win[win.len() / 2])
        })
        .collect();
    let mut out: Vec<(i64, f64)> = Vec::new();
    for (t, x) in med {
        match out.last() {
            None => out.push((t, x)),
            Some((_, lx)) if (x - lx).abs() > dead => out.push((t, x)),
            _ => {}
        }
    }
    out
}

impl Workspace {
    /// The followed centre of a clip over its length, sampled twice a second.
    fn follow_clip(
        &mut self,
        clip: &framehand_core::timeline::Clip,
        fps: Rational,
    ) -> ToolResult<Vec<(i64, f64)>> {
        let rec = self.media(&clip.media)?;
        let path = self.project.media_path(&rec);
        let sc = self.sidecar()?;
        let (Some(sw), Some(sh)) = (rec.info.width, rec.info.height) else {
            return Ok(vec![(0, 0.5)]);
        };
        if rec.kind != framehand_core::media::MediaKind::Video {
            // A still picture: one look is enough.
            let img = small(&framehand_media::decode_image(&sc, &path, (sw, sh))?);
            return Ok(vec![(0, subject_x(&img, None).map(|s| s.0).unwrap_or(0.5))]);
        }
        let src_rate = rec.info.fps.unwrap_or(fps);
        // The reader decodes at the file's own size; looks happen small.
        let mut reader = framehand_media::FrameReader::new(&sc, &path, src_rate, (sw, sh));
        let step = fps.secs_to_frames(0.5).max(1);
        let start = clip.source_in.rate.frames_to_secs(clip.source_in.frames);
        let mut samples = Vec::new();
        let mut prev: Option<RgbaImage> = None;
        let mut t = 0;
        while t < clip.duration {
            let secs = start + fps.frames_to_secs(t);
            let idx = src_rate.secs_to_frames(secs);
            let img = small(reader.frame(idx)?);
            samples.push((t, subject_x(&img, prev.as_ref()).map(|s| s.0)));
            prev = Some(img);
            t += step;
        }
        Ok(crop_path(&samples, 0.04))
    }

    /// Make a vertical (9:16) copy of a video whose footage follows the
    /// person on screen (plan M8).
    pub(crate) fn reframe_vertical(&mut self, args: &Value) -> ToolResult<Output> {
        use framehand_core::prop::{Easing, Keyframe, Prop};
        use framehand_core::timeline::Fit;
        let video = s(args, "video")?;
        let src = self.timeline(video)?;
        if src.format.height > src.format.width {
            return bad(format!("{video} is already vertical"));
        }
        let fmt = framehand_core::Format {
            width: 1080,
            height: 1920,
            ..src.format
        };
        let name = opt_s(args, "name")
            .map(String::from)
            .unwrap_or_else(|| format!("{} (vertical)", src.name));
        let mut tracks = src.tracks.clone();
        let mut followed = 0;
        for track in &mut tracks {
            for item in &mut track.items {
                let Item::Clip(clip) = item else { continue };
                let rec = self.media(&clip.media)?;
                let (Some(sw), Some(sh)) = (rec.info.width, rec.info.height) else {
                    continue;
                };
                // Picture size once it covers the 9:16 frame.
                let k = (fmt.width as f64 / sw as f64).max(fmt.height as f64 / sh as f64)
                    * clip.transform.scale.at(0);
                let wide = sw as f64 * k;
                let room = ((wide - fmt.width as f64) / 2.0).max(0.0);
                let path = self.follow_clip(clip, src.format.fps)?;
                let to_x = |c: f64| (-(c - 0.5) * wide).clamp(-room, room).round();
                let y = clip.transform.position.at(0)[1];
                clip.fit = Fit::Cover;
                clip.transform.position = if path.len() <= 1 {
                    Prop::Static([to_x(path.first().map(|p| p.1).unwrap_or(0.5)), y])
                } else {
                    Prop::Animated {
                        keyframes: path
                            .iter()
                            .map(|(t, c)| Keyframe {
                                t: *t,
                                v: [to_x(*c), y],
                                easing: Easing::EaseInOut,
                            })
                            .collect(),
                    }
                };
                followed += 1;
            }
        }
        let mut tl = self.project.create_video(&name, Some(fmt))?;
        let id = tl.id.clone();
        tl.tracks = tracks;
        tl.markers = src.markers.clone();
        tl.memory_version = src.memory_version.clone();
        tl.rev += 1;
        for t in &mut tl.tracks {
            for item in &mut t.items {
                item.set_rev(tl.rev);
            }
        }
        self.project.save_timeline(&tl)?;
        Ok(Output::text(format!(
            "made {id} \"{name}\" 1080x1920 from {video}: {followed} clip(s) follow the person on screen. \
             Check it with frames_contact_sheet; titles keep their places and may need moving."
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(segs: &[(f64, f64, &str)]) -> stt::Transcript {
        stt::Transcript {
            language: "en".into(),
            model: "test".into(),
            segments: segs
                .iter()
                .map(|(a, b, x)| stt::Segment {
                    start: *a,
                    end: *b,
                    text: x.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn finds_words_and_phrases() {
        let tr = t(&[
            (0.0, 2.0, "Welcome back to the workshop."),
            (2.0, 4.5, "Today we build a wooden"),
            (4.5, 6.0, "birdhouse, step by step!"),
            (6.0, 8.0, "The house needs a roof."),
        ]);
        let h = search_transcript("med_1", &tr, "wooden birdhouse");
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].start, h[0].end), (2.0, 6.0));
        // Word starts count for longer words: "work" finds "workshop".
        assert_eq!(search_transcript("med_1", &tr, "work").len(), 1);
        assert!(search_transcript("med_1", &tr, "\"house needs\"").len() == 1);
        assert!(search_transcript("med_1", &tr, "\"needs house\"").is_empty());
        assert!(search_transcript("med_1", &tr, "  !! ").is_empty());
        assert!(search_transcript("med_1", &tr, "garden").is_empty());
    }

    /// A grey frame with a skin-coloured block centred at `cx` (0..1).
    fn frame_with_person(cx: f64) -> RgbaImage {
        let (w, h) = (160u32, 90u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let inside = (x as f64 - cx * w as f64).abs() < 10.0 && y > 20 && y < 80;
                let px = if inside {
                    [224, 172, 140]
                } else {
                    [70, 90, 110]
                };
                data[i..i + 3].copy_from_slice(&px);
                data[i + 3] = 255;
            }
        }
        RgbaImage {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn follows_the_person() {
        for cx in [0.2, 0.5, 0.8] {
            let (x, share) = subject_x(&frame_with_person(cx), None).unwrap();
            assert!((x - cx).abs() < 0.03, "{cx} -> {x}");
            assert!(share > 0.05);
        }
        let empty = RgbaImage {
            width: 160,
            height: 90,
            data: vec![80; 160 * 90 * 4],
        };
        assert!(subject_x(&empty, None).is_none());
    }

    #[test]
    fn crop_path_holds_still_and_moves_when_needed() {
        let samples = vec![
            (0, None),
            (15, Some(0.30)),
            (30, Some(0.31)),
            (45, Some(0.95)), // one stray reading
            (60, Some(0.30)),
            (75, Some(0.70)),
            (90, Some(0.71)),
            (105, Some(0.70)),
        ];
        let p = crop_path(&samples, 0.04);
        assert_eq!(p[0], (0, 0.30));
        assert!(
            p.iter().all(|(_, x)| *x < 0.9),
            "stray reading ignored: {p:?}"
        );
        assert!((p.last().unwrap().1 - 0.70).abs() < 0.02, "{p:?}");
        assert!(p.len() <= 3, "{p:?}");
    }
}
