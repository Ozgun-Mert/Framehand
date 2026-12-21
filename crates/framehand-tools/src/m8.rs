//! M8 tools: search footage by what's said, platform export presets and
//! auto vertical crop.

use super::*;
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

impl Workspace {
    fn cached_transcript(&self, id: &str) -> Option<stt::Transcript> {
        let p = self
            .project
            .root()
            .join("cache")
            .join("analysis")
            .join(format!("{id}.transcript.json"));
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
        for rec in self.project.media()? {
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
                missing.join(", ")
            ));
        }
        Ok(Output::text(out))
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
}
