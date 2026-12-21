//! `fh-render`: try the M1 engine from a terminal.
//!
//!   fh-render info                                   GPU and FFmpeg in use
//!   fh-render demo <folder>                          build a demo project and export demo.mp4
//!   fh-render frame <project> <video> <n> <out.png> [--width W]
//!   fh-render export <project> <video> [--preset h264|h265|lossless] [--out FILE]
//!
//! The full `framehand` CLI for agents arrives in M2.

use framehand_core::commands::{Command, PlaceMode};
use framehand_core::history::{Editor, Transaction};
use framehand_core::project::{ImportMode, Project};
use framehand_core::timeline::*;
use framehand_core::{Rational, RationalTime};
use framehand_media::{probe, Preset, Sidecar};
use framehand_render::{export, save_png, Compositor, ExportOptions, MediaSource, Mode};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("info") => info(),
        Some("demo") => demo(
            args.get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| "framehand-demo".into()),
        ),
        Some("frame") if args.len() >= 5 => frame(&args),
        Some("export") if args.len() >= 3 => export_cmd(&args),
        _ => {
            eprintln!("usage:\n  fh-render info\n  fh-render demo <folder>\n  fh-render frame <project> <video> <n> <out.png> [--width W]\n  fh-render export <project> <video> [--preset h264|h265|lossless] [--out FILE]");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn info() -> Res<()> {
    let sc = Sidecar::locate()?;
    println!("ffmpeg:  {} ({})", sc.ffmpeg.display(), sc.version()?);
    println!(
        "x264: {}, x265: {}",
        sc.has_encoder("libx264"),
        sc.has_encoder("libx265")
    );
    let comp = Compositor::new()?;
    println!("GPU:     {}", comp.gpu.describe());
    Ok(())
}

fn import(p: &mut Project, sc: &Sidecar, file: &Path) -> Res<String> {
    let pr = probe(sc, file)?;
    Ok(p.import(file, ImportMode::Copy, pr.kind, pr.info)?.id)
}

fn demo(folder: PathBuf) -> Res<()> {
    let sc = Sidecar::locate()?;
    std::fs::create_dir_all(&folder)?;
    let tmp = folder.join("demo-sources");
    std::fs::create_dir_all(&tmp)?;
    println!("making demo media with FFmpeg…");
    let clip = tmp.join("testsrc.mp4");
    let ok = std::process::Command::new(&sc.ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=30:duration=6",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=6",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&clip)
        .status()?;
    if !ok.success() {
        return Err("ffmpeg could not make the demo clip".into());
    }
    let still = tmp.join("gradient.png");
    let (w, h) = (1600u32, 900u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let k = ((y * w + x) * 4) as usize;
            data[k..k + 4].copy_from_slice(&[(x * 255 / w) as u8, 60, (y * 255 / h) as u8, 255]);
        }
    }
    save_png(
        &still,
        &framehand_media::RgbaImage {
            width: w,
            height: h,
            data,
        },
    )?;
    let svg = tmp.join("character.svg");
    std::fs::write(&svg, include_str!("../../assets/demo/character.svg"))?;

    let mut p = Project::create(&folder, "Framehand demo", Format::landscape_1080p30())?;
    let m_clip = import(&mut p, &sc, &clip)?;
    let m_still = import(&mut p, &sc, &still)?;
    let m_svg = import(&mut p, &sc, &svg)?;
    let tl = p.create_video("Demo", None)?;
    let mut ed = Editor::new(tl);
    let add_track = |kind| Command::AddTrack {
        id: None,
        kind,
        name: None,
        index: None,
    };
    let r = ed.apply(&Transaction::user(
        "tracks",
        vec![
            add_track(TrackKind::Video),
            add_track(TrackKind::Video),
            add_track(TrackKind::Video),
            add_track(TrackKind::Video),
        ],
    ))?;
    let (v1, v2, v3, v4) = (
        r.created[0].clone(),
        r.created[1].clone(),
        r.created[2].clone(),
        r.created[3].clone(),
    );
    let item = |v: serde_json::Value| -> Res<Item> { Ok(serde_json::from_value(v)?) };
    let place = |track: &str, at, it| Command::Place {
        track: track.into(),
        at,
        item: it,
        mode: PlaceMode::Overwrite,
    };
    let r = ed.apply(&Transaction::user(
        "build demo",
        vec![
            place(&v1, 0, Item::Clip(Clip {
                id: String::new(),
                name: Some("test pattern".into()),
                media: m_clip.clone(),
                source_in: RationalTime::new(0, Rational::fps(30)),
                effects: vec![],
                duration: 130,
                fit: Fit::Cover,
                transform: Transform::default(),
                volume: 0.3.into(),
                rev: 0,
            })),
            place(&v1, 130, item(json!({"type": "clip", "id": "", "media": m_still, "source_in": {"frames": 0, "rate": "30/1"},
                "duration": 110, "fit": "cover",
                "transform": {"scale": {"keyframes": [{"t": 0, "v": 1.0}, {"t": 109, "v": 1.15, "easing": "ease_in_out"}]}}}))?),
            place(&v2, 30, item(json!({"type": "shape", "id": "", "duration": 180, "fill": "#1b1f3bdd",
                "shape": {"kind": "rect", "width": 1500, "height": 150, "radius": 24},
                "transform": {"position": [0, 380], "opacity": {"keyframes": [{"t": 0, "v": 0}, {"t": 15, "v": 1}, {"t": 165, "v": 1}, {"t": 179, "v": 0}]}}}))?),
            place(&v4, 150, item(json!({"type": "svg", "id": "", "duration": 90, "source": {"media": m_svg},
                "transform": {"scale": 0.6, "position": [520, -120],
                  "rotation": {"keyframes": [{"t": 0, "v": -6}, {"t": 45, "v": 6, "easing": "ease_in_out"}, {"t": 89, "v": -6, "easing": "ease_in_out"}]}}}))?),
            place(&v3, 30, item(json!({"type": "text", "id": "", "duration": 180, "text": "Made with Framehand",
                "style": {"size": 84, "weight": 700, "color": "#ffffff"},
                "transform": {"position": [0, 380], "opacity": {"keyframes": [{"t": 0, "v": 0}, {"t": 15, "v": 1}, {"t": 165, "v": 1}, {"t": 179, "v": 0}]}}}))?),
            place(&v3, 0, item(json!({"type": "text", "id": "", "duration": 25, "text": "M1 engine demo",
                "style": {"size": 48, "color": "#ffd166", "background": "#000000aa", "padding": 18},
                "transform": {"position": [-620, -420]}}))?),
        ],
    ))?;
    let first_clip = r.created[0].clone();
    ed.apply(&Transaction::user(
        "dissolve",
        vec![Command::AddTransition {
            left: first_clip,
            kind: TransitionKind::Dissolve,
            duration: 20,
        }],
    ))?;
    p.save_timeline(ed.timeline())?;
    println!("{}", framehand_core::summary::summary(ed.timeline()));

    let mut comp = Compositor::new()?;
    println!("GPU: {}", comp.gpu.describe());
    let mut src = MediaSource::for_project(&p, sc.clone(), Mode::Export)?;
    let out = folder.join("demo.mp4");
    let report = export(
        &mut comp,
        ed.timeline(),
        &mut src,
        &sc,
        &out,
        &ExportOptions::default(),
        &mut |d, t| {
            if d % 30 == 0 || d == t {
                println!("  frame {d}/{t}");
            }
            true
        },
    )?;
    let mut prev = MediaSource::for_project(&p, sc, Mode::Preview)?;
    let png = folder.join("demo-frame-100.png");
    save_png(&png, &comp.render_frame(ed.timeline(), 100, &mut prev)?)?;
    println!(
        "wrote {} ({} frames, {} at {:.1} fps) and {}",
        report.path.display(),
        report.frames,
        report.codec,
        report.render_fps,
        png.display()
    );
    println!("project folder: {}", p.root().display());
    Ok(())
}

fn frame(args: &[String]) -> Res<()> {
    let p = Project::open(Path::new(&args[1]))?;
    let tl = p.load_timeline(&args[2])?;
    let n: i64 = args[3].parse()?;
    let sc = Sidecar::locate()?;
    let mut comp = Compositor::new()?;
    let mut src = MediaSource::for_project(&p, sc, Mode::Preview)?.with_memory(&pinned(&p, &tl)?);
    let img = match flag(args, "--width").and_then(|w| w.parse::<u32>().ok()) {
        Some(w) => {
            let h = (w as u64 * tl.format.height as u64 / tl.format.width as u64) as u32;
            comp.render_frame_sized(&tl, n, &mut src, (w, h))?
        }
        None => comp.render_frame(&tl, n, &mut src)?,
    };
    save_png(Path::new(&args[4]), &img)?;
    println!("wrote {}", args[4]);
    Ok(())
}

fn export_cmd(args: &[String]) -> Res<()> {
    let p = Project::open(Path::new(&args[1]))?;
    let tl = p.load_timeline(&args[2])?;
    let preset = match flag(args, "--preset").as_deref() {
        None | Some("h264") => Preset::H264,
        Some("h265") => Preset::H265,
        Some("lossless") => Preset::Lossless,
        Some(o) => return Err(format!("unknown preset {o}").into()),
    };
    let out = flag(args, "--out").map(PathBuf::from).unwrap_or_else(|| {
        p.renders_dir(&tl.id)
            .join(format!("{}.{}", tl.id, preset.extension()))
    });
    let sc = Sidecar::locate()?;
    let mut comp = Compositor::new()?;
    let mut src =
        MediaSource::for_project(&p, sc.clone(), Mode::Export)?.with_memory(&pinned(&p, &tl)?);
    let r = export(
        &mut comp,
        &tl,
        &mut src,
        &sc,
        &out,
        &ExportOptions {
            preset,
            range: None,
            short_side: None,
            hardware: Default::default(),
            loudness: None,
        },
        &mut |d, t| {
            if d % 60 == 0 || d == t {
                eprintln!("frame {d}/{t}");
            }
            true
        },
    )?;
    println!(
        "wrote {} ({} frames in {:.1}s, {:.1} fps, {})",
        r.path.display(),
        r.frames,
        r.seconds,
        r.render_fps,
        r.codec
    );
    Ok(())
}

/// The project memory a timeline is pinned to (characters for rendering).
fn pinned(
    p: &framehand_core::project::Project,
    tl: &framehand_core::Timeline,
) -> Res<framehand_core::memory::Memory> {
    let store = framehand_core::memory::MemoryStore::new(p.root());
    Ok(
        match tl
            .memory_version
            .as_deref()
            .and_then(framehand_core::memory::parse_version)
        {
            Some(v) => store.at(v)?,
            None => store.current()?,
        },
    )
}
