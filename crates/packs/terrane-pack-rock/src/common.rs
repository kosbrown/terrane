//! Shared helpers of the rock pack: parameter builders, cancel flag, region and lattice helpers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::noise::value::LPos2;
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

/// `f` cropped to exactly `r` (a copy when the regions differ).
pub fn crop(f: &Field, r: &Region) -> Result<Field, NodeError> {
    if f.region == *r {
        Ok(f.clone())
    } else {
        f.crop(r)
    }
}

/// Offset of `inner` inside `f`'s region, as a Contract error when it does not fit.
pub fn offset_in(f: &Field, inner: &Region, what: &str) -> Result<[usize; 2], NodeError> {
    f.region
        .offset_of(inner)
        .map(|[x, y]| [x as usize, y as usize])
        .ok_or_else(|| {
            NodeError::Contract(format!(
                "rock: `{what}` on {:?} does not cover {inner:?}",
                f.region
            ))
        })
}

/// The world position (metres, f64) of the centre of pixel `(x, y)` of `r`.
#[inline]
pub fn centre(r: &Region, x: usize, y: usize) -> (f64, f64) {
    (
        r.origin.x + (x as f64 + 0.5) * r.px,
        r.origin.y + (y as f64 + 0.5) * r.px,
    )
}

/// A lattice position from lattice coordinates (f64): cell = floor, fraction as a Q0.32 word.
#[inline]
pub fn lattice(u: f64, v: f64) -> LPos2 {
    let split = |a: f64| -> (i64, u32) {
        let f = a.floor();
        let t = ((a - f) * 4_294_967_296.0).clamp(0.0, 4_294_967_295.0);
        (f as i64, t as u32)
    };
    let (cu, fu) = split(u);
    let (cv, fv) = split(v);
    LPos2 {
        cell: [cu, cv],
        frac: [fu, fv],
    }
}

/// The bounding region of two regions on the same grid.
pub fn union(a: Region, b: Region) -> Region {
    let [ax, ay] = a.world_px();
    let [bx, by] = b.world_px();
    let x0 = ax.min(bx);
    let y0 = ay.min(by);
    let x1 = (ax + a.w as i64).max(bx + b.w as i64);
    let y1 = (ay + a.h as i64).max(by + b.h as i64);
    Region::on_grid(a.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
}

/// One bounding region per pixel size; the pixel size `first_px` first, then the others from
/// fine to coarse.
pub fn merge(regions: &[Region], first_px: f64) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for r in regions {
        match out.iter_mut().find(|o| o.same_grid(r)) {
            Some(o) => *o = union(*o, *r),
            None => out.push(*r),
        }
    }
    out.sort_by(|a, b| {
        let ka = (a.px != first_px, a.px);
        let kb = (b.px != first_px, b.px);
        ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// The level of pixel size `px` above `base` (0 when equal or not a power of two).
pub fn level_of(px: f64, base: f64) -> u32 {
    let k = (px / base).round();
    if k >= 2.0 && (k as u64).is_power_of_two() {
        (k as u64).trailing_zeros()
    } else {
        0
    }
}

/// The crop to `r` of the first field of `list` on `r`'s grid that covers it.
pub fn pick(list: &[Arc<Field>], r: &Region, what: &str) -> Result<Field, NodeError> {
    let f = list
        .iter()
        .find(|f| f.region.same_grid(r) && f.region.contains_region(r))
        .ok_or_else(|| NodeError::Contract(format!("rock: no `{what}` input covers {r:?}")))?;
    crop(f, r)
}

/// The first field of `list` on `r`'s grid that covers `r` (no copy).
pub fn find<'a>(list: &'a [Arc<Field>], r: &Region, what: &str) -> Result<&'a Field, NodeError> {
    list.iter()
        .find(|f| f.region.same_grid(r) && f.region.contains_region(r))
        .map(|f| f.as_ref())
        .ok_or_else(|| NodeError::Contract(format!("rock: no `{what}` input covers {r:?}")))
}

/// Polynomial smooth maximum of `a` and `b` with blend width `k` (metres): `max(a, b)` when
/// they differ by `k` or more, at most `k / 4` above it. `k <= 0` gives `max`.
#[inline]
pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    let m = a.max(b);
    if k <= 0.0 {
        return m;
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    m + h * h * k * 0.25
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;

    #[test]
    fn smooth_max_bounds() {
        assert_eq!(smax(1.0, 5.0, 2.0), 5.0);
        assert_eq!(smax(5.0, 1.0, 0.0), 5.0);
        assert_eq!(smax(3.0, 3.0, 4.0), 4.0);
        for (a, b) in [(0.0f32, 0.5f32), (2.0, 1.2), (-3.0, -3.1)] {
            let s = smax(a, b, 1.0);
            assert!(s >= a.max(b) && s <= a.max(b) + 0.25);
            assert_eq!(s, smax(b, a, 1.0));
        }
    }

    #[test]
    fn regions_merge_and_levels() {
        let a = Region::on_grid(1.0, 0, 0, 2, 2);
        let b = Region::on_grid(1.0, 5, -1, 1, 1);
        assert_eq!(union(a, b), Region::on_grid(1.0, 0, -1, 6, 3));
        let c = Region::on_grid(4.0, 0, 0, 2, 2);
        let m = merge(&[c, a, b], 1.0);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].px, 1.0);
        assert_eq!(level_of(4.0, 1.0), 2);
        assert_eq!(level_of(3.0, 1.0), 0);
        assert_eq!(level_of(1.0, 1.0), 0);
    }

    #[test]
    fn pick_and_lattice_and_cancel() {
        let r = Region::on_grid(2.0, 10, -3, 5, 5);
        let f = Arc::new(Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (x + 10 * y) as f32
        }));
        let inner = Region::on_grid(2.0, 11, -2, 2, 2);
        let p = pick(std::slice::from_ref(&f), &inner, "h").unwrap();
        assert_eq!(p.get(0, 0, 0), Some(11.0));
        assert!(pick(std::slice::from_ref(&f), &r.expand_px(1), "h").is_err());
        assert!(
            find(
                std::slice::from_ref(&f),
                &Region::on_grid(4.0, 5, -1, 1, 1),
                "h"
            )
            .is_err()
        );
        assert_eq!(offset_in(&f, &inner, "h").unwrap(), [1, 1]);
        assert_eq!(centre(&r, 0, 0), (21.0, -5.0));
        let l = lattice(-1.25, 3.5);
        assert_eq!(l.cell, [-2, 3]);
        let flag = Arc::new(AtomicBool::new(false));
        let k = Cancel(Some(flag.clone()));
        assert!(k.check().is_ok());
        flag.store(true, Ordering::Relaxed);
        assert!(matches!(k.check(), Err(NodeError::Cancelled)));
    }
}
