//! Framehand's Kokoro voice (plan section 9): text to speech with the
//! Kokoro-82M model (Apache-2.0) on ONNX Runtime, run as its own program so
//! Framehand never links the GPL espeak-ng phonemizer (RULES 18, 19).
//!
//! Text goes through `espeak-ng` (a separate GPL program shipped beside this
//! one) to get IPA phonemes, which are mapped to the model's tokens. The
//! voice is a style vector picked by the number of tokens.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub type Res<T> = Result<T, String>;

pub const SAMPLE_RATE: u32 = 24_000;
/// The model takes at most 510 tokens between the two padding tokens.
pub const MAX_TOKENS: usize = 510;

/// Where the model, voices, ONNX Runtime and espeak-ng live.
#[derive(Debug, Clone)]
pub struct Assets {
    pub model: PathBuf,
    pub vocab: PathBuf,
    pub voices: PathBuf,
    pub onnxruntime: PathBuf,
    pub espeak: PathBuf,
    pub espeak_data: Option<PathBuf>,
}

#[cfg(windows)]
const ORT_LIB: &str = "onnxruntime.dll";
#[cfg(target_os = "macos")]
const ORT_LIB: &str = "libonnxruntime.dylib";
#[cfg(all(not(windows), not(target_os = "macos")))]
const ORT_LIB: &str = "libonnxruntime.so";

#[cfg(windows)]
const ESPEAK: &str = "espeak-ng.exe";
#[cfg(not(windows))]
const ESPEAK: &str = "espeak-ng";

impl Assets {
    /// `FRAMEHAND_KOKORO_DIR`, else the `kokoro` folder next to this
    /// program. espeak-ng is in `espeak-ng/` there, or on PATH.
    pub fn locate() -> Res<Self> {
        let dir = match std::env::var_os("FRAMEHAND_KOKORO_DIR") {
            Some(d) => PathBuf::from(d),
            None => std::env::current_exe()
                .map_err(|e| e.to_string())?
                .parent()
                .ok_or("no program folder")?
                .join("kokoro"),
        };
        Self::in_dir(&dir)
    }

    pub fn in_dir(dir: &Path) -> Res<Self> {
        let need = |p: PathBuf| -> Res<PathBuf> {
            if p.exists() {
                Ok(p)
            } else {
                Err(format!("Kokoro is missing {}", p.display()))
            }
        };
        let local_espeak = dir.join("espeak-ng").join(ESPEAK);
        let espeak = if local_espeak.is_file() {
            local_espeak
        } else {
            which(ESPEAK).ok_or_else(|| {
                format!(
                    "espeak-ng not found in {} or on PATH",
                    dir.join("espeak-ng").display()
                )
            })?
        };
        let data = dir.join("espeak-ng").join("espeak-ng-data");
        Ok(Self {
            model: need(dir.join("model.onnx"))?,
            vocab: need(dir.join("tokenizer.json"))?,
            voices: need(dir.join("voices"))?,
            onnxruntime: std::env::var_os("ORT_DYLIB_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.join(ORT_LIB)),
            espeak,
            espeak_data: data.is_dir().then_some(data),
        })
    }
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// espeak-ng voice for a Kokoro voice name (`af_heart` is American English).
pub fn language(voice: &str) -> Res<&'static str> {
    Ok(match voice.chars().next() {
        Some('a') => "en-us",
        Some('b') => "en-gb",
        Some('e') => "es",
        Some('f') => "fr-fr",
        Some('h') => "hi",
        Some('i') => "it",
        Some('p') => "pt-br",
        _ => {
            return Err(format!(
                "voice {voice}: this build speaks English, Spanish, French, Hindi, Italian and Portuguese voices (names starting a, b, e, f, h, i, p)"
            ))
        }
    })
}

/// Pieces of text with the punctuation that ends them, so pauses survive
/// phonemizing (espeak drops punctuation).
pub fn segments(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in text.chars() {
        if matches!(c, '.' | ',' | '!' | '?' | ';' | ':' | '—' | '…' | '\n') {
            let punct = if c == '\n' {
                String::new()
            } else {
                c.to_string()
            };
            if !cur.trim().is_empty() || !punct.is_empty() {
                out.push((cur.trim().to_string(), punct));
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push((cur.trim().to_string(), String::new()));
    }
    out
}

/// IPA for one piece of text.
pub fn espeak(assets: &Assets, lang: &str, text: &str) -> Res<String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let mut cmd = Command::new(&assets.espeak);
    cmd.args(["-q", "--ipa", "-b", "1", "-v", lang]);
    if let Some(d) = &assets.espeak_data {
        // espeak-ng wants the folder that holds espeak-ng-data.
        cmd.arg(format!("--path={}", d.parent().unwrap_or(d).display()));
    }
    // The text goes in on stdin, never as an argument, so text that starts
    // with "-" can't be read as an espeak-ng option (such as -w <file>).
    cmd.arg("--stdin");
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().map_err(|e| format!("espeak-ng: {e}"))?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().ok_or("espeak-ng: no stdin")?;
        stdin
            .write_all(text.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .map_err(|e| format!("espeak-ng: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("espeak-ng: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "espeak-ng failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" "))
}

/// The same clean-up Kokoro's own pipeline does on espeak output.
pub fn tidy(ps: &str, lang: &str) -> String {
    let mut s = ps
        .replace("kəkˈoːɹoʊ", "kˈoʊkəɹoʊ")
        .replace("kəkˈɔːɹəʊ", "kˈəʊkəɹəʊ")
        .replace('ʲ', "j")
        .replace('r', "ɹ")
        .replace('x', "k")
        .replace('ɬ', "l");
    if lang == "en-us" {
        s = s.replace("nˈaɪnti", "nˈaɪndi");
    }
    s
}

/// The model's symbol table (`tokenizer.json` with `model.vocab`, or a
/// `config.json` with `vocab`).
pub fn load_vocab(path: &Path) -> Res<HashMap<char, i64>> {
    let v: serde_json::Value = serde_json::from_slice(
        &std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let table = v["model"]["vocab"]
        .as_object()
        .or(v["vocab"].as_object())
        .ok_or_else(|| format!("{}: no vocab", path.display()))?;
    let mut out = HashMap::new();
    for (k, id) in table {
        let mut chars = k.chars();
        if let (Some(c), None, Some(id)) = (chars.next(), chars.next(), id.as_i64()) {
            out.insert(c, id);
        }
    }
    Ok(out)
}

pub fn tokens(ps: &str, vocab: &HashMap<char, i64>) -> Vec<i64> {
    ps.chars().filter_map(|c| vocab.get(&c).copied()).collect()
}

/// Phonemes for the whole text, split into model-sized chunks of tokens.
pub fn chunks(
    pieces: &[(String, String)],
    vocab: &HashMap<char, i64>,
    mut ipa: impl FnMut(&str) -> Res<String>,
) -> Res<Vec<Vec<i64>>> {
    let mut out: Vec<Vec<i64>> = vec![];
    let mut cur: Vec<i64> = vec![];
    for (text, punct) in pieces {
        let ps = format!("{}{}", ipa(text)?, punct);
        let mut t = tokens(&ps, vocab);
        if let Some(&space) = vocab.get(&' ') {
            t.push(space);
        }
        if cur.len() + t.len() > MAX_TOKENS && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        // A single piece longer than the model takes is cut.
        for part in t.chunks(MAX_TOKENS) {
            if cur.len() + part.len() > MAX_TOKENS {
                out.push(std::mem::take(&mut cur));
            }
            cur.extend_from_slice(part);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// A voice file: style vectors of 256 floats, one per token count.
pub fn load_voice(dir: &Path, name: &str) -> Res<Vec<[f32; 256]>> {
    if name.is_empty() || name.contains(['/', '\\', '.']) {
        return Err(format!("bad voice name {name:?}"));
    }
    let p = dir.join(format!("{name}.bin"));
    let bytes = std::fs::read(&p).map_err(|_| {
        let mut have: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        e.file_name()
                            .to_str()
                            .and_then(|n| n.strip_suffix(".bin"))
                            .map(String::from)
                    })
                    .collect()
            })
            .unwrap_or_default();
        have.sort();
        format!("no voice {name} (have: {})", have.join(", "))
    })?;
    if bytes.len() % (256 * 4) != 0 || bytes.is_empty() {
        return Err(format!("{}: not a Kokoro voice file", p.display()));
    }
    Ok(bytes
        .as_chunks::<1024>()
        .0
        .iter()
        .map(|row| {
            let mut v = [0f32; 256];
            for (i, b) in row.as_chunks::<4>().0.iter().enumerate() {
                v[i] = f32::from_le_bytes(*b);
            }
            v
        })
        .collect())
}

/// 16-bit mono WAV.
pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Res<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

/// Speak `text` with `voice` at `speed` into a WAV file.
pub fn speak(assets: &Assets, text: &str, voice: &str, speed: f32, out: &Path) -> Res<()> {
    use ort::session::Session;
    use ort::value::Tensor;
    let lang = language(voice)?;
    let vocab = load_vocab(&assets.vocab)?;
    let styles = load_voice(&assets.voices, voice)?;
    let pieces = segments(text);
    let chunks = chunks(&pieces, &vocab, |t| {
        Ok(tidy(&espeak(assets, lang, t)?, lang))
    })?;
    if chunks.is_empty() {
        return Err("nothing to say".into());
    }
    let env = ort::init_from(&assets.onnxruntime)
        .map_err(|e| format!("ONNX Runtime ({}): {e}", assets.onnxruntime.display()))?
        .with_name("framehand-kokoro")
        .build()
        .map_err(|e| format!("ONNX Runtime: {e}"))?;
    let mut session = Session::builder(&env)
        .and_then(|mut b| b.commit_from_file(&assets.model))
        .map_err(|e| format!("Kokoro model: {e}"))?;
    let names: Vec<String> = session
        .inputs()
        .iter()
        .map(|i| i.name().to_string())
        .collect();
    let pick = |want: &[&str]| {
        names
            .iter()
            .find(|n| want.iter().any(|w| n.contains(w)))
            .cloned()
    };
    let ids_name = pick(&["input_ids", "tokens"]).ok_or("model has no token input")?;
    let style_name = pick(&["style"]).ok_or("model has no style input")?;
    let speed_name = pick(&["speed"]).ok_or("model has no speed input")?;
    let mut audio: Vec<f32> = vec![];
    for t in chunks {
        let style = styles[t.len().min(styles.len() - 1)];
        let mut ids = Vec::with_capacity(t.len() + 2);
        ids.push(0i64);
        ids.extend_from_slice(&t);
        ids.push(0);
        let n = ids.len();
        let inputs = ort::inputs![
            ids_name.as_str() => Tensor::from_array(([1usize, n], ids)).map_err(|e| e.to_string())?,
            style_name.as_str() => Tensor::from_array(([1usize, 256], style.to_vec())).map_err(|e| e.to_string())?,
            speed_name.as_str() => Tensor::from_array(([1usize], vec![speed])).map_err(|e| e.to_string())?,
        ];
        let outputs = session.run(inputs).map_err(|e| format!("Kokoro: {e}"))?;
        let (_, wave) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        audio.extend_from_slice(wave);
        // A short breath between chunks.
        audio.extend(std::iter::repeat_n(0.0, (SAMPLE_RATE / 20) as usize));
    }
    write_wav(out, &audio, SAMPLE_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_keep_punctuation() {
        let s = segments("Hello, world. How are you?\nFine");
        assert_eq!(
            s,
            vec![
                ("Hello".into(), ",".into()),
                ("world".into(), ".".into()),
                ("How are you".into(), "?".into()),
                ("Fine".into(), String::new()),
            ]
        );
    }

    #[test]
    fn tidy_and_tokens() {
        assert_eq!(tidy("ɹˈɛd rʲ", "en-us"), "ɹˈɛd ɹj");
        let vocab: HashMap<char, i64> = [('h', 1), ('i', 2), (' ', 3), ('!', 4)]
            .into_iter()
            .collect();
        assert_eq!(tokens("hi!? h", &vocab), vec![1, 2, 4, 3, 1]);
        let pieces = vec![
            ("hi".to_string(), "!".to_string()),
            ("hi".into(), String::new()),
        ];
        let c = chunks(&pieces, &vocab, |t| Ok(t.to_string())).unwrap();
        assert_eq!(c, vec![vec![1, 2, 4, 3, 1, 2, 3]]);
        // Long text splits into model-sized chunks.
        let long: Vec<(String, String)> = (0..400)
            .map(|_| ("hi".to_string(), "!".to_string()))
            .collect();
        let c = chunks(&long, &vocab, |t| Ok(t.to_string())).unwrap();
        assert!(c.len() >= 3 && c.iter().all(|x| x.len() <= MAX_TOKENS));
    }

    #[test]
    fn voices_vocab_and_wav() {
        let d = tempfile::tempdir().unwrap();
        let mut bytes = vec![];
        for row in 0..3 {
            for i in 0..256 {
                bytes.extend_from_slice(&((row * 1000 + i) as f32).to_le_bytes());
            }
        }
        std::fs::write(d.path().join("af_test.bin"), bytes).unwrap();
        let v = load_voice(d.path(), "af_test").unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[2][5], 2005.0);
        assert!(load_voice(d.path(), "../x").is_err());
        assert!(load_voice(d.path(), "af_nope")
            .unwrap_err()
            .contains("af_test"));
        std::fs::write(
            d.path().join("tokenizer.json"),
            r#"{"model": {"vocab": {"a": 43, "ˈ": 156, "$": 0}}}"#,
        )
        .unwrap();
        let vocab = load_vocab(&d.path().join("tokenizer.json")).unwrap();
        assert_eq!(vocab[&'ˈ'], 156);
        let w = d.path().join("x.wav");
        write_wav(&w, &[0.0, 0.5, -1.0], SAMPLE_RATE).unwrap();
        let b = std::fs::read(&w).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(b.len(), 44 + 6);
        assert_eq!(language("bf_emma").unwrap(), "en-gb");
        assert!(language("zf_xiaobei").is_err());
    }
}
