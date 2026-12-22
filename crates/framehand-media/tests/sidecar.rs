//! Needs ffmpeg/ffprobe (skipped with a message when they're missing).
use framehand_core::media::MediaKind;
use framehand_core::Rational;
use framehand_media::*;
use std::path::Path;

/// Test frame whose top band encodes `index` in 12 binary cells.
fn coded_frame(w: u32, h: u32, index: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let px = if y < h / 4 {
                let cell = x * 12 / w;
                if (index >> (11 - cell)) & 1 == 1 {
                    [255, 255, 255]
                } else {
                    [0, 0, 0]
                }
            } else {
                [((x * 3 + index) % 256) as u8, (y * 255 / h) as u8, 90]
            };
            buf[i..i + 3].copy_from_slice(&px);
            buf[i + 3] = 255;
        }
    }
    buf
}

fn read_index(img: &RgbaImage) -> u32 {
    let y = img.height / 8;
    (0..12).fold(0, |acc, cell| {
        let x = cell * img.width / 12 + img.width / 24;
        let i = ((y * img.width + x) * 4) as usize;
        acc << 1 | u32::from(img.data[i] > 127)
    })
}

fn make_clip(sc: &Sidecar, dir: &Path) -> std::path::PathBuf {
    let tone = dir.join("tone.wav");
    std::process::Command::new(&sc.ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-ac",
            "2",
        ])
        .arg(&tone)
        .status()
        .unwrap();
    let out = dir.join("coded.mp4");
    let mut enc = Encoder::start(
        sc,
        &out,
        (320, 180),
        Rational::fps(25),
        Preset::H264,
        Some(&tone),
    )
    .unwrap();
    for i in 0..60 {
        enc.push(&coded_frame(320, 180, i)).unwrap();
    }
    enc.finish().unwrap()
}

#[test]
fn probe_decode_and_read_sequentially() {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let clip = make_clip(&sc, dir.path());
    let p = probe(&sc, &clip).unwrap();
    assert_eq!(p.kind, MediaKind::Video);
    assert_eq!((p.info.width, p.info.height), (Some(320), Some(180)));
    assert_eq!(p.info.fps, Some(Rational::fps(25)));
    assert!(p.info.has_audio());
    assert!((p.info.duration_secs.unwrap() - 2.4).abs() < 0.1);

    let rate = Rational::fps(25);
    for i in [0, 1, 17, 30, 59] {
        let f = decode_frame(&sc, &clip, i, rate, (320, 180)).unwrap();
        assert_eq!(read_index(&f), i as u32, "single decode of {i}");
    }
    // Sequential reads (export path) return exactly what single decodes
    // (preview path) return, including repeats, skips and going back.
    let mut r = FrameReader::new(&sc, &clip, rate, (320, 180));
    for i in [0, 1, 1, 2, 5, 40, 41, 10, 59, 80] {
        let seq = r.frame(i).unwrap().clone();
        let expect = i.min(59);
        assert_eq!(read_index(&seq), expect as u32, "sequential {i}");
        let single = decode_frame(&sc, &clip, expect, rate, (320, 180)).unwrap();
        assert_eq!(seq.data, single.data, "frame {i} must match bit for bit");
    }
}

#[test]
fn audio_thumbs_and_proxy() {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let clip = make_clip(&sc, dir.path());
    let mix = dir.path().join("mix.wav");
    mix_audio(
        &sc,
        &[
            AudioPiece {
                path: clip.clone(),
                source_secs: 0.5,
                at_secs: 1.0,
                duration_secs: 1.0,
                gain: 0.5,
                envelope: vec![],
            },
            AudioPiece {
                path: clip.clone(),
                source_secs: 0.0,
                at_secs: 3.0,
                duration_secs: 0.5,
                gain: 1.0,
                envelope: vec![],
            },
        ],
        4.0,
        48_000,
        &mix,
    )
    .unwrap();
    let m = probe(&sc, &mix).unwrap();
    assert_eq!(m.kind, MediaKind::Audio);
    assert!(
        (m.info.duration_secs.unwrap() - 4.0).abs() < 0.02,
        "{:?}",
        m.info.duration_secs
    );
    let pk = peaks(&sc, &mix, 8, 4.0).unwrap();
    assert_eq!(pk.len(), 8);
    assert!(pk[0] < 0.01, "silence first: {pk:?}");
    // lavfi's sine is at 1/8 amplitude: full gain ≈ 0.125, half ≈ 0.0625.
    assert!((pk[2] - 0.0625).abs() < 0.01, "half gain tone: {pk:?}");
    assert!((pk[6] - 0.125).abs() < 0.01, "full gain tone: {pk:?}");

    // A gain envelope (volume keyframes, ducking): full, down to 0.25, back.
    let ducked = dir.path().join("ducked.wav");
    mix_audio(
        &sc,
        &[AudioPiece {
            path: clip.clone(),
            source_secs: 0.0,
            at_secs: 0.0,
            duration_secs: 2.4,
            gain: 1.0,
            envelope: vec![(0.0, 1.0), (0.5, 1.0), (0.6, 0.25), (1.4, 0.25), (1.5, 1.0)],
        }],
        2.4,
        48_000,
        &ducked,
    )
    .unwrap();
    let pk = peaks(&sc, &ducked, 12, 2.4).unwrap();
    assert!((pk[1] - 0.125).abs() < 0.01, "before the duck: {pk:?}");
    assert!(
        (pk[5] - 0.03125).abs() < 0.008,
        "ducked to a quarter: {pk:?}"
    );
    assert!((pk[9] - 0.125).abs() < 0.01, "after the duck: {pk:?}");
    let l = framehand_media::loudness(&sc, &ducked).unwrap();
    assert!(l.integrated_lufs < -10.0 && l.true_peak_db < 0.0, "{l:?}");

    let thumb = dir.path().join("t.jpg");
    thumbnail(&sc, &clip, 1.0, 160, &thumb).unwrap();
    assert!(thumb.metadata().unwrap().len() > 0);
    let sheet = dir.path().join("sheet.jpg");
    contact_sheet(&sc, &clip, 2.4, 3, 2, 120, &sheet).unwrap();
    let s = probe(&sc, &sheet).unwrap();
    assert_eq!(s.kind, MediaKind::Image);
    assert_eq!(s.info.width, Some(360));
    let proxy = dir.path().join("proxy.mp4");
    make_proxy(&sc, &clip, Rational::fps(25), 90, &proxy).unwrap();
    assert_eq!(probe(&sc, &proxy).unwrap().info.height, Some(90));
}

#[test]
fn lossless_round_trip_is_exact() {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("l.mkv");
    let mut enc = Encoder::start(
        &sc,
        &out,
        (64, 36),
        Rational::new(30000, 1001),
        Preset::Lossless,
        None,
    )
    .unwrap();
    let frames: Vec<Vec<u8>> = (0..5).map(|i| coded_frame(64, 36, i)).collect();
    for f in &frames {
        enc.push(f).unwrap();
    }
    enc.finish().unwrap();
    let mut r = FrameReader::new(&sc, &out, Rational::new(30000, 1001), (64, 36));
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(&r.frame(i as i64).unwrap().data, f);
    }
}

/// M8 platform presets: a quiet mix is brought to -14 LUFS; silence is left.
#[test]
fn loudness_is_brought_to_the_platform_level() {
    let Ok(sc) = Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("quiet.wav");
    let ok = sc
        .command(&sc.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=6:sample_rate=48000,volume=0.03",
            "-ac",
            "2",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&wav)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let before = loudness(&sc, &wav).unwrap().integrated_lufs;
    assert!(before < -25.0, "{before}");
    let n = normalize_loudness(&sc, &wav, -14.0, -1.0, 48_000)
        .unwrap()
        .unwrap();
    assert!((n.before - before).abs() < 1.5, "{n:?} vs {before}");
    let after = loudness(&sc, &wav).unwrap();
    assert!((after.integrated_lufs + 14.0).abs() < 1.0, "{after:?}");
    assert!(after.true_peak_db <= -0.5, "{after:?}");

    let silent = dir.path().join("silent.wav");
    sc.command(&sc.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "3",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&silent)
        .status()
        .unwrap();
    assert!(normalize_loudness(&sc, &silent, -14.0, -1.0, 48_000)
        .unwrap()
        .is_none());
}
