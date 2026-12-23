//! M5 tools: colour and effects, adjustment items, LUTs, the track mixer and
//! export presets. The editor uses the same tools (RULES 9).

use super::*;
use framehand_core::effect::Effect;
use framehand_core::jobs::JobInfo;
use framehand_media::RgbaImage;

/// Playback state: a media source with sequential readers, rebuilt when the
/// video or its media change.
pub(crate) struct Player {
    video: String,
    key: (u64, usize, Option<String>, bool),
    src: MediaSource,
    /// Frames rendered at this revision, for scrubbing back and forth (M6).
    frames: std::collections::VecDeque<((i64, u32), std::sync::Arc<RgbaImage>)>,
}

/// Rendered frames kept per video for the editor.
const FRAME_CACHE: usize = 48;

impl Workspace {
    fn luts_dir(&self) -> PathBuf {
        self.project.root().join("luts")
    }

    /// `.cube` files in the project's luts/ folder.
    pub fn luts(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.luts_dir())
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| n.to_lowercase().ends_with(".cube"))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    fn item_effects(&mut self, video: &str, id: &str) -> ToolResult<Vec<Effect>> {
        let tl = self.timeline(video)?;
        match tl.item(id) {
            Some(Item::Clip(c)) => Ok(c.effects.clone()),
            Some(Item::Adjustment(a)) => Ok(a.effects.clone()),
            Some(_) => bad(format!(
                "{id} can't take effects (media clips and adjustment items can)"
            )),
            None => bad(format!("no item {id}")),
        }
    }

    fn set_effects(
        &mut self,
        video: &str,
        id: &str,
        effects: Vec<Effect>,
        label: &str,
        args: &Value,
    ) -> ToolResult<Output> {
        let a = self.apply(
            video,
            label,
            vec![Command::SetProp {
                id: id.into(),
                path: "/effects".into(),
                value: serde_json::to_value(effects).expect("effects"),
            }],
            Self::expect_of(args, id),
        )?;
        self.report(video, &a)
    }

    fn parse_effect(&self, v: &Value) -> ToolResult<Effect> {
        let e: Effect = serde_json::from_value(v.clone()).map_err(|e| {
            ToolError::BadArgs(format!(
                "effect: {e}. Types: color (exposure, contrast, saturation, temperature, tint), lut (file, strength), blur (radius), vignette (amount)"
            ))
        })?;
        e.check().map_err(ToolError::BadArgs)?;
        if let framehand_core::effect::EffectKind::Lut { file, .. } = &e.kind {
            let have = self.luts();
            if !have.contains(file) {
                return bad(format!(
                    "no LUT {file} in luts/ (have: {}). Import one with lut_import.",
                    if have.is_empty() {
                        "none".into()
                    } else {
                        have.join(", ")
                    }
                ));
            }
        }
        Ok(e)
    }

    pub(crate) fn effect_add(&mut self, args: &Value) -> ToolResult<Output> {
        let (video, id) = (s(args, "video")?, s(args, "id")?);
        let e = self.parse_effect(
            arg(args, "effect").ok_or_else(|| ToolError::BadArgs("missing `effect`".into()))?,
        )?;
        let mut list = self.item_effects(video, id)?;
        let label = format!("add {} to {id}", e.label());
        match arg(args, "index").and_then(Value::as_u64) {
            Some(i) if (i as usize) <= list.len() => list.insert(i as usize, e),
            Some(i) => return bad(format!("index {i} is past the end ({})", list.len())),
            None => list.push(e),
        }
        self.set_effects(video, id, list, &label, args)
    }

    pub(crate) fn effect_remove(&mut self, args: &Value) -> ToolResult<Output> {
        let (video, id) = (s(args, "video")?, s(args, "id")?);
        let i = arg(args, "index")
            .and_then(Value::as_u64)
            .ok_or_else(|| ToolError::BadArgs("missing `index`".into()))? as usize;
        let mut list = self.item_effects(video, id)?;
        if i >= list.len() {
            return bad(format!("{id} has {} effects", list.len()));
        }
        let gone = list.remove(i);
        self.set_effects(
            video,
            id,
            list,
            &format!("remove {} from {id}", gone.label()),
            args,
        )
    }

    /// An adjustment item on its own track above everything else.
    pub(crate) fn adjustment_add(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let at = self.req_time(video, args, "at")?;
        let duration = self.req_time(video, args, "duration")?;
        let effects: Vec<Effect> = match arg(args, "effects") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| self.parse_effect(v))
                .collect::<ToolResult<_>>()?,
            Some(_) => return bad("effects must be a list"),
            None => vec![],
        };
        let tl = self.timeline(video)?;
        let mut cmds = vec![];
        let track = match opt_s(args, "track") {
            Some(t) => t.to_string(),
            None => {
                let taken: Vec<&str> = tl.tracks.iter().map(|t| t.id.as_str()).collect();
                let id = (1..)
                    .map(|n| {
                        if n == 1 {
                            "trk_adj".to_string()
                        } else {
                            format!("trk_adj{n}")
                        }
                    })
                    .find(|c| !taken.contains(&c.as_str()))
                    .expect("free id");
                cmds.push(Command::AddTrack {
                    id: Some(id.clone()),
                    kind: TrackKind::Video,
                    name: Some("Adjust".into()),
                    index: None,
                });
                id
            }
        };
        cmds.push(Command::Place {
            track,
            at,
            item: Item::Adjustment(framehand_core::timeline::AdjustmentClip {
                id: String::new(),
                duration,
                effects,
                rev: 0,
            }),
            mode: Default::default(),
        });
        let a = self.apply(video, "add adjustment", cmds, vec![])?;
        self.report(video, &a)
    }

    pub(crate) fn lut_import(&mut self, args: &Value) -> ToolResult<Output> {
        let path = PathBuf::from(s(args, "path")?);
        // Check the name before reading, so only .cube files are ever opened.
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.to_lowercase().ends_with(".cube") && !n.starts_with('.'))
            .ok_or_else(|| ToolError::BadArgs("give a .cube file".into()))?
            .to_string();
        self.check_fence(&path)?;
        let path = if self.fenced && path.is_relative() {
            self.project.folder().join(path)
        } else {
            path
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|e| ToolError::BadArgs(format!("{}: {e}", path.display())))?;
        let lut = framehand_render::color::Lut::parse(&text)
            .map_err(|e| ToolError::BadArgs(format!("{}: {e}", path.display())))?;
        let dir = self.luts_dir();
        std::fs::create_dir_all(&dir).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        std::fs::write(dir.join(&name), text).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        Ok(Output::text(format!(
            "imported LUT {name} ({}³). Use it with effect_add {{\"type\": \"lut\", \"file\": \"{name}\"}}",
            lut.size
        )))
    }

    pub(crate) fn track_set(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let track = s(args, "track")?;
        let cmd = Command::SetTrack {
            track: track.into(),
            name: opt_s(args, "name").map(String::from),
            muted: arg(args, "muted").and_then(Value::as_bool),
            hidden: arg(args, "hidden").and_then(Value::as_bool),
            locked: arg(args, "locked").and_then(Value::as_bool),
            volume: arg(args, "volume").and_then(Value::as_f64),
        };
        let a = self.apply(video, &format!("set track {track}"), vec![cmd], vec![])?;
        self.report(video, &a)
    }

    pub(crate) fn export_presets(&mut self) -> ToolResult<Output> {
        let mut t = String::from("export presets (render_export preset):");
        for p in framehand_render::named_presets() {
            t.push_str(&format!("\n{} {}", p.id, p.label));
            if let Some(m) = p.max_secs {
                t.push_str(&format!(", up to {}", fmt_secs(m as f64)));
            }
            if let Some(l) = p.loudness {
                t.push_str(&format!(", sound at {l:.0} LUFS"));
            }
        }
        let sc = self.sidecar()?;
        let cards = framehand_media::working_hardware(&sc);
        t.push_str(&format!(
            "\nH.264/H.265 encoders on this PC: {}CPU",
            cards
                .iter()
                .map(|c| format!("{}, ", c.label()))
                .collect::<String>()
        ));
        Ok(Output::text(t))
    }

    /// One frame for the editor's monitors, `width` pixels wide (height
    /// follows the video's shape). Playing forward reuses open decoders.
    pub fn frame_rgba(&mut self, video: &str, frame: i64, width: u32) -> ToolResult<RgbaImage> {
        Ok((*self.frame_cached(video, frame, width)?).clone())
    }

    /// Like `frame_rgba`, sharing the cached picture.
    pub fn frame_cached(
        &mut self,
        video: &str,
        frame: i64,
        width: u32,
    ) -> ToolResult<std::sync::Arc<RgbaImage>> {
        let tl = self.timeline(video)?;
        let width = width.clamp(32, 3840);
        let height = ((width as u64 * tl.format.height as u64 / tl.format.width.max(1) as u64)
            as u32)
            .max(2);
        let media = self.project.media().unwrap_or_default();
        let key = (
            tl.rev,
            media.len() + media.iter().filter(|m| m.proxy.is_some()).count() * 1000,
            tl.memory_version.clone(),
            self.use_proxies,
        );
        let fresh = self
            .player
            .as_ref()
            .is_none_or(|p| p.video != video || p.key != key);
        if fresh {
            let mut src = self.sources_for(&tl, Mode::Export)?;
            if self.use_proxies {
                src = src.with_proxies(&self.project);
            }
            self.player = Some(Player {
                video: video.to_string(),
                key,
                src,
                frames: Default::default(),
            });
        }
        let mut player = self.player.take().expect("set");
        let k = (frame.max(0), width);
        if let Some((_, img)) = player.frames.iter().find(|(kk, _)| *kk == k) {
            let img = img.clone();
            self.player = Some(player);
            return Ok(img);
        }
        let r = self.compositor().and_then(|c| {
            Ok(c.render_frame_sized(&tl, frame.max(0), &mut player.src, (width, height))?)
        });
        let r = r.map(|img| {
            let img = std::sync::Arc::new(img);
            player.frames.push_back((k, img.clone()));
            while player.frames.len() > FRAME_CACHE {
                player.frames.pop_front();
            }
            img
        });
        self.player = Some(player);
        r
    }

    /// Play from proxies where they exist (the editor's setting).
    pub fn set_use_proxies(&mut self, on: bool) {
        self.use_proxies = on;
    }

    /// The video's sound mixed to a WAV for playback in the editor, cached
    /// per revision under `cache/preview/`.
    pub fn preview_mix(&mut self, video: &str) -> ToolResult<PathBuf> {
        let tl = self.timeline(video)?;
        let dir = self.project.root().join("cache").join("preview");
        std::fs::create_dir_all(&dir).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let out = dir.join(format!("{video}-rev{}.wav", tl.rev));
        if out.is_file() {
            return Ok(out);
        }
        // Old mixes of this video are no longer needed.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with(&format!("{video}-rev")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let sc = self.sidecar()?;
        let src = self.sources_for(&tl, Mode::Preview)?;
        let pieces = framehand_render::audio_plan(&tl, &src);
        let secs = tl.format.fps.frames_to_secs(tl.duration().max(1));
        let tmp = out.with_extension("part.wav");
        framehand_media::mix_audio(&sc, &pieces, secs, tl.format.sample_rate, &tmp)?;
        std::fs::rename(&tmp, &out).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        Ok(out)
    }

    pub fn jobs(&self) -> Vec<JobInfo> {
        self.jobs.list()
    }

    pub fn cancel_job(&self, id: &str) {
        self.jobs.cancel(id)
    }
}
