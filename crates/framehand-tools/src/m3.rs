//! M3 tools: project memory, characters, style kit, recipes, speech, music
//! with ducking, and the deep check (plan 6.1 to 6.4).

use super::*;
use framehand_core::memory::{
    parse_version, Memory, MemoryChange, MemoryKind, MemoryStore, Proposal,
};
use framehand_core::timeline::MouthCue;
use framehand_speech::{models, stt, tts};

/// Default music level and the level under speech (linear: -6 dB, -18 dB).
const MUSIC_GAIN: f64 = 0.5;
const DUCKED_GAIN: f64 = 0.125;
/// Ramp into and out of a duck, seconds.
const DUCK_RAMP: f64 = 0.25;

impl Workspace {
    pub(crate) fn memory_store(&self) -> MemoryStore {
        MemoryStore::new(self.project.root())
    }

    /// The memory version a video is pinned to (current memory if unpinned).
    pub(crate) fn pinned_memory(&self, tl: &Timeline) -> ToolResult<Memory> {
        let store = self.memory_store();
        Ok(match tl.memory_version.as_deref().and_then(parse_version) {
            Some(v) => store.at(v)?,
            None => store.current()?,
        })
    }

    /// Media for rendering a video, with the characters of its memory pin.
    pub(crate) fn sources_for(&mut self, tl: &Timeline, mode: Mode) -> ToolResult<MediaSource> {
        let memory = self.pinned_memory(tl)?;
        let sc = self.sidecar()?;
        Ok(MediaSource::for_project(&self.project, sc, mode)?.with_memory(&memory))
    }

    /// A text style from the pinned kit, as JSON for `text_item`.
    pub(crate) fn kit_style(&self, tl: &Timeline, id: &str) -> ToolResult<Value> {
        let m = self.pinned_memory(tl)?;
        let st = m.style_kit.text_styles.get(id).ok_or_else(|| {
            ToolError::BadArgs(format!(
                "no text style {id} in the style kit (memory v{}); styles: {}",
                m.version,
                m.style_kit
                    .text_styles
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
        Ok(serde_json::to_value(st).unwrap_or_default())
    }

    /// The style id a text tool uses: the one given, else the kit's default.
    pub(crate) fn style_id_for(
        &self,
        tl: &Timeline,
        args: &Value,
        caption: bool,
    ) -> ToolResult<Option<String>> {
        if let Some(id) = opt_s(args, "style_id") {
            return Ok(Some(id.to_string()));
        }
        if arg(args, "style").is_some() {
            return Ok(None);
        }
        let k = self.pinned_memory(tl)?.style_kit;
        Ok(if caption {
            k.caption_style
        } else {
            k.title_style
        })
    }

    pub(crate) fn memory_get(&mut self, args: &Value) -> ToolResult<Output> {
        let store = self.memory_store();
        let m = match opt_s(args, "version").and_then(parse_version) {
            Some(v) => store.at(v)?,
            None => match opt_s(args, "video") {
                Some(video) => {
                    let tl = self.timeline(video)?;
                    self.pinned_memory(&tl)?
                }
                None => store.current()?,
            },
        };
        let Some(kind) = opt_s(args, "kind") else {
            return Ok(Output::text(m.summary()));
        };
        let kind = MemoryKind::parse(kind).ok_or_else(|| {
            ToolError::BadArgs(format!(
                "unknown kind {kind}: character, style_kit, editing_style, story, facts, recipe"
            ))
        })?;
        let v = m
            .get(kind, opt_s(args, "id").unwrap_or(""))
            .map_err(ToolError::BadArgs)?;
        let text = match &v {
            Value::String(s) => s.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        Ok(Output::text(format!("memory v{} {text}", m.version)))
    }

    pub(crate) fn memory_propose_update(&mut self, args: &Value) -> ToolResult<Output> {
        let kind = s(args, "kind")?;
        let kind = MemoryKind::parse(kind)
            .ok_or_else(|| ToolError::BadArgs(format!("unknown kind {kind}")))?;
        let id = opt_s(args, "id").unwrap_or("").to_string();
        if kind.keyed() && !framehand_core::ids::is_valid_id(&id) && !is_slug(&id) {
            return bad("id: lower-case letters, digits and - or _ (for example \"mira\")");
        }
        let value = arg(args, "value").cloned().unwrap_or(Value::Null);
        let change = MemoryChange { kind, id, value };
        let by = match &self.author {
            Author::User => "user".to_string(),
            Author::Agent { session } => session.clone(),
        };
        let store = self.memory_store();
        let auto = self
            .project
            .info()
            .settings
            .get("memory_auto_approve")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let p = store.propose(change, opt_s(args, "reason").unwrap_or(""), &by)?;
        if auto || self.author == Author::User {
            let v = store.accept(&p.id)?;
            return Ok(Output::text(format!(
                "memory updated to v{v} ({}). Videos keep their pinned version; use memory_pin to move a video to v{v}.",
                p.id
            )));
        }
        Ok(Output::text(format!(
            "proposed {} (waiting for the user to accept it in Framehand). Until then, treat it as a one-off for this video.",
            p.id
        )))
    }

    pub(crate) fn memory_pin(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let store = self.memory_store();
        let version = match opt_s(args, "version").unwrap_or("latest") {
            "latest" => store.version()?,
            v => parse_version(v).ok_or_else(|| ToolError::BadArgs(format!("bad version {v}")))?,
        };
        if version > store.version()? {
            return bad(format!("memory has no v{version} yet"));
        }
        store.at(version)?;
        let pin = (version > 0).then(|| format!("v{version}"));
        let a = self.apply(
            video,
            &format!("pin memory v{version}"),
            vec![Command::PinMemory { version: pin }],
            vec![],
        )?;
        Ok(Output::text(format!(
            "{video} now uses memory v{version} (rev {})",
            a.rev
        )))
    }

    /// User-only: proposals waiting, and accepting or rejecting one.
    pub fn memory_proposals(&self) -> ToolResult<Vec<Proposal>> {
        Ok(self.memory_store().proposals()?)
    }

    pub fn memory_decide(&self, id: &str, accept: bool) -> ToolResult<String> {
        if self.author != Author::User {
            return bad("only the user can accept or reject memory changes");
        }
        let store = self.memory_store();
        if accept {
            let v = store.accept(id)?;
            Ok(format!("accepted {id}: memory is now v{v}"))
        } else {
            store.reject(id)?;
            Ok(format!("rejected {id}"))
        }
    }

    /// User-only: save hand edits of the memory files as a new version.
    pub fn memory_commit(&self) -> ToolResult<String> {
        if self.author != Author::User {
            return bad("only the user can commit memory");
        }
        let store = self.memory_store();
        let v = store.commit(store.current()?)?;
        Ok(format!("memory is now v{v}"))
    }

    pub(crate) fn character_place(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let m = self.pinned_memory(&tl)?;
        let cid = s(args, "character")?;
        let ch = m.characters.get(cid).ok_or_else(|| {
            ToolError::BadArgs(format!("no character {cid} in memory v{}", m.version))
        })?;
        let rig = ch.rig.as_ref().ok_or_else(|| {
            ToolError::BadArgs(format!(
                "character {cid} has no SVG rig; place its reference images or footage with clip_add"
            ))
        })?;
        let pose = opt_s(args, "pose").unwrap_or(&rig.default_pose).to_string();
        rig.layers_for(&pose, None).map_err(ToolError::BadArgs)?;
        let at = self.req_time(video, args, "at")?;
        let duration = self.req_time(video, args, "duration")?;
        let mouth = rig
            .mouths
            .contains_key("closed")
            .then(|| "closed".to_string());
        let mut cmds = vec![];
        let track = match opt_s(args, "track") {
            Some(t) => {
                Self::check_track(&tl, t)?;
                t.to_string()
            }
            None => Self::track_named(&tl, TrackKind::Video, "Characters", &mut cmds),
        };
        let mut item = json!({"type": "character", "id": "", "character": cid, "pose": pose,
            "duration": duration, "transform": {}});
        if let Some(mo) = mouth {
            item["mouth"] = json!(mo);
        }
        if let Some(p) = pos(args)? {
            item["transform"]["position"] = json!(p);
        }
        if let Some(sc) = f(args, "scale") {
            item["transform"]["scale"] = json!(sc);
        }
        let item: Item =
            serde_json::from_value(item).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        cmds.push(Command::Place {
            track,
            at,
            item,
            mode: PlaceMode::Overwrite,
        });
        let a = self.apply(video, &format!("place {cid}"), cmds, vec![])?;
        self.report(video, &a)
    }

    /// Mouth cues for a character item from an audio clip's loudness.
    fn mouth_cues(
        &mut self,
        media: &str,
        source_secs: f64,
        len_secs: f64,
        fps: framehand_core::Rational,
        shapes: &[&str],
    ) -> ToolResult<Vec<MouthCue>> {
        let rec = self.media(media)?;
        let path = self.project.media_path(&rec);
        let sc = self.sidecar()?;
        let rate = 8000u32;
        let samples =
            framehand_media::decode_audio_mono(&sc, &path, Some((source_secs, len_secs)), rate)?;
        let frames = fps.secs_to_frames(len_secs).max(1);
        let per = (rate as f64 / fps.as_f64()).max(1.0);
        let rms: Vec<f32> = (0..frames)
            .map(|i| {
                let a = (i as f64 * per) as usize;
                let b = (((i + 1) as f64 * per) as usize).min(samples.len());
                if a >= b {
                    return 0.0;
                }
                let sum: f32 = samples[a..b].iter().map(|x| x * x).sum();
                (sum / (b - a) as f32).sqrt()
            })
            .collect();
        let mut sorted = rms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p90 = sorted[(sorted.len() * 9 / 10).min(sorted.len() - 1)].max(1e-4);
        let (closed, open) = (shapes[0], shapes[1]);
        let wide = shapes.get(2).copied();
        let mut cues: Vec<MouthCue> = vec![];
        let mut last = "";
        let mut held = 0;
        for (i, r) in rms.iter().enumerate() {
            let level = r / p90;
            let shape = match wide {
                Some(w) if level > 0.85 => w,
                _ if level > 0.3 => open,
                _ => closed,
            };
            held += 1;
            // Hold each shape at least two frames so the mouth doesn't flicker.
            if shape != last && (held >= 2 || last.is_empty()) {
                cues.push(MouthCue {
                    at: i as Frames,
                    shape: shape.to_string(),
                });
                last = shape;
                held = 0;
            }
        }
        Ok(cues)
    }

    fn mouth_shapes(rig: &framehand_core::memory::Rig) -> ToolResult<Vec<&'static str>> {
        let has = |k: &str| rig.mouths.contains_key(k);
        if !(has("closed") && has("open")) {
            return bad("the rig needs mouth shapes \"closed\" and \"open\" for lip-sync");
        }
        Ok(if has("wide") {
            vec!["closed", "open", "wide"]
        } else {
            vec!["closed", "open"]
        })
    }

    pub(crate) fn character_lipsync(&mut self, args: &Value) -> ToolResult<Output> {
        let (video, id, audio) = (s(args, "video")?, s(args, "id")?, s(args, "audio")?);
        let tl = self.timeline(video)?;
        let Some(Item::Character(ci)) = tl.item(id).cloned() else {
            return bad(format!("{id} is not a character item"));
        };
        let Some(Item::Clip(ac)) = tl.item(audio).cloned() else {
            return bad(format!("{audio} is not a media clip"));
        };
        let (cr, ar) = (
            tl.item_range(id).expect("located"),
            tl.item_range(audio).expect("located"),
        );
        let m = self.pinned_memory(&tl)?;
        let rig = m
            .characters
            .get(&ci.character)
            .and_then(|c| c.rig.clone())
            .ok_or_else(|| ToolError::BadArgs(format!("{} has no rig", ci.character)))?;
        let shapes = Self::mouth_shapes(&rig)?;
        let fps = tl.format.fps;
        let start = ar.start.max(cr.start);
        let end = ar.end().min(cr.end());
        if end <= start {
            return bad("the audio clip and the character item don't overlap in time");
        }
        let source = ac.source_in.secs() + fps.frames_to_secs(start - ar.start);
        let mut cues = self.mouth_cues(
            &ac.media,
            source,
            fps.frames_to_secs(end - start),
            fps,
            &shapes,
        )?;
        let shift = start - cr.start;
        for c in &mut cues {
            c.at += shift;
        }
        cues.push(MouthCue {
            at: end - cr.start,
            shape: "closed".into(),
        });
        let n = cues.len();
        let a = self.apply(
            video,
            &format!("lip-sync {id}"),
            vec![Command::SetProp {
                id: id.into(),
                path: "/mouth_cues".into(),
                value: serde_json::to_value(cues).unwrap_or_default(),
            }],
            Self::expect_of(args, id),
        )?;
        let mut out = self.report(video, &a)?;
        out.text = format!("{n} mouth cue(s) from {audio}\n{}", out.text);
        Ok(out)
    }

    /// Speak text with a TTS engine into a new media item. Returns its id.
    fn speak_to_media(
        &mut self,
        text: &str,
        engine: &str,
        voice: &str,
        speed: f64,
        characters: Vec<String>,
    ) -> ToolResult<(MediaRecord, f64)> {
        let eng = tts::engine(engine).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let dir = self.project.root().join("cache").join("tts");
        std::fs::create_dir_all(&dir).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let tmp = dir.join(format!(
            "tts-{}-{}.wav",
            std::process::id(),
            self.project.media()?.len()
        ));
        eng.speak(&tts::TtsRequest { text, voice, speed }, &tmp)
            .map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let sc = self.sidecar()?;
        let p = framehand_media::probe(&sc, &tmp)?;
        let dur = p.info.duration_secs.unwrap_or(0.0);
        let mut rec = self
            .project
            .import(&tmp, ImportMode::Copy, p.kind, p.info)?;
        let _ = std::fs::remove_file(&tmp);
        rec.license = Some(format!("generated: {}", eng.name));
        rec.tags = vec!["voice".into()];
        rec.description = Some(short_text(text, 80));
        rec.generated = Some(framehand_core::media::Generated {
            prompt: text.into(),
            model: format!("{}:{voice}", eng.name),
            character_ids: characters,
            source: None,
            job: None,
        });
        self.project.update_media(&rec)?;
        Ok((rec, dur))
    }

    pub(crate) fn voice_tts(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let text = s(args, "text")?;
        let (engine, voice, speed, character) = match opt_s(args, "character") {
            Some(cid) => {
                let m = self.pinned_memory(&tl)?;
                let ch = m
                    .characters
                    .get(cid)
                    .ok_or_else(|| ToolError::BadArgs(format!("no character {cid}")))?;
                let v = ch.voice.clone().ok_or_else(|| {
                    ToolError::BadArgs(format!("character {cid} has no voice in memory"))
                })?;
                (v.engine, v.voice, v.speed, Some(cid.to_string()))
            }
            None => (
                opt_s(args, "engine").unwrap_or("kokoro").to_string(),
                opt_s(args, "voice")
                    .unwrap_or(tts::KOKORO_DEFAULT_VOICE)
                    .to_string(),
                f(args, "speed").unwrap_or(1.0),
                None,
            ),
        };
        let (rec, dur) = self.speak_to_media(
            text,
            &engine,
            &voice,
            speed,
            character.clone().into_iter().collect(),
        )?;
        let at = self.time(video, args, "at")?.unwrap_or(tl.duration());
        let fps = tl.format.fps;
        let len = fps.secs_to_frames(dur).max(1);
        let mut cmds = vec![];
        let track = Self::track_named(&tl, TrackKind::Audio, "Voice", &mut cmds);
        let clip: Item = serde_json::from_value(json!({"type": "clip", "id": "", "media": rec.id,
            "source_in": {"frames": 0, "rate": fps}, "duration": len}))
        .map_err(|e| ToolError::BadArgs(e.to_string()))?;
        cmds.push(Command::Place {
            track,
            at,
            item: clip,
            mode: PlaceMode::Overwrite,
        });
        let a = self.apply(video, "voice-over", cmds, vec![])?;
        let mut out = self.report(video, &a)?;
        out.text = format!(
            "spoke {dur:.2}s with {engine}:{voice} into {}\n{}",
            rec.id, out.text
        );
        // Lip-sync a character that is on screen then, if asked.
        if let (Some(cid), true) = (character, b(args, "lipsync")) {
            let tl = self.timeline(video)?;
            let audio_id = a
                .created
                .iter()
                .find(|i| matches!(tl.item(i), Some(Item::Clip(_))))
                .cloned();
            let target = tl
                .tracks
                .iter()
                .flat_map(|t| t.placed())
                .find_map(|p| match p.item {
                    Item::Character(c) if c.character == cid && p.range.contains(at) => {
                        Some(c.id.clone())
                    }
                    _ => None,
                });
            match (audio_id, target) {
                (Some(au), Some(ch)) => {
                    let r =
                        self.character_lipsync(&json!({"video": video, "id": ch, "audio": au}))?;
                    out.text.push('\n');
                    out.text.push_str(&r.text);
                }
                _ => out
                    .text
                    .push_str("\nno character item of this character at that time to lip-sync"),
            }
        }
        Ok(out)
    }

    pub(crate) fn recipe_apply(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let m = self.pinned_memory(&tl)?;
        let id = s(args, "id")?;
        let r = m
            .recipes
            .get(id)
            .ok_or_else(|| ToolError::BadArgs(format!("no recipe {id} in memory v{}", m.version)))?
            .clone();
        let mut t = format!("recipe {} \"{}\" ({})", r.id, r.name, r.video_type);
        if let Some(fmt) = &r.format {
            let aspect = match fmt.as_str() {
                "vertical" => "9:16",
                "square" => "1:1",
                "landscape" => "16:9",
                other => other,
            };
            let want = match aspect {
                "9:16" => (1080, 1920),
                "1:1" => (1080, 1080),
                "4:5" => (1080, 1350),
                _ => (1920, 1080),
            };
            if (tl.format.width, tl.format.height) != want {
                let o = self.format_reframe(&json!({"video": video, "aspect": aspect}))?;
                t.push_str(&format!("\n{}", o.text.lines().next().unwrap_or_default()));
            }
        }
        t.push_str("\nsteps:");
        for (i, st) in r.steps.iter().enumerate() {
            t.push_str(&format!("\n{}. {st}", i + 1));
        }
        if !r.settings.is_null() {
            t.push_str(&format!("\nsettings: {}", r.settings));
        }
        Ok(Output::text(t))
    }

    pub(crate) fn music_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let fps = tl.format.fps;
        let media = self.project.media()?;
        let rec = match opt_s(args, "media") {
            Some(id) => self.media(id)?,
            None => {
                let mood = opt_s(args, "mood").map(str::to_lowercase);
                let mut pick: Vec<&MediaRecord> = media
                    .iter()
                    .filter(|m| {
                        m.kind == MediaKind::Audio
                            && m.tags.iter().any(|t| t.eq_ignore_ascii_case("music"))
                    })
                    .collect();
                if let Some(mo) = &mood {
                    let with: Vec<&MediaRecord> = pick
                        .iter()
                        .copied()
                        .filter(|m| m.tags.iter().any(|t| t.eq_ignore_ascii_case(mo)))
                        .collect();
                    if with.is_empty() {
                        return bad(format!(
                            "no music tagged \"{mo}\"; music tracks: {}",
                            pick.iter()
                                .map(|m| format!("{} {:?}", m.id, m.tags))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    pick = with;
                }
                (*pick.first().ok_or_else(|| {
                    ToolError::BadArgs(
                        "no music in the project: import audio with tags [\"music\", \"<mood>\"] and its license".into(),
                    )
                })?)
                .clone()
            }
        };
        let rec = self.need_license(rec, video)?;
        if rec.license.as_deref().unwrap_or("").trim().is_empty() {
            return bad(format!(
                "{} has no license on record; only clearly licensed music can be used (set it with media_import's license)",
                rec.id
            ));
        }
        if !rec.info.has_audio() {
            return bad(format!("{} has no audio", rec.id));
        }
        let total = self.time(video, args, "duration")?.unwrap_or(tl.duration());
        let at = self.time(video, args, "at")?.unwrap_or(0);
        if total <= 0 {
            return bad("the video is empty; add the edit before the music");
        }
        let len = fps.secs_to_frames(rec.info.duration_secs.unwrap_or(0.0));
        if len <= 0 {
            return bad(format!("{} has no length", rec.id));
        }
        let gain = f(args, "volume").unwrap_or(MUSIC_GAIN);
        let mut cmds = vec![];
        let track = Self::track_named(&tl, TrackKind::Audio, "Music", &mut cmds);
        let mut placed = 0;
        let mut pos_f = at;
        while pos_f < at + total {
            let d = len.min(at + total - pos_f);
            let item: Item =
                serde_json::from_value(json!({"type": "clip", "id": "", "media": rec.id,
                "source_in": {"frames": 0, "rate": fps}, "duration": d, "volume": gain}))
                .map_err(|e| ToolError::BadArgs(e.to_string()))?;
            cmds.push(Command::Place {
                track: track.clone(),
                at: pos_f,
                item,
                mode: PlaceMode::Overwrite,
            });
            pos_f += d;
            placed += 1;
        }
        let a = self.apply(video, &format!("music {}", rec.id), cmds, vec![])?;
        let mut t = format!(
            "music {} on {track} in {placed} piece(s), volume {gain}",
            rec.id
        );
        if arg(args, "duck").and_then(Value::as_bool).unwrap_or(true) {
            let r = self.audio_duck(&json!({"video": video, "track": track}))?;
            t.push('\n');
            t.push_str(&r.text);
        } else {
            t.push_str(&format!(" (rev {})", a.rev));
        }
        Ok(Output::text(t))
    }

    /// Timeline ranges (in seconds) where something other than `skip_track`
    /// has sound, found from each clip's own audio.
    fn speech_ranges(&mut self, tl: &Timeline, skip_track: &str) -> ToolResult<Vec<(f64, f64)>> {
        let fps = tl.format.fps;
        let sc = self.sidecar()?;
        let mut out = vec![];
        for t in tl.tracks.iter().filter(|t| t.id != skip_track && !t.muted) {
            for p in t.placed() {
                let Item::Clip(c) = p.item else { continue };
                let rec = match self.media(&c.media) {
                    Ok(r) if r.info.has_audio() && r.kind != MediaKind::Image => r,
                    _ => continue,
                };
                if rec.tags.iter().any(|x| x.eq_ignore_ascii_case("music")) {
                    continue;
                }
                let path = self.project.media_path(&rec);
                let src = c.source_in.secs();
                let len = fps.frames_to_secs(p.range.duration);
                let at = fps.frames_to_secs(p.range.start);
                let sil = framehand_media::detect_silences(&sc, &path, src, len, -35.0, 0.4)?;
                // Sound = the clip minus its silences.
                let mut cur = 0.0;
                for (a, b) in sil {
                    let (a, b) = ((a - src).max(0.0), (b - src).min(len));
                    if a > cur + 0.05 {
                        out.push((at + cur, at + a));
                    }
                    cur = cur.max(b);
                }
                if len > cur + 0.05 {
                    out.push((at + cur, at + len));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Merge ranges closer than two ramps, so the music doesn't pump.
        let mut merged: Vec<(f64, f64)> = vec![];
        for r in out {
            match merged.last_mut() {
                Some(l) if r.0 <= l.1 + 2.0 * DUCK_RAMP + 0.3 => l.1 = l.1.max(r.1),
                _ => merged.push(r),
            }
        }
        Ok(merged)
    }

    pub(crate) fn audio_duck(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let fps = tl.format.fps;
        let track = match opt_s(args, "track") {
            Some(t) => t.to_string(),
            None => tl
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio && t.name == "Music")
                .map(|t| t.id.clone())
                .ok_or_else(|| ToolError::BadArgs("no Music track; use music_add".into()))?,
        };
        Self::check_track(&tl, &track)?;
        let speech = self.speech_ranges(&tl, &track)?;
        let base = f(args, "volume");
        let low = f(args, "ducked_volume").unwrap_or(DUCKED_GAIN);
        let mut cmds = vec![];
        let t = tl.track(&track).expect("checked");
        let mut n = 0;
        for p in t.placed() {
            let Item::Clip(c) = p.item else { continue };
            let g = base.unwrap_or_else(|| c.volume.at(0)).max(0.0);
            let (s0, s1) = (
                fps.frames_to_secs(p.range.start),
                fps.frames_to_secs(p.range.end()),
            );
            let mut pts: Vec<(f64, f64)> = vec![(0.0, g)];
            for &(a, b) in speech.iter().filter(|r| r.1 > s0 && r.0 < s1) {
                let (a, b) = ((a - s0).max(0.0), (b - s0).min(s1 - s0));
                let down = (a - DUCK_RAMP).max(0.0);
                if down > pts.last().map(|p| p.0).unwrap_or(0.0) {
                    pts.push((down, g));
                }
                pts.push((a.max(down), low));
                pts.push((b, low));
                pts.push(((b + DUCK_RAMP).min(s1 - s0), g));
                n += 1;
            }
            let value = if pts.len() <= 1 {
                json!(g)
            } else {
                let mut last = -1;
                let kfs: Vec<Value> = pts
                    .iter()
                    .filter_map(|&(t, v)| {
                        let f = (t * fps.as_f64()).round() as Frames;
                        (f > last).then(|| {
                            last = f;
                            json!({"t": f, "v": v})
                        })
                    })
                    .collect();
                json!({ "keyframes": kfs })
            };
            cmds.push(Command::SetProp {
                id: c.id.clone(),
                path: "/volume".into(),
                value,
            });
        }
        if cmds.is_empty() {
            return bad(format!("no clips on {track} to duck"));
        }
        let a = self.apply(video, "duck music", cmds, vec![])?;
        Ok(Output::text(format!(
            "ducked the music under {n} stretch(es) of speech or sound to {low} (rev {})",
            a.rev
        )))
    }

    /// Transcribe a media item with whisper; cached in `cache/analysis/`.
    pub(crate) fn transcript_of(
        &mut self,
        rec: &MediaRecord,
        language: Option<&str>,
    ) -> ToolResult<stt::Transcript> {
        let cache = self.transcript_path(&rec.id);
        if let Ok(bytes) = std::fs::read(&cache) {
            if let Ok(t) = serde_json::from_slice::<stt::Transcript>(&bytes) {
                if language.is_none_or(|l| l == t.language) {
                    return Ok(t);
                }
            }
        }
        let path = self.project.media_path(rec);
        let t = self.transcribe_file(&path, None, language)?;
        let _ = framehand_core::project::write_json_atomic(&cache, &t);
        Ok(t)
    }

    pub(crate) fn transcribe_file(
        &mut self,
        path: &Path,
        range: Option<(f64, f64)>,
        language: Option<&str>,
    ) -> ToolResult<stt::Transcript> {
        let sc = self.sidecar()?;
        transcribe(&sc, path, range, language)
    }

    pub(crate) fn media_transcribe(&mut self, args: &Value) -> ToolResult<Output> {
        let rec = self.media(s(args, "media")?)?;
        if !rec.info.has_audio() {
            return bad(format!("{} has no audio", rec.id));
        }
        let t = self.transcript_of(&rec, opt_s(args, "language"))?;
        let mut out = format!(
            "{} transcript ({}, {} segments, media seconds):",
            rec.id,
            t.language,
            t.segments.len()
        );
        for s in t.segments.iter().take(200) {
            out.push_str(&format!("\n{:.2}-{:.2} {}", s.start, s.end, s.text));
        }
        if t.segments.len() > 200 {
            out.push_str("\n...");
        }
        Ok(Output::text(out))
    }

    pub(crate) fn captions_generate(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        if tl.duration() == 0 {
            return bad("the video is empty");
        }
        // Transcribe what the video sounds like: its own audio mix.
        let mut src = self.sources_for(&tl, Mode::Export)?;
        let pieces = framehand_render::audio_plan(&tl, &src);
        if pieces.is_empty() {
            return bad("the video has no audio to caption");
        }
        let sc = self.sidecar()?;
        let tmp = std::env::temp_dir().join(format!(
            "framehand-captions-{video}-{}-{}.wav",
            tl.rev,
            std::process::id()
        ));
        framehand_media::mix_audio(
            &sc,
            &pieces,
            tl.format.fps.frames_to_secs(tl.duration()),
            16_000,
            &tmp,
        )?;
        let _ = &mut src;
        let t = self.transcribe_file(&tmp, None, opt_s(args, "language"));
        let _ = std::fs::remove_file(&tmp);
        let t = t?;
        if t.segments.is_empty() {
            return bad("no speech found");
        }
        let segs: Vec<Value> = t
            .segments
            .iter()
            .map(|s| json!({"text": s.text, "start": format!("{:.3}s", s.start), "end": format!("{:.3}s", s.end.max(s.start + 0.3))}))
            .collect();
        let mut cargs = json!({"video": video, "segments": segs});
        for k in ["style", "style_id", "position"] {
            if let Some(v) = arg(args, k) {
                cargs[k] = v.clone();
            }
        }
        let mut out = self.captions_add(&cargs)?;
        out.text = format!(
            "transcribed ({}): {}\n{}",
            t.language,
            short_text(&t.text(), 200),
            out.text
        );
        Ok(out)
    }

    /// Loudness and peaks of the video's mix (plan 6.3 rule checks).
    /// Returns (problems, a summary line).
    pub(crate) fn audio_checks(&mut self, tl: &Timeline) -> ToolResult<(Vec<String>, String)> {
        let src = self.sources_for(tl, Mode::Export)?;
        let pieces = framehand_render::audio_plan(tl, &src);
        if pieces.is_empty() {
            return Ok((vec!["audio: the video is silent".into()], String::new()));
        }
        let sc = self.sidecar()?;
        let tmp = std::env::temp_dir().join(format!(
            "framehand-loud-{}-{}-{}.wav",
            tl.id,
            tl.rev,
            std::process::id()
        ));
        framehand_media::mix_audio(
            &sc,
            &pieces,
            tl.format.fps.frames_to_secs(tl.duration()),
            tl.format.sample_rate,
            &tmp,
        )?;
        let l = framehand_media::loudness(&sc, &tmp);
        let _ = std::fs::remove_file(&tmp);
        let l = l?;
        let mut out = vec![];
        if l.true_peak_db > -1.0 {
            out.push(format!(
                "audio: peaks reach {:.1} dBTP and may clip; lower the loudest clip (keep peaks under -1 dB)",
                l.true_peak_db
            ));
        }
        if l.integrated_lufs > -9.0 {
            out.push(format!(
                "audio: very loud at {:.1} LUFS (social platforms aim for about -14)",
                l.integrated_lufs
            ));
        } else if l.integrated_lufs < -23.0 {
            out.push(format!(
                "audio: quiet at {:.1} LUFS (social platforms aim for about -14); raise the voice",
                l.integrated_lufs
            ));
        }
        let summary = format!(
            "audio: {:.1} LUFS, peaks {:.1} dBTP",
            l.integrated_lufs, l.true_peak_db
        );
        Ok((out, summary))
    }

    pub(crate) fn deep_check_run(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let m = self.pinned_memory(&tl)?;
        if tl.duration() == 0 {
            return bad("the video is empty");
        }
        let count = arg(args, "count")
            .and_then(Value::as_u64)
            .unwrap_or(4)
            .clamp(1, 6) as usize;
        // Frames where characters and titles are, then evenly spaced ones.
        let mut times: Vec<Frames> = vec![];
        let mut chars: Vec<String> = vec![];
        for t in tl.tracks.iter().filter(|t| !t.hidden) {
            for p in t.placed() {
                match p.item {
                    Item::Character(c) => {
                        times.push(p.range.start + p.range.duration / 2);
                        if !chars.contains(&c.character) {
                            chars.push(c.character.clone());
                        }
                    }
                    Item::Text(_) => times.push(p.range.start + p.range.duration / 2),
                    _ => {}
                }
            }
        }
        times.sort();
        times.dedup();
        if times.len() > count {
            let step = times.len() as f64 / count as f64;
            times = (0..count)
                .map(|i| times[(i as f64 * step) as usize])
                .collect();
        }
        let d = tl.duration();
        let mut k = 0;
        while times.len() < count {
            let f = d * (2 * k as i64 + 1) / (2 * count as i64);
            if !times.contains(&f) {
                times.push(f);
            }
            k += 1;
            if k > 2 * count {
                break;
            }
        }
        times.sort();
        let times_json: Vec<Value> = times.iter().map(|f| json!(f)).collect();
        let mut out =
            self.render_frames(&json!({"video": video, "times": times_json, "width": 480}))?;
        // References: each character's rig drawn alone, or its reference images.
        let mut refs = vec![];
        for cid in &chars {
            let Some(ch) = m.characters.get(cid) else {
                refs.push(format!("{cid}: not in memory v{}!", m.version));
                continue;
            };
            if let Some(rig) = &ch.rig {
                let probe_tl: Timeline = serde_json::from_value(json!({
                    "id": "vid_ref", "name": "ref",
                    "format": {"width": 480, "height": 480, "fps": tl.format.fps},
                    "memory_version": tl.memory_version,
                    "tracks": [{"id": "trk_1", "kind": "video", "name": "R", "items": [
                        {"type": "character", "id": "chr_ref", "character": cid, "pose": rig.default_pose,
                         "duration": 1, "transform": {"scale": (440.0 / rig.width.max(rig.height))}}
                    ]}]
                }))
                .map_err(|e| ToolError::BadArgs(e.to_string()))?;
                let mut src = self.sources_for(&tl, Mode::Preview)?;
                let img = self.compositor()?.render_frame(&probe_tl, 0, &mut src)?;
                out.images.push(Image {
                    data: png_bytes(&img),
                    mime: "image/png",
                });
                refs.push(format!(
                    "{cid}: reference = its rig, pose {}",
                    rig.default_pose
                ));
            } else if let Some(r) = ch.refs.first() {
                let rec = self.media(r)?;
                let path = self.project.media_path(&rec);
                let sc = self.sidecar()?;
                let tmp = std::env::temp_dir().join(format!(
                    "framehand-ref-{}-{}.jpg",
                    rec.id,
                    std::process::id()
                ));
                framehand_media::thumbnail(&sc, &path, 0.0, 480, &tmp)?;
                if let Ok(data) = std::fs::read(&tmp) {
                    out.images.push(Image {
                        data,
                        mime: "image/jpeg",
                    });
                }
                let _ = std::fs::remove_file(&tmp);
                refs.push(format!("{cid}: reference = {}", rec.id));
            }
        }
        let k = &m.style_kit;
        let mut t = format!(
            "deep check of {video} with memory v{}: {} frame(s) first, then character references.\n{}",
            m.version,
            times.len(),
            out.text
        );
        for r in refs {
            t.push_str(&format!("\n{r}"));
        }
        if !k.is_empty() {
            t.push_str(&format!(
                "\nstyle kit: fonts {}; colours {}",
                k.fonts.join(", "),
                k.colors
                    .iter()
                    .map(|(n, c)| format!("{n} {c}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        t.push_str("\nCompare: do characters match their references (shape, colours, outfit)? Are text colours and fonts from the kit? Is all text readable and inside the safe area? Anything cut off, covered or off-brand? Fix with the edit tools, then run validate_run.");
        out.text = t;
        Ok(out)
    }
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn short_text(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(n).collect::<String>())
    }
}

/// Speech to text with whisper. The first use downloads the speech model.
pub(crate) fn transcribe(
    sc: &Sidecar,
    path: &Path,
    range: Option<(f64, f64)>,
    language: Option<&str>,
) -> ToolResult<stt::Transcript> {
    let name = std::env::var("FRAMEHAND_WHISPER_MODEL")
        .unwrap_or_else(|_| models::DEFAULT_WHISPER_MODEL.to_string());
    let model = models::whisper_model(&name, &mut |_, _| {})
        .map_err(|e| ToolError::BadArgs(e.to_string()))?;
    let opts = stt::SttOptions {
        language,
        ..Default::default()
    };
    stt::transcribe(sc, &model, path, range, &opts).map_err(|e| ToolError::BadArgs(e.to_string()))
}
