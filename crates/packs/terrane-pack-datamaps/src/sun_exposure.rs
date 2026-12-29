//! `datamaps.sun_exposure`: how much direct sun each point gets over one day.
//!
//! The day is cut into `samples` equal steps; step `k` is centred on solar time
//! `t_k = (k + 0.5) * 24 / samples`. For every step with the sun above the horizon
//! (`sun_pos::sun_position`, elevation > 0) the direct light `lit * max(0, n . s)` is added (the
//! lit fraction from the same sweep as Sun Shadow when Shadows is on, else 1). The mask is the
//! sum divided by the number of daylight steps, so a surface that faces the sun all day and is
//! never shaded gets 1; output `hours` counts the hours of direct sun (`lit` where `n . s > 0`,
//! `24 / samples` hours per step). A day without sun gives 0.
//!
//! Far field and tiles: as Sun Shadow (same halo, one coarse sweep per daylight step).

use crate::common::{
    channel0, day_param, halo_m_of, input, latitude_param, shadow_halo_px, softness_param,
};
use crate::occlusion::FAR_FIELD_TEST_SIZE;
use crate::sun_shadow::{shade, shadow_params};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, FAR_FIELD_TILE_TOL, Node};
use terrane_core::ops::{gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_light::sun_pos::{SunDir, sun_position};

static PARAMS: &[ParamSpec] = &[
    latitude_param(),
    day_param(),
    ParamSpec::new(
        "samples",
        "Samples",
        ParamKind::Int {
            min: 4,
            max: 96,
            default: 12,
        },
    )
    .help("How many sun positions over the day are added up. More samples are smoother and slower. Very few samples give too much light."),
    ParamSpec::new("shadows", "Shadows", ParamKind::Bool { default: true })
        .help("Lets hills shade each other. Off counts only which way each slope faces, which is much faster."),
    softness_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows how much direct sun each place gets over one day, from the slope's direction and the shadows of other hills. The Hours output gives the hours of direct sun.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("mask", "Exposure", PortKind::Mask),
        OutputSpec::new("hours", "Hours", PortKind::Scalar),
    ],
    locality: Locality::Halo,
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 2700.0,
        mem_layers: 6,
    },
    ..NodeSpec::new("datamaps.sun_exposure", "Sun Exposure", "datamaps")
};

/// The sun positions of a day: `(solar hour, sun)` of every step with the sun above the horizon.
pub fn day_suns(latitude: f64, day: f64, samples: u32) -> Vec<(f64, SunDir)> {
    let n = samples.max(1);
    (0..n)
        .map(|k| (k as f64 + 0.5) * 24.0 / n as f64)
        .map(|t| (t, sun_position(latitude, day, t)))
        .filter(|(_, s)| s.elevation_deg > 0.0)
        .collect()
}

/// Rule 4 bound of Sun Exposure (RMS of the range, 128 against 256 box-filtered): the sum of
/// several shadow masks (measured 3.2 % on the harness terrain); the bound is 5 %.
pub const EXPOSURE_COHERENCE_RMS: f32 = 0.05;

/// The Sun Exposure node.
pub struct SunExposure;

impl Node for SunExposure {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        match p.bool("shadows") {
            Ok(false) => px,
            _ => halo_m_of(shadow_halo_px(px), px),
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let latitude = p.float("latitude")?;
        let day = p.int("day")? as f64;
        let samples = p.int("samples")?.clamp(1, 1024) as u32;
        let shadows = p.bool("shadows")?;
        let softness = p.float("softness")?;
        let suns = day_suns(latitude, day, samples);
        let step_h = 24.0 / samples as f32;
        let cancel = ctx.cancel_handle();
        let coarse = ctx.coarse("height");
        let height = channel0(input(ctx, "height")?);
        let mut acc = Field::new(FieldKind::Mask, r).with_unit(Unit::Ratio);
        let mut hours = Field::new(FieldKind::Scalar, r).with_unit(Unit::None);
        let normals = gradient::normals(&height, r)?;
        let w = r.w as usize;
        for (i, (_, sun)) in suns.iter().enumerate() {
            ctx.cancelled()?;
            ctx.progress(i as f32 / suns.len() as f32);
            let s = sun.vector().map(|v| v as f32);
            let lit = if shadows {
                let sp = shadow_params(*sun, softness, r.px);
                Some(shade(&height, r, coarse, &sp, false, cancel.as_deref())?.0)
            } else {
                None
            };
            let nd = normals.data();
            let ld = lit.as_ref().map(|l| l.data());
            par::for_rows_mut_n(&mut [&mut acc, &mut hours], |rows, bands| {
                let start = rows.start as usize * w;
                let [a, h] = bands else {
                    return;
                };
                for k in 0..a.len() {
                    let px = start + k;
                    let c = nd[3 * px] * s[0] + nd[3 * px + 1] * s[1] + nd[3 * px + 2] * s[2];
                    let l = ld.map_or(1.0, |d| d[px]);
                    if c > 0.0 {
                        a[k] += l * c;
                        h[k] += l * step_h;
                    }
                }
            });
        }
        ctx.cancelled()?;
        let n_day = suns.len().max(1) as f32;
        for v in acc.data_mut() {
            *v = (*v / n_day).clamp(0.0, 1.0);
        }
        ctx.set("mask", acc);
        ctx.set("hours", hours);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: FAR_FIELD_TEST_SIZE,
            far_field: true,
            coherence_rms: Some(EXPOSURE_COHERENCE_RMS),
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
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn run(p: &Params, h: Field, r: Region) -> (Field, Field) {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&SunExposure).unwrap();
        (
            b.output_field("mask").unwrap().as_ref().clone(),
            b.output_field("hours").unwrap().as_ref().clone(),
        )
    }

    fn params(lat: f64, day: i64, shadows: bool) -> Params {
        Params::normalize(PARAMS, &Params::new())
            .unwrap()
            .with("latitude", ParamValue::Float(lat))
            .with("day", ParamValue::Int(day))
            .with("shadows", ParamValue::Bool(shadows))
            .with("samples", ParamValue::Int(48))
    }

    #[test]
    fn day_length_on_flat_ground() {
        // Equinox at the equator: 12 hours of sun on flat ground.
        let r = Region::on_grid(10.0, 0, 0, 8, 8);
        let h = Field::filled(FieldKind::Height, r.expand_px(shadow_halo_px(10.0)), 0.0);
        let (m, hours) = run(&params(0.0, 80, true), h.clone(), r);
        let hv = hours.get(3, 3, 0).unwrap();
        assert!((hv - 12.0).abs() <= 0.5, "{hv}");
        // Mean of sin(elevation) over the daylight steps of the equinox: about 2/pi.
        let mv = m.get(3, 3, 0).unwrap();
        assert!((mv - 0.637).abs() < 0.03, "{mv}");
        // Polar night: nothing.
        let (m, hours) = run(&params(80.0, 355, true), h, r);
        assert!(m.data().iter().all(|v| *v == 0.0));
        assert!(hours.data().iter().all(|v| *v == 0.0));
    }

    #[test]
    fn south_slopes_get_more_sun_in_the_north() {
        let r = Region::on_grid(10.0, 0, 0, 8, 8);
        let halo = shadow_halo_px(10.0);
        // Ground rising to the north (faces south) and rising to the south (faces north).
        let south = Field::from_fn(FieldKind::Height, r.expand_px(halo), |_, y, _| {
            y as f32 * 6.0
        });
        let north = Field::from_fn(FieldKind::Height, r.expand_px(halo), |_, y, _| {
            -(y as f32) * 6.0
        });
        for shadows in [false, true] {
            // Winter: a low sun in the south.
            let p = params(50.0, 355, shadows);
            let (ms, _) = run(&p, south.clone(), r);
            let (mn, _) = run(&p, north.clone(), r);
            let (a, b) = (ms.get(4, 4, 0).unwrap(), mn.get(4, 4, 0).unwrap());
            assert!(a > b + 0.05, "shadows {shadows}: {a} vs {b}");
        }
    }

    #[test]
    fn day_suns_are_above_the_horizon() {
        let s = day_suns(45.0, 172.0, 24);
        assert!(s.len() > 12 && s.len() < 20);
        assert!(s.iter().all(|(_, d)| d.elevation_deg > 0.0));
        assert!(day_suns(-85.0, 172.0, 24).is_empty());
        assert_eq!(day_suns(0.0, 80.0, 0).len(), 1);
    }

    #[test]
    fn halo_without_shadows_is_one_pixel() {
        let p = params(0.0, 1, false);
        assert_eq!(SunExposure.halo_m(&p, 4.0, "height"), 4.0);
        let p = params(0.0, 1, true);
        assert_eq!(SunExposure.halo_m(&p, 4.0, "height"), 1024.0);
    }
}
