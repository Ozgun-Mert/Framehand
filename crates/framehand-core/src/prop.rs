//! Keyframeable properties (plan section 5: `value | keyframes[{t, v, easing}]`).
//!
//! A property is either a plain value or `{"keyframes": [...]}`. Keyframe
//! times are frames relative to the start of the item that owns them.

use crate::time::Frames;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Prop<T> {
    Animated { keyframes: Vec<Keyframe<T>> },
    Static(T),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyframe<T> {
    pub t: Frames,
    pub v: T,
    #[serde(default, skip_serializing_if = "Easing::is_linear")]
    pub easing: Easing,
}

/// Easing from this keyframe to the next.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    #[default]
    Linear,
    /// Keep this value until the next keyframe.
    Hold,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// CSS-style cubic bezier `(x1, y1, x2, y2)`.
    Cubic([f64; 4]),
}

impl Easing {
    pub fn is_linear(&self) -> bool {
        *self == Easing::Linear
    }

    /// Map progress `x` in 0..=1 to eased progress.
    pub fn apply(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Easing::Linear => x,
            Easing::Hold => 0.0,
            Easing::EaseIn => cubic_bezier(0.42, 0.0, 1.0, 1.0, x),
            Easing::EaseOut => cubic_bezier(0.0, 0.0, 0.58, 1.0, x),
            Easing::EaseInOut => cubic_bezier(0.42, 0.0, 0.58, 1.0, x),
            Easing::Cubic([x1, y1, x2, y2]) => cubic_bezier(x1, y1, x2, y2, x),
        }
    }
}

fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let bez = |a: f64, b: f64, t: f64| {
        3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
    };
    // Solve bez_x(t) = x by bisection: robust and plenty fast for UI rates.
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

/// Values that can be interpolated between keyframes.
pub trait Lerp: Clone {
    fn lerp(&self, other: &Self, t: f64) -> Self;
}

impl Lerp for f64 {
    fn lerp(&self, other: &Self, t: f64) -> Self {
        self + (other - self) * t
    }
}

impl Lerp for [f64; 2] {
    fn lerp(&self, o: &Self, t: f64) -> Self {
        [self[0].lerp(&o[0], t), self[1].lerp(&o[1], t)]
    }
}

impl Lerp for String {
    fn lerp(&self, other: &Self, t: f64) -> Self {
        if t < 1.0 {
            self.clone()
        } else {
            other.clone()
        }
    }
}

impl<T: Lerp> Prop<T> {
    /// Value at frame `t` (relative to the item start).
    pub fn at(&self, t: Frames) -> T {
        match self {
            Prop::Static(v) => v.clone(),
            Prop::Animated { keyframes } => {
                let kf = keyframes;
                match kf.iter().position(|k| k.t > t) {
                    None => kf.last().expect("keyframes not empty").v.clone(),
                    Some(0) => kf[0].v.clone(),
                    Some(i) => {
                        let (a, b) = (&kf[i - 1], &kf[i]);
                        let x = (t - a.t) as f64 / (b.t - a.t) as f64;
                        a.v.lerp(&b.v, a.easing.apply(x))
                    }
                }
            }
        }
    }
}

impl<T> Prop<T> {
    pub fn is_animated(&self) -> bool {
        matches!(self, Prop::Animated { .. })
    }

    /// Keyframes must be non-empty with strictly increasing times.
    pub fn check(&self) -> Result<(), String> {
        if let Prop::Animated { keyframes } = self {
            if keyframes.is_empty() {
                return Err("keyframes list is empty".into());
            }
            if keyframes.windows(2).any(|w| w[0].t >= w[1].t) {
                return Err("keyframe times must increase".into());
            }
        }
        Ok(())
    }

    /// Insert or replace the keyframe at `t`; a static value becomes the
    /// first keyframe at 0 if `t` isn't 0.
    pub fn set_keyframe(&mut self, t: Frames, v: T, easing: Easing)
    where
        T: Clone,
    {
        let mut kfs = match std::mem::replace(self, Prop::Animated { keyframes: vec![] }) {
            Prop::Static(old) if t != 0 => vec![Keyframe {
                t: 0,
                v: old,
                easing: Easing::Linear,
            }],
            Prop::Static(_) => vec![],
            Prop::Animated { keyframes } => keyframes,
        };
        match kfs.binary_search_by_key(&t, |k| k.t) {
            Ok(i) => kfs[i] = Keyframe { t, v, easing },
            Err(i) => kfs.insert(i, Keyframe { t, v, easing }),
        }
        *self = Prop::Animated { keyframes: kfs };
    }
}

impl<T: Default> Default for Prop<T> {
    fn default() -> Self {
        Prop::Static(T::default())
    }
}

impl<T> From<T> for Prop<T> {
    fn from(v: T) -> Self {
        Prop::Static(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_forms() {
        let p: Prop<f64> = serde_json::from_str("0.5").unwrap();
        assert_eq!(p, Prop::Static(0.5));
        let a: Prop<f64> =
            serde_json::from_str(r#"{"keyframes":[{"t":0,"v":0},{"t":10,"v":1,"easing":"hold"}]}"#)
                .unwrap();
        assert!(a.is_animated());
        assert_eq!(serde_json::to_string(&Prop::Static(1.0)).unwrap(), "1.0");
    }

    #[test]
    fn interpolation() {
        let mut p = Prop::Static(0.0);
        p.set_keyframe(10, 1.0, Easing::Linear);
        assert_eq!(p.at(-5), 0.0);
        assert_eq!(p.at(5), 0.5);
        assert_eq!(p.at(20), 1.0);
        let mut h = Prop::Static(0.0);
        h.set_keyframe(0, 0.0, Easing::Hold);
        h.set_keyframe(10, 1.0, Easing::Linear);
        assert_eq!(h.at(9), 0.0);
        assert_eq!(h.at(10), 1.0);
    }

    #[test]
    fn easing_shapes() {
        assert!((Easing::EaseInOut.apply(0.5) - 0.5).abs() < 1e-6);
        assert!(Easing::EaseIn.apply(0.25) < 0.25);
        assert!(Easing::EaseOut.apply(0.25) > 0.25);
    }
}
