//! `datamaps.sun_shadow`: where the sun is hidden behind the terrain.
//!
//! The sun sweep of terrane-light (`sun_sweep::sun_shadow`, plan 2.6): a running maximum along
//! the sun's azimuth with two limb heights for soft edges. Output `mask` is the lit fraction
//! (1 full sun, 0 shadow); output `light` is the direct light `mask * max(0, n . s)` (`n` the
//! Horn surface normal, `s` the unit vector towards the sun), which also darkens slopes facing
//! away from the sun.
//!
//! **Far field.** The full-resolution sweep looks at most [`crate::common::shadow_halo_px`]
//! pixels up-sun (256 px, at most 8,192 m). Beyond that every sample starts from the coarse
//! sweep of the whole-world context field (`context_inputs = ["height"]`), computed in each
//! evaluation with `CoarseShadow::compute`. So a tile equals the direct result at the same
//! context resolution (rule 3b, bound 4/255; in practice bit-equal); the difference to a
//! full-resolution whole-image sweep is reported by the conformance harness.
//!
//! The sun comes from a direction (azimuth, elevation) or from latitude, day and solar time
//! (`sun_pos::sun_position`). The action "Use viewport sun" copies the viewport's sun into the
//! direction params.

use crate::common::{SUN_PARAMS, channel0, halo_m_of, input, shadow_halo_px, sun_of, unit01};
use crate::occlusion::FAR_FIELD_TEST_SIZE;
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ActionResult, ConformanceCfg, FAR_FIELD_TILE_TOL, Node, ParamEdit};
use terrane_core::ops::{gradient, par};
use terrane_core::params::{ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::{
    ActionNeeds, ActionSpec, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{CoarseShadow, SunShadowParams, sun_shadow};

static PARAMS: &[ParamSpec] = &SUN_PARAMS;

/// Id of the action "Use viewport sun".
pub const USE_VIEWPORT_SUN: &str = "use_viewport_sun";

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows where the terrain is in the shadow of other terrain. The Lit mask is 1 in full sun and 0 in shadow. Direct Light also darkens slopes that face away from the sun.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("mask", "Lit", PortKind::Mask),
        OutputSpec::new("light", "Direct Light", PortKind::Mask),
    ],
    actions: &[ActionSpec {
        id: USE_VIEWPORT_SUN,
        label: "Use viewport sun",
        help: "Copies the sun direction of the 3D view into this node.",
        needs: ActionNeeds {
            inputs_res: None,
            viewport: true,
            out_dir: false,
        },
    }],
    locality: Locality::Halo,
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 530.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 4,
    },
    ..NodeSpec::new("datamaps.sun_shadow", "Sun Shadow", "datamaps")
};

/// Lit fraction and direct light of `height` on `out` for the sun of `sp` (built with
/// [`shadow_params`]). `coarse` is the whole-world context field (or `None`: the sweep then sees
/// only the halo); `height` must cover `out` grown by the halo of `sp`.
pub fn shade(
    height: &Field,
    out: Region,
    coarse: Option<&Field>,
    sp: &SunShadowParams,
    want_light: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Field, Option<Field>), NodeError> {
    let height = channel0(height);
    sp.validate()?;
    let sun = sp.sun;
    let below = sun.elevation_deg + sp.disc_radius_deg <= 0.0;
    let cs = match coarse {
        Some(c) if !below => Some(CoarseShadow::compute(c, sun, sp.disc_radius_deg, cancel)?),
        _ => None,
    };
    let lit = sun_shadow(&height, out, cs.as_ref(), sp, cancel)?;
    let light = if want_light {
        let n = gradient::normals(&height, out)?;
        let s = sun.vector().map(|v| v as f32);
        let mut l = Field::new(FieldKind::Mask, out).with_unit(Unit::Ratio);
        let w = out.w as usize;
        let (nd, ld) = (n.data(), lit.data());
        par::for_rows_mut(&mut l, |rows, band| {
            let start = rows.start as usize * w;
            for (k, d) in band.iter_mut().enumerate() {
                let i = start + k;
                let c = nd[3 * i] * s[0] + nd[3 * i + 1] * s[1] + nd[3 * i + 2] * s[2];
                *d = unit01(ld[i] * c.max(0.0));
            }
        });
        Some(l)
    } else {
        None
    };
    Ok((lit, light))
}

/// The sweep settings of the node at pixel size `px`: the window fills [`shadow_halo_px`].
pub fn shadow_params(sun: SunDir, softness_deg: f64, px: f64) -> SunShadowParams {
    SunShadowParams {
        sun,
        disc_radius_deg: softness_deg,
        window_px: u32::MAX,
    }
    .with_halo(shadow_halo_px(px))
}

/// Rule 4 bound of Sun Shadow (RMS of the range, 128 against 256 box-filtered). Shadow edges
/// are hard, so a coarser grid moves them by up to a pixel (measured 7.0 % on the harness
/// terrain); the bound is 10 % (see the handoff note).
pub const SHADOW_COHERENCE_RMS: f32 = 0.10;

/// The Sun Shadow node.
pub struct SunShadow;

impl Node for SunShadow {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        halo_m_of(shadow_halo_px(px), px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let sun = sun_of(ctx.p())?;
        let softness = ctx.p().float("softness")?;
        let coarse = ctx.coarse("height");
        let cancel = ctx.cancel_handle();
        let (lit, light) = shade(
            input(ctx, "height")?,
            r,
            coarse,
            &shadow_params(sun, softness, r.px),
            ctx.wants("light"),
            cancel.as_deref(),
        )?;
        ctx.cancelled()?;
        ctx.set("mask", lit);
        if let Some(l) = light {
            ctx.set("light", l);
        }
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        if id != USE_VIEWPORT_SUN {
            return Err(NodeError::Contract(format!("unknown action `{id}`")));
        }
        let v = ctx.view;
        if !(v.sun_azimuth_deg.is_finite() && v.sun_elevation_deg.is_finite()) {
            return Err(NodeError::bad_param("sun", "the viewport sun is not set"));
        }
        let sun = SunDir::new(v.sun_azimuth_deg as f64, v.sun_elevation_deg as f64);
        Ok(ActionResult::ParamEdits(vec![
            ParamEdit {
                param: "sun_from".into(),
                value: ParamValue::Enum("direction".into()),
            },
            ParamEdit {
                param: "azimuth".into(),
                value: ParamValue::Angle(sun.azimuth_deg),
            },
            ParamEdit {
                param: "elevation".into(),
                value: ParamValue::Float(sun.elevation_deg.clamp(-10.0, 90.0)),
            },
        ]))
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: FAR_FIELD_TEST_SIZE,
            far_field: true,
            coherence_rms: Some(SHADOW_COHERENCE_RMS),
            tile_tol: FAR_FIELD_TILE_TOL,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::ops::fmath;

    fn run(p: &Params, h: Field, coarse: Option<Field>, r: Region) -> (Field, Field) {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        if let Some(c) = coarse {
            b = b.coarse_input("height", c);
        }
        b.run(&SunShadow).unwrap();
        (
            b.output_field("mask").unwrap().as_ref().clone(),
            b.output_field("light").unwrap().as_ref().clone(),
        )
    }

    fn dir(az: f64, el: f64, soft: f64) -> Params {
        Params::normalize(PARAMS, &Params::new())
            .unwrap()
            .with("azimuth", ParamValue::Angle(az))
            .with("elevation", ParamValue::Float(el))
            .with("softness", ParamValue::Float(soft))
    }

    #[test]
    fn flat_ground_is_lit() {
        let r = Region::on_grid(8.0, -5, 2, 20, 16);
        let halo = shadow_halo_px(8.0);
        let h = Field::filled(FieldKind::Height, r.expand_px(halo), 100.0);
        let (lit, light) = run(&dir(135.0, 30.0, 0.267), h, None, r);
        assert!(lit.data().iter().all(|v| *v == 1.0));
        let want = fmath::sin64(30f64.to_radians()) as f32;
        assert!(light.data().iter().all(|v| (v - want).abs() < 1e-5));
    }

    #[test]
    fn wall_shadow_has_the_analytic_length() {
        // A wall 40 m high running north-south at x = 0, sun in the west at 20 degrees: the
        // shadow reaches 40 / tan(20) = 109.9 m east of the wall (hard edges).
        let px = 2.0;
        let r = Region::on_grid(px, 0, -8, 100, 16);
        let halo = shadow_halo_px(px);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, _, _| {
            let wx = (x as f64 - halo as f64 + 0.5) * px;
            if (-4.0..0.0).contains(&wx) { 40.0 } else { 0.0 }
        });
        let (lit, _) = run(&dir(270.0, 20.0, 0.0), h, None, r);
        let len = 40.0 / fmath::tan64(20f64.to_radians());
        for x in 0..r.w {
            let wx = (x as f64 + 0.5) * px;
            let v = lit.get(x, 8, 0).unwrap();
            if wx < len - 1.5 * px {
                assert_eq!(v, 0.0, "x {wx}");
            } else if wx > len + 1.5 * px {
                assert_eq!(v, 1.0, "x {wx}");
            }
        }
    }

    #[test]
    fn coarse_sweep_casts_shadows_from_far_away() {
        // A 2 km high wall 6 km west of the region, far outside the halo: the coarse sweep
        // shadows the region at a 10 degree sun from the west.
        let px = 16.0;
        let r = Region::on_grid(px, 0, 0, 16, 16);
        let halo = shadow_halo_px(px);
        let wall = |wx: f64| {
            if (-6400.0..-6000.0).contains(&wx) {
                2000.0
            } else {
                0.0
            }
        };
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, _, _| {
            wall((x as f64 - halo as f64 + 0.5) * px) as f32
        });
        let cr = Region::on_grid(64.0, -200, -200, 400, 400);
        let coarse = Field::from_fn(FieldKind::Height, cr, |x, _, _| {
            wall((x as f64 - 200.0 + 0.5) * 64.0) as f32
        });
        let p = dir(270.0, 10.0, 0.267);
        let (near, _) = run(&p, h.clone(), None, r);
        let (far, _) = run(&p, h, Some(coarse), r);
        assert!(near.data().iter().all(|v| *v == 1.0));
        assert!(far.data().iter().all(|v| *v == 0.0));
    }

    #[test]
    fn sun_below_the_horizon_is_dark() {
        let r = Region::on_grid(8.0, 0, 0, 8, 8);
        let h = Field::filled(FieldKind::Height, r.expand_px(shadow_halo_px(8.0)), 0.0);
        let (lit, light) = run(&dir(90.0, -5.0, 0.267), h, None, r);
        assert!(lit.data().iter().all(|v| *v == 0.0));
        assert!(light.data().iter().all(|v| *v == 0.0));
    }

    #[test]
    fn use_viewport_sun_returns_param_edits() {
        let r = Region::on_grid(8.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, r);
        let view = ViewInfo {
            sun_azimuth_deg: -45.0,
            sun_elevation_deg: 33.0,
            ..ViewInfo::default()
        };
        let res = b
            .run_action(&SunShadow, USE_VIEWPORT_SUN, view, None)
            .unwrap();
        let ActionResult::ParamEdits(e) = res else {
            panic!("not param edits");
        };
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].value, ParamValue::Enum("direction".into()));
        assert_eq!(e[1].value, ParamValue::Angle(315.0));
        assert_eq!(e[2].value, ParamValue::Float(33.0));
        // The edits are valid params.
        let mut p = Params::normalize(PARAMS, &Params::new()).unwrap();
        for ed in e {
            p.set(ed.param, ed.value);
        }
        assert!(Params::normalize(PARAMS, &p).is_ok());
        assert!(b.run_action(&SunShadow, "nope", view, None).is_err());
    }
}
