//! Rational time (plan section 5: "times stored as rational frames, never floats").
//!
//! Timeline positions and durations are whole frames at the timeline's frame
//! rate. Source positions inside media are [`RationalTime`]: whole frames at the
//! media's own rate. Floats appear only at the edge, when a time is handed to
//! FFmpeg.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Frame index or frame count at the timeline's rate.
pub type Frames = i64;

/// An exact rate such as 30/1 or 30000/1001, serialized as `"30000/1001"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    pub num: u32,
    pub den: u32,
}

impl Rational {
    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    /// Integer rates like 24, 25, 30, 60.
    pub const fn fps(n: u32) -> Self {
        Self { num: n, den: 1 }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (n, d) = match s.split_once('/') {
            Some((n, d)) => (n.trim().parse().ok()?, d.trim().parse().ok()?),
            None => (s.trim().parse().ok()?, 1),
        };
        (n != 0 && d != 0).then_some(Self { num: n, den: d })
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Seconds for `frames` at this rate, as an exact fraction `(numer, denom)`.
    pub fn frames_to_secs_exact(self, frames: Frames) -> (i128, i128) {
        (frames as i128 * self.den as i128, self.num as i128)
    }

    /// Seconds for `frames` at this rate (for handing to FFmpeg only).
    pub fn frames_to_secs(self, frames: Frames) -> f64 {
        let (n, d) = self.frames_to_secs_exact(frames);
        n as f64 / d as f64
    }

    /// The frame that contains time `secs`, rounding down. For converting
    /// probe results; never used to store times.
    pub fn secs_to_frames(self, secs: f64) -> Frames {
        (secs * self.as_f64() + 1e-9).floor() as Frames
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl Serialize for Rational {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{}/{}", self.num, self.den))
    }
}

impl<'de> Deserialize<'de> for Rational {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            S(String),
            N(u32),
        }
        match Raw::deserialize(d)? {
            Raw::S(s) => Rational::parse(&s)
                .ok_or_else(|| serde::de::Error::custom(format!("bad rate {s:?}"))),
            Raw::N(n) if n > 0 => Ok(Rational::fps(n)),
            Raw::N(_) => Err(serde::de::Error::custom("rate must be > 0")),
        }
    }
}

/// Convert a frame count from one rate to another, rounding down.
pub fn convert_frames(frames: Frames, from: Rational, to: Rational) -> Frames {
    let n = frames as i128 * from.den as i128 * to.num as i128;
    let d = from.num as i128 * to.den as i128;
    n.div_euclid(d) as Frames
}

/// A position in source media: whole frames at the media's rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RationalTime {
    pub frames: Frames,
    pub rate: Rational,
}

impl RationalTime {
    pub const fn new(frames: Frames, rate: Rational) -> Self {
        Self { frames, rate }
    }

    pub fn zero(rate: Rational) -> Self {
        Self { frames: 0, rate }
    }

    pub fn secs(self) -> f64 {
        self.rate.frames_to_secs(self.frames)
    }

    /// Move by `delta` frames at `delta_rate` (rounded down to this rate).
    pub fn offset(self, delta: Frames, delta_rate: Rational) -> Self {
        Self {
            frames: self.frames + convert_frames(delta, delta_rate, self.rate),
            rate: self.rate,
        }
    }
}

/// A half-open range `[start, start + duration)` on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub start: Frames,
    pub duration: Frames,
}

impl Range {
    pub const fn new(start: Frames, duration: Frames) -> Self {
        Self { start, duration }
    }

    pub const fn end(self) -> Frames {
        self.start + self.duration
    }

    pub const fn contains(self, f: Frames) -> bool {
        f >= self.start && f < self.end()
    }

    pub fn overlaps(self, other: Range) -> bool {
        self.start < other.end() && other.start < self.end()
    }
}

/// SMPTE-style timecode `HH:MM:SS:FF` for display (non-drop-frame).
pub fn timecode(frame: Frames, rate: Rational) -> String {
    let fps = (rate.as_f64().round() as i64).max(1);
    let sign = if frame < 0 { "-" } else { "" };
    let f = frame.abs();
    let total_secs = f / fps;
    format!(
        "{sign}{:02}:{:02}:{:02}:{:02}",
        total_secs / 3600,
        (total_secs / 60) % 60,
        total_secs % 60,
        f % fps
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_serialize() {
        let r = Rational::parse("30000/1001").unwrap();
        assert_eq!(serde_json::to_string(&r).unwrap(), "\"30000/1001\"");
        let back: Rational = serde_json::from_str("\"30000/1001\"").unwrap();
        assert_eq!(back, r);
        let n: Rational = serde_json::from_str("25").unwrap();
        assert_eq!(n, Rational::fps(25));
        assert!(Rational::parse("0/0").is_none());
    }

    #[test]
    fn exact_conversion() {
        let ntsc = Rational::new(30000, 1001);
        // 30000 frames at 29.97 = 1001 s = 24024 frames at 24.
        assert_eq!(convert_frames(30000, ntsc, Rational::fps(24)), 24024);
        assert_eq!(convert_frames(1, Rational::fps(30), Rational::fps(30)), 1);
        assert_eq!(convert_frames(-1, Rational::fps(30), Rational::fps(60)), -2);
    }

    #[test]
    fn source_offsets() {
        let t = RationalTime::new(100, Rational::fps(25));
        // 30 timeline frames at 30 fps = 1 s = 25 source frames.
        assert_eq!(t.offset(30, Rational::fps(30)).frames, 125);
    }

    #[test]
    fn timecodes() {
        assert_eq!(
            timecode(3 * 3600 * 30 + 61 * 30 + 7, Rational::fps(30)),
            "03:01:01:07"
        );
    }
}
