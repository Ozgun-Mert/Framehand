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
    /// Gain changes over the piece: (seconds from the piece's start, linear
    /// gain), sorted. Linear between points; empty means `gain` throughout.
    pub envelope: Vec<(f64, f64)>,
}

/// An FFmpeg `volume` expression for a gain envelope (t = seconds).
fn envelope_expr(points: &[(f64, f64)]) -> String {
    let mut expr = format!("{:.6}", points.last().map(|p| p.1).unwrap_or(1.0));
    for w in points.windows(2).rev() {
        let ((t0, g0), (t1, g1)) = (w[0], w[1]);
        let seg = if (t1 - t0).abs() < 1e-9 {
            format!("{g1:.6}")
        } else {
            format!("{g0:.6}+({g1:.6}-{g0:.6})*(t-{t0:.6})/({t1:.6}-{t0:.6})")
        };
        expr = format!("if(lt(t,{t1:.6}),{seg},{expr})");
    }
    if let Some((t0, g0)) = points.first() {
        expr = format!("if(lt(t,{t0:.6}),{g0:.6},{expr})");
    }
    expr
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
        let volume = if p.envelope.len() >= 2 {
            format!("volume='{}':eval=frame", envelope_expr(&p.envelope))
        } else {
            format!(
                "volume={:.6}",
                p.envelope.first().map(|e| e.1).unwrap_or(p.gain)
            )
        };
        graph.push_str(&format!(
            "[{n}:a]aresample={sample_rate},aformat=channel_layouts=stereo,asetpts=N/SR/TB,{volume},adelay={d}|{d}[a{i}];",
            n = i + 1,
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

/// Loudness of a file (EBU R128): integrated LUFS and true peak in dBTP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    pub integrated_lufs: f64,
    pub true_peak_db: f64,
}

pub fn loudness(sc: &Sidecar, path: &Path) -> MediaResult<Loudness> {
    let out = sc
        .command(&sc.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-v", "info", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-af",
            "ebur128=peak=true:framelog=quiet",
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
    // The summary comes last: "I: -16.2 LUFS" ... "Peak: -1.3 dBFS".
    let summary = &text[text.rfind("Summary:").unwrap_or(0)..];
    let find = |key: &str| -> Option<f64> {
        let line = summary.lines().find(|l| l.trim_start().starts_with(key))?;
        let rest = line.trim_start()[key.len()..].trim();
        let num = rest.split_whitespace().next()?;
        if num.contains("inf") {
            return Some(f64::NEG_INFINITY);
        }
        num.parse().ok()
    };
    match (find("I:"), find("Peak:")) {
        (Some(i), Some(p)) => Ok(Loudness {
            integrated_lufs: i,
            true_peak_db: p,
        }),
        _ => Err(MediaError::Invalid(
            "could not read the loudness summary".into(),
        )),
    }
}

/// Mono float samples of a file's audio at `rate` Hz (for speech-to-text and
/// lip-sync). `range` is (start, length) in seconds; None reads it all.
pub fn decode_audio_mono(
    sc: &Sidecar,
    path: &Path,
    range: Option<(f64, f64)>,
    rate: u32,
) -> MediaResult<Vec<f32>> {
    let mut c = sc.ffmpeg();
    if let Some((from, len)) = range {
        c.args(["-ss", &ts(from), "-t", &ts(len)]);
    }
    let rate = rate.to_string();
    let out = c
        .arg("-i")
        .arg(path)
        .args([
            "-map", "0:a:0", "-ac", "1", "-ar", &rate, "-f", "f32le", "pipe:1",
        ])
        .output()?;
    if !out.status.success() {
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    Ok(out
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

#[cfg(test)]
mod envelope_tests {
    use super::envelope_expr;

    #[test]
    fn piecewise_linear() {
        let e = envelope_expr(&[(0.0, 1.0), (1.0, 0.25), (2.0, 0.25), (2.5, 1.0)]);
        assert!(
            e.starts_with("if(lt(t,0.000000),1.000000,if(lt(t,1.000000),"),
            "{e}"
        );
        assert!(e.ends_with("1.000000))))"), "{e}");
    }
}

/// What a loudness pass measured and did (EBU R128).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Normalized {
    /// Integrated loudness before, in LUFS.
    pub before: f64,
    /// The target it was brought to, in LUFS.
    pub target: f64,
}

fn loudnorm_json(stderr: &str) -> Option<serde_json::Value> {
    let start = stderr.rfind('{')?;
    let end = stderr[start..].find('}')? + start + 1;
    serde_json::from_str(&stderr[start..end]).ok()
}

/// Bring a WAV file to `target` LUFS integrated with peaks under
/// `true_peak` dBTP, in place (two-pass loudnorm, linear when possible, so
/// the mix's own dynamics stay). Silence is left alone (returns None).
pub fn normalize_loudness(
    sc: &Sidecar,
    path: &Path,
    target: f64,
    true_peak: f64,
    sample_rate: u32,
) -> MediaResult<Option<Normalized>> {
    let filter = format!("loudnorm=I={target}:TP={true_peak}:LRA=11:print_format=json");
    let out = sc
        .command(&sc.ffmpeg)
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", &filter, "-f", "null", "-"])
        .output()?;
    if !out.status.success() {
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let m =
        loudnorm_json(&stderr).ok_or_else(|| MediaError::Invalid("no loudness reading".into()))?;
    let num = |k: &str| m[k].as_str().and_then(|v| v.trim().parse::<f64>().ok());
    let (Some(i), Some(tp), Some(lra), Some(thresh), Some(offset)) = (
        num("input_i"),
        num("input_tp"),
        num("input_lra"),
        num("input_thresh"),
        num("target_offset"),
    ) else {
        // -inf: nothing but silence.
        return Ok(None);
    };
    if !i.is_finite() || i < -70.0 {
        return Ok(None);
    }
    let filter = format!(
        "loudnorm=I={target}:TP={true_peak}:LRA=11:measured_I={i}:measured_TP={tp}:measured_LRA={lra}:measured_thresh={thresh}:offset={offset}:linear=true"
    );
    let tmp = path.with_extension("norm.wav");
    let out = sc
        .command(&sc.ffmpeg)
        .args(["-hide_banner", "-nostats", "-y", "-i"])
        .arg(path)
        .args([
            "-af",
            &filter,
            "-ar",
            &sample_rate.to_string(),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&tmp)
        .output()?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(MediaError::Tool {
            tool: "ffmpeg",
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        });
    }
    std::fs::rename(&tmp, path)?;
    Ok(Some(Normalized { before: i, target }))
}
