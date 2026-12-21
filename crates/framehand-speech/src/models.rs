//! Where speech models live, and the whisper model download on first use.
//!
//! Folder: `FRAMEHAND_MODELS_DIR` if set, else `%LOCALAPPDATA%\Framehand\models`
//! on Windows, `$XDG_DATA_HOME/framehand/models` or
//! `~/.local/share/framehand/models` elsewhere. A model file you put there
//! yourself is used as is.

use crate::{SpeechError, SpeechResult};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The whisper model used by default: multilingual "base", about 148 MB.
pub const DEFAULT_WHISPER_MODEL: &str = "ggml-base.bin";

const WHISPER_MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";

pub fn models_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FRAMEHAND_MODELS_DIR") {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(d).join("Framehand").join("models");
        }
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(d).join("framehand").join("models");
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local")
        .join("share")
        .join("framehand")
        .join("models")
}

/// Only plain whisper.cpp model names, so a name can't point elsewhere.
fn check_name(name: &str) -> SpeechResult<()> {
    let ok = name.starts_with("ggml-")
        && name.ends_with(".bin")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
    if ok {
        Ok(())
    } else {
        Err(SpeechError::Download(format!(
            "not a whisper model name: {name}"
        )))
    }
}

/// A whisper.cpp model file starts with the bytes "lmgg" (ggml, little endian).
fn looks_like_model(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == b"lmgg"
}

/// The path of a whisper model, downloading it the first time it is needed.
/// `progress(done, total)` is called while downloading.
pub fn whisper_model(
    name: &str,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> SpeechResult<PathBuf> {
    check_name(name)?;
    let dir = models_dir();
    let path = dir.join(name);
    if path.is_file() && looks_like_model(&path) {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir)?;
    let url = format!("{WHISPER_MODEL_URL}{name}");
    // The system's TLS (SChannel on Windows) and its own root certificates.
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).build().into();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| SpeechError::Download(format!("{url}: {e}")))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let tmp = path.with_extension("part");
    let mut out = std::fs::File::create(&tmp)?;
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| SpeechError::Download(e.to_string()))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    out.flush()?;
    drop(out);
    if total.is_some_and(|t| t != done) || !looks_like_model(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(SpeechError::Download(format!(
            "{name} did not download completely or is not a whisper model"
        )));
    }
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        assert!(check_name("ggml-base.bin").is_ok());
        assert!(check_name("ggml-large-v3-turbo.bin").is_ok());
        assert!(check_name("../evil.bin").is_err());
        assert!(check_name("ggml-base.bin?x=1").is_err());
    }
}
