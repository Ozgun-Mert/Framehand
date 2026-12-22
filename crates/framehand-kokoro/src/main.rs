//! `framehand-kokoro <text_file> <out.wav> [--voice af_heart] [--speed 1.0]`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") || args.len() < 2 {
        eprintln!("usage: framehand-kokoro <text_file> <out.wav> [--voice af_heart] [--speed 1.0]");
        std::process::exit(if args.len() < 2 { 2 } else { 0 });
    }
    let mut voice = "af_heart".to_string();
    let mut speed = 1.0f32;
    let mut i = 2;
    while i < args.len() {
        match (args[i].as_str(), args.get(i + 1)) {
            ("--voice", Some(v)) => voice = v.clone(),
            ("--speed", Some(v)) => speed = v.parse().unwrap_or(1.0),
            (other, _) => {
                eprintln!("framehand-kokoro: unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    let run = || -> framehand_kokoro::Res<()> {
        let text = std::fs::read_to_string(&args[0]).map_err(|e| format!("{}: {e}", args[0]))?;
        let assets = framehand_kokoro::Assets::locate()?;
        framehand_kokoro::speak(
            &assets,
            &text,
            &voice,
            speed.clamp(0.5, 2.0),
            std::path::Path::new(&args[1]),
        )
    };
    if let Err(e) = run() {
        eprintln!("framehand-kokoro: {e}");
        std::process::exit(1);
    }
}
