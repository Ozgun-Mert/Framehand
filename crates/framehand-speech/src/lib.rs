//! Speech for Framehand (plan M3): speech-to-text with whisper, built in
//! through whisper.cpp, and text-to-speech engines that run as separate
//! programs (Kokoro first). Kokoro's phonemizer (espeak-ng) is GPL, so it is
//! never linked into Framehand (plan 11.7).

pub mod models;
pub mod stt;
pub mod tts;

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error(transparent)]
    Media(#[from] framehand_media::MediaError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("model download failed: {0}")]
    Download(String),
    #[error("speech-to-text failed: {0}")]
    Whisper(String),
    #[error("{0}")]
    Tts(String),
}

pub type SpeechResult<T> = Result<T, SpeechError>;
