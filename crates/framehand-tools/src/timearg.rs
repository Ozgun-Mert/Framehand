//! Times in tool arguments. Integers are frames; strings may be seconds
//! (`"2.5s"`), frames (`"75f"`) or timecode (`"00:00:02:15"`).

use framehand_core::{Frames, Rational};
use serde_json::Value;

pub fn parse(v: &Value, fps: Rational) -> Result<Frames, String> {
    match v {
        Value::Number(n) => match n.as_i64() {
            Some(f) => Ok(f),
            None => Err(format!(
                "{n} is not a whole frame number; for seconds write \"{n}s\""
            )),
        },
        Value::String(s) => parse_str(s.trim(), fps),
        other => Err(format!("expected a time, got {other}")),
    }
}

pub fn parse_str(s: &str, fps: Rational) -> Result<Frames, String> {
    if let Some(sec) = s.strip_suffix('s') {
        let secs: f64 = sec
            .trim()
            .parse()
            .map_err(|_| format!("bad seconds {s:?}"))?;
        // Round to the nearest frame.
        return Ok((secs * fps.num as f64 / fps.den as f64).round() as Frames);
    }
    if let Some(f) = s.strip_suffix('f') {
        return f
            .trim()
            .parse()
            .map_err(|_| format!("bad frame count {s:?}"));
    }
    if s.contains(':') {
        let parts: Vec<i64> = s
            .split(':')
            .map(|p| p.parse())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("bad timecode {s:?}"))?;
        let [h, m, sec, f] = parts[..] else {
            return Err(format!("timecode must be HH:MM:SS:FF, got {s:?}"));
        };
        let base = (fps.as_f64().round() as i64).max(1);
        return Ok(((h * 60 + m) * 60 + sec) * base + f);
    }
    s.parse()
        .map_err(|_| format!("bad time {s:?} (use frames, \"2.5s\" or \"HH:MM:SS:FF\")"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn forms() {
        let r = Rational::fps(30);
        assert_eq!(parse(&json!(45), r), Ok(45));
        assert_eq!(parse(&json!("1.5s"), r), Ok(45));
        assert_eq!(parse(&json!("45f"), r), Ok(45));
        assert_eq!(parse(&json!("00:00:01:15"), r), Ok(45));
        assert!(parse(&json!(1.5), r).is_err());
    }
}
