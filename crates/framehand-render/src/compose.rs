//! Builds one vello scene per timeline frame. The same code renders preview
//! frames and export frames (plan P10), so they can't drift apart.

use crate::color;
use crate::gpu::Gpu;
use crate::source::FrameSource;
use crate::text::{self, Fonts};
use crate::{RenderError, RenderResult};
use framehand_core::effect::EffectAt;
use framehand_core::media::MediaKind;
use framehand_core::time::{convert_frames, Frames, Range};
use framehand_core::timeline::*;
use framehand_media::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;
use vello::kurbo::{Affine, Ellipse, Rect, RoundedRect, Stroke};
use vello::peniko::{
    self, Blob, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, Mix,
};
use vello_svg::usvg;

pub struct Compositor {
    pub gpu: Gpu,
    pub fonts: Fonts,
    svg_trees: HashMap<u64, Arc<usvg::Tree>>,
    svg_options: usvg::Options<'static>,
    /// Recently drawn pictures. Reusing a brush lets the GPU keep the
    /// picture resident instead of uploading it again every frame.
    brushes: std::collections::VecDeque<((String, i64, String), ImageBrush)>,
}

/// One thing to draw from a track at a frame.
struct Draw<'a> {
    item: &'a Item,
    /// Frames since the item's start (may be outside 0..duration during transitions).
    local: Frames,
    alpha: f64,
    /// Black behind it (dip-to-black transitions).
    black_under: bool,
}

fn color(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

fn hex(s: &str) -> Color {
    color(parse_color(s).unwrap_or([255, 0, 255, 255]))
}

fn hash_str(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

impl Compositor {
    pub fn new() -> RenderResult<Self> {
        let mut svg_options = usvg::Options {
            // A drawing's pictures come inside it. By default it could also
            // name any file on this PC, and drawings come from agents and
            // the web (M10).
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        svg_options
            .fontdb_mut()
            .load_font_data(crate::text::INTER_REGULAR.to_vec());
        svg_options
            .fontdb_mut()
            .load_font_data(crate::text::INTER_BOLD.to_vec());
        Ok(Self {
            gpu: Gpu::new()?,
            fonts: Fonts::new(),
            svg_trees: HashMap::new(),
            svg_options,
            brushes: Default::default(),
        })
    }

    /// Render timeline frame `frame` at the timeline's own size.
    pub fn render_frame(
        &mut self,
        tl: &Timeline,
        frame: Frames,
        src: &mut dyn FrameSource,
    ) -> RenderResult<RgbaImage> {
        let size = (tl.format.width, tl.format.height);
        self.render_frame_sized(tl, frame, src, size)
    }

    /// Render at another size (thumbnails, contact sheets, small previews).
    pub fn render_frame_sized(
        &mut self,
        tl: &Timeline,
        frame: Frames,
        src: &mut dyn FrameSource,
        size: (u32, u32),
    ) -> RenderResult<RgbaImage> {
        let (fw, fh) = (tl.format.width as f64, tl.format.height as f64);
        let global = Affine::scale_non_uniform(size.0 as f64 / fw, size.1 as f64 / fh);
        let frame_rect = Rect::new(0.0, 0.0, fw, fh);
        let mut scene = self.base_scene(global, frame_rect, None);
        for track in &tl.tracks {
            if track.kind != TrackKind::Video || track.hidden {
                continue;
            }
            for d in active(track, frame) {
                if let Item::Adjustment(a) = d.item {
                    // Everything drawn so far gets the effects: flatten it
                    // to a picture, grade that, and keep drawing on top.
                    let fx: Vec<EffectAt> =
                        a.effects.iter().filter_map(|e| e.at(d.local)).collect();
                    if fx.is_empty() || d.alpha <= 0.0 {
                        continue;
                    }
                    let data = self.gpu.render(&scene, size)?;
                    let mut img = RgbaImage {
                        width: size.0,
                        height: size.1,
                        data,
                    };
                    let before = (d.alpha < 1.0).then(|| img.clone());
                    color::apply_effects(&mut img, &fx, size.0 as f64 / fw, &mut |f| src.lut(f))?;
                    if let Some(b) = before {
                        mix_into(&mut img, &b, d.alpha as f32);
                    }
                    scene = self.base_scene(global, frame_rect, Some(img));
                    continue;
                }
                if d.black_under {
                    scene.fill(
                        Fill::NonZero,
                        global,
                        Color::from_rgba8(0, 0, 0, 255),
                        None,
                        &frame_rect,
                    );
                }
                self.draw_item(&mut scene, tl, &d, src, global, frame_rect)?;
            }
        }
        let data = self.gpu.render(&scene, size)?;
        Ok(RgbaImage {
            width: size.0,
            height: size.1,
            data,
        })
    }

    /// A black frame, or a picture at output size to keep drawing on.
    fn base_scene(
        &self,
        global: Affine,
        frame_rect: Rect,
        under: Option<RgbaImage>,
    ) -> vello::Scene {
        let mut scene = vello::Scene::new();
        scene.fill(
            Fill::NonZero,
            global,
            Color::from_rgba8(0, 0, 0, 255),
            None,
            &frame_rect,
        );
        if let Some(img) = under {
            let b = ImageBrush::new(ImageData {
                data: Blob::new(Arc::new(img.data)),
                format: ImageFormat::Rgba8,
                alpha_type: ImageAlphaType::Alpha,
                width: img.width,
                height: img.height,
            });
            scene.draw_image(&b, Affine::IDENTITY);
        }
        scene
    }

    /// The vello scene for one frame, ignoring adjustment items (tests).
    pub fn scene(
        &mut self,
        tl: &Timeline,
        frame: Frames,
        src: &mut dyn FrameSource,
        size: (u32, u32),
    ) -> RenderResult<vello::Scene> {
        let mut scene = vello::Scene::new();
        let (fw, fh) = (tl.format.width as f64, tl.format.height as f64);
        let global = Affine::scale_non_uniform(size.0 as f64 / fw, size.1 as f64 / fh);
        let frame_rect = Rect::new(0.0, 0.0, fw, fh);
        scene.fill(
            Fill::NonZero,
            global,
            Color::from_rgba8(0, 0, 0, 255),
            None,
            &frame_rect,
        );
        for track in &tl.tracks {
            if track.kind != TrackKind::Video || track.hidden {
                continue;
            }
            for d in active(track, frame) {
                if d.black_under {
                    scene.fill(
                        Fill::NonZero,
                        global,
                        Color::from_rgba8(0, 0, 0, 255),
                        None,
                        &frame_rect,
                    );
                }
                self.draw_item(&mut scene, tl, &d, src, global, frame_rect)?;
            }
        }
        Ok(scene)
    }

    fn draw_item(
        &mut self,
        scene: &mut vello::Scene,
        tl: &Timeline,
        d: &Draw,
        src: &mut dyn FrameSource,
        global: Affine,
        frame_rect: Rect,
    ) -> RenderResult<()> {
        let Some(t) = d.item.transform() else {
            return Ok(());
        };
        let alpha = (t.opacity.at(d.local) * d.alpha).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return Ok(());
        }
        let (fw, fh) = (tl.format.width as f64, tl.format.height as f64);
        let pos = t.position.at(d.local);
        let s = t.scale.at(d.local);
        let rot = t.rotation.at(d.local).to_radians();
        // Box size of the item, its draw callback (in box coordinates).
        let place = |bw: f64, bh: f64| {
            global
                * Affine::translate((fw / 2.0 + pos[0], fh / 2.0 + pos[1]))
                * Affine::rotate(rot)
                * Affine::scale(s)
                * Affine::translate((-bw / 2.0, -bh / 2.0))
        };
        let layer = alpha < 1.0;
        if layer {
            scene.push_layer(
                Fill::NonZero,
                Mix::Normal,
                alpha as f32,
                global,
                &frame_rect,
            );
        }
        match d.item {
            Item::Clip(c) => {
                let rec = src
                    .record(&c.media)
                    .ok_or_else(|| RenderError::Missing(format!("media {}", c.media)))?
                    .clone();
                match rec.kind {
                    MediaKind::Video | MediaKind::Image => {
                        let index = if rec.kind == MediaKind::Video {
                            c.source_in.frames
                                + convert_frames(d.local, tl.format.fps, c.source_in.rate)
                        } else {
                            0
                        };
                        let fx: Vec<EffectAt> =
                            c.effects.iter().filter_map(|e| e.at(d.local)).collect();
                        let fx_key = if fx.is_empty() {
                            String::new()
                        } else {
                            format!("{fx:?}")
                        };
                        let key = (c.media.clone(), index, fx_key);
                        let brush = match self.brushes.iter().find(|(k, _)| *k == key) {
                            Some((_, b)) => b.clone(),
                            None => {
                                let pic = src.picture(&c.media, index)?;
                                let img = if fx.is_empty() {
                                    pic
                                } else {
                                    let mut img = (*pic).clone();
                                    let (bw, _) = fit_box(
                                        c.fit,
                                        (fw, fh),
                                        (img.width as f64, img.height as f64),
                                    );
                                    let scale = img.width as f64 / bw.max(1.0);
                                    color::apply_effects(&mut img, &fx, scale, &mut |f| {
                                        src.lut(f)
                                    })?;
                                    Arc::new(img)
                                };
                                let b = ImageBrush::new(ImageData {
                                    data: Blob::new(Arc::new(img.data.clone())),
                                    format: ImageFormat::Rgba8,
                                    alpha_type: ImageAlphaType::Alpha,
                                    width: img.width,
                                    height: img.height,
                                })
                                .with_quality(peniko::ImageQuality::High);
                                self.brushes.push_back((key, b.clone()));
                                if self.brushes.len() > 32 {
                                    self.brushes.pop_front();
                                }
                                b
                            }
                        };
                        let (iw, ih) = (brush.image.width as f64, brush.image.height as f64);
                        // Size the box from the original picture, so a
                        // smaller proxy lands in exactly the same place.
                        let native = match (rec.info.width, rec.info.height) {
                            (Some(w), Some(h)) => (w as f64, h as f64),
                            _ => (iw, ih),
                        };
                        let (bw, bh) = fit_box(c.fit, (fw, fh), native);
                        scene.draw_image(
                            &brush,
                            place(bw, bh) * Affine::scale_non_uniform(bw / iw, bh / ih),
                        );
                    }
                    MediaKind::Svg => {
                        let markup = src.svg(&c.media)?;
                        self.draw_svg(scene, &markup, place)?;
                    }
                    MediaKind::Audio => {}
                }
            }
            Item::Text(x) => {
                let c = parse_color(&x.style.color).unwrap_or([255, 255, 255, 255]);
                let block = self.fonts.layout(&x.text, &x.style, c);
                let pad = if x.style.background.is_some() {
                    x.style.padding
                } else {
                    0.0
                };
                let (bw, bh) = (
                    block.width as f64 + 2.0 * pad,
                    block.height as f64 + 2.0 * pad,
                );
                let a = place(bw, bh);
                if let Some(bg) = &x.style.background {
                    let r = RoundedRect::new(0.0, 0.0, bw, bh, (pad * 0.5).min(bh / 2.0));
                    scene.fill(Fill::NonZero, a, hex(bg), None, &r);
                }
                text::draw(scene, &block, a * Affine::translate((pad, pad)), 1.0);
            }
            Item::Shape(x) => {
                let (bw, bh) = match x.shape {
                    Shape::Rect { width, height, .. } | Shape::Ellipse { width, height } => {
                        (width, height)
                    }
                };
                let a = place(bw, bh);
                let stroke = Stroke::new(x.stroke_width.max(0.0));
                match x.shape {
                    Shape::Rect {
                        width,
                        height,
                        radius,
                    } => {
                        let r = RoundedRect::new(0.0, 0.0, width, height, radius);
                        if let Some(f) = &x.fill {
                            scene.fill(Fill::NonZero, a, hex(f), None, &r);
                        }
                        if let (Some(s), true) = (&x.stroke, x.stroke_width > 0.0) {
                            scene.stroke(&stroke, a, hex(s), None, &r);
                        }
                    }
                    Shape::Ellipse { width, height } => {
                        let e = Ellipse::from_rect(Rect::new(0.0, 0.0, width, height));
                        if let Some(f) = &x.fill {
                            scene.fill(Fill::NonZero, a, hex(f), None, &e);
                        }
                        if let (Some(s), true) = (&x.stroke, x.stroke_width > 0.0) {
                            scene.stroke(&stroke, a, hex(s), None, &e);
                        }
                    }
                }
            }
            Item::Svg(x) => {
                let markup = match &x.source {
                    SvgSource::Inline(m) => Arc::new(m.clone()),
                    SvgSource::Media(id) => src.svg(id)?,
                };
                self.draw_svg(scene, &markup, place)?;
            }
            Item::Character(x) => {
                let ch = src.character(&x.character)?;
                let rig = ch.rig.as_ref().ok_or_else(|| {
                    RenderError::Missing(format!("character {} has no SVG rig", ch.id))
                })?;
                let layers = rig
                    .layers_for(&x.pose, x.mouth_at(d.local))
                    .map_err(RenderError::Missing)?;
                let (rw, rh) = (rig.width, rig.height);
                for l in layers {
                    let markup = l.svg.clone();
                    self.draw_svg(scene, &markup, |_, _| place(rw, rh))?;
                }
            }
            Item::Adjustment(_) | Item::Gap(_) | Item::Transition(_) => {}
        }
        if layer {
            scene.pop_layer();
        }
        Ok(())
    }

    fn draw_svg(
        &mut self,
        scene: &mut vello::Scene,
        markup: &str,
        place: impl Fn(f64, f64) -> Affine,
    ) -> RenderResult<()> {
        let key = hash_str(markup);
        let tree = match self.svg_trees.get(&key) {
            Some(t) => t.clone(),
            None => {
                let t = Arc::new(
                    usvg::Tree::from_str(markup, &self.svg_options)
                        .map_err(|e| RenderError::Svg(e.to_string()))?,
                );
                self.svg_trees.insert(key, t.clone());
                t
            }
        };
        let size = tree.size();
        vello_svg::append_tree_with_transform(
            scene,
            &tree,
            place(size.width() as f64, size.height() as f64),
        );
        Ok(())
    }
}

/// What a track shows at `frame`, in draw order.
/// Size of a picture `img` fitted into frame `frame`.
fn fit_box(fit: Fit, frame: (f64, f64), img: (f64, f64)) -> (f64, f64) {
    let ((fw, fh), (iw, ih)) = (frame, img);
    match fit {
        Fit::Contain => {
            let k = (fw / iw).min(fh / ih);
            (iw * k, ih * k)
        }
        Fit::Cover => {
            let k = (fw / iw).max(fh / ih);
            (iw * k, ih * k)
        }
        Fit::Stretch => (fw, fh),
        Fit::None => (iw, ih),
    }
}

/// `img = before + (img - before) * alpha`, per channel.
fn mix_into(img: &mut RgbaImage, before: &RgbaImage, alpha: f32) {
    for (a, b) in img.data.iter_mut().zip(&before.data) {
        *a = (*b as f32 + (*a as f32 - *b as f32) * alpha).round() as u8;
    }
}

fn active(track: &Track, frame: Frames) -> Vec<Draw<'_>> {
    let placed = track.placed();
    for pt in track.transitions() {
        let tr = pt.transition;
        let span = Range::new(pt.at - tr.in_offset, tr.in_offset + tr.out_offset);
        if !span.contains(frame) {
            continue;
        }
        let left = placed
            .iter()
            .find(|p| p.range.end() == pt.at && !p.item.is_gap());
        let right = placed
            .iter()
            .find(|p| p.range.start == pt.at && !p.item.is_gap());
        let (Some(l), Some(r)) = (left, right) else {
            continue;
        };
        // Progress through the transition, sampled at frame centres.
        let p = ((frame - span.start) as f64 + 0.5) / span.duration as f64;
        let ld = |alpha, black_under| Draw {
            item: l.item,
            local: frame - l.range.start,
            alpha,
            black_under,
        };
        let rd = |alpha, black_under| Draw {
            item: r.item,
            local: frame - r.range.start,
            alpha,
            black_under,
        };
        return match tr.kind {
            TransitionKind::Dissolve => vec![ld(1.0, false), rd(p, false)],
            TransitionKind::DipToBlack if p < 0.5 => vec![ld(1.0 - 2.0 * p, true)],
            TransitionKind::DipToBlack => vec![rd(2.0 * p - 1.0, true)],
        };
    }
    track
        .item_at(frame)
        .map(|p| {
            vec![Draw {
                item: p.item,
                local: frame - p.range.start,
                alpha: 1.0,
                black_under: false,
            }]
        })
        .unwrap_or_default()
}
