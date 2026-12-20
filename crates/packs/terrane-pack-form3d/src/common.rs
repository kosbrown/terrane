//! Shared helpers of the form3d pack: parameter builders, the cancel flag, seeds, pixel centres
//! and small maths helpers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;

/// A float spec with a unit, a hard range, a soft range and a default.
pub const fn number(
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

/// A float spec in metres.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    number(id, label, range, soft, default, Unit::Metres)
}

/// A float spec in metres with a logarithmic slider.
pub const fn metres_log(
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
            log: true,
        },
    )
}

/// A plain ratio spec (no unit).
pub const fn ratio(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    default: f64,
) -> ParamSpec {
    number(id, label, range, range, default, Unit::None)
}

/// An int spec.
pub const fn int(
    id: &'static str,
    label: &'static str,
    min: i64,
    max: i64,
    default: i64,
) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Int { min, max, default })
}

/// The request's cancel flag, readable from parallel loops.
#[derive(Clone, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// `Err(Cancelled)` once the request is cancelled.
    pub fn check(&self) -> Result<(), NodeError> {
        if self.is_set() {
            Err(NodeError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// The noise seed of a node: the world seed combined with the node's `seed` parameter.
pub fn seed_of(p: &Params, world_seed: u64) -> Result<u64, NodeError> {
    Ok(combine_seeds(world_seed, p.seed("seed")?))
}

/// A finite float parameter in f64.
pub fn finite(p: &Params, id: &str) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(NodeError::bad_param(id, "must be finite"))
    }
}

/// An int parameter clamped to `lo..=hi`.
pub fn int_in(p: &Params, id: &str, lo: i64, hi: i64) -> Result<i64, NodeError> {
    Ok(p.int(id)?.clamp(lo, hi))
}

/// The world position (metres, f64) of the centre of world pixel `(ix, iy)` of pixel size `px`.
/// Exact for every world pixel index below 2^52: tiles and whole regions get the same bits.
#[inline]
pub fn centre_of(px: f64, ix: i64, iy: i64) -> (f64, f64) {
    ((ix as f64 + 0.5) * px, (iy as f64 + 0.5) * px)
}

/// The world position of the centre of pixel `(x, y)` of `r`.
#[inline]
pub fn centre(r: &Region, x: usize, y: usize) -> (f64, f64) {
    let [ox, oy] = r.world_px();
    centre_of(r.px, ox + x as i64, oy + y as i64)
}

/// Offset of `inner` inside `f`'s region, as a Contract error when it does not fit.
pub fn offset_in(f: &Field, inner: &Region, what: &str) -> Result<[usize; 2], NodeError> {
    f.region
        .offset_of(inner)
        .map(|[x, y]| [x as usize, y as usize])
        .ok_or_else(|| {
            NodeError::Contract(format!(
                "form3d: `{what}` on {:?} does not cover {inner:?}",
                f.region
            ))
        })
}

/// Hermite smoothstep of `x` between `e0` and `e1` (f64). `e0 == e1` gives a step.
#[inline]
pub fn smooth64(e0: f64, e1: f64, x: f64) -> f64 {
    if e1 <= e0 {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pixel count of a distance of `m` metres at pixel size `px` (ceil, at least 0).
pub fn px_of(m: f64, px: f64) -> u32 {
    if !(m.is_finite() && px > 0.0) || m <= 0.0 {
        return 0;
    }
    let n = (m / px - 1e-9).ceil();
    n.clamp(0.0, (1u32 << 22) as f64) as u32
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;

    #[test]
    fn centres_and_offsets() {
        let r = Region::on_grid(2.0, 10, -3, 5, 5);
        assert_eq!(centre(&r, 0, 0), (21.0, -5.0));
        assert_eq!(centre_of(2.0, 10, -3), (21.0, -5.0));
        let f = Field::new(FieldKind::Height, r);
        let inner = Region::on_grid(2.0, 11, -2, 2, 2);
        assert_eq!(offset_in(&f, &inner, "h").unwrap(), [1, 1]);
        assert!(offset_in(&f, &r.expand_px(1), "h").is_err());
    }

    #[test]
    fn smooth_and_pixels() {
        assert_eq!(smooth64(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smooth64(0.0, 1.0, 2.0), 1.0);
        assert_eq!(smooth64(0.0, 1.0, 0.5), 0.5);
        assert_eq!(smooth64(1.0, 1.0, 0.5), 0.0);
        assert_eq!(smooth64(1.0, 1.0, 1.5), 1.0);
        assert_eq!(px_of(10.0, 4.0), 3);
        assert_eq!(px_of(8.0, 4.0), 2);
        assert_eq!(px_of(0.0, 4.0), 0);
        assert_eq!(px_of(f64::NAN, 4.0), 0);
    }

    #[test]
    fn cancel_flag() {
        let flag = Arc::new(AtomicBool::new(false));
        let k = Cancel(Some(flag.clone()));
        assert!(k.check().is_ok());
        flag.store(true, Ordering::Relaxed);
        assert!(matches!(k.check(), Err(NodeError::Cancelled)));
        assert!(Cancel::default().check().is_ok());
    }

    #[test]
    fn param_helpers() {
        let specs = [ratio("a", "A", (0.0, 1.0), 0.5), int("n", "N", 1, 9, 4)];
        let p = Params::defaults(&specs);
        assert_eq!(finite(&p, "a").unwrap(), 0.5);
        assert_eq!(int_in(&p, "n", 1, 3).unwrap(), 3);
        assert!(finite(&p, "missing").is_err());
    }
}
