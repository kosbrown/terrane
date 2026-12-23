//! `datamaps.occlusion`: how much of the sky each point sees (ambient occlusion).
//!
//! The horizon scan of terrane-light (`horizon::horizon_scan`, plan 2.6) gives the sky
//! visibility `mean(cos^2 e)` over the horizon elevations `e` of many directions, up to `radius`
//! metres away; the mask is `visibility ^ contrast` (1 open ground, lower in valleys, pits and
//! at the foot of cliffs).
//!
//! **Far field.** The full-resolution march stays inside the node's halo: at most
//! [`terrane_light::horizon::BUILD_HALO_PX`] pixels, less when the radius is shorter (the halo is
//! derived from the radius in metres, so a coarser grid needs fewer pixels and the evaluator's
//! halo fallback can find a level that fits its cap). Farther steps read the coarse world field
//! (`context_inputs = ["height"]`, `ctx.coarse`) and its max pyramid. A tile therefore equals the
//! direct result at the same context resolution (rule 3b, bound 4/255; in practice bit-equal);
//! the difference to a full-resolution scan is reported by the conformance harness.
//!
//! Quality: Draft 8 directions at half resolution, Preview 16 at half resolution, Final 16 at full
//! resolution; "More Directions" doubles the near directions to 32 (`HorizonParams::high`).
//!
//! **Stable ids.** GP5 attaches a GPU kernel to this node by type id. The parameter ids
//! (`radius`, `more_directions`, `contrast`) and the output id (`mask`) stay as they are, and
//! `impl_version` is raised on any change of the result.

use crate::common::{channel0, coarse_on_lattice, halo_m_of, input, map1, number};
use terrane_core::ctx::{EvalCtx, Quality};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, FAR_FIELD_TILE_TOL, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_light::horizon::{BUILD_HALO_PX, CoarseHeights, HorizonParams, horizon_scan};

static PARAMS: &[ParamSpec] = &[
    number(
        "radius",
        "Radius",
        (10.0, 50_000.0),
        (200.0, 4000.0),
        1500.0,
        Unit::Metres,
    )
    .help("How far each point looks for hills that hide the sky, in metres. Larger values darken wide valleys too."),
    ParamSpec::new("more_directions", "More Directions", ParamKind::Bool { default: false })
        .help("Looks in 32 directions near each point instead of 16. Smoother result, slower."),
    number("contrast", "Contrast", (0.1, 8.0), (0.5, 3.0), 1.0, Unit::None)
        .help("Raises the result to this power. Above 1 darkens the occluded places more."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows how much of the sky each point sees. Open ground and peaks are bright, valleys, pits and the feet of cliffs are dark.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("mask", "Occlusion", PortKind::Mask)],
    locality: Locality::Halo,
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 11000.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 3,
    },
    ..NodeSpec::new("datamaps.occlusion", "Occlusion", "datamaps")
};

/// Conformance size of the far-field nodes (smaller than the Halo default: the scans are slow).
pub const FAR_FIELD_TEST_SIZE: u32 = 256;

/// Rule 4 bound of Occlusion (RMS of the range, 128 against 256 box-filtered). The plan's 2 %
/// is for procedural nodes; a horizon scan at 128 m pixels sees shallower valleys than at
/// 64 m (measured 3.8 % on the harness terrain), so the bound is 5 % (see the handoff note).
pub const OCCLUSION_COHERENCE_RMS: f32 = 0.05;

/// The settings of one Occlusion evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub radius_m: f64,
    pub more_directions: bool,
    pub contrast: f32,
}

impl Settings {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Settings {
            radius_m: p.float("radius")?,
            more_directions: p.bool("more_directions")?,
            contrast: p.float32("contrast")?,
        })
    }

    /// The node's halo in pixels at pixel size `px`: what a march to `radius` needs (with the
    /// half-resolution margin, the larger one), at most [`BUILD_HALO_PX`].
    pub fn halo_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite() && self.radius_m > 0.0) {
            return 0;
        }
        let mut hp = HorizonParams::for_quality(Quality::Draft, self.radius_m);
        hp.fine_radius_px = (self.radius_m / px).ceil().min(1.0e6) as u32;
        hp.halo_px().min(BUILD_HALO_PX)
    }

    /// The scan settings for a quality and a halo.
    pub fn horizon(&self, q: Quality, halo_px: u32) -> HorizonParams {
        let hp = HorizonParams::for_quality(q, self.radius_m);
        let hp = if self.more_directions { hp.high() } else { hp };
        hp.with_halo(halo_px)
    }
}

/// The Occlusion node.
pub struct Occlusion;

impl Node for Occlusion {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        Settings::read(p)
            .map(|s| halo_m_of(s.halo_px(px), px))
            .unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::read(ctx.p())?;
        let halo = s.halo_px(r.px);
        let hp = s.horizon(ctx.quality(), halo);
        // Beyond the full-resolution march the scan reads the coarse world field.
        let needs_far = (hp.fine_radius_px as f64) * r.px < s.radius_m;
        let coarse = match (needs_far, ctx.coarse("height")) {
            (true, Some(c)) => Some(CoarseHeights::new(coarse_on_lattice(c, r.px)?.as_ref())?),
            _ => None,
        };
        ctx.cancelled()?;
        let cancel = ctx.cancel_handle();
        let height = channel0(input(ctx, "height")?);
        let ao = horizon_scan(&height, r, coarse.as_ref(), &hp, cancel.as_deref())?.ao;
        ctx.cancelled()?;
        let out = if s.contrast == 1.0 {
            map1(FieldKind::Mask, Unit::None, &ao, crate::common::unit01)
        } else {
            let k = s.contrast;
            map1(FieldKind::Mask, Unit::None, &ao, |v| {
                fmath::powf(crate::common::unit01(v), k)
            })
        };
        ctx.set("mask", out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: FAR_FIELD_TEST_SIZE,
            far_field: true,
            coherence_rms: Some(OCCLUSION_COHERENCE_RMS),
            tile_tol: FAR_FIELD_TILE_TOL,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn run(p: &Params, h: Field, coarse: Option<Field>, r: Region, q: Quality) -> Field {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .with_quality(q)
            .input("height", h);
        if let Some(c) = coarse {
            b = b.coarse_input("height", c);
        }
        b.run(&Occlusion).unwrap();
        b.output_field("mask").unwrap().as_ref().clone()
    }

    fn defaults() -> Params {
        Params::normalize(PARAMS, &Params::new()).unwrap()
    }

    #[test]
    fn flat_ground_sees_the_whole_sky() {
        let r = Region::on_grid(10.0, 3, -7, 24, 20);
        let p = defaults().with("radius", ParamValue::Float(300.0));
        let halo = Settings::read(&p).unwrap().halo_px(10.0);
        let h = Field::filled(FieldKind::Height, r.expand_px(halo), 500.0);
        for q in [Quality::Draft, Quality::Preview, Quality::Final] {
            let m = run(&p, h.clone(), None, r, q);
            assert!(m.data().iter().all(|v| *v == 1.0), "{q:?}");
        }
    }

    #[test]
    fn a_v_valley_matches_the_analytic_visibility() {
        // A long V valley with walls at angle a: visibility at the floor is cos(a) (L1's test,
        // through the node).
        let px = 4.0;
        let r = Region::on_grid(px, -6, -6, 12, 12);
        let p = defaults()
            .with("radius", ParamValue::Float(800.0))
            .with("more_directions", ParamValue::Bool(true));
        let halo = Settings::read(&p).unwrap().halo_px(px);
        let a = 30.0f64.to_radians();
        let t = fmath::tan64(a);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, _, _| {
            let wx = (x as f64 - halo as f64 - 6.0 + 0.5) * px;
            (wx.abs() * t) as f32
        });
        let m = run(&p, h, None, r, Quality::Final);
        let want = fmath::cos64(a) as f32;
        let c = m.get(6, 6, 0).unwrap();
        assert!((c - want).abs() < 0.03, "{c} vs {want}");
    }

    #[test]
    fn coarse_field_reaches_beyond_the_halo() {
        // A tall wall 2 km to the east, far outside the 256 px halo at 4 m: only the coarse
        // field can see it.
        let px = 4.0;
        let r = Region::on_grid(px, 0, 0, 16, 16);
        let p = defaults().with("radius", ParamValue::Float(5000.0));
        let s = Settings::read(&p).unwrap();
        let halo = s.halo_px(px);
        assert_eq!(halo, BUILD_HALO_PX);
        let wall = |wx: f64| {
            if wx > 2000.0 && wx < 2400.0 {
                3000.0
            } else {
                0.0
            }
        };
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, _, _| {
            wall((x as f64 - halo as f64 + 0.5) * px) as f32
        });
        let cr = Region::on_grid(32.0, -200, -200, 400, 400);
        let coarse = Field::from_fn(FieldKind::Height, cr, |x, _, _| {
            wall((x as f64 - 200.0 + 0.5) * 32.0) as f32
        });
        let near = run(&p, h.clone(), None, r, Quality::Final);
        let far = run(&p, h, Some(coarse), r, Quality::Final);
        assert!(near.data().iter().all(|v| *v == 1.0));
        let v = far.get(8, 8, 0).unwrap();
        assert!(v < 0.97, "{v}");
    }

    #[test]
    fn contrast_and_halo() {
        let s = Settings {
            radius_m: 100.0,
            more_directions: false,
            contrast: 1.0,
        };
        // 25 px march + cell + 1 + 8 px margin.
        assert!(s.halo_px(4.0) > 25 && s.halo_px(4.0) < 64);
        assert_eq!(s.halo_px(0.0), 0);
        let big = Settings {
            radius_m: 50_000.0,
            ..s
        };
        assert_eq!(big.halo_px(1.0), BUILD_HALO_PX);
        // On a coarse grid the halo shrinks below the conformance cap of 32 px.
        assert!(big.halo_px(4096.0) <= 32);
        let hp = s.horizon(Quality::Final, s.halo_px(4.0));
        assert!(hp.halo_px() <= s.halo_px(4.0));
        assert_eq!(hp.near_dirs, 16);
        let hp = Settings {
            more_directions: true,
            ..s
        }
        .horizon(Quality::Draft, 40);
        assert_eq!(hp.near_dirs, 32);
        // Contrast darkens occluded places.
        let px = 4.0;
        let r = Region::on_grid(px, 0, 0, 8, 8);
        let p = defaults().with("radius", ParamValue::Float(100.0));
        let halo = Settings::read(&p).unwrap().halo_px(px);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, y, _| {
            let dx = x as f32 - (halo + 4) as f32;
            let dy = y as f32 - (halo + 4) as f32;
            (dx * dx + dy * dy).sqrt() * 2.0
        });
        let m1 = run(&p, h.clone(), None, r, Quality::Final);
        let m2 = run(
            &p.with("contrast", ParamValue::Float(2.0)),
            h,
            None,
            r,
            Quality::Final,
        );
        let (a, b) = (m1.get(4, 4, 0).unwrap(), m2.get(4, 4, 0).unwrap());
        assert!(a < 1.0 && (b - a * a).abs() < 1e-5, "{a} {b}");
    }
}
