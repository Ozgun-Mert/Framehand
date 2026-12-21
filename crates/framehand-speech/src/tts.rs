//! Text-to-speech engines, each a separate program (plan section 9, 11.7).
//!
//! Kokoro runs as Framehand's own `framehand-kokoro` program (shipped next to
//! Framehand with its model), or else a `kokoro-tts` program (found through
//! `FRAMEHAND_KOKORO`, next to Framehand, or on `PATH`). Its command line can be changed with
//! `FRAMEHAND_KOKORO_ARGS`, a template where `{text_file}`, `{out}`,
//! `{voice}` and `{speed}` are filled in, one argument per space. It runs in
//! `FRAMEHAND_KOKORO_DIR` (where its model files are), or else in its own folder.

use crate::{SpeechError, SpeechResult};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Default arguments for `kokoro-tts <input.txt> <output.wav> --voice V --speed S`.
pub const KOKORO_ARGS: &str = "{text_file} {out} --voice {voice} --speed {speed}";

pub const KOKORO_DEFAULT_VOICE: &str = "af_heart";

/// What to say and how.
pub struct TtsRequest<'a> {
    pub text: &'a str,
    pub voice: &'a str,
    pub speed: f64,
}

/// A speech engine installed on this computer.
pub struct Engine {
    pub name: &'static str,
    pub program: PathBuf,
    pub args: String,
    /// Working folder (the engine looks for its model files there).
    pub dir: Option<PathBuf>,
}

/// The Kokoro engine, if its program can be found.
pub fn kokoro() -> SpeechResult<Engine> {
    let program = framehand_media::find_program("framehand-kokoro", "FRAMEHAND_KOKORO")
        .or_else(|| framehand_media::find_program("kokoro-tts", "FRAMEHAND_KOKORO"))
        .ok_or_else(|| {
            SpeechError::Tts(
                "the Kokoro voice program (framehand-kokoro) was not found next to Framehand; reinstall Framehand, or set FRAMEHAND_KOKORO to a Kokoro program".into(),
            )
        })?;
    let args = std::env::var("FRAMEHAND_KOKORO_ARGS").unwrap_or_else(|_| KOKORO_ARGS.into());
    let dir = std::env::var_os("FRAMEHAND_KOKORO_DIR")
        .map(PathBuf::from)
        .or_else(|| program.parent().map(Path::to_path_buf));
    Ok(Engine {
        name: "kokoro",
        program,
        args,
        dir,
    })
}

/// Pick an engine by name (only `kokoro` for now).
pub fn engine(name: &str) -> SpeechResult<Engine> {
    match name {
        "kokoro" | "" => kokoro(),
        other => Err(SpeechError::Tts(format!(
            "unknown voice engine {other}; available: kokoro"
        ))),
    }
}

fn fill(template: &str, text_file: &Path, out: &Path, req: &TtsRequest) -> Vec<String> {
    template
        .split_whitespace()
        .map(|a| {
            a.replace("{text_file}", &text_file.to_string_lossy())
                .replace("{out}", &out.to_string_lossy())
                .replace("{voice}", req.voice)
                .replace("{speed}", &format!("{}", req.speed))
        })
        .collect()
}

impl Engine {
    /// Speak `req` into the WAV file `out`. The text goes through a file, so
    /// no text ever becomes a command-line switch.
    pub fn speak(&self, req: &TtsRequest, out: &Path) -> SpeechResult<()> {
        if req.text.trim().is_empty() {
            return Err(SpeechError::Tts("nothing to say".into()));
        }
        if !req
            .voice
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(SpeechError::Tts(format!("bad voice name {}", req.voice)));
        }
        // Absolute paths: the engine runs in its own folder.
        let out = &std::path::absolute(out)?;
        let text_file = out.with_extension("txt");
        std::fs::write(&text_file, req.text)?;
        let args = fill(&self.args, &text_file, out, req);
        let mut cmd = Command::new(&self.program);
        cmd.args(&args);
        if let Some(d) = &self.dir {
            cmd.current_dir(d);
        }
        let result = cmd.output();
        let _ = std::fs::remove_file(&text_file);
        let o = result?;
        if !o.status.success() || !out.is_file() {
            return Err(SpeechError::Tts(format!(
                "{} failed: {}",
                self.name,
                String::from_utf8_lossy(&o.stderr).trim()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_fills_each_argument() {
        let req = TtsRequest {
            text: "hi",
            voice: "af_heart",
            speed: 1.1,
        };
        let a = fill(KOKORO_ARGS, Path::new("in.txt"), Path::new("out.wav"), &req);
        assert_eq!(
            a,
            ["in.txt", "out.wav", "--voice", "af_heart", "--speed", "1.1"]
        );
    }
}
