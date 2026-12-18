//! Small helpers shared by the trial nodes.

use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;

/// A float spec in metres with a hard range `min..max` and a soft (slider and random) range
/// `soft_min..soft_max`.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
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
            unit: Unit::Metres,
            log: false,
        },
    )
}

/// The field of a required input, or `MissingInput`.
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// `a + (b - a) * t`, written out so the CPU and the WGSL kernels use the same operations.
#[inline]
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `t * t * (3 - 2 t)` for `t` in 0..1.
#[inline]
pub fn smooth01(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The offset of `inner` in `outer`'s pixels, or a contract error naming `what`.
pub fn offset_in(outer: &Region, inner: &Region, what: &str) -> Result<[u32; 2], NodeError> {
    outer.offset_of(inner).ok_or_else(|| {
        NodeError::Contract(format!(
            "{what}: input region {outer:?} does not cover {inner:?}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metres_spec_has_soft_range() {
        let s = metres("r", "R", (0.0, 10.0), (2.0, 5.0), 3.0);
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
    fn mix_and_smooth_ends() {
        assert_eq!(mix(2.0, 6.0, 0.0), 2.0);
        assert_eq!(mix(2.0, 6.0, 1.0), 6.0);
        assert_eq!(mix(2.0, 6.0, 0.25), 3.0);
        assert_eq!(smooth01(0.0), 0.0);
        assert_eq!(smooth01(1.0), 1.0);
        assert_eq!(smooth01(0.5), 0.5);
        for i in 0..100 {
            let t = i as f32 / 99.0;
            let s = smooth01(t);
            assert!((0.0..=1.0).contains(&s));
            assert!((smooth01(1.0 - t) - (1.0 - s)).abs() < 1e-6, "symmetric");
        }
    }

    #[test]
    fn offset_in_reports_uncovered_regions() {
        let outer = Region::on_grid(2.0, -4, 3, 10, 10);
        let inner = Region::on_grid(2.0, -2, 5, 4, 4);
        assert_eq!(offset_in(&outer, &inner, "t").ok(), Some([2, 2]));
        let far = Region::on_grid(2.0, 20, 5, 4, 4);
        assert!(matches!(
            offset_in(&outer, &far, "t"),
            Err(NodeError::Contract(_))
        ));
    }

    #[test]
    fn input_reports_missing() {
        use terrane_core::ctx::MemBackend;
        use terrane_core::spec::NodeSpec;
        static S: NodeSpec = NodeSpec::new("trial.t", "T", "trial");
        let mut b = MemBackend::new(&S, Region::on_grid(1.0, 0, 0, 2, 2));
        let ctx = EvalCtx::new(&mut b);
        assert!(matches!(input(&ctx, "x"), Err(NodeError::MissingInput(_))));
    }
}
