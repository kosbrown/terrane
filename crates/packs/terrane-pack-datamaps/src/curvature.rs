//! `datamaps.curvature`: how the ground bends (hollows and crests).
//!
//! The height is smoothed by a Gaussian of `scale` metres (none at 0), then the
//! Zevenbergen-Thorne curvature (`ops::gradient::curvature`, 1/m, **positive where the ground is
//! concave**: valleys and hollows) of the chosen kind is taken. With `k = curvature * radius`
//! (`radius` = the bend radius in metres that gives a full mask):
//!
//! - Both: `mask = 0.5 + 0.5 * clamp(k, -1, 1)` (0 crests, 0.5 straight, 1 hollows);
//! - Convex: `mask = clamp(-k, 0, 1)` (crests and ridges);
//! - Concave: `mask = clamp(k, 0, 1)` (hollows and valleys).
//!
//! **Scales** (HR13): with `scales = n > 1` the curvature is measured at the `n` Gaussian scales
//! `scale * 2^i` (`i = 0..n`) and combined as the mean of the scale-normalised curvatures
//! `c_i * 2^i` (curvature times the scale over the first scale, so features of every size weigh
//! alike: the curvature of a feature falls as one over its size). This is the multi-scale view of
//! surface shape of Koenderink and van Doorn 1992 ("Surface shape and curvature scales", Image
//! and Vision Computing 10(8)). The value stays in 1/m at the first scale. With `n = 1` (the
//! default) the result is the one-scale curvature, bit for bit; with `scale = 0` there is only
//! one scale to measure, so `n` is ignored.
//!
//! **Stencil** (M2.5 terrain verification): the curvature samples the smoothed ground
//! [`stencil_px`] pixels apart, 1 up to a sigma of 16 pixels and `sigma / 8` above, so that the
//! f32 rounding of a wide blur does not turn into salt-and-pepper noise at fine pixels.
//!
//! Halo: the blur's halo of the largest scale plus its stencil spacing. Exact for quadratic surfaces (a
//! Gaussian adds only a constant to a quadratic, so the curvature does not change at any scale).

use crate::common::{
    channel0, input, map1, number, on_region, scale_param, smoothed_surface, surface_halo_px,
    unit01,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::gradient::{self, Curvature as Kind};
use terrane_core::ops::{blur, par};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Most scales of the `scales` parameter (and of Feature Select).
pub const MAX_SCALES: i64 = 4;

/// The `scales` spec: how many doubling Gaussian scales the curvature is averaged over.
pub const fn scales_param(default: i64) -> ParamSpec {
    ParamSpec::new(
        "scales",
        "Scales",
        ParamKind::Int {
            min: 1,
            max: MAX_SCALES,
            default,
        },
    )
}

const KINDS: &[(&str, &str)] = &[
    ("general", "General"),
    ("profile", "Profile"),
    ("plan", "Plan"),
];
const SELECT: &[(&str, &str)] = &[
    ("both", "Both"),
    ("convex", "Convex"),
    ("concave", "Concave"),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "kind",
        "Kind",
        ParamKind::Enum {
            options: KINDS,
            default: "general",
        },
    )
    .ui(UiHint::Segmented)
    .help("General measures the bend in every direction. Profile measures it down the slope (where water speeds up or slows down). Plan measures it across the slope (where water spreads or gathers)."),
    scale_param(50.0),
    ParamSpec::new(
        "select",
        "Show",
        ParamKind::Enum {
            options: SELECT,
            default: "both",
        },
    )
    .ui(UiHint::Segmented)
    .help("Both shows crests dark and hollows bright around a middle grey. Convex shows only crests and ridges. Concave shows only hollows and valleys."),
    number(
        "radius",
        "Bend Radius",
        (1.0, 1.0e6),
        (20.0, 2000.0),
        150.0,
        Unit::Metres,
    )
    .help("A bend this tight (radius in metres) gives a full mask. Larger values show gentler bends."),
    scales_param(1).help("Measures the bend at this many sizes (Scale, 2 x Scale, 4 x Scale, 8 x Scale) and averages them, each weighted by its size, so large and small features show together. 1 measures at the Scale only."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows how the ground bends. Hollows and valleys are concave, crests and ridges are convex. The Curvature output gives the value in 1/m, positive in hollows.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("curvature", "Curvature", PortKind::Scalar),
    ],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 25.0,
        mem_layers: 2,
    },
    impl_version: 2,
    ..NodeSpec::new("datamaps.curvature", "Curvature", "datamaps")
};

/// The curvature kind of a `kind` option id.
pub fn kind_of(id: &str) -> Result<Kind, NodeError> {
    match id {
        "general" => Ok(Kind::General),
        "profile" => Ok(Kind::Profile),
        "plan" => Ok(Kind::Plan),
        o => Err(NodeError::bad_param("kind", format!("unknown `{o}`"))),
    }
}

/// Which part of the curvature the mask shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    Both,
    Convex,
    Concave,
}

impl Select {
    pub fn of(id: &str) -> Result<Self, NodeError> {
        match id {
            "both" => Ok(Select::Both),
            "convex" => Ok(Select::Convex),
            "concave" => Ok(Select::Concave),
            o => Err(NodeError::bad_param("select", format!("unknown `{o}`"))),
        }
    }

    /// The mask of curvature `c` (1/m) with full-mask bend radius `radius` (m).
    #[inline]
    pub fn mask(self, c: f32, radius: f32) -> f32 {
        if c.is_nan() {
            return if self == Select::Both { 0.5 } else { 0.0 };
        }
        let k = c * radius;
        match self {
            Select::Both => 0.5 + 0.5 * k.clamp(-1.0, 1.0),
            Select::Convex => unit01(-k),
            Select::Concave => unit01(k),
        }
    }
}

/// The Curvature node.
pub struct Curvature;

impl Node for Curvature {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        match (p.float("scale"), p.int("scales")) {
            (Ok(s), Ok(n)) => curvature_halo_px(largest_scale(s, n), px) as f64 * px,
            _ => px,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let kind = kind_of(p.choice("kind")?)?;
        let select = Select::of(p.choice("select")?)?;
        let scale = p.float("scale")?;
        let scales = p.int("scales")?;
        let radius = p.float32("radius")?;
        let height = input(ctx, "height")?;
        let c = multi_scale_curvature(height, r, scale, scales, kind, &|| ctx.cancelled())?;
        if ctx.wants("mask") {
            let m = map1(FieldKind::Mask, Unit::None, &c, |v| select.mask(v, radius));
            ctx.set("mask", m);
        }
        ctx.set("curvature", c.with_unit(Unit::None));
        Ok(())
    }
}

/// The number of scales measured for `scale` and the `scales` parameter `n`: 1 when the scale
/// is 0 (every scale would be the unsmoothed ground), else `n` clamped to `1..=MAX_SCALES`.
pub fn effective_scales(scale_m: f64, n: i64) -> u32 {
    if scale_m > 0.0 {
        n.clamp(1, MAX_SCALES) as u32
    } else {
        1
    }
}

/// The largest Gaussian sigma in metres of `scale_m` with `n` scales: `scale_m * 2^(n - 1)`.
pub fn largest_scale(scale_m: f64, n: i64) -> f64 {
    scale_m * (1u32 << (effective_scales(scale_m, n) - 1)) as f64
}

/// Pixels per curvature stencil sample for ground smoothed by `sigma_m` at pixel size `px`:
/// 1 up to 16 pixels of sigma, then `floor(sigma / 8)`.
///
/// The second differences of a surface blurred by a wide Gaussian are tiny at one pixel
/// (they fall with the square of the pixel size) while the f32 rounding of the blur is not, so
/// at fine pixels the one-pixel 3 x 3 curvature turns into salt-and-pepper noise (at 3.5 m
/// pixels and a 150 m sigma the noise was as large as the signal). The blurred surface has no
/// detail below sigma, so samples `sigma / 8` apart lose nothing (the stencil error is below
/// 1 % of the signal) and cut the noise by the square of the spacing. Up to 16 pixels the
/// spacing is 1, which keeps the results of coarse pixels bit for bit.
pub fn stencil_px(sigma_m: f64, px: f64) -> u32 {
    let s = sigma_m / px;
    if !(s.is_finite() && s >= 16.0) {
        return 1;
    }
    ((s / 8.0).floor() as u32).clamp(1, MAX_STENCIL_PX)
}

/// Largest stencil spacing in pixels (a sigma of 8192 pixels, far beyond the halo cap).
pub const MAX_STENCIL_PX: u32 = 1024;

/// Halo in pixels of the curvature of ground smoothed by `sigma_m`: the blur's halo plus the
/// stencil spacing ([`stencil_px`]); the same as `surface_halo_px` up to 16 pixels of sigma.
pub fn curvature_halo_px(sigma_m: f64, px: f64) -> u32 {
    surface_halo_px(sigma_m, px) - gradient::HALO_PX + stencil_px(sigma_m, px)
}

/// The height smoothed by a Gaussian of `sigma_m` metres on `out` grown by `grow` pixels.
fn smoothed_grown(src: &Field, out: Region, sigma_m: f64, grow: u32) -> Result<Field, NodeError> {
    if grow == gradient::HALO_PX {
        return smoothed_surface(src, out, sigma_m);
    }
    let src = channel0(src);
    let grown = out.expand_px(grow);
    if sigma_m > 0.0 {
        blur::gaussian(&src, grown, sigma_m)
    } else {
        Ok(on_region(&src, &grown)?.into_owned())
    }
}

/// The Zevenbergen-Thorne curvature of `surf` on `out` with samples `step` pixels apart
/// (`ops::gradient::curvature` for `step` 1). `surf` must cover `out` grown by `step`.
pub fn curvature_with_step(
    surf: &Field,
    out: Region,
    kind: Kind,
    step: u32,
) -> Result<Field, NodeError> {
    if step <= 1 {
        return gradient::curvature(surf, out, kind);
    }
    let need = out.expand_px(step);
    if surf.channels != 1 || surf.region.px != out.px || !surf.region.contains_region(&need) {
        return Err(NodeError::Contract(format!(
            "curvature: the surface does not cover the output grown by {step} px"
        )));
    }
    let [sx, sy] = surf.region.world_px();
    let [nx, ny] = need.world_px();
    let (x0, y0) = ((nx - sx) as usize, (ny - sy) as usize);
    let st = step as usize;
    let w = out.w as usize;
    let h = out.px * step as f64;
    let mut dst = Field::new(FieldKind::Scalar, out);
    par::for_rows_mut(&mut dst, |rows, band| {
        for (k, y) in rows.enumerate() {
            // row y of `out` is row y + step of `need`
            let ry = y0 + y as usize + st;
            let r = [
                surf.row((ry - st) as u32),
                surf.row(ry as u32),
                surf.row((ry + st) as u32),
            ];
            let orow = &mut band[k * w..(k + 1) * w];
            for (x, o) in orow.iter_mut().enumerate() {
                let cx = x0 + x + st;
                let c = [cx - st, cx, cx + st];
                let win: gradient::Window = [
                    [r[0][c[0]], r[0][c[1]], r[0][c[2]]],
                    [r[1][c[0]], r[1][c[1]], r[1][c[2]]],
                    [r[2][c[0]], r[2][c[1]], r[2][c[2]]],
                ];
                *o = gradient::curvature_of(&gradient::zt_coeffs(&win, h), kind) as f32;
            }
        }
    });
    Ok(dst)
}

/// The curvature of `kind` (1/m, positive in hollows) on `out` from `height`, which must cover
/// `out` grown by `curvature_halo_px(largest_scale(scale_m, n))`: with one scale the curvature
/// of the ground smoothed by `scale_m`; with more, the mean over the scales `scale_m * 2^i` of
/// `curvature_i * 2^i` (see the module doc). Each scale samples its smoothed ground
/// [`stencil_px`] pixels apart. `cancelled` is asked between the scales.
pub fn multi_scale_curvature(
    height: &Field,
    out: Region,
    scale_m: f64,
    n: i64,
    kind: Kind,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let scales = effective_scales(scale_m, n);
    let curvature_at = |sigma_m: f64| -> Result<Field, NodeError> {
        let step = stencil_px(sigma_m, out.px);
        let surf = smoothed_grown(height, out, sigma_m, step)?;
        curvature_with_step(&surf, out, kind, step)
    };
    let first = curvature_at(scale_m)?;
    cancelled()?;
    if scales == 1 {
        return Ok(first);
    }
    let mut sum = first;
    for i in 1..scales {
        cancelled()?;
        let weight = (1u32 << i) as f32;
        let c = curvature_at(scale_m * weight as f64)?;
        for (s, v) in sum.data_mut().iter_mut().zip(c.data()) {
            *s += v * weight;
        }
    }
    let inv = 1.0 / scales as f32;
    for s in sum.data_mut() {
        *s *= inv;
    }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    /// Elliptic paraboloid `z = a dx^2 + b dy^2` around `c`.
    fn paraboloid(r: Region, a: f64, b: f64, c: [f64; 2]) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let (dx, dy) = (p.x - c[0], p.y - c[1]);
            (a * dx * dx + b * dy * dy) as f32
        })
    }

    fn run(p: &Params, h: Field, r: Region) -> (Field, Field) {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&Curvature).unwrap();
        (
            b.output_field("mask").unwrap().as_ref().clone(),
            b.output_field("curvature").unwrap().as_ref().clone(),
        )
    }

    fn params(kind: &str, scale: f64) -> Params {
        Params::new()
            .with("kind", ParamValue::Enum(kind.into()))
            .with("scale", ParamValue::Float(scale))
    }

    #[test]
    fn analytic_curvature_of_a_paraboloid() {
        // z = a r^2 (a bowl): general 4a, profile 2a, plan 2a everywhere (concave, positive).
        let a = 0.0004;
        let c = [37.0, 11.0];
        let r = Region::on_grid(5.0, -12, -9, 40, 30);
        for (kind, want) in [
            ("general", 4.0 * a),
            ("profile", 2.0 * a),
            ("plan", 2.0 * a),
        ] {
            for scale in [0.0, 15.0] {
                let halo = surface_halo_px(scale, 5.0);
                let h = paraboloid(r.expand_px(halo), a, a, c);
                let (_, cv) = run(&params(kind, scale), h, r);
                for (i, v) in cv.data().iter().enumerate() {
                    // Skip the pixel at the apex, where profile and plan are undefined (flat).
                    let (x, y) = (i as u32 % r.w, i as u32 / r.w);
                    let p = r.pixel_center(x as i64, y as i64);
                    if kind != "general" && (p.x - c[0]).abs() < 6.0 && (p.y - c[1]).abs() < 6.0 {
                        continue;
                    }
                    let rel = ((*v as f64) - want).abs() / want;
                    assert!(rel < 2e-3, "{kind} scale {scale}: {v} vs {want}");
                }
            }
        }
    }

    /// Fine pixels and a wide smoothing (found by the M2.5 terrain verifier: Feature Select
    /// Valley at 3.5 m pixels was salt-and-pepper noise): a bowl 1000 m up, 3.5 m
    /// pixels, a 150 m sigma (43 px). With samples one pixel apart the f32 rounding of the blur
    /// is about as large as the curvature; with [`stencil_px`] (5 px here) the curvature is
    /// within 2 % of the exact value. Up to 16 pixels of sigma the stencil is one pixel, so the
    /// coarse results keep their bits.
    #[test]
    fn wide_smoothing_at_fine_pixels_is_not_noise() {
        // curvature 4a = 2e-4 /m, as a valley that fills the Valley mask at a 150 m radius
        let (px, sigma, a) = (3.5, 150.0, 5.0e-5);
        assert_eq!(stencil_px(sigma, px), 5);
        assert_eq!(stencil_px(15.9 * px, px), 1);
        assert_eq!(stencil_px(0.0, px), 1);
        assert_eq!(
            curvature_halo_px(sigma, px),
            surface_halo_px(sigma, px) - 1 + 5
        );
        assert_eq!(curvature_halo_px(50.0, 4.0), surface_halo_px(50.0, 4.0));
        let r = Region::on_grid(px, 40, -30, 96, 96);
        let c = r.rect().center();
        let mut h = paraboloid(r.expand_px(curvature_halo_px(sigma, px)), a, a, [c.x, c.y]);
        for v in h.data_mut() {
            *v += 1000.0;
        }
        let want = 4.0 * a; // general curvature 2 (a + b)
        let rel_rms = |f: &Field| {
            let s: f64 = f
                .data()
                .iter()
                .map(|v| {
                    let e = (*v as f64 - want) / want;
                    e * e
                })
                .sum();
            (s / f.data().len() as f64).sqrt()
        };
        let ok = || Ok(());
        let new = multi_scale_curvature(&h, r, sigma, 1, Kind::General, &ok).unwrap();
        let old = gradient::curvature(&smoothed_surface(&h, r, sigma).unwrap(), r, Kind::General)
            .unwrap();
        let (e_new, e_old) = (rel_rms(&new), rel_rms(&old));
        println!("relative rms: stencil 1 {e_old:.4}, stencil 5 {e_new:.4}");
        assert!(e_new < 0.02, "stencil 5: relative rms {e_new}");
        assert!(
            e_old > 5.0 * e_new,
            "stencil 1: relative rms {e_old} vs {e_new}"
        );
        // a stencil of one pixel is ops::gradient::curvature, bit for bit
        let s1 = smoothed_surface(&h, r, sigma).unwrap();
        let one = curvature_with_step(&s1, r, Kind::Plan, 1).unwrap();
        assert!(one.bits_eq(&gradient::curvature(&s1, r, Kind::Plan).unwrap()));
        // a surface that does not cover the stencil is a contract error
        assert!(curvature_with_step(&s1, r, Kind::General, 5).is_err());
    }

    /// Why `impl_version` is 2 (the plan expected 1 for HR13; the M2.5 terrain verifier's
    /// stencil changed the results): the node's output above 16 px of sigma is not the
    /// one-pixel stencil any more, and below it is, bit for bit.
    #[test]
    fn impl_version_2_because_wide_scales_changed() {
        assert_eq!(SPEC.impl_version, 2);
        let a = 5.0e-5;
        for (px, sigma, changed) in [(3.5, 150.0, true), (4.0, 50.0, false)] {
            let r = Region::on_grid(px, 0, 0, 48, 48);
            let c = r.rect().center();
            let mut h = paraboloid(r.expand_px(curvature_halo_px(sigma, px)), a, a, [c.x, c.y]);
            for v in h.data_mut() {
                *v += 1000.0;
            }
            let (_, node) = run(&params("general", sigma), h.clone(), r);
            let s1 = smoothed_surface(&h, r, sigma).unwrap();
            let old = gradient::curvature(&s1, r, Kind::General).unwrap();
            assert_eq!(
                !node.bits_eq(&old),
                changed,
                "px {px}, sigma {sigma} m: changed must be {changed}"
            );
        }
    }

    #[test]
    fn saddle_profile_and_plan_differ() {
        // z = a x^2 - a y^2: general 0; along the x axis (gradient along x) profile 2a, plan -2a.
        let a = 0.001;
        let r = Region::on_grid(2.0, 10, -1, 8, 3);
        // Centred on y = 1 m, the centre of the middle row, so the gradient there is along x.
        let h = paraboloid(r.expand_px(1), a, -a, [0.0, 1.0]);
        let (_, g) = run(&params("general", 0.0), h.clone(), r);
        let (_, pr) = run(&params("profile", 0.0), h.clone(), r);
        let (_, pl) = run(&params("plan", 0.0), h, r);
        let y = 1;
        for x in 0..r.w {
            assert!(g.get(x, y, 0).unwrap().abs() < 1e-6);
            assert!((pr.get(x, y, 0).unwrap() as f64 - 2.0 * a).abs() < 1e-5);
            assert!((pl.get(x, y, 0).unwrap() as f64 + 2.0 * a).abs() < 1e-5);
        }
    }

    #[test]
    fn several_scales_average_the_normalised_curvature() {
        // A bowl has the curvature 4a at every scale: with n scales the mean of 4a * 2^i.
        let a = 0.0004;
        let r = Region::on_grid(5.0, -6, -6, 12, 12);
        for (n, factor) in [(1, 1.0), (2, 1.5), (3, 7.0 / 3.0), (4, 15.0 / 4.0)] {
            let p = params("general", 10.0).with("scales", ParamValue::Int(n));
            // the largest scale (80 m, 16 px at n = 4) samples 2 px apart: exact on a bowl
            let halo = curvature_halo_px(largest_scale(10.0, n), 5.0);
            assert_eq!(
                Curvature.halo_m(&Params::normalize(PARAMS, &p).unwrap(), 5.0, "height"),
                halo as f64 * 5.0
            );
            let h = paraboloid(r.expand_px(halo), a, a, [0.0, 0.0]);
            let (_, cv) = run(&p, h, r);
            let want = 4.0 * a * factor;
            for v in cv.data() {
                assert!(
                    ((*v as f64) - want).abs() / want < 2e-3,
                    "{n}: {v} vs {want}"
                );
            }
        }
    }

    #[test]
    fn one_scale_is_the_old_curvature_and_scale_zero_has_one_scale() {
        assert_eq!(effective_scales(0.0, 4), 1);
        assert_eq!(effective_scales(10.0, 9), 4);
        assert_eq!(largest_scale(10.0, 3), 40.0);
        assert_eq!(largest_scale(0.0, 3), 0.0);
        let r = Region::on_grid(4.0, 0, 0, 16, 16);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(40), |x, y, _| {
            ((x * 7 + y * 13) % 11) as f32
        });
        let ok = || Ok(());
        let old =
            gradient::curvature(&smoothed_surface(&h, r, 30.0).unwrap(), r, Kind::Plan).unwrap();
        let one = multi_scale_curvature(&h, r, 30.0, 1, Kind::Plan, &ok).unwrap();
        assert!(old.bits_eq(&one));
        let flat = multi_scale_curvature(&h, r, 0.0, 4, Kind::Plan, &ok).unwrap();
        let unsmoothed =
            gradient::curvature(&smoothed_surface(&h, r, 0.0).unwrap(), r, Kind::Plan).unwrap();
        assert!(flat.bits_eq(&unsmoothed));
        let stop = || Err(NodeError::Cancelled);
        assert!(multi_scale_curvature(&h, r, 30.0, 2, Kind::Plan, &stop).is_err());
    }

    #[test]
    fn masks_of_select() {
        assert_eq!(Select::Both.mask(0.0, 100.0), 0.5);
        assert_eq!(Select::Both.mask(0.02, 100.0), 1.0);
        assert_eq!(Select::Both.mask(-0.002, 100.0), 0.4);
        assert_eq!(Select::Convex.mask(-0.005, 100.0), 0.5);
        assert_eq!(Select::Convex.mask(0.005, 100.0), 0.0);
        assert_eq!(Select::Concave.mask(0.005, 100.0), 0.5);
        assert_eq!(Select::Concave.mask(f32::NAN, 1.0), 0.0);
        assert_eq!(Select::Both.mask(f32::NAN, 1.0), 0.5);
        assert!(Select::of("x").is_err());
        assert!(kind_of("x").is_err());
        // A bowl is concave: the default mask is above 0.5.
        let r = Region::on_grid(5.0, 0, 0, 6, 6);
        let h = paraboloid(
            r.expand_px(surface_halo_px(50.0, 5.0)),
            1e-4,
            1e-4,
            [0.0, 0.0],
        );
        let (m, _) = run(&Params::new(), h, r);
        // General curvature 4e-4 1/m times the default bend radius 150 m: 0.5 + 0.5 * 0.06.
        assert!(
            m.data().iter().all(|v| (v - 0.53).abs() < 1e-3),
            "{:?}",
            &m.data()[..3]
        );
    }
}
