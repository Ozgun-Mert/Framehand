//! Speech-to-text with whisper.cpp (plan section 9: whisper-rs, offline,
//! timestamps). Audio comes through the FFmpeg sidecar as 16 kHz mono.

use crate::{SpeechError, SpeechResult};
use framehand_media::Sidecar;
use serde::{Deserialize, Serialize};
use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// One piece of speech with its time in the file, in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// A transcript of one media file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    /// Detected or given language code (`en`, `tr`, `de`...).
    pub language: String,
    pub model: String,
    pub segments: Vec<Segment>,
}

impl Transcript {
    pub fn text(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.text.trim())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub struct SttOptions<'a> {
    /// `None` detects the language.
    pub language: Option<&'a str>,
    /// Longest caption line, in characters (whisper splits on words).
    pub max_chars: u32,
    pub threads: u32,
}

impl Default for SttOptions<'_> {
    fn default() -> Self {
        Self {
            language: None,
            max_chars: 42,
            threads: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(4)
                .min(8),
        }
    }
}

/// Transcribe `path` (or a range of it) with the model at `model`.
pub fn transcribe(
    sc: &Sidecar,
    model: &Path,
    path: &Path,
    range: Option<(f64, f64)>,
    opts: &SttOptions,
) -> SpeechResult<Transcript> {
    let audio = framehand_media::decode_audio_mono(sc, path, range, 16_000)?;
    if audio.is_empty() {
        return Err(SpeechError::Whisper("the file has no audio".into()));
    }
    let ctx = WhisperContext::new_with_params(model, WhisperContextParameters::default())
        .map_err(|e| SpeechError::Whisper(format!("loading {}: {e}", model.display())))?;
    let mut state = ctx
        .create_state()
        .map_err(|e| SpeechError::Whisper(e.to_string()))?;
    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    p.set_n_threads(opts.threads as i32);
    p.set_language(Some(opts.language.unwrap_or("auto")));
    p.set_translate(false);
    p.set_token_timestamps(true);
    p.set_max_len(opts.max_chars as i32);
    p.set_split_on_word(true);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    state
        .full(p, &audio)
        .map_err(|e| SpeechError::Whisper(e.to_string()))?;
    let lang_id = state.full_lang_id_from_state();
    let language = whisper_rs::get_lang_str(lang_id)
        .unwrap_or(opts.language.unwrap_or("?"))
        .to_string();
    let offset = range.map(|r| r.0).unwrap_or(0.0);
    let mut segments = vec![];
    for seg in state.as_iter() {
        let text = seg
            .to_str_lossy()
            .map_err(|e| SpeechError::Whisper(e.to_string()))?
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        // Timestamps are in centiseconds.
        segments.push(Segment {
            start: offset + seg.start_timestamp() as f64 / 100.0,
            end: offset + seg.end_timestamp() as f64 / 100.0,
            text,
        });
    }
    Ok(Transcript {
        language,
        model: model
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        segments,
    })
}
