//! Colour and effects on media clips and adjustment items (plan 10.1: basic
//! correction, LUTs). Every number can be keyframed like any other property:
//! `/effects/0/exposure`.

use crate::prop::Prop;
use crate::time::Frames;
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn zero() -> Prop<f64> {
    Prop::Static(0.0)
}
fn one() -> Prop<f64> {
    Prop::Static(1.0)
}

/// One effect in a stack. Effects apply in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    /// Switched off effects stay in the stack but do nothing.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
    #[serde(flatten)]
    pub kind: EffectKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    /// Basic correction. All zero (saturation 1) leaves the picture as is.
    Color {
        /// Stops: +1 doubles the light, -1 halves it.
        #[serde(default = "zero")]
        exposure: Prop<f64>,
        /// -1..1, 0 = unchanged.
        #[serde(default = "zero")]
        contrast: Prop<f64>,
        /// 0 = grey, 1 = unchanged, 2 = double.
        #[serde(default = "one")]
        saturation: Prop<f64>,
        /// -1 (cooler, bluer) .. 1 (warmer, more orange).
        #[serde(default = "zero")]
        temperature: Prop<f64>,
        /// -1 (greener) .. 1 (more magenta).
        #[serde(default = "zero")]
        tint: Prop<f64>,
    },
    /// A 3D LUT (`.cube` file in the project's `luts/` folder).
    Lut {
        /// File name inside `luts/`.
        file: String,
        /// 0 = off, 1 = full LUT.
        #[serde(default = "one")]
        strength: Prop<f64>,
    },
    /// Gaussian-like blur; radius in pixels at the video's own size.
    Blur { radius: Prop<f64> },
    /// Darker corners. 0 = none, 1 = strong.
    Vignette { amount: Prop<f64> },
}

/// An effect's numbers at one frame.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectAt {
    Color {
        exposure: f64,
        contrast: f64,
        saturation: f64,
        temperature: f64,
        tint: f64,
    },
    Lut {
        file: String,
        strength: f64,
    },
    Blur {
        radius: f64,
    },
    Vignette {
        amount: f64,
    },
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self { on: true, kind }
    }

    /// Values at `t` frames from the item start; `None` when it does nothing.
    pub fn at(&self, t: Frames) -> Option<EffectAt> {
        if !self.on {
            return None;
        }
        let e = match &self.kind {
            EffectKind::Color {
                exposure,
                contrast,
                saturation,
                temperature,
                tint,
            } => EffectAt::Color {
                exposure: exposure.at(t),
                contrast: contrast.at(t).clamp(-1.0, 1.0),
                saturation: saturation.at(t).max(0.0),
                temperature: temperature.at(t).clamp(-1.0, 1.0),
                tint: tint.at(t).clamp(-1.0, 1.0),
            },
            EffectKind::Lut { file, strength } => EffectAt::Lut {
                file: file.clone(),
                strength: strength.at(t).clamp(0.0, 1.0),
            },
            EffectKind::Blur { radius } => EffectAt::Blur {
                radius: radius.at(t).max(0.0),
            },
            EffectKind::Vignette { amount } => EffectAt::Vignette {
                amount: amount.at(t).clamp(0.0, 1.0),
            },
        };
        (!e.is_identity()).then_some(e)
    }

    /// Problems with keyframes or the LUT name.
    pub fn check(&self) -> Result<(), String> {
        let props: Vec<(&str, &Prop<f64>)> = match &self.kind {
            EffectKind::Color {
                exposure,
                contrast,
                saturation,
                temperature,
                tint,
            } => vec![
                ("exposure", exposure),
                ("contrast", contrast),
                ("saturation", saturation),
                ("temperature", temperature),
                ("tint", tint),
            ],
            EffectKind::Lut { file, strength } => {
                if file.is_empty()
                    || file.contains(['/', '\\'])
                    || file.starts_with('.')
                    || !file.to_lowercase().ends_with(".cube")
                {
                    return Err(format!(
                        "LUT file {file:?} must be a .cube file name inside luts/"
                    ));
                }
                vec![("strength", strength)]
            }
            EffectKind::Blur { radius } => vec![("radius", radius)],
            EffectKind::Vignette { amount } => vec![("amount", amount)],
        };
        for (name, p) in props {
            p.check().map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(())
    }

    /// Short text for summaries: `color(exposure 0.5)`, `lut(film.cube)`.
    pub fn label(&self) -> String {
        let name = match &self.kind {
            EffectKind::Color { .. } => "color".to_string(),
            EffectKind::Lut { file, .. } => format!("lut {file}"),
            EffectKind::Blur { .. } => "blur".into(),
            EffectKind::Vignette { .. } => "vignette".into(),
        };
        if self.on {
            name
        } else {
            format!("{name} (off)")
        }
    }
}

impl EffectAt {
    pub fn is_identity(&self) -> bool {
        const E: f64 = 1e-6;
        match self {
            EffectAt::Color {
                exposure,
                contrast,
                saturation,
                temperature,
                tint,
            } => {
                exposure.abs() < E
                    && contrast.abs() < E
                    && (saturation - 1.0).abs() < E
                    && temperature.abs() < E
                    && tint.abs() < E
            }
            EffectAt::Lut { strength, .. } => *strength < E,
            EffectAt::Blur { radius } => *radius < 0.5,
            EffectAt::Vignette { amount } => *amount < E,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_shape_and_defaults() {
        let e: Effect = serde_json::from_value(json!({"type": "color", "exposure": 0.5})).unwrap();
        assert!(e.on);
        assert_eq!(
            e.at(0),
            Some(EffectAt::Color {
                exposure: 0.5,
                contrast: 0.0,
                saturation: 1.0,
                temperature: 0.0,
                tint: 0.0
            })
        );
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "color");
        assert!(v.get("on").is_none());

        let off: Effect =
            serde_json::from_value(json!({"type": "vignette", "amount": 0.4, "on": false}))
                .unwrap();
        assert_eq!(off.at(0), None);
        let neutral: Effect = serde_json::from_value(json!({"type": "color"})).unwrap();
        assert_eq!(neutral.at(0), None);
    }

    #[test]
    fn lut_names_stay_inside_luts() {
        for bad in ["../x.cube", "a/b.cube", "x.png", ""] {
            let e = Effect::new(EffectKind::Lut {
                file: bad.into(),
                strength: Prop::Static(1.0),
            });
            assert!(e.check().is_err(), "{bad}");
        }
        let ok = Effect::new(EffectKind::Lut {
            file: "Film Look.cube".into(),
            strength: Prop::Static(1.0),
        });
        assert!(ok.check().is_ok());
    }
}
