//! M3: project memory, characters, style kit, recipes, music with ducking,
//! rule checks and the deep check. The last test is the M3 "done when":
//! two episodes made in two separate sessions look and sound the same.

use framehand_core::history::Author;
use framehand_core::project::Project;
use framehand_core::{Format, Rational};
use framehand_tools::{ToolError, Workspace};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn agent(s: &str) -> Author {
    Author::Agent { session: s.into() }
}

fn project(dir: &Path) -> PathBuf {
    Project::create(dir, "Series", Format::new(320, 180, Rational::fps(25)))
        .unwrap()
        .root()
        .to_path_buf()
}

fn call(ws: &mut Workspace, name: &str, args: Value) -> String {
    match ws.call(name, &args) {
        Ok(o) => o.text,
        Err(e) => panic!("{name} {args}: {e}"),
    }
}

fn first_id(text: &str, prefix: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ')' || c == '(')
        .find(|w| w.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix} in: {text}"))
        .to_string()
}

fn layer(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"200\" viewBox=\"0 0 200 200\">{body}</svg>")
}

/// A small code-drawn character: an orange blob with eyes and two mouths.
fn blob() -> Value {
    json!({
        "name": "Blob",
        "personality": "cheerful",
        "voice": {"engine": "kokoro", "voice": "af_heart"},
        "look": {"palette": ["#ff8800"]},
        "rig": {
            "width": 200, "height": 200,
            "layers": [
                {"name": "body", "svg": layer("<circle cx=\"100\" cy=\"100\" r=\"90\" fill=\"#ff8800\"/>")},
                {"name": "eyes", "svg": layer("<circle cx=\"70\" cy=\"80\" r=\"10\" fill=\"#000\"/><circle cx=\"130\" cy=\"80\" r=\"10\" fill=\"#000\"/>")},
                {"name": "arm_up", "svg": layer("<rect x=\"170\" y=\"20\" width=\"20\" height=\"80\" fill=\"#cc6600\"/>")},
                {"name": "mouth_closed", "svg": layer("<rect x=\"70\" y=\"130\" width=\"60\" height=\"6\" fill=\"#000\"/>")},
                {"name": "mouth_open", "svg": layer("<ellipse cx=\"100\" cy=\"135\" rx=\"30\" ry=\"20\" fill=\"#600\"/>")}
            ],
            "poses": {"idle": ["body", "eyes"], "wave": ["body", "eyes", "arm_up"]},
            "mouths": {"closed": "mouth_closed", "open": "mouth_open"},
            "default_pose": "idle"
        }
    })
}

fn kit() -> Value {
    json!({
        "fonts": ["Inter"],
        "colors": {"brand": "#ff8800", "ink": "#ffffff", "box": "#000000"},
        "text_styles": {
            "brand.title": {"font": "Inter", "size": 28, "weight": 700, "color": "#ff8800"},
            "brand.caption": {"font": "Inter", "size": 16, "weight": 700, "color": "#ffffff", "background": "#000000b3", "padding": 4, "max_width": 280}
        },
        "caption_style": "brand.caption",
        "title_style": "brand.title"
    })
}

/// The user sets up memory, as they will in the app's memory screen.
fn set_up_memory(root: &Path) {
    let mut user = Workspace::open(root, Author::User).unwrap();
    call(
        &mut user,
        "memory_propose_update",
        json!({"kind": "character", "id": "blob", "value": blob(), "reason": "setup"}),
    );
    call(
        &mut user,
        "memory_propose_update",
        json!({"kind": "style_kit", "value": kit(), "reason": "setup"}),
    );
    call(
        &mut user,
        "memory_propose_update",
        json!({"kind": "recipe", "id": "short", "reason": "setup", "value": {
            "name": "Short", "video_type": "short-form", "format": "vertical",
            "steps": ["Hook in the first 2 seconds", "Captions on", "End with the character waving"]
        }}),
    );
}

#[test]
fn memory_versions_proposals_and_pins() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    set_up_memory(&root);
    let mut ws = Workspace::open(&root, agent("a1")).unwrap();
    let ov = call(&mut ws, "project_overview", json!({}));
    assert!(
        ov.contains("memory v3") && ov.contains("character blob"),
        "{ov}"
    );

    let t = call(&mut ws, "video_create", json!({"name": "Ep 1"}));
    let vid = first_id(&t, "vid_");
    let tl = ws.project().load_timeline(&vid).unwrap();
    assert_eq!(tl.memory_version.as_deref(), Some("v3"));

    // An agent's change waits for the user.
    let mut kit2 = kit();
    kit2["colors"]["brand"] = json!("#00aaff");
    kit2["text_styles"]["brand.title"]["color"] = json!("#00aaff");
    let r = call(
        &mut ws,
        "memory_propose_update",
        json!({"kind": "style_kit", "value": kit2, "reason": "new brand colour"}),
    );
    let prop = first_id(&r, "prop_");
    assert!(r.contains("waiting"), "{r}");
    assert!(call(&mut ws, "memory_get", json!({})).contains("memory v3"));
    // Agents can't accept their own proposals.
    assert!(ws.memory_decide(&prop, true).is_err());
    let user = Workspace::open(&root, Author::User).unwrap();
    assert!(user.memory_decide(&prop, true).unwrap().contains("v4"));

    // The old video still uses v3 until it is moved.
    let g = call(
        &mut ws,
        "memory_get",
        json!({"kind": "style_kit", "video": vid}),
    );
    assert!(g.starts_with("memory v3") && g.contains("#ff8800"), "{g}");
    call(&mut ws, "memory_pin", json!({"video": vid}));
    let g = call(
        &mut ws,
        "memory_get",
        json!({"kind": "style_kit", "video": vid}),
    );
    assert!(g.starts_with("memory v4") && g.contains("#00aaff"), "{g}");

    // Bad changes are refused before anyone has to accept them.
    let mut broken = blob();
    broken["rig"]["poses"]["idle"] = json!(["body", "nope"]);
    let e = ws
        .call(
            "memory_propose_update",
            &json!({"kind": "character", "id": "blob", "value": broken, "reason": "x"}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("nope"), "{e}");

    // The recipe sets the format and lists its steps.
    let r = call(
        &mut ws,
        "recipe_apply",
        json!({"video": vid, "id": "short"}),
    );
    assert!(r.contains("1080x1920") && r.contains("Captions on"), "{r}");
}

#[test]
fn style_kit_and_rule_checks() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    set_up_memory(&root);
    let mut ws = Workspace::open(&root, agent("a1")).unwrap();
    let vid = first_id(
        &call(&mut ws, "video_create", json!({"name": "Ep"})),
        "vid_",
    );
    // Titles default to the kit's title style.
    let r = call(
        &mut ws,
        "text_add",
        json!({"video": vid, "text": "Hi", "at": 0, "duration": 25}),
    );
    let title = first_id(&r, "text_");
    let got = call(
        &mut ws,
        "timeline_get",
        json!({"video": vid, "ids": [title]}),
    );
    assert!(
        got.contains("\"style_id\":\"brand.title\"") && got.contains("#ff8800"),
        "{got}"
    );
    let r = call(
        &mut ws,
        "captions_add",
        json!({"video": vid, "segments": [{"text": "hello there", "start": 0, "end": 25}]}),
    );
    assert!(r.contains("16px"), "{r}");
    // An off-kit colour, text outside the frame and an unknown character.
    let r = call(
        &mut ws,
        "text_add",
        json!({"video": vid, "text": "Off brand", "at": 0, "duration": 25,
        "style": {"color": "#00ff00"}, "position": [150, 0]}),
    );
    let off = first_id(&r, "text_");
    call(
        &mut ws,
        "edit",
        json!({"video": vid, "commands": [{"op": "place", "track": "trk_v1", "at": 0,
        "item": {"type": "character", "id": "chr_x", "character": "ghost", "pose": "idle", "duration": 25}}]}),
    );
    let v = call(&mut ws, "validate_run", json!({"video": vid}));
    assert!(
        v.contains(&format!("{off}: colour #00ff00 is not in the style kit")),
        "{v}"
    );
    assert!(
        v.contains(&format!("{off}: text")) && v.contains("safe area"),
        "{v}"
    );
    assert!(v.contains("character ghost is not in memory v3"), "{v}");
    assert!(
        !v.contains(&format!("{title}:")),
        "the kit title is fine: {v}"
    );
    // Unknown kit style ids are refused when adding.
    assert!(matches!(
        ws.call(
            "text_add",
            &json!({"video": vid, "text": "x", "at": 0, "duration": 5, "style_id": "nope"})
        ),
        Err(ToolError::BadArgs(_))
    ));
}

fn tone(sc: &framehand_media::Sidecar, out: &Path, expr: &str, secs: u32) {
    let st = std::process::Command::new(&sc.ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency=330:duration={secs},volume='{expr}':eval=frame"
        ))
        .args(["-ac", "2"])
        .arg(out)
        .status()
        .unwrap();
    assert!(st.success());
}

/// Episode `n`: the character waves and talks, captions in the kit style,
/// music ducked under the voice. Returns (video id, timeline).
fn episode(root: &Path, session: &str, voice: &str, music: &str) -> String {
    let mut ws = Workspace::open(root, agent(session)).unwrap();
    let vid = first_id(
        &call(&mut ws, "video_create", json!({"name": session})),
        "vid_",
    );
    call(
        &mut ws,
        "shape_add",
        json!({"video": vid, "kind": "rect", "width": 320, "height": 180, "fill": "#000000", "at": 0, "duration": 100, "track": "trk_v1"}),
    );
    let r = call(
        &mut ws,
        "character_place",
        json!({"video": vid, "character": "blob", "pose": "wave", "at": 0, "duration": 100, "scale": 0.6}),
    );
    let chr = first_id(&r, "chr_");
    let r = call(
        &mut ws,
        "clip_add",
        json!({"video": vid, "media": voice, "at": 0}),
    );
    let voice_clip = first_id(&r, "clip_");
    let r = call(
        &mut ws,
        "character_lipsync",
        json!({"video": vid, "id": chr, "audio": voice_clip}),
    );
    assert!(r.contains("mouth cue"), "{r}");
    call(
        &mut ws,
        "captions_add",
        json!({"video": vid, "segments": [{"text": "Hi, I'm Blob", "start": 0, "end": 50}]}),
    );
    let r = call(&mut ws, "music_add", json!({"video": vid, "mood": "calm"}));
    assert!(r.contains(music) && r.contains("ducked"), "{r}");
    call(
        &mut ws,
        "checkpoint",
        json!({"video": vid, "label": "turn end"}),
    );
    vid
}

#[test]
fn two_episodes_stay_consistent() {
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    set_up_memory(&root);
    // Voice: on for 0-1 s and 2-3 s; music: steady.
    let voice = dir.path().join("voice.wav");
    tone(&sc, &voice, "if(between(t,0,1)+between(t,2,3),0.8,0)", 4);
    let music = dir.path().join("music.wav");
    tone(&sc, &music, "0.5", 10);
    let mut ws = Workspace::open(&root, Author::User).unwrap();
    let v = first_id(
        &call(
            &mut ws,
            "media_import",
            json!({"path": voice, "license": "own", "tags": ["voice"]}),
        ),
        "med_",
    );
    // Music without a license is refused; with one it's used.
    let m = first_id(
        &call(
            &mut ws,
            "media_import",
            json!({"path": music, "tags": ["music", "calm"]}),
        ),
        "med_",
    );
    let vid0 = first_id(&call(&mut ws, "video_create", json!({"name": "x"})), "vid_");
    call(
        &mut ws,
        "shape_add",
        json!({"video": vid0, "kind": "rect", "at": 0, "duration": 10}),
    );
    let e = ws.call("music_add", &json!({"video": vid0})).unwrap_err();
    assert!(e.to_string().contains("license"), "{e}");
    let mut rec = ws.project().media_record(&m).unwrap();
    rec.license = Some("CC0".into());
    ws.project().update_media(&rec).unwrap();
    drop(ws);

    let e1 = episode(&root, "chat-1", &v, &m);
    let e2 = episode(&root, "chat-2", &v, &m);

    let mut ws = Workspace::open(&root, agent("check")).unwrap();
    // Same structure: same character and pose, same caption style, ducked music.
    for vid in [&e1, &e2] {
        let tl = ws.project().load_timeline(vid).unwrap();
        let j = serde_json::to_string(&tl).unwrap();
        assert!(
            j.contains("\"character\":\"blob\"") && j.contains("\"pose\":\"wave\""),
            "{j}"
        );
        assert!(j.contains("\"style_id\":\"brand.caption\""), "{j}");
        assert!(j.contains("\"mouth_cues\""), "{j}");
        assert!(j.contains("\"keyframes\""), "music should be ducked: {j}");
        let v = call(&mut ws, "validate_run", json!({"video": vid}));
        assert!(
            !v.contains("not in the style kit") && !v.contains("not in memory"),
            "{v}"
        );
    }

    // Same look: frames of both episodes match exactly.
    let frames = |ws: &mut Workspace, vid: &str| -> Option<Vec<Vec<u8>>> {
        match ws.call(
            "render_frames",
            &json!({"video": vid, "times": [10, 60], "width": 320}),
        ) {
            Ok(o) => Some(o.images.into_iter().map(|i| i.data).collect()),
            Err(e) => {
                eprintln!("no GPU adapter ({e}); skipping the render part");
                None
            }
        }
    };
    let Some(a) = frames(&mut ws, &e1) else {
        return;
    };
    let b = frames(&mut ws, &e2).unwrap();
    assert_eq!(a, b, "the two episodes render differently");
    // The character is drawn: orange pixels at the centre of frame 10.
    let img = image_rgba(&a[0]);
    let c = &img[((90 * 320) + 160) * 4..((90 * 320) + 160) * 4 + 3];
    assert!(
        c[0] > 200 && c[1] > 100 && c[1] < 170 && c[2] < 60,
        "centre pixel {c:?}"
    );

    // Same sound: the mix measures the same, and is ducked under the voice.
    let v1 = call(&mut ws, "validate_run", json!({"video": e1, "audio": true}));
    let v2 = call(&mut ws, "validate_run", json!({"video": e2, "audio": true}));
    let lufs = |t: &str| {
        t.lines()
            .find(|l| l.starts_with("audio: ") && l.contains("LUFS"))
            .map(String::from)
    };
    assert!(lufs(&v1).is_some(), "{v1}");
    assert_eq!(lufs(&v1), lufs(&v2));

    let dc = ws
        .call("deep_check_run", &json!({"video": e1, "count": 2}))
        .unwrap();
    assert_eq!(dc.images.len(), 3, "two frames and the character reference");
    assert!(dc.text.contains("blob: reference"), "{}", dc.text);

    let out = call(&mut ws, "render_export", json!({"video": e1, "wait": true}));
    assert!(out.starts_with("exported"), "{out}");
}

fn image_rgba(png_data: &[u8]) -> Vec<u8> {
    let dec = png::Decoder::new(std::io::Cursor::new(png_data));
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size()];
    r.next_frame(&mut buf).unwrap();
    buf
}

/// Text-to-speech through a stand-in for the Kokoro program (a script that
/// makes a tone with FFmpeg), so the pipeline is tested without the model.
#[cfg(unix)]
#[test]
fn voice_from_a_tts_program() {
    use std::os::unix::fs::PermissionsExt;
    let Ok(sc) = framehand_media::Sidecar::locate() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    set_up_memory(&root);
    let fake = dir.path().join("kokoro-tts");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\n# args: text_file out --voice V --speed S\ntest -s \"$1\" || exit 3\n\"{}\" -v error -y -f lavfi -i sine=frequency=200:duration=1.5 \"$2\"\n",
            sc.ffmpeg.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("FRAMEHAND_KOKORO", &fake);

    let mut ws = Workspace::open(&root, agent("a")).unwrap();
    let vid = first_id(
        &call(&mut ws, "video_create", json!({"name": "Talk"})),
        "vid_",
    );
    let r = call(
        &mut ws,
        "character_place",
        json!({"video": vid, "character": "blob", "at": 0, "duration": 50}),
    );
    assert!(r.contains("chr_"), "{r}");
    let r = call(
        &mut ws,
        "voice_tts",
        json!({"video": vid, "text": "Hello from Blob.", "character": "blob", "at": 0, "lipsync": true}),
    );
    assert!(
        r.contains("kokoro:af_heart") && r.contains("mouth cue"),
        "{r}"
    );
    let med = first_id(&r, "med_");
    let rec = ws.project().media_record(&med).unwrap();
    let g = rec.generated.expect("generated record");
    assert_eq!(g.prompt, "Hello from Blob.");
    assert_eq!(g.character_ids, vec!["blob".to_string()]);
    assert!(rec.license.unwrap().contains("kokoro"));
}
