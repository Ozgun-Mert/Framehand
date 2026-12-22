//! The bundled voice speaks. Needs the model and helpers that
//! packaging/fetch-kokoro.sh fetches; set FRAMEHAND_KOKORO_DIR to them.

#[test]
fn says_hello() {
    let Ok(assets) = framehand_kokoro::Assets::locate() else {
        eprintln!("Kokoro files not found (set FRAMEHAND_KOKORO_DIR); skipping");
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("hello.wav");
    framehand_kokoro::speak(
        &assets,
        "Hello from Framehand. This is a test.",
        "af_heart",
        1.0,
        &out,
    )
    .unwrap();
    let b = std::fs::read(&out).unwrap();
    let samples: Vec<i16> = b[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c))
        .collect();
    let secs = samples.len() as f64 / framehand_kokoro::SAMPLE_RATE as f64;
    let loud = samples.iter().filter(|s| s.unsigned_abs() > 1000).count();
    eprintln!("{secs:.2}s, {loud} loud samples");
    assert!(secs > 1.0 && secs < 10.0, "{secs}s");
    assert!(loud > 2000, "too quiet: {loud}");
}
