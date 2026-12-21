//! Framehand's compositor (plan section 4, P10, P13): wgpu + vello draw
//! video frames, images, text (parley, embedded fonts), shapes and SVG.
//! Preview and export share [`Compositor::render_frame`], so they produce the
//! same pixels; golden-frame tests guard that.

pub mod color;
pub mod compose;
pub mod export;
pub mod gpu;
pub mod scopes;
pub mod source;
pub mod text;

pub use compose::Compositor;
pub use export::{
    audio_plan, export, frame_shape, named_presets, output_size, ExportOptions, ExportReport,
    NamedPreset,
};
pub use source::{FrameSource, MediaSource, Mode};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("GPU: {0}")]
    Gpu(String),
    #[error(transparent)]
    Media(#[from] framehand_media::MediaError),
    #[error("missing: {0}")]
    Missing(String),
    #[error("SVG: {0}")]
    Svg(String),
    #[error("cancelled")]
    Cancelled,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type RenderResult<T> = Result<T, RenderError>;

/// Save RGBA pixels as a PNG.
pub fn save_png(path: &std::path::Path, img: &framehand_media::RgbaImage) -> RenderResult<()> {
    let f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(f, img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&img.data))
        .map_err(|e| RenderError::Io(std::io::Error::other(e)))
}

/// Load a PNG as RGBA pixels.
pub fn load_png(path: &std::path::Path) -> RenderResult<framehand_media::RgbaImage> {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
    let mut reader = dec
        .read_info()
        .map_err(|e| RenderError::Io(std::io::Error::other(e)))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| RenderError::Io(std::io::Error::other(e)))?;
    buf.truncate(info.buffer_size());
    let data = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        other => {
            return Err(RenderError::Io(std::io::Error::other(format!(
                "unsupported PNG {other:?}"
            ))))
        }
    };
    Ok(framehand_media::RgbaImage {
        width: info.width,
        height: info.height,
        data,
    })
}
