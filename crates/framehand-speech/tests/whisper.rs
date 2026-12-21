//! Speech-to-text end to end: the model downloads on first use, then a known
//! recording is transcribed with timestamps. Needs the network and a speech
//! sample, so it runs only when FRAMEHAND_TEST_SPEECH_WAV points to one (CI
//! uses whisper.cpp's jfk.wav with the small "tiny" model).

use framehand_speech::{models, stt};

#[test]
fn transcribes_a_known_recording() {
    let Some(wav) = std::env::var_os("FRAMEHAND_TEST_SPEECH_WAV") else {
        eprintln!("FRAMEHAND_TEST_SPEECH_WAV not set; skipping");
        return;
    };
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let name = std::env::var("FRAMEHAND_WHISPER_MODEL").unwrap_or_else(|_| "ggml-tiny.bin".into());
    let mut last = 0;
    let model = models::whisper_model(&name, &mut |done, _| last = done).unwrap();
    eprintln!(
        "model at {} ({} bytes downloaded now)",
        model.display(),
        last
    );
    // A second call finds it without downloading.
    let mut again = 0;
    models::whisper_model(&name, &mut |d, _| again = d).unwrap();
    assert_eq!(again, 0);

    let t = stt::transcribe(
        &sc,
        &model,
        std::path::Path::new(&wav),
        None,
        &stt::SttOptions {
            language: Some("en"),
            ..Default::default()
        },
    )
    .unwrap();
    let text = t.text().to_lowercase();
    eprintln!("{text}");
    assert!(text.contains("ask not what your country"), "{text}");
    assert!(t.segments.len() >= 2, "short caption lines expected");
    assert!(t
        .segments
        .iter()
        .all(|s| s.end >= s.start && s.text.len() <= 60));
    assert!(t.segments.windows(2).all(|w| w[1].start >= w[0].start));
}
