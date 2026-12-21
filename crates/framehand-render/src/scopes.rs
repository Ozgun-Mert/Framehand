//! Video scopes for the colour panel (plan 10.1): histogram, luma waveform
//! and vectorscope, computed from a rendered frame.

use framehand_media::RgbaImage;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Histogram {
    pub r: Vec<u32>,
    pub g: Vec<u32>,
    pub b: Vec<u32>,
    pub luma: Vec<u32>,
}

/// Rec.709 luma of 8-bit sRGB values.
fn luma(p: &[u8]) -> f32 {
    0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32
}

pub fn histogram(img: &RgbaImage) -> Histogram {
    let mut h = Histogram {
        r: vec![0; 256],
        g: vec![0; 256],
        b: vec![0; 256],
        luma: vec![0; 256],
    };
    for p in img.data.as_chunks::<4>().0.iter() {
        h.r[p[0] as usize] += 1;
        h.g[p[1] as usize] += 1;
        h.b[p[2] as usize] += 1;
        h.luma[(luma(p).round() as usize).min(255)] += 1;
    }
    h
}

/// Tone curve so a few hits show and many saturate gently.
fn glow(count: u32, scale: f32) -> u8 {
    if count == 0 {
        return 0;
    }
    ((count as f32 * scale).sqrt().min(1.0) * 255.0) as u8
}

/// Luma waveform: one column per `width` slice of the picture, brightness
/// up the side (0 at the bottom, 255 at the top).
pub fn waveform(img: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let mut counts = vec![0u32; w * h];
    let iw = img.width.max(1) as usize;
    for (i, p) in img.data.as_chunks::<4>().0.iter().enumerate() {
        let x = (i % iw) * w / iw;
        let y = h - 1 - ((luma(p) / 255.0) * (h - 1) as f32).round() as usize;
        counts[y * w + x] += 1;
    }
    let per_col = (img.height.max(1) as f32) / h as f32;
    let scale = 4.0 / per_col.max(1.0);
    let mut out = RgbaImage::new(width.max(1), height.max(1));
    for (k, c) in counts.iter().enumerate() {
        let v = glow(*c, scale);
        out.data[k * 4..k * 4 + 4].copy_from_slice(&[v / 3, v, v / 3, if v > 0 { 255 } else { 0 }]);
    }
    out
}

/// Vectorscope: Cb across, Cr up, `size` pixels square, centre = no colour.
pub fn vectorscope(img: &RgbaImage, size: u32) -> RgbaImage {
    let s = size.max(8) as usize;
    let mut counts = vec![0u32; s * s];
    for p in img.data.as_chunks::<4>().0.iter() {
        let (r, g, b) = (
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
        );
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let cb = (b - y) / 1.8556; // -0.5..0.5
        let cr = (r - y) / 1.5748;
        let x = ((cb + 0.5) * (s - 1) as f32)
            .round()
            .clamp(0.0, (s - 1) as f32) as usize;
        let yy = ((0.5 - cr) * (s - 1) as f32)
            .round()
            .clamp(0.0, (s - 1) as f32) as usize;
        counts[yy * s + x] += 1;
    }
    let total = (img.width as f32 * img.height as f32).max(1.0);
    let scale = 2000.0 / total;
    let mut out = RgbaImage::new(s as u32, s as u32);
    for (k, c) in counts.iter().enumerate() {
        let v = glow(*c, scale);
        out.data[k * 4..k * 4 + 4].copy_from_slice(&[v, v, v, if v > 0 { 255 } else { 0 }]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(c: [u8; 3], w: u32, h: u32) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        for p in img.data.as_chunks_mut::<4>().0.iter_mut() {
            p.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        img
    }

    #[test]
    fn histogram_counts_every_pixel() {
        let h = histogram(&solid([10, 20, 30], 8, 4));
        assert_eq!(h.r[10], 32);
        assert_eq!(h.g[20], 32);
        assert_eq!(h.luma.iter().sum::<u32>(), 32);
    }

    #[test]
    fn grey_sits_in_the_vectorscope_centre_and_white_at_the_waveform_top() {
        let v = vectorscope(&solid([128, 128, 128], 16, 16), 33);
        let centre = (16 * 33 + 16) * 4;
        assert!(v.data[centre] > 0);
        assert_eq!(
            v.data.iter().filter(|x| **x > 0).count(),
            4,
            "only the centre is lit"
        );
        let w = waveform(&solid([255, 255, 255], 16, 16), 16, 64);
        assert!(w.data[1] > 0, "top row lit");
        assert_eq!(w.data[(63 * 16) * 4 + 1], 0, "bottom row dark");
    }
}
