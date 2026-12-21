//! M6 tools: OTIO export, playback proxies and templates.

use super::*;
use framehand_core::project::slugify;

/// Templates that come with Framehand. Each is a small timeline whose video
/// tracks get copied onto a video (ids are made fresh).
fn builtin_templates() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "title_card",
            "Centred title and subtitle on a dark card, 4 seconds",
            json!({"tracks": [{"kind": "video", "name": "Title card", "items": [
                {"type": "shape", "id": "", "duration": 100, "fill": "#14151a",
                 "shape": {"kind": "rect", "width": 3840, "height": 2160}},
            ]}, {"kind": "video", "name": "Title text", "items": [
                {"type": "text", "id": "", "text": "Title", "duration": 100,
                 "style": {"size": 110, "weight": 700, "color": "#ffffff"},
                 "transform": {"position": [0, -40], "opacity": {"keyframes": [{"t": 0, "v": 0}, {"t": 12, "v": 1}, {"t": 88, "v": 1}, {"t": 99, "v": 0}]}}},
            ]}, {"kind": "video", "name": "Subtitle", "items": [
                {"type": "gap", "duration": 8},
                {"type": "text", "id": "", "text": "Subtitle", "duration": 92,
                 "style": {"size": 48, "color": "#c9c6c0"}, "transform": {"position": [0, 60]}},
            ]}]}),
        ),
        (
            "lower_third",
            "Name and role in a bar at the bottom left, 5 seconds",
            json!({"tracks": [{"kind": "video", "name": "Lower third bar", "items": [
                {"type": "shape", "id": "", "duration": 125, "fill": "#e8743bdd",
                 "shape": {"kind": "rect", "width": 720, "height": 130, "radius": 10},
                 "transform": {"position": [-540, 360]}},
            ]}, {"kind": "video", "name": "Lower third text", "items": [
                {"type": "text", "id": "", "text": "Name Surname\nRole", "duration": 125,
                 "style": {"size": 46, "weight": 700, "color": "#1a1a1a", "align": "left", "max_width": 660},
                 "transform": {"position": [-540, 360]}},
            ]}]}),
        ),
        (
            "vertical_hook",
            "Big hook text at the top of a vertical short, 3 seconds",
            json!({"tracks": [{"kind": "video", "name": "Hook", "items": [
                {"type": "text", "id": "", "text": "Wait for it…", "duration": 75,
                 "style": {"size": 84, "weight": 800, "color": "#ffffff", "background": "#000000aa", "padding": 24, "max_width": 900},
                 "transform": {"position": [0, -620], "scale": {"keyframes": [{"t": 0, "v": 0.8, "easing": "ease_out"}, {"t": 8, "v": 1}]}}},
            ]}]}),
        ),
    ]
}

impl Workspace {
    fn templates_dir(&self) -> PathBuf {
        self.project.root().join("templates")
    }

    /// Built-in and project templates: (id, description, tracks).
    fn templates(&self) -> Vec<(String, String, Value)> {
        let mut out: Vec<(String, String, Value)> = builtin_templates()
            .into_iter()
            .map(|(id, d, v)| (id.to_string(), d.to_string(), v))
            .collect();
        if let Ok(rd) = std::fs::read_dir(self.templates_dir()) {
            let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            files.sort();
            for p in files {
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Ok(v) = std::fs::read(&p)
                    .map_err(|_| ())
                    .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
                else {
                    continue;
                };
                let id = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                let desc = v["description"]
                    .as_str()
                    .unwrap_or("saved from a video")
                    .to_string();
                out.push((id, desc, v));
            }
        }
        out
    }

    pub(crate) fn template_list(&self) -> Output {
        let mut t = String::from("templates (template_apply):");
        for (id, d, _) in self.templates() {
            t.push_str(&format!("\n{id}: {d}"));
        }
        Output::text(t)
    }

    /// Save a video's video tracks (or a time span of them) as a template.
    pub(crate) fn template_save(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let name = s(args, "name")?;
        let id = slugify(name);
        if id.is_empty() || builtin_templates().iter().any(|(b, _, _)| slugify(b) == id) {
            return bad(format!("pick another name than {name:?}"));
        }
        let tl = self.timeline(video)?;
        let tracks: Vec<Value> = tl
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video && !t.items.is_empty())
            .map(|t| {
                let items: Vec<Value> = t
                    .items
                    .iter()
                    .map(|i| {
                        let mut v = serde_json::to_value(i).expect("item");
                        if v.get("id").is_some() {
                            v["id"] = json!("");
                        }
                        v
                    })
                    .collect();
                json!({"kind": "video", "name": t.name, "items": items})
            })
            .collect();
        if tracks.is_empty() {
            return bad("the video has nothing on its video tracks to save");
        }
        let dir = self.templates_dir();
        std::fs::create_dir_all(&dir).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        let doc = json!({
            "description": opt_s(args, "description").unwrap_or(name),
            "from": {"video": tl.id, "rev": tl.rev, "format": tl.format},
            "tracks": tracks,
        });
        framehand_core::project::write_json_atomic(&dir.join(format!("{id}.json")), &doc)?;
        Ok(Output::text(format!(
            "saved template {id} ({} tracks)",
            doc["tracks"].as_array().map(|a| a.len()).unwrap_or(0)
        )))
    }

    /// Copy a template's tracks onto a video at `at`, as new tracks on top.
    pub(crate) fn template_apply(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let name = s(args, "template")?;
        let at = self.time(video, args, "at")?.unwrap_or(0);
        let Some((id, _, doc)) = self.templates().into_iter().find(|(id, _, _)| id == name) else {
            let ids: Vec<String> = self.templates().into_iter().map(|t| t.0).collect();
            return bad(format!("no template {name} (have: {})", ids.join(", ")));
        };
        let tl = self.timeline(video)?;
        let mut taken: Vec<String> = tl.tracks.iter().map(|t| t.id.clone()).collect();
        let mut cmds = vec![];
        for (n, track) in doc["tracks"].as_array().into_iter().flatten().enumerate() {
            let tid = (1..)
                .map(|k| {
                    format!(
                        "trk_{}{}",
                        slugify(&id).replace('-', "_"),
                        if n + k == 1 {
                            String::new()
                        } else {
                            (n + k).to_string()
                        }
                    )
                })
                .find(|c| !taken.contains(c))
                .expect("free id");
            taken.push(tid.clone());
            cmds.push(Command::AddTrack {
                id: Some(tid.clone()),
                kind: TrackKind::Video,
                name: track["name"].as_str().map(String::from),
                index: None,
            });
            let mut t = at;
            for item in track["items"].as_array().into_iter().flatten() {
                let it: Item = serde_json::from_value(item.clone())
                    .map_err(|e| ToolError::BadArgs(format!("template {id}: {e}")))?;
                let d = it.duration();
                if !matches!(it, Item::Gap(_) | Item::Transition(_)) && d > 0 {
                    cmds.push(Command::Place {
                        track: tid.clone(),
                        at: t,
                        item: it,
                        mode: Default::default(),
                    });
                }
                t += d;
            }
        }
        let a = self.apply(video, &format!("apply template {id}"), cmds, vec![])?;
        self.report(video, &a)
    }

    /// Write the video as OpenTimelineIO next to its renders.
    pub(crate) fn export_otio(&mut self, args: &Value) -> ToolResult<Output> {
        let video = s(args, "video")?;
        let tl = self.timeline(video)?;
        let media = self.project.media()?;
        let project = &self.project;
        let doc = framehand_core::otio::to_otio(&tl, &|id| {
            media
                .iter()
                .find(|m| m.id == id)
                .map(|m| (m.clone(), project.media_path(m)))
        });
        let out = project
            .renders_dir(video)
            .join(format!("{video}-rev{}.otio", tl.rev));
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d).map_err(|e| ToolError::BadArgs(e.to_string()))?;
        }
        std::fs::write(&out, serde_json::to_vec_pretty(&doc).expect("json"))
            .map_err(|e| ToolError::BadArgs(e.to_string()))?;
        Ok(Output::text(format!(
            "wrote {} (open it in DaVinci Resolve, Premiere or any OTIO tool; titles and graphics come across as placeholders)",
            out.display()
        )))
    }

    /// Make a playback proxy for a video file (background job).
    pub(crate) fn media_proxy(&mut self, args: &Value) -> ToolResult<Output> {
        let id = s(args, "media")?.to_string();
        let height = arg(args, "height")
            .and_then(Value::as_u64)
            .unwrap_or(540)
            .clamp(144, 1080) as u32;
        let rec = self.project.media_record(&id)?;
        if rec.kind != framehand_core::media::MediaKind::Video {
            return bad(format!("{id} is not a video"));
        }
        if rec.info.height.is_some_and(|h| h <= height) {
            return Ok(Output::text(format!(
                "{id} is already {}p or smaller; no proxy needed",
                rec.info.height.unwrap_or(0)
            )));
        }
        let sc = self.sidecar()?;
        let src = self.project.media_path(&rec);
        let rel = format!("cache/proxies/{id}-{height}p.mp4");
        let root = self.project.root().to_path_buf();
        let rate = framehand_render::source::media_rate(&rec);
        let job = self.jobs.submit("proxy", &format!("proxy {id}"), move |p| {
            let out = root.join(&rel);
            std::fs::create_dir_all(out.parent().expect("dir")).map_err(|e| e.to_string())?;
            let tmp = out.with_extension("part.mp4");
            p.set(0.05, "making proxy");
            framehand_media::make_proxy(&sc, &src, rate, height, &tmp)
                .map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
            let project = Project::open(&root).map_err(|e| e.to_string())?;
            let mut rec = project.media_record(&id).map_err(|e| e.to_string())?;
            rec.proxy = Some(rel.clone());
            project.update_media(&rec).map_err(|e| e.to_string())?;
            Ok(json!({"path": out, "media": id}))
        });
        if b(args, "wait") {
            return match self.jobs.wait(&job) {
                Some(JobStatus::Done { result }) => Ok(Output::text(format!(
                    "proxy ready: {}",
                    result["path"].as_str().unwrap_or_default()
                ))),
                Some(JobStatus::Failed { error }) => bad(format!("proxy failed: {error}")),
                other => bad(format!("proxy job ended as {other:?}")),
            };
        }
        Ok(Output::text(format!(
            "making a {height}p proxy as job {job}"
        )))
    }
}
