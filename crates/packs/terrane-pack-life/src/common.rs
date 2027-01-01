//! Shared helpers of the life pack: parameter builders, the cancel flag, coarse sampling, the
//! mask merge rule and small maths.

use glam::DVec2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::hash::combine_seeds;
use terrane_core::ops::resample::sample_bilinear;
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

/// A 0..1 float spec (ratio).
pub const fn ratio(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    number(id, label, (0.0, 1.0), (0.0, 1.0), default, Unit::Ratio)
}

/// An angle spec in degrees as a float with a range.
pub const fn degrees(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    number(id, label, range, soft, default, Unit::Degrees)
}

/// A colour spec (linear RGBA).
pub const fn colour(id: &'static str, label: &'static str, default: [f32; 4]) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Color { default })
}

/// The request's cancel flag, readable from parallel loops.
#[derive(Clone, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// The cancel flag of a request.
    pub fn of(ctx: &EvalCtx) -> Self {
        Self(ctx.cancel_handle())
    }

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

/// The seed of a node: the world seed combined with the node's `seed` parameter.
pub fn seed_of(p: &Params, world_seed: u64) -> Result<u64, NodeError> {
    Ok(combine_seeds(world_seed, p.seed("seed")?))
}

/// The field of a required input, or `MissingInput`.
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// `f` cropped to exactly `r` (a copy when the regions differ).
pub fn crop(f: &Field, r: &Region) -> Result<Field, NodeError> {
    if f.region == *r {
        Ok(f.clone())
    } else {
        f.crop(r)
    }
}

/// An optional input cropped to `r`, as a field of `kind` (`None` when not wired).
pub fn optional_on(ctx: &EvalCtx, id: &str, r: &Region) -> Result<Option<Field>, NodeError> {
    ctx.field(id).map(|f| crop(f, r)).transpose()
}

/// A whole-world coarse field read bilinearly, with a constant when the input is not wired.
#[derive(Clone, Copy)]
pub struct Coarse<'a> {
    pub field: Option<&'a Field>,
    pub default: f32,
}

impl<'a> Coarse<'a> {
    /// A sampler of `field` (or the constant `default`).
    pub fn new(field: Option<&'a Field>, default: f32) -> Self {
        Self { field, default }
    }

    /// The value at world point `p` (bilinear, edge-clamped; non-finite values read as the
    /// default).
    #[inline]
    pub fn at(&self, p: DVec2) -> f32 {
        match self.field {
            Some(f) => {
                let v = sample_bilinear(f, p, 0);
                if v.is_finite() { v } else { self.default }
            }
            None => self.default,
        }
    }

    /// The pixel size of the field (`None` for a constant).
    pub fn px(&self) -> Option<f64> {
        self.field.map(|f| f.region.px)
    }

    /// The gradient `(dz/dx, dz/dy)` at `p` by central differences one coarse pixel apart.
    pub fn gradient(&self, p: DVec2) -> DVec2 {
        let Some(s) = self.px() else {
            return DVec2::ZERO;
        };
        let dx = self.at(p + DVec2::new(s, 0.0)) as f64 - self.at(p - DVec2::new(s, 0.0)) as f64;
        let dy = self.at(p + DVec2::new(0.0, s)) as f64 - self.at(p - DVec2::new(0.0, s)) as f64;
        DVec2::new(dx, dy) / (2.0 * s)
    }

    /// The Laplacian at `p` (1/m, positive in hollows), one coarse pixel apart.
    pub fn laplacian(&self, p: DVec2) -> f64 {
        let Some(s) = self.px() else {
            return 0.0;
        };
        let c = self.at(p) as f64;
        let n = self.at(p + DVec2::new(s, 0.0)) as f64
            + self.at(p - DVec2::new(s, 0.0)) as f64
            + self.at(p + DVec2::new(0.0, s)) as f64
            + self.at(p - DVec2::new(0.0, s)) as f64;
        (n - 4.0 * c) / (s * s)
    }
}

/// True for keys merged by sum (depths in metres): fixed keys ending in `_depth` and open keys
/// whose last segment is `depth` or ends in `_depth`. Every other key is merged by max.
pub fn is_depth_key(key: &str) -> bool {
    let last = key.rsplit('.').next().unwrap_or(key);
    last == "depth" || last.ends_with("_depth")
}

/// Merges `f` into `set` under `key` by the mask rule: max for masks, sum for depths
/// ([`is_depth_key`]). `f` must lie on the same region as the fields already in `set`.
pub fn merge_into(set: &mut MaskSet, key: &str, f: Field) -> Result<(), NodeError> {
    let merged = match set.get(key) {
        Some(old) => {
            if old.region != f.region {
                return Err(NodeError::Contract(format!(
                    "life: mask `{key}` on {:?}, not {:?}",
                    old.region, f.region
                )));
            }
            let mut out = f;
            let depth = is_depth_key(key);
            for (o, a) in out.data_mut().iter_mut().zip(old.data()) {
                *o = if depth { *o + *a } else { o.max(*a) };
            }
            out
        }
        None => f,
    };
    set.insert(key.to_string(), Arc::new(merged))
}

/// The input mask set (if any) cropped to `r`, every field as stored.
pub fn masks_on(ctx: &EvalCtx, id: &str, r: &Region) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    if let Some(set) = ctx.masks(id) {
        for (k, f) in &set.maps {
            let same = f.region == *r;
            let f = if same {
                f.clone()
            } else {
                Arc::new(crop(f, r)?)
            };
            out.insert(k.clone(), f)?;
        }
    }
    Ok(out)
}

/// A field of `kind` on `r` with the values of `src` (same region) and the given unit.
pub fn retag(src: &Field, kind: FieldKind, unit: Unit) -> Result<Field, NodeError> {
    let f = Field::from_vec(kind, src.region, 1, src.data())?;
    Ok(f.with_unit(unit))
}

/// A Gaussian response `exp(-((x - mid) / width)^2)`; a width of 0 or less gives a step of 1
/// at `mid` only.
#[inline]
pub fn bell(x: f32, mid: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return if x == mid { 1.0 } else { 0.0 };
    }
    let t = (x - mid) / width;
    terrane_core::ops::fmath::exp(-t * t)
}

/// `0` below `a`, `1` above `b`, smooth between (a step at `a` when `b <= a`).
#[inline]
pub fn ramp(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= a { 1.0 } else { 0.0 };
    }
    terrane_core::ops::fmath::smoothstep(a, b, x)
}

/// The world position (metres) of the centre of pixel `(x, y)` of `r`.
#[inline]
pub fn centre(r: &Region, x: usize, y: usize) -> DVec2 {
    DVec2::new(
        r.origin.x + (x as f64 + 0.5) * r.px,
        r.origin.y + (y as f64 + 0.5) * r.px,
    )
}

/// The linear colour `c` as 8-bit sRGB with alpha.
pub fn srgb8(c: [f32; 4]) -> [u8; 4] {
    terrane_color::Rgba::new(c[0], c[1], c[2], c[3]).to_srgb8()
}

/// `a + (b - a) * t` per channel of two colours, in Oklab.
pub fn mix_colour(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let g = terrane_color::Gradient::two(
        terrane_color::Rgba::new(a[0], a[1], a[2], a[3]),
        terrane_color::Rgba::new(b[0], b[1], b[2], b[3]),
    );
    let c = g.sample(t.clamp(0.0, 1.0));
    [c.r, c.g, c.b, c.a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_keys_sum_and_masks_take_the_max() {
        assert!(is_depth_key("debris_depth"));
        assert!(is_depth_key("user.layer.depth"));
        assert!(is_depth_key("user.mud_depth"));
        assert!(!is_depth_key("debris"));
        assert!(!is_depth_key("user.depthmap"));
        assert!(!is_depth_key("flow"));
        let r = Region::on_grid(1.0, 0, 0, 2, 1);
        let mut set = MaskSet::default();
        let f = |a, b| Field::from_vec(FieldKind::Mask, r, 1, &[a, b]).unwrap();
        merge_into(&mut set, "debris", f(0.2, 0.9)).unwrap();
        merge_into(&mut set, "debris", f(0.5, 0.1)).unwrap();
        merge_into(&mut set, "debris_depth", f(1.0, 2.0)).unwrap();
        merge_into(&mut set, "debris_depth", f(0.5, 0.25)).unwrap();
        assert_eq!(set.get("debris").unwrap().data(), &[0.5, 0.9]);
        assert_eq!(set.get("debris_depth").unwrap().data(), &[1.5, 2.25]);
        // another region is a contract error
        let g = Field::new(FieldKind::Mask, Region::on_grid(1.0, 1, 0, 2, 1));
        assert!(merge_into(&mut set, "debris", g).is_err());
        assert!(merge_into(&mut set, "Bad key", f(0.0, 0.0)).is_err());
    }

    #[test]
    fn merge_is_order_independent() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let a = Field::from_vec(FieldKind::Mask, r, 1, &[0.1, 0.7, 0.3]).unwrap();
        let b = Field::from_vec(FieldKind::Mask, r, 1, &[0.4, 0.2, 0.3]).unwrap();
        for key in ["snow", "snow_depth"] {
            let mut x = MaskSet::default();
            merge_into(&mut x, key, a.clone()).unwrap();
            merge_into(&mut x, key, b.clone()).unwrap();
            let mut y = MaskSet::default();
            merge_into(&mut y, key, b.clone()).unwrap();
            merge_into(&mut y, key, a.clone()).unwrap();
            assert!(x.get(key).unwrap().bits_eq(y.get(key).unwrap()), "{key}");
        }
    }

    #[test]
    fn bell_and_ramp() {
        assert_eq!(bell(3.0, 3.0, 2.0), 1.0);
        assert!((bell(5.0, 3.0, 2.0) - terrane_core::ops::fmath::exp(-1.0f32)).abs() < 1e-6);
        assert_eq!(bell(1.0, 3.0, 0.0), 0.0);
        assert_eq!(ramp(1.0, 2.0, 0.0), 0.0);
        assert_eq!(ramp(1.0, 2.0, 3.0), 1.0);
        assert_eq!(ramp(1.0, 1.0, 1.0), 1.0);
        assert_eq!(ramp(1.0, 1.0, 0.5), 0.0);
    }

    #[test]
    fn coarse_sampler() {
        let r = Region::on_grid(2.0, 0, 0, 8, 8);
        // z = 3 x (metres): gradient (3, 0), Laplacian 0
        let f = Field::from_fn(FieldKind::Height, r, |x, _, _| 3.0 * (x as f32 * 2.0 + 1.0));
        let c = Coarse::new(Some(&f), 0.0);
        let p = DVec2::new(8.0, 8.0);
        assert!((c.at(p) - 24.0).abs() < 1e-4);
        let g = c.gradient(p);
        assert!((g.x - 3.0).abs() < 1e-6 && g.y.abs() < 1e-9);
        assert!(c.laplacian(p).abs() < 1e-9);
        let k = Coarse::new(None, 0.5);
        assert_eq!(k.at(p), 0.5);
        assert_eq!(k.gradient(p), DVec2::ZERO);
        assert_eq!(k.px(), None);
    }

    #[test]
    fn colours() {
        let a = [0.1, 0.2, 0.3, 1.0];
        let m = mix_colour(a, [0.9, 0.8, 0.7, 1.0], 0.0);
        assert!((m[0] - 0.1).abs() < 1e-3 && (m[2] - 0.3).abs() < 1e-3);
        assert_eq!(srgb8([1.0, 1.0, 1.0, 1.0]), [255; 4]);
        assert_eq!(srgb8([0.0, 0.0, 0.0, 0.0]), [0; 4]);
    }

    #[test]
    fn merging_retagged_fields() {
        let r = Region::on_grid(1.0, 0, 0, 2, 1);
        let h = Field::from_vec(FieldKind::Height, r, 1, &[1.0, 2.0]).unwrap();
        let s = retag(&h, FieldKind::Scalar, Unit::Metres).unwrap();
        assert_eq!(s.kind, FieldKind::Scalar);
        assert_eq!(s.unit, Unit::Metres);
        assert_eq!(s.data(), h.data());
    }
}
