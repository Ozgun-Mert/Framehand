//! Text layout with parley over embedded fonts only, so titles render the
//! same on every machine (M0 spike d). System fonts are never used.

use framehand_core::timeline::{Align, TextStyle};
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontWeight, Layout, LayoutContext, LineHeight,
    StyleProperty,
};
use std::sync::Arc;

pub(crate) static INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
pub(crate) static INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.otf");

pub struct Fonts {
    fcx: FontContext,
    lcx: LayoutContext<[u8; 4]>,
    families: Vec<String>,
}

/// A laid-out block of text, ready to draw.
pub struct TextBlock {
    pub layout: Layout<[u8; 4]>,
    pub width: f32,
    pub height: f32,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    /// Inter Regular and Bold are always available.
    pub fn new() -> Self {
        let fcx = FontContext {
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: SourceCache::default(),
        };
        let mut f = Self {
            fcx,
            lcx: LayoutContext::new(),
            families: vec![],
        };
        f.register(INTER_REGULAR.to_vec());
        f.register(INTER_BOLD.to_vec());
        f
    }

    /// Add a font file (project style kit fonts). Returns its family names.
    pub fn register(&mut self, data: Vec<u8>) -> Vec<String> {
        let added = self
            .fcx
            .collection
            .register_fonts(Blob::new(Arc::new(data)), None);
        let mut names = vec![];
        for (family, _) in added {
            if let Some(name) = self.fcx.collection.family_name(family) {
                let name = name.to_string();
                if !self.families.contains(&name) {
                    self.families.push(name.clone());
                }
                names.push(name);
            }
        }
        names
    }

    pub fn families(&self) -> &[String] {
        &self.families
    }

    pub fn has_family(&self, name: &str) -> bool {
        self.families.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    pub fn layout(&mut self, text: &str, style: &TextStyle, color: [u8; 4]) -> TextBlock {
        let family = if self.has_family(&style.font) {
            style.font.clone()
        } else {
            "Inter".to_string()
        };
        let mut b = self.lcx.ranged_builder(&mut self.fcx, text, 1.0, false);
        b.push_default(StyleProperty::FontFamily(parley::FontFamily::named(
            &family,
        )));
        b.push_default(StyleProperty::FontSize(style.size as f32));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(
            style.weight as f32,
        )));
        b.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            style.line_height as f32,
        )));
        b.push_default(StyleProperty::Brush(color));
        let mut layout: Layout<[u8; 4]> = b.build(text);
        let max = style.max_width.map(|w| w as f32);
        layout.break_all_lines(max);
        let align = match style.align {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
        };
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(max);
        let width = max.unwrap_or(layout.width()).max(layout.width());
        TextBlock {
            width,
            height: layout.height(),
            layout,
        }
    }
}

/// Draw a laid-out block with its top-left at the origin of `transform`.
pub fn draw(
    scene: &mut vello::Scene,
    block: &TextBlock,
    transform: vello::kurbo::Affine,
    alpha: f32,
) {
    use parley::PositionedLayoutItem;
    for line in block.layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            let style = run.style();
            let c = style.brush;
            let r = run.run();
            let font = r.font();
            scene
                .draw_glyphs(font)
                .font_size(r.font_size())
                .transform(transform)
                .brush(vello::peniko::Color::from_rgba8(c[0], c[1], c[2], c[3]))
                .brush_alpha(alpha)
                .draw(
                    vello::peniko::Fill::NonZero,
                    run.positioned_glyphs().map(|g| vello::Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                    }),
                );
        }
    }
}
