//! Small helpers shared by the compose nodes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;

/// A float spec in metres with a hard range `min..max` and a soft (slider and random) range.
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

/// A float spec without unit with a hard and a soft range.
pub const fn number(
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
            unit: Unit::None,
            log: false,
        },
    )
}

/// The cancel flag of a request, readable inside parallel bands.
#[derive(Clone, Debug, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// The flag of `ctx`'s request.
    pub fn of(ctx: &EvalCtx) -> Cancel {
        Cancel(ctx.cancel_handle())
    }

    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// The field of input `id` on the declared region `r`, `None` when the input is not connected.
pub fn fetch_opt(ctx: &EvalCtx, id: &str, r: Region) -> Result<Option<Arc<Field>>, NodeError> {
    match ctx.fetch(id, r) {
        Ok(f) => Ok(Some(f)),
        Err(NodeError::MissingInput(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// `a + (b - a) * t`.
#[inline]
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_have_ranges() {
        match metres("r", "R", (0.0, 10.0), (2.0, 5.0), 3.0).kind {
            ParamKind::Float {
                soft_min,
                unit,
                default,
                ..
            } => assert_eq!((soft_min, unit, default), (2.0, Unit::Metres, 3.0)),
            _ => panic!("not a float"),
        }
        match number("n", "N", (0.0, 10.0), (2.0, 5.0), 3.0).kind {
            ParamKind::Float { max, unit, .. } => assert_eq!((max, unit), (10.0, Unit::None)),
            _ => panic!("not a float"),
        }
    }

    #[test]
    fn cancel_flag() {
        let flag = Arc::new(AtomicBool::new(false));
        let c = Cancel(Some(flag.clone()));
        assert!(!c.is_set());
        flag.store(true, Ordering::Relaxed);
        assert!(c.is_set());
        assert!(!Cancel::default().is_set());
    }

    #[test]
    fn mix_ends() {
        assert_eq!(mix(2.0, 6.0, 0.0), 2.0);
        assert_eq!(mix(2.0, 6.0, 1.0), 6.0);
        assert_eq!(mix(2.0, 6.0, 0.5), 4.0);
    }

    #[test]
    fn fetch_opt_maps_missing_inputs_to_none() {
        use terrane_core::ctx::MemBackend;
        use terrane_core::data::PortKind;
        use terrane_core::field::FieldKind;
        use terrane_core::spec::{InputSpec, NodeSpec};
        static S: NodeSpec = NodeSpec {
            inputs: &[InputSpec::new("a", "A", PortKind::Height).optional()],
            ..NodeSpec::new("compose.t", "T", "compose")
        };
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&S, r).declare("a", r);
        let ctx = EvalCtx::new(&mut b);
        assert!(fetch_opt(&ctx, "a", r).unwrap().is_none());
        assert!(fetch_opt(&ctx, "a", r.expand_px(3)).is_err());
        let mut b = MemBackend::new(&S, r)
            .fetch_source("a", Field::filled(FieldKind::Height, r, 2.0))
            .declare("a", r);
        let ctx = EvalCtx::new(&mut b);
        assert_eq!(fetch_opt(&ctx, "a", r).unwrap().unwrap().data()[0], 2.0);
    }
}
