//! Small helpers shared by the ice nodes: parameter builders, input access, sampling of a
//! simulation state on the world lattice, masks and a banded parallel loop over `f64` rows.
//! (Packs do not share code; parts of this file follow the erosion pack's helpers.)

use std::ops::Range;
use std::sync::{Arc, Mutex};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::par;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;

/// Relative tolerance for "the same pixel size".
pub const PX_EPS: f64 = 1e-9;

/// A float spec with a unit, a hard range `min..max` and a soft (slider and random) range.
pub const fn float_unit(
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
    float_unit(id, label, range, soft, default, Unit::Metres)
}

/// A plain float spec.
pub const fn number(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    float_unit(id, label, range, soft, default, Unit::None)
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

/// A bool spec.
pub const fn flag(id: &'static str, label: &'static str, default: bool) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Bool { default })
}

/// The `sim_res` parameter of the ice simulations: 256 by default, at most 512 (plan 3.14:
/// the solver runs on a 256-512 grid). 0 uses the build setting (still at most 512).
pub const fn sim_res_param() -> ParamSpec {
    int(SIM_RES, "Simulation resolution", 0, 512, 256)
        .group("Simulation")
        .help("Pixels across the world for the ice solve, at most 512. 0 uses the build setting.")
}

/// The field of a required input, or `MissingInput`.
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// True when `a` and `b` are the same pixel size.
#[inline]
pub fn same_px(a: f64, b: f64) -> bool {
    (a - b).abs() <= PX_EPS * a.abs().max(b.abs())
}

/// A field on `r`: channel `c` of `f` brought onto `r` with `filter` when finer, an exact
/// copy on the same grid and an area average when coarser. World-anchored per pixel.
fn onto_with(f: &Field, r: Region, finer: Filter) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        finer
    };
    resample(f, r, filter)
}

/// Bilinear when finer (no overshoot: masks, directions, depths).
pub fn onto_linear(f: &Field, r: Region) -> Field {
    onto_with(f, r, Filter::Bilinear)
}

/// Cubic B-spline weights of the four taps around fraction `t`.
#[inline]
fn bspline(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let u = 1.0 - t;
    [
        u * u * u / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// Like [`onto_linear`] but a cubic B-spline when finer: smooth at a large refinement (no
/// facets, no overshoot around one-pixel features). World-anchored per pixel; edges extend
/// the source. All channels.
pub fn onto_smooth(f: &Field, r: Region) -> Field {
    if same_px(f.region.px, r.px) || r.px > f.region.px {
        return onto_linear(f, r);
    }
    let mut out = Field::with_channels(f.kind, r, f.channels);
    let (fo, ro) = (f.region.origin, r.origin);
    let s = r.px / f.region.px;
    let tap = |p: f64| {
        let i = p.floor();
        (i as i64, bspline(p - i))
    };
    let xs: Vec<(i64, [f64; 4])> = (0..r.w)
        .map(|x| tap((ro.x - fo.x) / f.region.px + (x as f64 + 0.5) * s - 0.5))
        .collect();
    let ch = f.channels as usize;
    let w = r.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            let (j0, wy) = tap((ro.y - fo.y) / f.region.px + (y as f64 + 0.5) * s - 0.5);
            for (x, (i0, wx)) in xs.iter().enumerate() {
                for c in 0..ch {
                    let mut v = 0.0f64;
                    for (b, wyb) in wy.iter().enumerate() {
                        for (a, wxa) in wx.iter().enumerate() {
                            let g =
                                f.get_clamped(i0 - 1 + a as i64, j0 - 1 + b as i64, c as u8) as f64;
                            v += wyb * wxa * g;
                        }
                    }
                    band[(k * w + x) * ch + c] = v as f32;
                }
            }
        }
    });
    out
}

/// Bilinear sample of channel `c` of `f` at the world point `(x, y)` (edge-clamped).
pub fn sample_at(f: &Field, x: f64, y: f64, c: u8) -> f32 {
    let r = f.region;
    let fx = (x - r.origin.x) / r.px - 0.5;
    let fy = (y - r.origin.y) / r.px - 0.5;
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (i, j) = (x0 as i64, y0 as i64);
    let g = |a: i64, b: i64| f.get_clamped(a, b, c) as f64;
    let top = g(i, j) * (1.0 - tx) + g(i + 1, j) * tx;
    let bot = g(i, j + 1) * (1.0 - tx) + g(i + 1, j + 1) * tx;
    (top * (1.0 - ty) + bot * ty) as f32
}

/// An optional mask input on `r` (0..1), or `default` everywhere when it is not connected.
pub fn mask_on(f: Option<&Field>, r: Region, default: f32) -> Vec<f32> {
    match f {
        Some(f) => onto_linear(f, r)
            .data()
            .iter()
            .step_by(f.channels.max(1) as usize)
            .map(|v| {
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect(),
        None => vec![default; r.pixel_count() as usize],
    }
}

/// Channel 0 of `f` with non-finite values replaced by 0.
pub fn finite_copy(f: &Field) -> Vec<f32> {
    f.data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { 0.0 })
        .collect()
}

/// A field of `kind` on `r` from values (one channel).
pub fn field_of(kind: FieldKind, r: Region, v: Vec<f32>) -> Result<Field, NodeError> {
    Field::from_vec(kind, r, 1, &v)
}

/// The pass-through masks of an optional `masks` input, brought onto `r`, plus `extra`.
pub fn mask_set(
    input: Option<&MaskSet>,
    r: Region,
    extra: Vec<(&'static str, Field)>,
) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    if let Some(m) = input {
        for (k, f) in &m.maps {
            let c = if f.region == r {
                f.clone()
            } else {
                Arc::new(onto_linear(f, r))
            };
            out.maps.insert(k.clone(), c);
        }
    }
    for (k, f) in extra {
        out.insert(k, Arc::new(f))?;
    }
    Ok(out)
}

/// Runs `f` once per band of [`par::BAND_ROWS`] rows of a row-major grid `dst` of width `w`,
/// with the band's rows and the band's values, and returns the results in band order (so a
/// fold over them gives the same bits for every thread count).
pub fn bands_mut<T: Send>(
    dst: &mut [f64],
    w: usize,
    f: impl Fn(Range<usize>, &mut [f64]) -> T + Sync,
) -> Vec<T> {
    if w == 0 || dst.is_empty() {
        return Vec::new();
    }
    let h = dst.len() / w;
    let rows = par::BAND_ROWS as usize;
    let chunks: Vec<Mutex<&mut [f64]>> = dst.chunks_mut(rows * w).map(Mutex::new).collect();
    par::map_chunks(chunks.len(), 1, |r| {
        let i = r.start;
        let mut g = chunks[i]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(i * rows..((i + 1) * rows).min(h), &mut g)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_builders() {
        assert!(matches!(
            metres("a", "A", (0.0, 10.0), (1.0, 5.0), 2.0).kind,
            ParamKind::Float {
                unit: Unit::Metres,
                ..
            }
        ));
        assert!(matches!(
            number("n", "N", (0.0, 1.0), (0.0, 1.0), 0.5).kind,
            ParamKind::Float { .. }
        ));
        assert!(matches!(int("i", "I", 0, 4, 1).kind, ParamKind::Int { .. }));
        assert!(matches!(
            flag("b", "B", true).kind,
            ParamKind::Bool { default: true }
        ));
        assert_eq!(sim_res_param().id, SIM_RES);
        assert!(same_px(2.0, 2.0) && !same_px(2.0, 2.001));
    }

    #[test]
    fn sampling_is_world_anchored() {
        let s = Region::on_grid(4.0, -3, 2, 20, 18);
        let f = Field::from_fn(FieldKind::Height, s, |x, y, _| (x * 3 + y) as f32);
        let a = Region::on_grid(1.0, -10, 9, 40, 30);
        let b = Region::on_grid(1.0, 0, 15, 12, 10);
        for g in [onto_linear, onto_smooth] {
            let fa = g(&f, a);
            let fb = g(&f, b);
            assert!(fa.crop(&b).unwrap().bits_eq(&fb));
        }
        // the B-spline reproduces a linear ramp inside the source
        let lin = Field::from_fn(FieldKind::Height, s, |x, _, _| x as f32);
        let up = onto_smooth(&lin, Region::on_grid(1.0, 0, 20, 16, 4));
        let p = up.region.pixel_center(5, 0);
        let want = (p.x - s.origin.x) / 4.0 - 0.5;
        assert!((up.get(5, 0, 0).unwrap() as f64 - want).abs() < 1e-4);
        // point samples: pixel centres give the pixel value
        let c = s.pixel_center(4, 5);
        assert_eq!(sample_at(&f, c.x, c.y, 0), (4 * 3 + 5) as f32);
        assert_eq!(mask_on(None, b, 0.5), vec![0.5; 120]);
        assert_eq!(
            finite_copy(&Field::filled(FieldKind::Height, b, f32::NAN)),
            vec![0.0; 120]
        );
    }

    #[test]
    fn bands_cover_every_row_in_order() {
        let (w, h) = (3usize, 70usize);
        let mut v = vec![0.0f64; w * h];
        let firsts = bands_mut(&mut v, w, |rows, band| {
            for (k, y) in rows.clone().enumerate() {
                for x in 0..w {
                    band[k * w + x] = (y * w + x) as f64;
                }
            }
            rows.start
        });
        assert_eq!(firsts, vec![0, 32, 64]);
        assert!(v.iter().enumerate().all(|(i, x)| *x == i as f64));
        assert!(bands_mut(&mut [], 3, |_, _| 0).is_empty());
    }

    #[test]
    fn mask_set_passes_through_and_adds() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut m = MaskSet::default();
        m.insert(
            "snow",
            Arc::new(Field::filled(FieldKind::Mask, r.expand_px(2), 1.0)),
        )
        .unwrap();
        let out = mask_set(Some(&m), r, vec![("ice", Field::new(FieldKind::Mask, r))]).unwrap();
        assert_eq!(out.get("snow").unwrap().region, r);
        assert!(out.get("ice").is_some());
        assert!(mask_set(None, r, vec![("bad key", Field::new(FieldKind::Mask, r))]).is_err());
    }
}
