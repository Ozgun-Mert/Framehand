//! Where the compositor gets pictures from. Two modes over the same frame
//! addressing (plan P10): preview decodes single frames, export keeps one
//! sequential reader per media file.

use crate::{RenderError, RenderResult};
use framehand_core::media::{MediaKind, MediaRecord};
use framehand_core::memory::{Character, Memory};
use framehand_core::project::Project;
use framehand_core::Rational;
use framehand_media::{decode_frame, decode_image, FrameReader, RgbaImage, Sidecar};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub trait FrameSource {
    fn record(&self, id: &str) -> Option<&MediaRecord>;
    /// Frame `index` of a video (at its own rate), or the picture of an image.
    fn picture(&mut self, id: &str, index: i64) -> RenderResult<Arc<RgbaImage>>;
    /// SVG markup of an `.svg` media item.
    fn svg(&mut self, id: &str) -> RenderResult<Arc<String>>;
    /// Absolute path of a media file (for audio mixing).
    fn path(&self, id: &str) -> Option<PathBuf>;
    /// A character from the project memory version the timeline is pinned to.
    fn character(&self, id: &str) -> RenderResult<Arc<Character>> {
        Err(RenderError::Missing(format!("character {id}")))
    }
    /// A LUT from the project's `luts/` folder.
    fn lut(&mut self, file: &str) -> RenderResult<Arc<crate::color::Lut>> {
        Err(RenderError::Missing(format!("LUT {file}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Random access, one decode per request, small cache.
    Preview,
    /// Sequential readers kept open between frames.
    Export,
}

/// Media of a project, read through the FFmpeg sidecar.
pub struct MediaSource {
    sc: Sidecar,
    mode: Mode,
    records: HashMap<String, MediaRecord>,
    paths: HashMap<String, PathBuf>,
    readers: HashMap<String, FrameReader>,
    stills: HashMap<String, Arc<RgbaImage>>,
    svgs: HashMap<String, Arc<String>>,
    characters: HashMap<String, Arc<Character>>,
    luts_dir: Option<PathBuf>,
    /// Low-resolution copies to decode instead of the originals (editor
    /// playback only; exports always read the originals).
    proxies: HashMap<String, (PathBuf, (u32, u32))>,
    luts: HashMap<String, Arc<crate::color::Lut>>,
    cache: VecDeque<((String, i64), Arc<RgbaImage>)>,
    pub cache_frames: usize,
}

/// The height in a proxy's file name (`cache/proxies/<id>-540p.mp4`).
pub fn proxy_height(rel: &str) -> Option<u32> {
    let stem = Path::new(rel).file_stem()?.to_str()?;
    stem.rsplit('-').next()?.strip_suffix('p')?.parse().ok()
}

/// Frame rate used to address a video's frames.
pub fn media_rate(rec: &MediaRecord) -> Rational {
    rec.info.fps.unwrap_or(Rational::fps(30))
}

impl MediaSource {
    pub fn new(
        sc: Sidecar,
        mode: Mode,
        media: impl IntoIterator<Item = (MediaRecord, PathBuf)>,
    ) -> Self {
        let mut records = HashMap::new();
        let mut paths = HashMap::new();
        for (r, p) in media {
            paths.insert(r.id.clone(), p);
            records.insert(r.id.clone(), r);
        }
        Self {
            sc,
            mode,
            records,
            paths,
            readers: HashMap::new(),
            stills: HashMap::new(),
            svgs: HashMap::new(),
            characters: HashMap::new(),
            luts_dir: None,
            proxies: HashMap::new(),
            luts: HashMap::new(),
            cache: VecDeque::new(),
            cache_frames: 24,
        }
    }

    /// All media of a project.
    pub fn for_project(project: &Project, sc: Sidecar, mode: Mode) -> RenderResult<Self> {
        let media = project
            .media()
            .map_err(|e| RenderError::Missing(e.to_string()))?;
        Ok(Self::new(
            sc,
            mode,
            media.into_iter().map(|m| {
                let p = project.media_path(&m);
                (m, p)
            }),
        )
        .with_luts(project.root().join("luts")))
    }

    /// Use the characters of this memory version (the timeline's pin).
    pub fn with_memory(mut self, memory: &Memory) -> Self {
        self.characters = memory
            .characters
            .iter()
            .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
            .collect();
        self
    }

    /// Decode videos from their proxies where a project has made them.
    pub fn with_proxies(mut self, project: &Project) -> Self {
        for (id, rec) in &self.records {
            let (Some(rel), Some(w), Some(h)) = (&rec.proxy, rec.info.width, rec.info.height)
            else {
                continue;
            };
            let path = project.root().join(rel);
            let Some(ph) = proxy_height(rel) else {
                continue;
            };
            if !path.is_file() || ph >= h {
                continue;
            }
            let pw = ((w as u64 * ph as u64 / h.max(1) as u64) as u32 / 2 * 2).max(2);
            self.proxies.insert(id.clone(), (path, (pw, ph)));
        }
        self
    }

    /// Where `lut` effects find their `.cube` files.
    pub fn with_luts(mut self, dir: PathBuf) -> Self {
        self.luts_dir = Some(dir);
        self
    }

    pub fn sidecar(&self) -> &Sidecar {
        &self.sc
    }

    fn size(rec: &MediaRecord) -> RenderResult<(u32, u32)> {
        match (rec.info.width, rec.info.height) {
            (Some(w), Some(h)) => Ok((w, h)),
            _ => Err(RenderError::Missing(format!(
                "{} has no picture size (not probed?)",
                rec.id
            ))),
        }
    }
}

impl FrameSource for MediaSource {
    fn record(&self, id: &str) -> Option<&MediaRecord> {
        self.records.get(id)
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        self.paths.get(id).cloned()
    }

    fn character(&self, id: &str) -> RenderResult<Arc<Character>> {
        self.characters.get(id).cloned().ok_or_else(|| {
            RenderError::Missing(format!(
                "character {id} is not in the memory version this video uses"
            ))
        })
    }

    fn picture(&mut self, id: &str, index: i64) -> RenderResult<Arc<RgbaImage>> {
        let rec = self
            .records
            .get(id)
            .ok_or_else(|| RenderError::Missing(format!("media {id}")))?;
        let path = self.paths[id].clone();
        let size = Self::size(rec)?;
        match rec.kind {
            MediaKind::Image => {
                if let Some(img) = self.stills.get(id) {
                    return Ok(img.clone());
                }
                let img = Arc::new(decode_image(&self.sc, &path, size)?);
                self.stills.insert(id.to_string(), img.clone());
                Ok(img)
            }
            MediaKind::Video => {
                let rate = media_rate(rec);
                let (path, size) = match self.proxies.get(id) {
                    Some((p, s)) => (p.clone(), *s),
                    None => (path, size),
                };
                // Past the end, hold the last frame, the same way in both modes.
                let last = rec
                    .info
                    .duration_secs
                    .map(|d| (d * rate.as_f64()).ceil() as i64 - 1)
                    .unwrap_or(i64::MAX)
                    .max(0);
                let index = index.clamp(0, last);
                let key = (id.to_string(), index);
                if let Some((_, img)) = self.cache.iter().find(|(k, _)| *k == key) {
                    return Ok(img.clone());
                }
                let img = Arc::new(match self.mode {
                    Mode::Preview => match decode_frame(&self.sc, &path, index, rate, size) {
                        Ok(f) => f,
                        // Duration estimates can overshoot by a frame; use the reader's hold.
                        Err(_) => FrameReader::new(&self.sc, &path, rate, size)
                            .frame(index)?
                            .clone(),
                    },
                    Mode::Export => self
                        .readers
                        .entry(id.to_string())
                        .or_insert_with(|| FrameReader::new(&self.sc, &path, rate, size))
                        .frame(index)?
                        .clone(),
                });
                self.cache.push_back((key, img.clone()));
                while self.cache.len() > self.cache_frames {
                    self.cache.pop_front();
                }
                Ok(img)
            }
            other => Err(RenderError::Missing(format!(
                "{id} is {other:?}, not a picture"
            ))),
        }
    }

    fn svg(&mut self, id: &str) -> RenderResult<Arc<String>> {
        if let Some(s) = self.svgs.get(id) {
            return Ok(s.clone());
        }
        let path = self
            .paths
            .get(id)
            .ok_or_else(|| RenderError::Missing(format!("media {id}")))?;
        let text = Arc::new(
            std::fs::read_to_string(path)
                .map_err(|e| RenderError::Missing(format!("{id}: {e}")))?,
        );
        self.svgs.insert(id.to_string(), text.clone());
        Ok(text)
    }

    fn lut(&mut self, file: &str) -> RenderResult<Arc<crate::color::Lut>> {
        if let Some(l) = self.luts.get(file) {
            return Ok(l.clone());
        }
        let dir = self
            .luts_dir
            .as_ref()
            .ok_or_else(|| RenderError::Missing(format!("LUT {file} (no luts folder)")))?;
        if file.contains(['/', '\\']) || file.starts_with('.') {
            return Err(RenderError::Missing(format!("LUT {file}")));
        }
        let l = Arc::new(crate::color::Lut::load(&dir.join(file))?);
        self.luts.insert(file.to_string(), l.clone());
        Ok(l)
    }
}
