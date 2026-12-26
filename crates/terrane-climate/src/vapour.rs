//! Saturation water vapour (Tempestarium `qsat`): a table every 0.05 degC from -50 to +50 degC
//! of `3.8 exp(17.67 T / (T + 243.5))` g/kg (the Magnus formula at sea-level pressure), read
//! with linear interpolation.

use std::sync::OnceLock;

use terrane_core::ops::fmath;

/// Points of the table.
const POINTS: usize = 2001;
/// Lowest temperature of the table, degC.
const LOWEST_C: f64 = -50.0;
/// Table points per degree.
const PER_DEGREE: f64 = 20.0;
/// Degrees between table points.
const SPACING: f64 = 0.05;
/// Largest table position that still has a next point (`1999.9` in the source).
const LAST_POSITION: f64 = 1999.9;

fn table() -> &'static [f32; POINTS] {
    static TABLE: OnceLock<[f32; POINTS]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; POINTS];
        for (k, v) in t.iter_mut().enumerate() {
            let c = LOWEST_C + k as f64 * SPACING;
            *v = (3.8 * fmath::exp64(17.67 * c / (c + 243.5))) as f32;
        }
        t
    })
}

/// Saturation water vapour at `t_c` degC, g/kg; clamped to the table range.
pub(crate) fn saturation(t_c: f64) -> f64 {
    let q = table();
    let f = ((t_c - LOWEST_C) * PER_DEGREE).clamp(0.0, LAST_POSITION);
    let k = f as usize;
    let (a, b) = (f64::from(q[k]), f64::from(q[k + 1]));
    a + (b - a) * (f - k as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_grows_with_temperature() {
        assert!((saturation(0.0) - 3.8).abs() < 1e-6);
        assert!(saturation(20.0) > 14.0 && saturation(20.0) < 15.5);
        assert!(saturation(-60.0) == saturation(-50.0));
        assert!(saturation(30.0) > saturation(29.0));
    }
}
