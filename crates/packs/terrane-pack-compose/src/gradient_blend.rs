//! `compose.gradient_blend` (Gradient Blend): merges two terrains so that the slopes run on
//! across the seam (plan 3.8, package HL21).
//!
//! # Method
//!
//! Poisson image editing (Perez, Gangnet and Blake 2003, "Poisson Image Editing", SIGGRAPH):
//! the result is the surface whose gradient is closest, in the least-squares sense, to a guidance
//! field, here the gradients of the two inputs taken by the mask,
//! `g = (1 - m) grad A + m grad B`. Where the mask is 0 the result is pinned to A (the
//! Dirichlet border of the paper: B is cloned into A; only areas at least three S cells wide
//! pin, see [`pinned_cells`]); elsewhere the heights are free.
//!
//! The plain composite `C = A + m D` (with `D = B - A`) has the gradient `g + D grad m`: the
//! term `D grad m` is the step at the seam. The node solves for the correction `delta` with
//! `laplace(delta) = div(-D grad m)` and `delta = 0` where the mask is 0, so that
//! `C + delta` has the guidance gradient. On the grid faces the guidance of the correction is
//! `-(m_j - m_i) (D_i + D_j) / 2` (the composite's face difference subtracted from the mixed
//! face differences of A and B). Without any pinned cell the problem is the pure Neumann one
//! and the correction has mean zero.
//!
//! # Locality and resolutions
//!
//! Global. `prepare` reads A, B and the mask at the simulation resolution S and solves for the
//! correction there (`ops::laplace::solve_poisson`, multigrid). It keeps two smooth fields:
//! `low = m D + delta` (the large-scale offset of the result from A) and `D` itself. The tile
//! phase works at full resolution:
//!
//! `out = A + m (D - D_s) + low_s`
//!
//! where `_s` is the bilinear interpolation of the S field at the pixel. The large scales come
//! from the solve; the detail finer than S is blended by the full-resolution mask (so a hard mask
//! leaves no S-sized step: the detail term `D - D_s` is small near the seam). Where the mask is
//! 0 far from the seam the result is A exactly.

use crate::common::Cancel;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::laplace::{self, LaplaceCfg};
use terrane_core::ops::par;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES};

/// A mask value at or below this counts as 0: such cells are pinned to A in the solve (an area
/// average of a hard mask leaves tiny values next to the seam that would otherwise free the
/// whole world); see [`pinned_cells`].
pub const MASK_PINNED_BELOW: f32 = 1e-3;

/// The error allowed in the correction, in metres (the multigrid stops at a quarter of it per
/// V-cycle, `ops::laplace`).
pub const SOLVE_TOLERANCE_M: f32 = 1e-3;

/// The error allowed in the correction as a share of the size of the heights it is computed
/// from: about 16 f32 roundings, below which the change of a cycle is rounding noise.
pub const SOLVE_RELATIVE_TOLERANCE: f32 = 2e-6;

/// Most V-cycles of a solve; a V-cycle shrinks the error by about 0.4 (HR10), so 100 cycles
/// carry any height range of the planet below the tolerance.
pub const SOLVE_MAX_CYCLES: u32 = 100;

/// Largest simulation resolution: the solve holds about ten S-sized f32 grids.
pub const MAX_SIM_RES: u32 = 4096;

/// Rule 4 bound (RMS of the half resolution against the full one, of the range): the default of
/// contract 5. Both resolutions read the same S solution.
const COHERENCE_RMS: f32 = 0.02;

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    SIM_RES,
    "Simulation resolution",
    ParamKind::Int {
        min: 0,
        max: MAX_SIM_RES as i64,
        default: 0,
    },
)
.help(
    "Grid size across the world on which the slopes are joined. 0 uses the project setting. \
     Finer detail is blended by the mask at full resolution.",
)];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Merges two terrains so that the slopes run on across the seam. Where the mask is 0 \
           you get A, where it is 1 the shape of B; instead of a step at the edge of the mask, \
           B is raised or lowered smoothly so that it meets A at the same height and slope. \
           Use it to set a mountain from one terrain into the valleys of another.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height),
        InputSpec::new("b", "B", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    primary: Some(("a", "height")),
    tags: &["combine"],
    // Three reads, two bilinear lookups and a mix per pixel; `prepare` is a multigrid solve at S.
    cost: NodeCost {
        ns_per_px: 15.0,
        mem_layers: 5,
    },
    ..NodeSpec::new("compose.gradient_blend", "Gradient Blend", "Compose")
};

// ---- shared with Cliff Boost -------------------------------------------------------------------

/// The settings of the multigrid solves of this module and of Cliff Boost, for values up to
/// `scale` metres in size.
pub fn solve_cfg(scale: f32) -> LaplaceCfg {
    LaplaceCfg {
        tolerance: SOLVE_TOLERANCE_M.max(SOLVE_RELATIVE_TOLERANCE * scale),
        max_cycles: SOLVE_MAX_CYCLES,
    }
}

/// The largest absolute value of `v` (0 for none).
pub fn largest_abs(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// Channel 0 of the `prepare` input `id` as a dense grid; values that are not finite count as 0.
pub fn sim_values(ctx: &PrepareCtx, id: &str) -> Result<(Region, Vec<f32>), NodeError> {
    let f = ctx
        .field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
    let c = f.channels.max(1) as usize;
    let v = f
        .data()
        .chunks_exact(c)
        .map(|px| if px[0].is_finite() { px[0] } else { 0.0 })
        .collect();
    Ok((f.region, v))
}

/// Channel 0 of the input `id` on exactly `r` (the input is declared on `r`), row-major.
pub fn input_on(ctx: &EvalCtx, id: &str, r: &Region) -> Result<Vec<f32>, NodeError> {
    let f = ctx
        .field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
    let f = if f.region == *r {
        f.clone()
    } else {
        f.crop(r)?
    };
    let c = f.channels.max(1) as usize;
    Ok(f.data().iter().step_by(c).copied().collect())
}

/// The S field `s` brought onto the request `r` by bilinear interpolation (pointwise on the
/// world lattice, so every tile gets the same bits).
pub fn smooth_onto(s: &Field, r: Region) -> Field {
    resample(s, r, Filter::Bilinear)
}

/// A height field on `r` from S values.
pub fn sim_field(r: Region, values: &[f32]) -> Result<Field, NodeError> {
    Ok(Field::from_vec(FieldKind::Height, r, 1, values)?.with_unit(Unit::Metres))
}

// ---- prepare: the solve at S -------------------------------------------------------------------

/// The `prepare` result: the large-scale offset of the result from A and the difference B - A,
/// both at S.
#[derive(Clone, Debug)]
pub struct BlendState {
    pub low: Arc<Field>,
    pub diff: Arc<Field>,
}

impl SimState for BlendState {
    fn bytes(&self) -> u64 {
        ((self.low.data().len() + self.diff.data().len()) * std::mem::size_of::<f32>()) as u64
    }
}

/// The mask value used by the node: clamped to 0..1, NaN counts as 0.
#[inline]
pub fn mask01(m: f32) -> f32 {
    if m.is_nan() { 0.0 } else { m.clamp(0.0, 1.0) }
}

/// The correction's guidance across the faces of a `w` x `h` grid, `(gx, gy)` for
/// `laplace::divergence`: `-(m_j - m_i) (D_i + D_j) / 2`.
pub fn correction_guidance(w: u32, h: u32, d: &[f32], m: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (wu, hu) = (w as usize, h as usize);
    let face = |i: usize, j: usize| -(m[j] - m[i]) * 0.5 * (d[i] + d[j]);
    let mut gx = vec![0.0f32; wu * hu];
    let mut gy = vec![0.0f32; wu * hu];
    for y in 0..hu {
        for x in 0..wu {
            let i = y * wu + x;
            if x + 1 < wu {
                gx[i] = face(i, i + 1);
            }
            if y + 1 < hu {
                gy[i] = face(i, i + wu);
            }
        }
    }
    (gx, gy)
}

/// The cells pinned to A: the mask is at most [`MASK_PINNED_BELOW`] on the cell and on its
/// eight neighbours. A hole in the mask narrower than three S cells pins nothing: a pinned
/// speck would pull the surface down to A in a funnel whose shape depends on S (a point
/// constraint of the Laplace equation has no continuous limit).
pub fn pinned_cells(w: u32, h: u32, m: &[f32]) -> Vec<bool> {
    let (wu, hu) = (w as usize, h as usize);
    let low = |x: usize, y: usize| m[y * wu + x] <= MASK_PINNED_BELOW;
    let mut out = vec![false; wu * hu];
    for y in 0..hu {
        for x in 0..wu {
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(hu - 1));
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(wu - 1));
            out[y * wu + x] = (y0..=y1).all(|yy| (x0..=x1).all(|xx| low(xx, yy)));
        }
    }
    out
}

/// Solves the blend on S grids of A, B and the mask (`w` x `h`): returns `low = m D + delta`
/// and `D`, and the solve report.
pub fn solve_blend(
    w: u32,
    h: u32,
    a: &[f32],
    b: &[f32],
    mask: &[f32],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Vec<f32>, Vec<f32>, laplace::LaplaceReport), NodeError> {
    let m: Vec<f32> = mask.iter().map(|v| mask01(*v)).collect();
    let d: Vec<f32> = b.iter().zip(a).map(|(b, a)| b - a).collect();
    let (gx, gy) = correction_guidance(w, h, &d, &m);
    let rhs = laplace::divergence(w, h, &gx, &gy)?;
    let fixed = pinned_cells(w, h, &m);
    let mut delta = vec![0.0f32; d.len()];
    let cfg = solve_cfg(largest_abs(&d));
    let report = laplace::solve_poisson(w, h, &mut delta, &fixed, &rhs, &cfg, cancel)?;
    let low = m
        .iter()
        .zip(&d)
        .zip(&delta)
        .zip(&fixed)
        .map(|(((m, d), e), pinned)| if *pinned { 0.0 } else { m * d + e })
        .collect();
    Ok((low, d, report))
}

// ---- eval: the full-resolution blend -----------------------------------------------------------

/// `A + m (D - D_s) + low_s` on one pixel (`m` already clamped). Exactly A where `m` and `low_s`
/// are 0.
#[inline]
pub fn blend_px(a: f32, b: f32, m: f32, diff_s: f32, low_s: f32) -> f32 {
    let detail = if m == 0.0 {
        0.0
    } else {
        m * ((b - a) - diff_s)
    };
    a + detail + low_s
}

/// The Gradient Blend node.
pub struct GradientBlend;

impl Node for GradientBlend {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            coherence_rms: Some(COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let (r, a) = sim_values(ctx, "a")?;
        let (rb, b) = sim_values(ctx, "b")?;
        let (rm, m) = sim_values(ctx, "mask")?;
        if rb != r || rm != r {
            return Err(NodeError::Contract(
                "compose.gradient_blend: the prepare inputs lie on different grids".into(),
            ));
        }
        ctx.cancelled()?;
        let cancel = ctx.cancel_handle();
        let (low, diff, report) = solve_blend(r.w, r.h, &a, &b, &m, cancel.as_deref())?;
        ctx.stat("gradient_blend_cycles", f64::from(report.cycles));
        if report.cycles >= SOLVE_MAX_CYCLES {
            ctx.warn(format!(
                "Gradient Blend: the solve did not settle within {} cycles (last change {:.3} m)",
                report.cycles, report.change
            ));
        }
        Ok(GlobalState::new(BlendState {
            low: Arc::new(sim_field(r, &low)?),
            diff: Arc::new(sim_field(r, &diff)?),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let st = ctx
            .global::<BlendState>()
            .ok_or_else(|| NodeError::Contract("compose.gradient_blend: no prepare state".into()))?
            .clone();
        let a = input_on(ctx, "a", &r)?;
        let b = input_on(ctx, "b", &r)?;
        let m = input_on(ctx, "mask", &r)?;
        let low = smooth_onto(&st.low, r);
        let diff = smooth_onto(&st.diff, r);
        ctx.cancelled()?;
        let cancel = Cancel::of(ctx);
        let mut out = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        let w = r.w as usize;
        let (low, diff) = (low.data(), diff.data());
        par::for_rows_mut(&mut out, |rows, band| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    band[k * w + x] = blend_px(a[i], b[i], mask01(m[i]), diff[i], low[i]);
                }
            }
        });
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::ops::fmath;
    use terrane_core::world::WorldInfo;

    /// World side in metres of the tests.
    const WORLD: f64 = 2048.0;

    fn world() -> WorldInfo {
        let mut w = WorldInfo::default();
        w.rect.max = glam::DVec2::splat(WORLD);
        w
    }

    /// A tilted plane with gentle waves (A).
    fn terrain_a(x: f64, y: f64) -> f32 {
        (0.05 * x + 20.0 * fmath::sin64(x * 0.004) * fmath::cos64(y * 0.003)) as f32
    }

    /// Another terrain, 300 m higher and steeper (B).
    fn terrain_b(x: f64, y: f64) -> f32 {
        (300.0 + 0.08 * x - 0.03 * y + 15.0 * fmath::sin64(y * 0.005)) as f32
    }

    /// A hard disc of radius 600 m in the middle of the world.
    fn disc(x: f64, y: f64) -> f32 {
        let (dx, dy) = (x - 1024.0, y - 1024.0);
        if dx * dx + dy * dy < 600.0 * 600.0 {
            1.0
        } else {
            0.0
        }
    }

    fn field_of(kind: FieldKind, r: Region, f: fn(f64, f64) -> f32) -> Field {
        Field::from_fn(kind, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            f(p.x, p.y)
        })
    }

    /// Runs prepare at S and eval on `out` (inputs computed analytically on both grids).
    fn run(s: u32, out: Region) -> Field {
        let w = world();
        let sim = w.grid_region(s);
        let mut pb = MemBackend::new(&SPEC, sim)
            .with_world(w.clone())
            .input("a", field_of(FieldKind::Height, sim, terrain_a))
            .input("b", field_of(FieldKind::Height, sim, terrain_b))
            .input("mask", field_of(FieldKind::Mask, sim, disc));
        let g = pb.run_prepare(&GradientBlend).unwrap();
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w)
            .global(g)
            .input("a", field_of(FieldKind::Height, out, terrain_a))
            .input("b", field_of(FieldKind::Height, out, terrain_b))
            .input("mask", field_of(FieldKind::Mask, out, disc));
        b.run(&GradientBlend).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    /// The worst slope change across the seam (along y, at every crossing of the disc edge), in
    /// excess of the change of the inputs' own slopes there, as rise over run; and the largest
    /// height step of the plain composite there.
    fn seam_excess(f: &Field, a: &Field, b: &Field) -> (f32, f32) {
        let r = f.region;
        let px = r.px as f32;
        let inside = |x: u32, y: u32| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            disc(p.x, p.y)
        };
        let at = |g: &Field, x: u32, y: u32| g.get(x, y, 0).unwrap();
        let (mut excess, mut plain) = (0.0f32, 0.0f32);
        for x in 0..r.w {
            for y in 2..r.h - 3 {
                let (m0, m1) = (inside(x, y), inside(x, y + 1));
                if m0 == m1 {
                    continue;
                }
                let (inner, outer) = if m0 > m1 { (b, a) } else { (a, b) };
                // Slopes before the seam, across it and after it.
                let s = |g: &Field, k: u32| (at(g, x, k + 1) - at(g, x, k)) / px;
                let change = (s(f, y) - s(f, y - 1))
                    .abs()
                    .max((s(f, y + 1) - s(f, y)).abs());
                let inputs = (s(inner, y - 1) - s(outer, y + 1)).abs()
                    + (s(inner, y) - s(inner, y - 1)).abs()
                    + (s(outer, y + 1) - s(outer, y)).abs();
                excess = excess.max(change - inputs);
                plain = plain.max((at(inner, x, y) - at(outer, x, y + 1)).abs());
            }
        }
        (excess, plain)
    }

    /// Definition of done: no step across the seam. The plain composite steps by about 300 m at
    /// the edge of the disc; the blend's slope changes across the seam by no more than the
    /// inputs' slopes differ there plus [`SEAM_SLOPE_BOUND`] (rise over run).
    #[test]
    fn no_step_across_the_seam() {
        const SEAM_SLOPE_BOUND: f32 = 0.02;
        let out = Region::on_grid(4.0, 0, 0, 512, 512);
        let f = run(256, out);
        let a = field_of(FieldKind::Height, out, terrain_a);
        let b = field_of(FieldKind::Height, out, terrain_b);
        let (excess, plain) = seam_excess(&f, &a, &b);
        println!("slope change in excess of the inputs: {excess}, plain step {plain} m");
        assert!(plain > 200.0, "plain composite step {plain}");
        assert!(excess <= SEAM_SLOPE_BOUND, "excess slope change {excess}");
        // Far outside the disc the result is A exactly.
        assert_eq!(f.get(5, 5, 0), a.get(5, 5, 0));
    }

    #[test]
    fn tiles_equal_the_whole() {
        let whole = Region::on_grid(4.0, 0, 0, 300, 280);
        let f = run(128, whole);
        let tile = Region::on_grid(4.0, 117, 53, 61, 90);
        let t = run(128, tile);
        assert!(f.crop(&tile).unwrap().bits_eq(&t));
    }

    #[test]
    fn mask_zero_everywhere_gives_a() {
        let (w, h) = (16u32, 12u32);
        let a: Vec<f32> = (0..w * h).map(|i| i as f32 * 0.5).collect();
        let b: Vec<f32> = a.iter().map(|v| v + 100.0).collect();
        let (low, _, rep) = solve_blend(w, h, &a, &b, &vec![0.0; a.len()], None).unwrap();
        assert_eq!(rep.cycles, 0);
        assert!(low.iter().all(|v| *v == 0.0));
        assert_eq!(blend_px(3.0, 9.0, 0.0, 6.0, 0.0), 3.0);
    }

    #[test]
    fn mask_one_everywhere_gives_b_up_to_a_constant() {
        // No pinned cell: the Neumann problem; B's shape with mean offset of the composite.
        let (w, h) = (20u32, 20u32);
        let a: Vec<f32> = (0..w * h).map(|i| (i % w) as f32).collect();
        let b: Vec<f32> = (0..w * h).map(|i| 50.0 + (i / w) as f32 * 2.0).collect();
        let (low, d, _) = solve_blend(w, h, &a, &b, &vec![1.0; a.len()], None).unwrap();
        for i in 0..a.len() {
            assert!((a[i] + low[i] - b[i]).abs() < 1e-3, "{i}");
            assert_eq!(d[i], b[i] - a[i]);
        }
    }

    #[test]
    fn guidance_cancels_the_mask_step() {
        // m steps 0 -> 1 between cells 1 and 2 with D = 10: the face guidance is -10.
        let d = [10.0f32; 4];
        let m = [0.0, 0.0, 1.0, 1.0];
        let (gx, _) = correction_guidance(4, 1, &d, &m);
        assert_eq!(gx, vec![0.0, -10.0, 0.0, 0.0]);
    }

    #[test]
    fn a_speck_of_zero_mask_pins_nothing() {
        let (w, h) = (6u32, 5u32);
        let mut m = vec![1.0f32; 30];
        m[2 * 6 + 2] = 0.0;
        assert!(!pinned_cells(w, h, &m).contains(&true));
        // A 3 x 3 hole pins its middle cell; the grid edge counts as part of the hole.
        for y in 1..4 {
            for x in 2..5 {
                m[y * 6 + x] = 0.0;
            }
        }
        let p = pinned_cells(w, h, &m);
        assert_eq!(p.iter().filter(|v| **v).count(), 1);
        assert!(p[2 * 6 + 3]);
        assert!(pinned_cells(w, h, &[0.0; 30]).iter().all(|v| *v));
    }

    #[test]
    fn mask_values_are_clamped() {
        assert_eq!(mask01(f32::NAN), 0.0);
        assert_eq!(mask01(-1.0), 0.0);
        assert_eq!(mask01(3.0), 1.0);
    }

    #[test]
    fn missing_state_is_an_error() {
        let r = Region::on_grid(4.0, 0, 0, 8, 8);
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(world())
            .input("a", Field::new(FieldKind::Height, r))
            .input("b", Field::new(FieldKind::Height, r))
            .input("mask", Field::new(FieldKind::Mask, r));
        assert!(b.run(&GradientBlend).is_err());
    }

    /// Speed of the solves at S (timings for the handoff note, not checks):
    /// `cargo test -p terrane-pack-compose --lib solve_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn solve_speed() {
        use crate::cliff_boost::{Settings, solve_boost};
        use std::time::Instant;
        for s in [1024u32, 2048] {
            let r = world().grid_region(s);
            let a = field_of(FieldKind::Height, r, terrain_a);
            let b = field_of(FieldKind::Height, r, terrain_b);
            let m = field_of(FieldKind::Mask, r, disc);
            let t = Instant::now();
            let (_, _, rep) = solve_blend(r.w, r.h, a.data(), b.data(), m.data(), None).unwrap();
            println!(
                "Gradient Blend at S = {s}: {:.0} ms, {} cycles, last change {} m",
                t.elapsed().as_secs_f64() * 1e3,
                rep.cycles,
                rep.change
            );
            let p = terrane_core::params::Params::defaults(crate::cliff_boost::SPEC.params);
            let settings = Settings::from_params(&p).unwrap();
            let t = Instant::now();
            // Steep: ten times terrain B (slopes up to about 45 degrees).
            let steep: Vec<f32> = b.data().iter().map(|v| 10.0 * v).collect();
            let (_, rep) = solve_boost(&settings, r.w, r.h, r.px, &steep, None).unwrap();
            println!(
                "Cliff Boost at S = {s}: {:.0} ms, {} cycles, last change {} m",
                t.elapsed().as_secs_f64() * 1e3,
                rep.cycles,
                rep.change
            );
        }
    }
}
