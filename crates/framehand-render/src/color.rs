//! Colour correction, LUTs, blur and vignette on RGBA pictures (plan 10.1).
//! Runs on the CPU in the same code path for preview and export (P10), on
//! straight (not premultiplied) 8-bit RGBA, in gamma-encoded sRGB except
//! where noted.

use crate::{RenderError, RenderResult};
use framehand_core::effect::EffectAt;
use framehand_media::RgbaImage;
use std::path::Path;
use std::sync::Arc;

/// A 3D LUT from a `.cube` file: `size`³ RGB entries, red fastest.
#[derive(Debug, Clone, PartialEq)]
pub struct Lut {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

impl Lut {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut size = 0usize;
        let mut data = vec![];
        let mut domain_min = [0.0f32; 3];
        let mut domain_max = [1.0f32; 3];
        let three = |rest: &[&str]| -> Result<[f32; 3], String> {
            if rest.len() < 3 {
                return Err("expected three numbers".into());
            }
            let mut o = [0.0; 3];
            for (i, v) in rest.iter().take(3).enumerate() {
                o[i] = v.parse().map_err(|_| format!("bad number {v}"))?;
            }
            Ok(o)
        };
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            let err = |e: String| format!("line {}: {e}", n + 1);
            match parts[0] {
                "LUT_3D_SIZE" => {
                    size = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .filter(|s| (2..=256).contains(s))
                        .ok_or_else(|| err("bad LUT_3D_SIZE".into()))?;
                }
                "LUT_1D_SIZE" => return Err("1D LUTs aren't supported, use a 3D .cube".into()),
                "DOMAIN_MIN" => domain_min = three(&parts[1..]).map_err(err)?,
                "DOMAIN_MAX" => domain_max = three(&parts[1..]).map_err(err)?,
                "TITLE" | "LUT_3D_INPUT_RANGE" => {}
                p if p.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => {
                    data.push(three(&parts).map_err(err)?);
                }
                _ => {} // other keywords are informational
            }
        }
        if size == 0 {
            return Err("no LUT_3D_SIZE line".into());
        }
        if data.len() != size * size * size {
            return Err(format!(
                "expected {} entries for size {size}, found {}",
                size * size * size,
                data.len()
            ));
        }
        Ok(Self {
            size,
            data,
            domain_min,
            domain_max,
        })
    }

    pub fn load(path: &Path) -> RenderResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| RenderError::Missing(format!("LUT {}: {e}", path.display())))?;
        Self::parse(&text).map_err(|e| RenderError::Missing(format!("LUT {}: {e}", path.display())))
    }

    /// Look up one colour (0..1) with trilinear interpolation.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let m = (n - 1) as f32;
        let mut idx = [0usize; 3];
        let mut frac = [0f32; 3];
        for i in 0..3 {
            let span = (self.domain_max[i] - self.domain_min[i]).max(1e-6);
            let x = ((c[i] - self.domain_min[i]) / span).clamp(0.0, 1.0) * m;
            let f = x.floor().min(m - 1.0).max(0.0);
            idx[i] = f as usize;
            frac[i] = x - f;
        }
        let at = |r: usize, g: usize, b: usize| self.data[r + n * (g + n * b)];
        let mut out = [0f32; 3];
        for (dr, wr) in [(0, 1.0 - frac[0]), (1, frac[0])] {
            for (dg, wg) in [(0, 1.0 - frac[1]), (1, frac[1])] {
                for (db, wb) in [(0, 1.0 - frac[2]), (1, frac[2])] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let v = at(idx[0] + dr, idx[1] + dg, idx[2] + db);
                    for i in 0..3 {
                        out[i] += v[i] * w;
                    }
                }
            }
        }
        out
    }
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(v: f32) -> f32 {
    let v = v.max(0.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// 256-entry tables for the 8-bit conversions.
struct Tables {
    lin: [f32; 256],
}

impl Tables {
    fn get() -> &'static Tables {
        static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
        T.get_or_init(|| {
            let mut lin = [0f32; 256];
            for (i, l) in lin.iter_mut().enumerate() {
                *l = to_linear(i as f32 / 255.0);
            }
            Tables { lin }
        })
    }
}

/// Apply an effect stack to a picture. `scale` converts pixel sizes given at
/// the video's own size (blur radius) to this picture's pixels.
pub fn apply_effects(
    img: &mut RgbaImage,
    effects: &[EffectAt],
    scale: f64,
    luts: &mut dyn FnMut(&str) -> RenderResult<Arc<Lut>>,
) -> RenderResult<()> {
    for e in effects {
        match e {
            EffectAt::Color {
                exposure,
                contrast,
                saturation,
                temperature,
                tint,
            } => color(img, *exposure, *contrast, *saturation, *temperature, *tint),
            EffectAt::Lut { file, strength } => {
                let lut = luts(file)?;
                lut_pass(img, &lut, *strength as f32);
            }
            EffectAt::Blur { radius } => blur(img, (radius * scale).max(0.0)),
            EffectAt::Vignette { amount } => vignette(img, *amount as f32),
        }
    }
    Ok(())
}

/// Exposure and white balance work on linear light; contrast and saturation
/// on the encoded values, the way most editors' basic wheels feel.
pub fn color(img: &mut RgbaImage, exposure: f64, contrast: f64, sat: f64, temp: f64, tint: f64) {
    let t = Tables::get();
    let gain = 2f32.powf(exposure as f32);
    // White balance as per-channel gains (gentle, like a temperature slider).
    let (temp, tint) = (temp as f32, tint as f32);
    let wb = [
        gain * (1.0 + 0.25 * temp) * (1.0 + 0.10 * tint),
        gain * (1.0 - 0.20 * tint),
        gain * (1.0 - 0.25 * temp) * (1.0 + 0.10 * tint),
    ];
    let k = 1.0 + contrast as f32; // slope around mid grey
    let sat = sat as f32;
    for px in img.data.as_chunks_mut::<4>().0.iter_mut() {
        let mut c = [0f32; 3];
        for i in 0..3 {
            c[i] = to_srgb(t.lin[px[i] as usize] * wb[i]);
        }
        if k != 1.0 {
            for v in &mut c {
                *v = (*v - 0.5) * k + 0.5;
            }
        }
        if sat != 1.0 {
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for v in &mut c {
                *v = y + (*v - y) * sat;
            }
        }
        for i in 0..3 {
            px[i] = (c[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

pub fn lut_pass(img: &mut RgbaImage, lut: &Lut, strength: f32) {
    for px in img.data.as_chunks_mut::<4>().0.iter_mut() {
        let c = [
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
        ];
        let o = lut.apply(c);
        for i in 0..3 {
            let v = c[i] + (o[i] - c[i]) * strength;
            px[i] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

/// Darken towards the corners (smooth, elliptical).
pub fn vignette(img: &mut RgbaImage, amount: f32) {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    for y in 0..h {
        let dy = (y as f32 + 0.5 - cy) / cy;
        for x in 0..w {
            let dx = (x as f32 + 0.5 - cx) / cx;
            let d = ((dx * dx + dy * dy) / 2.0).sqrt(); // 0 centre, 1 corner
            let f = 1.0 - amount * smoothstep(0.35, 1.0, d);
            let i = (y * w + x) * 4;
            for c in &mut img.data[i..i + 3] {
                *c = (*c as f32 * f + 0.5) as u8;
            }
        }
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Three box blurs, which approximate a Gaussian with sigma ≈ radius / 2.
pub fn blur(img: &mut RgbaImage, radius: f64) {
    if radius < 0.5 || img.width == 0 || img.height == 0 {
        return;
    }
    let sigma = (radius / 2.0).max(0.5);
    // Box sizes for 3 passes (Kovesi).
    let n = 3.0;
    let wi = ((12.0 * sigma * sigma / n) + 1.0).sqrt().floor();
    let wl = if (wi as i64) % 2 == 0 { wi - 1.0 } else { wi };
    let wu = wl + 2.0;
    let m =
        ((12.0 * sigma * sigma - n * wl * wl - 4.0 * n * wl - 3.0 * n) / (-4.0 * wl - 4.0)).round();
    let (w, h) = (img.width as usize, img.height as usize);
    // Premultiply so transparent pixels don't bleed their colour.
    let mut buf: Vec<f32> = img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = p[3] as f32 / 255.0;
            [
                p[0] as f32 * a,
                p[1] as f32 * a,
                p[2] as f32 * a,
                p[3] as f32,
            ]
        })
        .collect();
    let mut tmp = buf.clone();
    for pass in 0..3 {
        let size = if (pass as f64) < m { wl } else { wu };
        let r = ((size - 1.0) / 2.0) as usize;
        if r == 0 {
            continue;
        }
        box_h(&buf, &mut tmp, w, h, r);
        box_v(&tmp, &mut buf, w, h, r);
    }
    for (p, q) in img
        .data
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(buf.as_chunks::<4>().0.iter())
    {
        let a = q[3];
        let inv = if a > 0.0 { 255.0 / a } else { 0.0 };
        p[0] = (q[0] * inv).clamp(0.0, 255.0).round() as u8;
        p[1] = (q[1] * inv).clamp(0.0, 255.0).round() as u8;
        p[2] = (q[2] * inv).clamp(0.0, 255.0).round() as u8;
        p[3] = a.clamp(0.0, 255.0).round() as u8;
    }
}

fn box_h(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = y * w;
        for c in 0..4 {
            let at = |x: isize| src[(row + x.clamp(0, w as isize - 1) as usize) * 4 + c];
            let mut acc = 0.0;
            for x in -(r as isize)..=(r as isize) {
                acc += at(x);
            }
            for x in 0..w {
                dst[(row + x) * 4 + c] = acc * norm;
                acc += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
            }
        }
    }
}

fn box_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for x in 0..w {
        for c in 0..4 {
            let at = |y: isize| src[(y.clamp(0, h as isize - 1) as usize * w + x) * 4 + c];
            let mut acc = 0.0;
            for y in -(r as isize)..=(r as isize) {
                acc += at(y);
            }
            for y in 0..h {
                dst[(y * w + x) * 4 + c] = acc * norm;
                acc += at(y as isize + r as isize + 1) - at(y as isize - r as isize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(c: [u8; 4], w: u32, h: u32) -> RgbaImage {
        RgbaImage {
            width: w,
            height: h,
            data: c
                .iter()
                .copied()
                .cycle()
                .take((w * h * 4) as usize)
                .collect(),
        }
    }

    #[test]
    fn neutral_grade_changes_nothing() {
        let mut img = solid([200, 100, 30, 255], 4, 4);
        let before = img.clone();
        color(&mut img, 0.0, 0.0, 1.0, 0.0, 0.0);
        assert_eq!(img, before);
    }

    #[test]
    fn exposure_and_saturation() {
        let mut img = solid([100, 100, 100, 255], 2, 2);
        color(&mut img, 1.0, 0.0, 1.0, 0.0, 0.0);
        // One stop up: linear light doubles.
        let expect = (to_srgb(to_linear(100.0 / 255.0) * 2.0) * 255.0).round() as u8;
        assert_eq!(img.data[0], expect);
        let mut img = solid([200, 50, 50, 255], 2, 2);
        color(&mut img, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(img.data[0], img.data[1]);
        assert_eq!(img.data[1], img.data[2]);
    }

    #[test]
    fn warm_is_more_red_than_blue() {
        let mut img = solid([128, 128, 128, 255], 2, 2);
        color(&mut img, 0.0, 0.0, 1.0, 1.0, 0.0);
        assert!(
            img.data[0] > 128 && img.data[2] < 128,
            "{:?}",
            &img.data[..4]
        );
    }

    fn identity_cube(n: usize) -> String {
        let mut s = format!("TITLE \"id\"\nLUT_3D_SIZE {n}\n");
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let m = (n - 1) as f32;
                    s += &format!("{} {} {}\n", r as f32 / m, g as f32 / m, b as f32 / m);
                }
            }
        }
        s
    }

    #[test]
    fn cube_parses_and_identity_is_identity() {
        let lut = Lut::parse(&identity_cube(5)).unwrap();
        assert_eq!(lut.size, 5);
        let mut img = solid([13, 140, 251, 255], 3, 3);
        let before = img.clone();
        lut_pass(&mut img, &lut, 1.0);
        for (a, b) in img.data.iter().zip(&before.data) {
            assert!((*a as i32 - *b as i32).abs() <= 1);
        }
        assert!(Lut::parse("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        // An inverting LUT.
        let inv = "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n";
        let lut = Lut::parse(inv).unwrap();
        let o = lut.apply([0.25, 0.5, 1.0]);
        assert!((o[0] - 0.75).abs() < 1e-5 && (o[1] - 0.5).abs() < 1e-5 && o[2].abs() < 1e-5);
    }

    #[test]
    fn blur_spreads_and_keeps_flat_areas() {
        let mut flat = solid([90, 90, 90, 255], 16, 16);
        let before = flat.clone();
        blur(&mut flat, 4.0);
        assert_eq!(flat, before);
        let mut dot = solid([0, 0, 0, 255], 21, 21);
        let c = (10 * 21 + 10) * 4;
        dot.data[c..c + 3].copy_from_slice(&[255, 255, 255]);
        blur(&mut dot, 4.0);
        assert!(dot.data[c] < 255 && dot.data[c + 8] > 0);
    }

    #[test]
    fn vignette_darkens_corners_only() {
        let mut img = solid([200, 200, 200, 255], 40, 20);
        vignette(&mut img, 1.0);
        let centre = ((10 * 40) + 20) * 4;
        assert_eq!(img.data[centre], 200);
        assert!(img.data[0] < 120);
    }
}
