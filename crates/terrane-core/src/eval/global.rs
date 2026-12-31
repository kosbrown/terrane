//! Global nodes: simulation resolution S, the `prepare` region and context inputs (plan 2.5).
//!
//! Owner: E1.
//!
//! - Build: `S = min(context_res, node max_res, node sim_res param)`.
//! - Preview: `S = min(S_build, preview_sim_res)`; the framework param [`PREVIEW_SIM_RES_PARAM`]
//!   of a node (0 = "Same as build") overrides the request's `EvalOpts::preview_sim_res`.
//! - `prepare` runs once at S on the world plus a 5 % margin ([`prepare_region`]). Its inputs are
//!   box-filtered from a 2x supersample when the request is finer than S ([`supersample`]),
//!   except with `NodeSpec::plain_prepare`: then they are read directly on the grid of S.
//! - Stable layout: a Global node never runs below S; requests at or below S share the one
//!   result at S (see `levels`).

use crate::eval::request::EvalOpts;
use crate::params::{ParamValue, Params};
use crate::region::{PX_RATIO_EPS, Region};
use crate::spec::{Locality, NodeSpec};
use crate::world::WorldInfo;

/// A Global node's own simulation resolution param (Int, pixels across the world; 0 = none).
pub const SIM_RES_PARAM: &str = "sim_res";
/// Framework param: preview cap on S (Int; 0 = "Same as build").
pub const PREVIEW_SIM_RES_PARAM: &str = "fx.preview_sim_res";
/// Margin of the `prepare` region as a fraction of S.
pub const MARGIN_FRACTION: f64 = 0.05;

fn int_param(p: &Params, id: &str) -> Option<i64> {
    match p.get(id) {
        Some(ParamValue::Int(v)) => Some(*v),
        Some(ParamValue::Float(v)) if v.is_finite() => Some(*v as i64),
        Some(ParamValue::Enum(s)) => s.parse().ok(),
        _ => None,
    }
}

/// S for a node: `None` for nodes that are not Global. `params` are the normalised params (for
/// `sim_res`), `raw` the document params (for the framework param).
pub fn sim_res(spec: &NodeSpec, params: &Params, raw: &Params, opts: &EvalOpts) -> Option<u32> {
    let Locality::Global { max_res, .. } = spec.locality else {
        return None;
    };
    let mut s = opts.context_res.max(1).min(max_res.max(1));
    if let Some(v) = int_param(params, SIM_RES_PARAM).filter(|v| *v > 0) {
        s = s.min(v.min(u32::MAX as i64) as u32);
    }
    if opts.is_preview() {
        let cap = match int_param(raw, PREVIEW_SIM_RES_PARAM) {
            Some(0) => None,
            Some(v) if v > 0 => Some(v.min(u32::MAX as i64) as u32),
            _ => opts.preview_sim_res,
        };
        if let Some(c) = cap {
            s = s.min(c.max(1));
        }
        // The grid of a very long world has as few pixels as the preview itself.
        s = opts.world.preview_res(s);
    }
    Some(s)
}

/// Resolution (pixels across the world width) of a region's grid.
pub fn res_of(world: &WorldInfo, r: &Region) -> f64 {
    world.rect.size().x / r.px
}

/// The `prepare` region: the world at `s` pixels across plus a 5 % margin on every side.
pub fn prepare_region(world: &WorldInfo, s: u32) -> Region {
    let m = (s as f64 * MARGIN_FRACTION).ceil() as u32;
    world.grid_region(s).expand_px(m)
}

/// True when a request on `req` is finer than S, so `prepare` inputs come from a 2x supersample.
pub fn supersample(world: &WorldInfo, s: u32, req: &Region) -> bool {
    req.px < world.px_for_res(s) * (1.0 - PX_RATIO_EPS)
}

/// Resolution of the coarse inputs (`ctx.coarse`) of a node that is not Global:
/// `min(context_res, request resolution)`, at least 1.
pub fn context_res(world: &WorldInfo, opts: &EvalOpts, req: &Region) -> u32 {
    let r = res_of(world, req).round().max(1.0);
    (opts.context_res.max(1) as f64).min(r) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Quality;

    static G: NodeSpec = NodeSpec {
        locality: Locality::Global {
            base_res: 512,
            default_res: 1024,
            max_res: 2048,
        },
        ..NodeSpec::new("t.g", "G", "t")
    };
    static P: NodeSpec = NodeSpec::new("t.p", "P", "t");

    #[test]
    fn s_build_and_preview() {
        let none = Params::new();
        let mut o = EvalOpts::build(4096);
        assert_eq!(sim_res(&P, &none, &none, &o), None);
        assert_eq!(sim_res(&G, &none, &none, &o), Some(2048));
        o.context_res = 1024;
        assert_eq!(sim_res(&G, &none, &none, &o), Some(1024));
        let p = Params::new().with(SIM_RES_PARAM, ParamValue::Int(256));
        assert_eq!(sim_res(&G, &p, &none, &o), Some(256));
        let p0 = Params::new().with(SIM_RES_PARAM, ParamValue::Int(0));
        assert_eq!(sim_res(&G, &p0, &none, &o), Some(1024));
        // preview
        let mut pv = EvalOpts {
            quality: Quality::Preview,
            context_res: 4096,
            preview_sim_res: Some(512),
            ..EvalOpts::default()
        };
        assert_eq!(sim_res(&G, &none, &none, &pv), Some(512));
        let same = Params::new().with(PREVIEW_SIM_RES_PARAM, ParamValue::Int(0));
        assert_eq!(sim_res(&G, &none, &same, &pv), Some(2048));
        let own = Params::new().with(PREVIEW_SIM_RES_PARAM, ParamValue::Enum("1024".into()));
        assert_eq!(sim_res(&G, &none, &own, &pv), Some(1024));
        pv.preview_sim_res = None;
        assert_eq!(sim_res(&G, &none, &none, &pv), Some(2048));
        let f = Params::new().with(SIM_RES_PARAM, ParamValue::Float(300.0));
        assert_eq!(sim_res(&G, &f, &none, &pv), Some(300));
    }

    #[test]
    fn only_a_preview_has_a_smaller_grid_on_a_very_long_world() {
        let none = Params::new();
        let world = |depth: f64| {
            let mut w = WorldInfo::default();
            w.rect.max = w.rect.min + glam::DVec2::new(1000.0, depth);
            w
        };
        // an image of 16 x 262,144 px
        let long = world(16_384_000.0);
        let preview = EvalOpts {
            world: long.clone(),
            ..EvalOpts::default()
        };
        let s = sim_res(&G, &none, &none, &preview).unwrap();
        assert!(long.grid_region(s).pixel_count() <= 4 * 1024 * 1024, "{s}");
        let own = Params::new().with(PREVIEW_SIM_RES_PARAM, ParamValue::Enum("2048".into()));
        let s = sim_res(&G, &none, &own, &preview).unwrap();
        assert!(long.grid_region(s).pixel_count() <= 4 * 2048 * 2048, "{s}");
        let build = EvalOpts {
            world: long,
            ..EvalOpts::build(4096)
        };
        assert_eq!(sim_res(&G, &none, &none, &build), Some(2048));
        let usual = EvalOpts {
            world: world(4000.0),
            ..EvalOpts::default()
        };
        assert_eq!(sim_res(&G, &none, &none, &usual), Some(1024));
    }

    #[test]
    fn regions() {
        let w = WorldInfo::default();
        let r = prepare_region(&w, 64);
        assert_eq!(r.px, 256.0);
        assert_eq!(r.world_px(), [-4, -4]);
        assert_eq!((r.w, r.h), (72, 72));
        assert!(supersample(&w, 64, &w.grid_region(128)));
        assert!(!supersample(&w, 64, &w.grid_region(64)));
        assert!(!supersample(&w, 64, &w.grid_region(32)));
        assert_eq!(res_of(&w, &w.grid_region(512)), 512.0);
        let o = EvalOpts::build(256);
        assert_eq!(context_res(&w, &o, &w.grid_region(1024)), 256);
        assert_eq!(context_res(&w, &o, &w.grid_region(128)), 128);
    }
}
