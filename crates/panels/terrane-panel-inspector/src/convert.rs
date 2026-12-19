//! Conversions between core parameter values and the kit's editor types, number formatting and
//! the value clipboard (pure functions; no egui state). Owner: A5.
//!
//! The K2 editors edit kit-level values (`Rgba`, `terrane_color::Gradient`, `Vec<[f32; 2]>`,
//! `LayerRow`, `Cell`) so the kit stays free of `terrane-core`; the inspector maps both ways here.

use terrane_color::{Gradient, Rgba};
use terrane_core::field::Unit;
use terrane_core::params::{GradientStop, GradientValue, ParamSpec, ParamValue};

/// The colour of a `Color` value as the kit's [`Rgba`] (linear).
pub fn rgba_of(c: [f32; 4]) -> Rgba {
    Rgba::new(c[0], c[1], c[2], c[3])
}

/// A kit [`Rgba`] as a `Color` value.
pub fn color_of(c: Rgba) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// A gradient value as a terrane-color gradient; `None` when it does not convert (no stops, not
/// finite), in which case the inspector offers a reset instead of the editor.
pub fn gradient_of(g: &GradientValue) -> Option<Gradient> {
    g.to_color_gradient().ok()
}

/// A terrane-color gradient as a gradient value.
pub fn gradient_value(g: &Gradient) -> GradientValue {
    GradientValue {
        stops: g
            .stops()
            .iter()
            .map(|s| GradientStop {
                pos: s.pos,
                color: color_of(s.color),
            })
            .collect(),
    }
}

/// The short unit suffix shown in value fields (`" m"`, `"°"`, `" %"`); empty for none.
pub fn unit_suffix(u: Unit) -> &'static str {
    match u {
        Unit::None | Unit::Ratio | Unit::Count => "",
        Unit::Metres => " m",
        Unit::Kilometres => " km",
        Unit::Millimetres => " mm",
        Unit::Percent => " %",
        Unit::Degrees => "°",
        Unit::Radians => " rad",
        Unit::MetresPerSecond => " m/s",
        Unit::Celsius => " °C",
        Unit::Seconds => " s",
        Unit::Years => " yr",
        Unit::Pixels => " px",
    }
}

/// Decimals for a float field: from the step when there is one, else from the size of the
/// range (a 0..1 range shows 2 decimals, 0..10000 shows none).
pub fn decimals_for(step: f64, min: f64, max: f64) -> usize {
    if step.is_finite() && step > 0.0 {
        let mut d = 0usize;
        let mut s = step;
        while d < 6 && (s - s.round()).abs() > 1e-9 {
            s *= 10.0;
            d += 1;
        }
        return d;
    }
    let span = (max - min).abs();
    if !span.is_finite() || span >= 1000.0 {
        0
    } else if span >= 10.0 {
        1
    } else {
        2
    }
}

/// The slider step of a float spec: its own step, else 1/100 of the soft range.
pub fn slider_step(step: f64, soft_min: f64, soft_max: f64) -> f64 {
    if step.is_finite() && step > 0.0 {
        step
    } else {
        let span = (soft_max - soft_min).abs();
        if span.is_finite() && span > 0.0 {
            span / 100.0
        } else {
            1.0
        }
    }
}

/// A new seed after `seed` (the dice button): SplitMix64 of the old seed mixed with `salt`
/// (the caller passes the time, so repeated presses differ).
pub fn next_seed(seed: u64, salt: u64) -> u64 {
    let mut z = seed ^ salt.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Parse a seed typed by the user (decimal, spaces and `_` ignored).
pub fn parse_seed(text: &str) -> Option<u64> {
    let t: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .collect();
    t.parse().ok()
}

/// Text of a value for the clipboard (the value's JSON, tagged with its type).
pub fn copy_value(v: &ParamValue) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// A value pasted into `spec`: parsed from [`copy_value`] text and checked against the spec
/// (clamped, normalised). A number pasted into a Float, Int or Angle is converted.
pub fn paste_value(spec: &ParamSpec, text: &str) -> Result<ParamValue, String> {
    let v: ParamValue = match serde_json::from_str(text.trim()) {
        Ok(v) => v,
        Err(_) => match text.trim().parse::<f64>() {
            Ok(x) => ParamValue::Float(x),
            Err(_) => return Err("The clipboard holds no parameter value.".into()),
        },
    };
    let v = coerce(spec, v);
    spec.check(&v).map_err(|e| format!("Cannot paste: {e}"))
}

/// Numbers converted between Float, Int and Angle to fit `spec` (other values unchanged).
pub fn coerce(spec: &ParamSpec, v: ParamValue) -> ParamValue {
    use terrane_core::params::ParamKind as K;
    let n = v.as_number();
    match (&spec.kind, n) {
        (K::Float { .. }, Some(x)) => ParamValue::Float(x),
        (K::Int { .. }, Some(x)) if x.is_finite() => ParamValue::Int(x.round() as i64),
        (K::Angle { .. }, Some(x)) => ParamValue::Angle(x),
        _ => v,
    }
}

/// Whether the clipboard text can be pasted into `spec`.
pub fn can_paste(spec: &ParamSpec, text: Option<&str>) -> bool {
    text.is_some_and(|t| paste_value(spec, t).is_ok())
}

/// A metres value for display: `16,384 m`, `1.5 m`.
pub fn metres_text(m: f64) -> String {
    if !m.is_finite() {
        return "-".into();
    }
    if (m - m.round()).abs() < 1e-9 {
        format!("{} m", group_thousands(m.round() as i64))
    } else {
        format!("{m:.1} m")
    }
}

/// `16384` as `16,384`.
pub fn group_thousands(v: i64) -> String {
    let s = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

/// Milliseconds for the header: `0.4 ms`, `12 ms`, `1.8 s`.
pub fn time_text(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        "-".into()
    } else if ms < 10.0 {
        format!("{ms:.1} ms")
    } else if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::params::ParamKind;

    #[test]
    fn colours_round_trip() {
        let c = [0.1, 0.2, 0.3, 0.4];
        assert_eq!(color_of(rgba_of(c)), c);
    }

    #[test]
    fn gradients_round_trip_and_bad_values_fall_back() {
        let g = GradientValue {
            stops: vec![
                GradientStop {
                    pos: 0.0,
                    color: [1.0, 0.0, 0.0, 1.0],
                },
                GradientStop {
                    pos: 0.5,
                    color: [0.0, 1.0, 0.0, 1.0],
                },
                GradientStop {
                    pos: 1.0,
                    color: [0.0, 0.0, 1.0, 1.0],
                },
            ],
        };
        let back = gradient_of(&g).map(|c| gradient_value(&c));
        assert_eq!(back, Some(g));
        assert!(gradient_of(&GradientValue { stops: vec![] }).is_none());
    }

    #[test]
    fn suffixes_and_decimals() {
        assert_eq!(unit_suffix(Unit::Metres), " m");
        assert_eq!(unit_suffix(Unit::Degrees), "°");
        assert_eq!(unit_suffix(Unit::None), "");
        for u in [
            Unit::Kilometres,
            Unit::Millimetres,
            Unit::Percent,
            Unit::Radians,
            Unit::MetresPerSecond,
            Unit::Celsius,
            Unit::Seconds,
            Unit::Years,
            Unit::Pixels,
        ] {
            assert!(!unit_suffix(u).is_empty(), "{u:?}");
        }
        assert_eq!(decimals_for(0.01, 0.0, 1.0), 2);
        assert_eq!(decimals_for(1.0, 0.0, 100.0), 0);
        assert_eq!(decimals_for(0.0, 0.0, 1.0), 2);
        assert_eq!(decimals_for(0.0, 0.0, 50.0), 1);
        assert_eq!(decimals_for(0.0, 0.0, 4096.0), 0);
        assert_eq!(slider_step(0.0, 0.0, 10.0), 0.1);
        assert_eq!(slider_step(0.5, 0.0, 10.0), 0.5);
        assert_eq!(slider_step(0.0, 1.0, 1.0), 1.0);
    }

    #[test]
    fn seeds() {
        assert_ne!(next_seed(1, 0), next_seed(1, 1));
        assert_ne!(next_seed(1, 0), next_seed(2, 0));
        assert_eq!(next_seed(5, 9), next_seed(5, 9));
        assert_eq!(parse_seed(" 48_213 "), Some(48213));
        assert_eq!(parse_seed("x"), None);
        assert_eq!(parse_seed("-1"), None);
    }

    #[test]
    fn copy_and_paste_check_the_spec() {
        let f = ParamSpec::float("a", "A", 0.0, 1.0, 0.5);
        let t = copy_value(&ParamValue::Float(0.25));
        assert_eq!(paste_value(&f, &t), Ok(ParamValue::Float(0.25)));
        // clamped
        assert_eq!(
            paste_value(&f, &copy_value(&ParamValue::Float(7.0))),
            Ok(ParamValue::Float(1.0))
        );
        // a plain number and an Int fit a Float
        assert_eq!(paste_value(&f, "0.75"), Ok(ParamValue::Float(0.75)));
        assert_eq!(
            paste_value(&f, &copy_value(&ParamValue::Int(0))),
            Ok(ParamValue::Float(0.0))
        );
        // the wrong type is refused
        let b = ParamSpec::new("b", "B", ParamKind::Bool { default: false });
        assert!(paste_value(&b, &t).is_err());
        assert!(paste_value(&b, "nonsense").is_err());
        assert!(can_paste(&f, Some(&t)));
        assert!(!can_paste(&b, Some(&t)));
        assert!(!can_paste(&b, None));
        let i = ParamSpec::new(
            "i",
            "I",
            ParamKind::Int {
                min: 0,
                max: 10,
                default: 1,
            },
        );
        assert_eq!(paste_value(&i, "3.6"), Ok(ParamValue::Int(4)));
        assert_eq!(
            coerce(&b, ParamValue::Bool(true)),
            ParamValue::Bool(true),
            "non-numbers pass"
        );
    }

    #[test]
    fn text_formats() {
        assert_eq!(group_thousands(16384), "16,384");
        assert_eq!(group_thousands(-1234567), "-1,234,567");
        assert_eq!(group_thousands(12), "12");
        assert_eq!(metres_text(16384.0), "16,384 m");
        assert_eq!(metres_text(1.25), "1.2 m");
        assert_eq!(metres_text(f64::NAN), "-");
        assert_eq!(time_text(0.42), "0.4 ms");
        assert_eq!(time_text(42.0), "42 ms");
        assert_eq!(time_text(1800.0), "1.8 s");
        assert_eq!(time_text(-1.0), "-");
    }
}
