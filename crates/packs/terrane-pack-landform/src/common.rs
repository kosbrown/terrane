//! Small helpers shared by the landform nodes.

use terrane_core::field::Unit;
use terrane_core::params::{ParamKind, ParamSpec};

/// A float spec with a hard range `min..max`, a soft (slider and random) range
/// `soft_min..soft_max`, a default and a unit.
pub const fn num(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// The world position (metres) of the centre of world pixel `i` on a grid of `px` metres.
#[inline]
pub fn centre(i: i64, px: f64) -> f64 {
    (i as f64 + 0.5) * px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_spec_has_soft_range_and_unit() {
        let s = num("h", "H", (0.0, 10.0), (2.0, 5.0), 3.0, Unit::Metres);
        match s.kind {
            ParamKind::Float {
                min,
                max,
                soft_min,
                soft_max,
                default,
                unit,
                ..
            } => assert_eq!(
                (min, max, soft_min, soft_max, default, unit),
                (0.0, 10.0, 2.0, 5.0, 3.0, Unit::Metres)
            ),
            _ => panic!("not a float"),
        }
    }

    #[test]
    fn pixel_centres() {
        assert_eq!(centre(0, 2.0), 1.0);
        assert_eq!(centre(-1, 2.0), -1.0);
        assert_eq!(centre(10, 0.5), 5.25);
    }
}
