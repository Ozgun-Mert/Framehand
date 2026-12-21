use crate::sidecar::ts;
use crate::{MediaError, MediaResult, Sidecar};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// One piece of audio placed on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioPiece {
    pub path: PathBuf,
    /// Where to start reading in the source.
    pub source_secs: f64,
    /// Where it starts on the timeline.
    pub at_secs: f64,
    pub duration_secs: f64,
    /// Linear gain.
    pub gain: f64,
}

/// Mix pieces into one 16-bit stereo WAV of exactly `total_secs`.
/// Silence where nothing plays. Mixing (not normalizing) keeps levels as set.
pub fn mix_audio(
    sc: &Sidecar,
    pieces: &[AudioPiece],
    total_secs: f64,
    sample_rate: u32,
    out: &Path,
) -> MediaResult<()> {
    let mut args: Vec<OsString> = vec!["-y".into()];
    // Input 0: silence bed that fixes the length.
    args.extend(["-f", "lavfi", "-t"].map(OsString::from));
    args.push(ts(total_secs).into());
    args.extend([
        "-i".into(),
        format!("anullsrc=r={sample_rate}:cl=stereo").into(),
    ]);
    for p in pieces {
        args.extend([
            "-ss".into(),
            ts(p.source_secs).into(),
            "-t".into(),
            ts(p.duration_secs).into(),
            "-i".into(),
        ]);
        args.push(p.path.clone().into_os_string());
    }
    let mut graph = String::new();
    let mut labels = vec!["[0:a]".to_string()];
    for (i, p) in pieces.iter().enumerate() {
        let delay_ms = (p.at_secs * 1000.0).round().max(0.0) as i64;
        graph.push_str(&format!(
            "[{n}:a]aresample={sample_rate},aformat=channel_layouts=stereo,volume={g:.6},adelay={d}|{d}[a{i}];",
            n = i + 1,
            g = p.gain,
            d = delay_ms
        ));
        labels.push(format!("[a{i}]"));
    }
    graph.push_str(&format!(
        "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0,atrim=0:{},asetpts=N/SR/TB[out]",
        labels.join(""),
        labels.len(),
        ts(total_secs)
    ));
    args.extend([
        "-filter_complex".into(),
        graph.into(),
        "-map".into(),
        "[out]".into(),
    ]);
    args.extend([
        "-ar".into(),
        sample_rate.to_string().into(),
        "-c:a".into(),
        "pcm_s16le".into(),
    ]);
    args.push(out.as_os_str().to_owned());
    let refs: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_os_str()).collect();
    sc.run_ffmpeg(&refs)
}

/// Peak levels (0..=1) of a file's audio in `buckets` equal slices, for waveforms.
pub fn peaks(
    sc: &Sidecar,
    path: &Path,
    buckets: usize,
    duration_secs: f64,
) -> MediaResult<Vec<f32>> {
    if buckets == 0 || duration_secs <= 0.0 {
        return Ok(vec![]);
    }
    // 8 kHz mono float is plenty for drawing.
    let rate = 8000.0;
    let mut child = sc
        .ffmpeg()
        .arg("-i")
        .arg(path)
        .args([
            "-map", "0:a:0", "-ac", "1", "-ar", "8000", "-f", "f32le", "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut bytes = vec![];
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_end(&mut bytes)?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    let samples: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    let per = ((duration_secs * rate) / buckets as f64).max(1.0);
    Ok((0..buckets)
        .map(|b| {
            let s = (b as f64 * per) as usize;
            let e = (((b + 1) as f64 * per) as usize).min(samples.len());
            samples
                .get(s..e)
                .map(|w| w.iter().fold(0f32, |m, v| m.max(v.abs())))
                .unwrap_or(0.0)
                .min(1.0)
        })
        .collect())
}

/// Silent stretches `(start, end)` in seconds of the source, between
/// `from_secs` and `from_secs + duration_secs`. Uses FFmpeg's silencedetect.
pub fn detect_silences(
    sc: &Sidecar,
    path: &Path,
    from_secs: f64,
    duration_secs: f64,
    noise_db: f64,
    min_secs: f64,
) -> MediaResult<Vec<(f64, f64)>> {
    let out = sc
        .command(&sc.ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "info",
            "-ss",
            &ts(from_secs),
            "-t",
            &ts(duration_secs),
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-af",
            &format!("silencedetect=n={noise_db}dB:d={min_secs}"),
            "-f",
            "null",
            "-",
        ])
        .output()?;
    if !out.status.success() {
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    let text = String::from_utf8_lossy(&out.stderr);
    let num = |line: &str, key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split_whitespace()
            .next()?
            .trim_end_matches('|')
            .parse()
            .ok()
    };
    let mut spans = vec![];
    let mut start: Option<f64> = None;
    for line in text.lines() {
        if let Some(s) = num(line, "silence_start: ") {
            start = Some(s.max(0.0));
        } else if let Some(e) = num(line, "silence_end: ") {
            spans.push((start.take().unwrap_or(0.0) + from_secs, e + from_secs));
        }
    }
    if let Some(s) = start {
        spans.push((s + from_secs, from_secs + duration_secs));
    }
    Ok(spans)
}
