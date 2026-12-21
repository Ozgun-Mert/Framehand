//! M5 tools: colour and effects, adjustment items, LUTs, the track mixer and
//! export presets. The editor uses the same tools (RULES 9).

use super::*;
use framehand_core::effect::Effect;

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
        let text = std::fs::read_to_string(&path)
            .map_err(|e| ToolError::BadArgs(format!("{}: {e}", path.display())))?;
        let lut = framehand_render::color::Lut::parse(&text)
            .map_err(|e| ToolError::BadArgs(format!("{}: {e}", path.display())))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.to_lowercase().ends_with(".cube"))
            .ok_or_else(|| ToolError::BadArgs("give a .cube file".into()))?
            .to_string();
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

    pub(crate) fn export_presets(&self) -> Output {
        let mut t = String::from("export presets (render_export preset):");
        for p in framehand_render::named_presets() {
            t.push_str(&format!("\n{} {}", p.id, p.label));
        }
        Output::text(t)
    }
}
