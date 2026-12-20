//! Spike (d): render the same SVG character + titles with resvg (CPU) and
//! vello (GPU), plus native vello text, and compare speed and pixels.
//!
//! `fh-spike-render [out_dir]` writes PNGs and prints timings.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const SVG: &str = include_str!("../../assets/character.svg");
const FONT: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.otf");
const W: u32 = 1280;
const H: u32 = 720;
const RUNS: u32 = 20;

fn main() -> Result<()> {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "spike-render-out".into()),
    );
    std::fs::create_dir_all(&out_dir)?;

    let cpu = resvg_render()?;
    save_png(&out_dir.join("resvg.png"), &cpu)?;

    match vello_render() {
        Ok((svg_px, text_px)) => {
            save_png(&out_dir.join("vello-svg.png"), &svg_px)?;
            save_png(&out_dir.join("vello-text.png"), &text_px)?;
            println!(
                "resvg vs vello (same SVG) mean abs diff: {:.2} (0..255)",
                mean_abs_diff(&cpu, &svg_px)
            );
        }
        Err(e) => println!("vello: skipped ({e:#})"),
    }
    println!("wrote PNGs to {}", out_dir.display());
    Ok(())
}

/// One embedded font, so text never depends on what fonts a machine has.
struct OneFont;

impl resvg::usvg::FontResolver for OneFont {
    fn select_font(&self, _font: &resvg::usvg::Font) -> Option<resvg::usvg::FontKey> {
        Some(resvg::usvg::FontKey(0))
    }
    fn select_fallback(
        &self,
        _c: char,
        _font: &resvg::usvg::Font,
        _used: &[resvg::usvg::FontKey],
    ) -> Option<resvg::usvg::FontKey> {
        None
    }
    fn load(&self, _key: resvg::usvg::FontKey) -> Option<resvg::usvg::FontData> {
        Some(resvg::usvg::FontData::new(FONT, 0))
    }
}

fn resvg_render() -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let opt = usvg::Options::default();
    let resolvers = usvg::Resolvers {
        font: &OneFont,
        ..Default::default()
    };
    let t = Instant::now();
    let tree = usvg::Tree::from_str(SVG, &opt, &resolvers)?;
    let parse = t.elapsed();
    let mut pixmap = tiny_skia::Pixmap::new(W, H).ok_or_else(|| anyhow!("pixmap"))?;
    let t = Instant::now();
    for _ in 0..RUNS {
        pixmap.fill(tiny_skia::Color::TRANSPARENT);
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
    }
    let per = t.elapsed() / RUNS;
    println!("resvg: parse {parse:?}, render {per:?} per {W}x{H} frame (CPU)");
    // tiny-skia stores premultiplied RGBA; the SVG is fully opaque so this is plain RGBA.
    Ok(pixmap.data().to_vec())
}

fn vello_render() -> Result<(Vec<u8>, Vec<u8>)> {
    use vello::{kurbo::Affine, peniko, wgpu};

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .context("no GPU adapter")?;
    let info = adapter.get_info();
    println!(
        "vello: adapter {} ({:?}, {:?})",
        info.name, info.backend, info.device_type
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("spike"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        ..Default::default()
    }))?;

    let t = Instant::now();
    let mut renderer = vello::Renderer::new(
        &device,
        vello::RendererOptions {
            use_cpu: false,
            antialiasing_support: vello::AaSupport::area_only(),
            num_init_threads: None,
            pipeline_cache: None,
        },
    )
    .map_err(|e| anyhow!("vello renderer: {e:?}"))?;
    println!("vello: renderer init {:?}", t.elapsed());

    // Scene 1: the same SVG through vello_svg (which uses its own usvg).
    let mut opt = vello_svg::usvg::Options::default();
    opt.fontdb_mut().load_font_data(FONT.to_vec());
    let tree = vello_svg::usvg::Tree::from_str(SVG, &opt)?;
    let mut svg_scene = vello::Scene::new();
    vello_svg::append_tree(&mut svg_scene, &tree);

    // Scene 2: native vello glyphs (what titles and captions would use).
    let mut text_scene = vello::Scene::new();
    text_scene.fill(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        peniko::Color::from_rgba8(27, 31, 59, 255),
        None,
        &vello::kurbo::Rect::new(0.0, 0.0, W as f64, H as f64),
    );
    let font = peniko::FontData::new(peniko::Blob::new(Arc::new(FONT)), 0);
    draw_line(
        &mut text_scene,
        &font,
        "Framehand captions",
        96.0,
        80.0,
        240.0,
    )?;
    draw_line(
        &mut text_scene,
        &font,
        "Native vello glyphs: the quick brown fox 0123456789",
        40.0,
        80.0,
        340.0,
    )?;

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let params = vello::RenderParams {
        base_color: peniko::Color::from_rgba8(0, 0, 0, 255),
        width: W,
        height: H,
        antialiasing_method: vello::AaConfig::Area,
    };

    let mut render = |scene: &vello::Scene, label: &str| -> Result<Vec<u8>> {
        // Warm up once, then time.
        renderer
            .render_to_texture(&device, &queue, scene, &view, &params)
            .map_err(|e| anyhow!("{e:?}"))?;
        let t = Instant::now();
        for _ in 0..RUNS {
            renderer
                .render_to_texture(&device, &queue, scene, &view, &params)
                .map_err(|e| anyhow!("{e:?}"))?;
        }
        let px = read_back(&device, &queue, &tex)?;
        println!(
            "vello: {label} {:?} per {W}x{H} frame incl. final readback",
            t.elapsed() / RUNS
        );
        Ok(px)
    };
    let svg_px = render(&svg_scene, "svg")?;
    let text_px = render(&text_scene, "text")?;
    Ok((svg_px, text_px))
}

/// Simple left-to-right layout with the font's advances. Real titles would use
/// a shaper (parley/harfrust) for kerning, ligatures and bidi.
fn draw_line(
    scene: &mut vello::Scene,
    font: &vello::peniko::FontData,
    text: &str,
    size: f32,
    x: f64,
    y: f64,
) -> Result<()> {
    use skrifa::{instance::LocationRef, prelude::Size, MetadataProvider};
    let fref = skrifa::FontRef::new(FONT).map_err(|e| anyhow!("{e}"))?;
    let cmap = fref.charmap();
    let metrics = fref.glyph_metrics(Size::new(size), LocationRef::default());
    let mut pen = 0.0f32;
    let glyphs: Vec<vello::Glyph> = text
        .chars()
        .filter_map(|c| {
            let gid = cmap.map(c)?;
            let g = vello::Glyph {
                id: gid.to_u32(),
                x: pen,
                y: 0.0,
            };
            pen += metrics.advance_width(gid).unwrap_or(0.0);
            Some(g)
        })
        .collect();
    scene
        .draw_glyphs(font)
        .font_size(size)
        .transform(vello::kurbo::Affine::translate((x, y)))
        .brush(vello::peniko::Color::from_rgba8(255, 255, 255, 255))
        .draw(vello::peniko::Fill::NonZero, glyphs.into_iter());
    Ok(())
}

fn read_back(
    device: &vello::wgpu::Device,
    queue: &vello::wgpu::Queue,
    tex: &vello::wgpu::Texture,
) -> Result<Vec<u8>> {
    use vello::wgpu;
    let padded = (W * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(H),
            },
        },
        wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice
        .get_mapped_range()
        .map_err(|e| anyhow!("map: {e:?}"))?;
    let mut out = Vec::with_capacity((W * H * 4) as usize);
    for row in 0..H {
        let start = (row * padded) as usize;
        out.extend_from_slice(&data[start..start + (W * 4) as usize]);
    }
    Ok(out)
}

fn save_png(path: &Path, rgba: &[u8]) -> Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(())
}

fn mean_abs_diff(a: &[u8], b: &[u8]) -> f64 {
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
        .sum();
    sum as f64 / a.len().max(1) as f64
}
