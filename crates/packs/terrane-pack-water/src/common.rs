//! Small helpers shared by the water nodes: parameter builders, input access, fields on a
//! region, mask sets and polyline tools.

use glam::DVec2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

/// A float spec in metres with a hard range and a soft (slider and random) range.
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

/// A plain float spec with a soft range.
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

/// The `sim_res` parameter of a Global node (0 = the build setting).
pub const fn sim_res_param() -> ParamSpec {
    int(SIM_RES, "Simulation resolution", 0, 8192, 0)
        .group("Simulation")
        .help("Pixels across the world for the large-scale solve. 0 uses the build setting.")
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

/// A one-channel field from values.
pub fn field_of(kind: FieldKind, r: Region, v: Vec<f32>) -> Result<Field, NodeError> {
    Field::from_vec(kind, r, 1, &v)
}

/// Channel 0 of `f` on `r`: an exact copy on the same grid (edge-clamped outside `f`), the
/// area average when `r` is coarser and bilinear when finer. A pure function of the world
/// position, so tiles agree.
pub fn on_region(f: &Field, r: Region, smooth_up: bool) -> Vec<f32> {
    if f.region == r && f.channels == 1 {
        return f.data().to_vec();
    }
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else if smooth_up {
        Filter::CatmullRom
    } else {
        Filter::Bilinear
    };
    let g = resample(f, r, filter);
    if g.channels == 1 {
        g.data().to_vec()
    } else {
        let c = g.channels as usize;
        g.data().iter().step_by(c).copied().collect()
    }
}

/// Finite copy of a height on `r`: NaN and infinities become 0.
pub fn height_on(f: &Field, r: Region) -> Vec<f32> {
    let mut v = on_region(f, r, true);
    for x in &mut v {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    v
}

/// A mask on `r` clamped to 0..1 (non-finite values give `default`), or `None` without input.
pub fn mask_on(f: Option<&Field>, r: Region, default: f32) -> Option<Vec<f32>> {
    f.map(|f| {
        on_region(f, r, false)
            .into_iter()
            .map(|v| {
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    default
                }
            })
            .collect()
    })
}

/// Crop `v` (one value per pixel of `from`) to `to`.
pub fn crop_vec<T: Copy>(v: &[T], from: Region, to: Region) -> Result<Vec<T>, NodeError> {
    let [ox, oy] = from
        .offset_of(&to)
        .ok_or_else(|| NodeError::Contract(format!("crop: {to:?} is not inside {from:?}")))?;
    let (fw, tw) = (from.w as usize, to.w as usize);
    let mut out = Vec::with_capacity(to.pixel_count() as usize);
    for y in 0..to.h as usize {
        let s = (y + oy as usize) * fw + ox as usize;
        out.extend_from_slice(&v[s..s + tw]);
    }
    Ok(out)
}

/// The input mask set brought onto `r`, plus `extra` maps (which replace maps of the same key).
pub fn mask_set(
    input: Option<&MaskSet>,
    r: Region,
    extra: Vec<(&'static str, Arc<Field>)>,
) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    if let Some(m) = input {
        for (k, f) in &m.maps {
            let c = if f.region == r {
                f.clone()
            } else if f.region.contains_region(&r) {
                Arc::new(f.crop(&r)?)
            } else {
                Arc::new(resample(f, r, Filter::Bilinear))
            };
            out.maps.insert(k.clone(), c);
        }
    }
    for (k, f) in extra {
        out.insert(k, f)?;
    }
    Ok(out)
}

/// Rows per parallel chunk of [`par_pixels`].
const PIXEL_CHUNK_ROWS: usize = 16;

/// `f(x, y)` for every pixel of region `r`, row by row, on parallel bands of
/// [`PIXEL_CHUNK_ROWS`] rows. Every band checks `cancel` before it starts.
///
/// # Errors
/// `NodeError::Cancelled` when a band saw `cancel` set; `NodeError::Failed` (naming the node
/// `label`) if the pixel count is wrong.
pub fn par_pixels<T: Send>(
    r: Region,
    cancel: Option<&AtomicBool>,
    label: &str,
    f: impl Fn(usize, usize) -> T + Sync,
) -> Result<Vec<T>, NodeError> {
    let stop = AtomicBool::new(false);
    let w = r.w as usize;
    let rows = par::map_chunks(r.h as usize, PIXEL_CHUNK_ROWS, |ys| {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            stop.store(true, Ordering::Relaxed);
            return Vec::new();
        }
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            for x in 0..w {
                out.push(f(x, y));
            }
        }
        out
    });
    if stop.load(Ordering::Relaxed) {
        return Err(NodeError::Cancelled);
    }
    let v: Vec<T> = rows.into_iter().flatten().collect();
    if v.len() != r.pixel_count() as usize {
        return Err(NodeError::Failed(format!("{label}: pixel count")));
    }
    Ok(v)
}

/// Cumulative arc length of a polyline (first value 0).
pub fn arc_lengths(p: &[DVec2]) -> Vec<f64> {
    let mut out = Vec::with_capacity(p.len());
    let mut s = 0.0;
    for (i, q) in p.iter().enumerate() {
        if i > 0 {
            s += q.distance(p[i - 1]);
        }
        out.push(s);
    }
    out
}

/// Total length of a polyline.
pub fn length(p: &[DVec2]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Chaikin corner cutting, `rounds` times; the end points stay. `vals` (one per point, may be
/// empty) are cut the same way.
pub fn chaikin(p: &[DVec2], vals: &[f32], rounds: u32) -> (Vec<DVec2>, Vec<f32>) {
    let mut pts = p.to_vec();
    let mut v = vals.to_vec();
    let with_vals = v.len() == pts.len();
    for _ in 0..rounds {
        if pts.len() < 3 {
            break;
        }
        let mut np = Vec::with_capacity(pts.len() * 2);
        let mut nv = Vec::with_capacity(pts.len() * 2);
        np.push(pts[0]);
        if with_vals {
            nv.push(v[0]);
        }
        for i in 0..pts.len() - 1 {
            let (a, b) = (pts[i], pts[i + 1]);
            np.push(a * 0.75 + b * 0.25);
            np.push(a * 0.25 + b * 0.75);
            if with_vals {
                nv.push(v[i] * 0.75 + v[i + 1] * 0.25);
                nv.push(v[i] * 0.25 + v[i + 1] * 0.75);
            }
        }
        np.push(pts[pts.len() - 1]);
        if with_vals {
            nv.push(v[v.len() - 1]);
        }
        pts = np;
        v = nv;
    }
    if !with_vals {
        v.clear();
    }
    (pts, v)
}

/// Linear interpolation of `vals` (one per vertex) between vertices `i` and `i + 1` at `t`.
#[inline]
pub fn lerp_at(vals: &[f32], i: usize, t: f64) -> f32 {
    let a = vals.get(i).copied().unwrap_or(0.0);
    let b = vals.get(i + 1).copied().unwrap_or(a);
    (a as f64 + (b as f64 - a as f64) * t) as f32
}

/// 1D coverage of a pixel of width `px` centred at distance `d` from the axis by a band of
/// half-width `half`: the share of the pixel inside the band (0..1).
#[inline]
pub fn band_cover(d: f64, half: f64, px: f64) -> f32 {
    let px = px.max(1e-9);
    let lo = (d - 0.5 * px).max(-half);
    let hi = (d + 0.5 * px).min(half);
    ((hi - lo) / px).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaikin_keeps_ends_and_values() {
        let p = vec![DVec2::ZERO, DVec2::new(10.0, 0.0), DVec2::new(10.0, 10.0)];
        let (q, v) = chaikin(&p, &[0.0, 1.0, 2.0], 2);
        assert_eq!(q[0], p[0]);
        assert_eq!(*q.last().unwrap(), p[2]);
        assert_eq!(q.len(), v.len());
        assert_eq!(v[0], 0.0);
        assert_eq!(*v.last().unwrap(), 2.0);
        assert!(length(&q) < length(&p));
    }

    #[test]
    fn band_cover_is_one_inside_and_zero_outside() {
        assert_eq!(band_cover(0.0, 5.0, 1.0), 1.0);
        assert_eq!(band_cover(10.0, 5.0, 1.0), 0.0);
        assert!((band_cover(5.0, 5.0, 1.0) - 0.5).abs() < 1e-6);
        // A band thinner than the pixel covers its share.
        assert!((band_cover(0.0, 1.0, 10.0) - 0.2).abs() < 1e-6);
    }

    #[test]
    fn arc_lengths_and_crop() {
        let p = vec![DVec2::ZERO, DVec2::new(3.0, 4.0), DVec2::new(3.0, 5.0)];
        assert_eq!(arc_lengths(&p), vec![0.0, 5.0, 6.0]);
        let r = Region::on_grid(1.0, 0, 0, 3, 3);
        let s = Region::on_grid(1.0, 1, 1, 2, 1);
        let v: Vec<u32> = (0..9).collect();
        assert_eq!(crop_vec(&v, r, s).unwrap(), vec![4, 5]);
        assert_eq!(lerp_at(&[0.0, 2.0], 0, 0.25), 0.5);
    }
}
