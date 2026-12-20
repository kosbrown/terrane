//! Speed figures of the compose nodes (plan 2.3 rule 11), for the docs page and the handoff
//! note. Ignored by default (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-compose --test speed -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{Node, plan_inputs};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params, Transform2D};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_compose::detail_transfer::DetailTransfer;
use terrane_pack_compose::layer_stack::{ITEM, LayerStack};
use terrane_pack_compose::placement::Placement;

const SIZE: u32 = 1024;

fn noise(r: Region, salt: u32) -> Field {
    let [ix, iy] = r.world_px();
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        500.0 * hash_unit(3, salt, ix + x as i64, iy + y as i64, 0)
    })
}

/// Best of 3 single-thread runs on 1024 x 1024 pixels of 16 m, in ns per pixel. Every input
/// slot gets a field on its declared region (variadic inputs: `slots` fields).
fn ns_per_px(node: &dyn Node, p: &Params, slots: usize) -> f64 {
    let w = WorldInfo::default();
    let out = Region::on_grid(16.0, 33, 21, SIZE, SIZE);
    let pool = EvalPool::new("speed", 1, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut b = MemBackend::new(node.spec(), out).with_params(p).unwrap();
        for (k, q) in plan_inputs(node, p, out, &w).iter().enumerate() {
            let spec = node.spec().input(q.input).unwrap();
            if spec.variadic {
                for s in 0..slots {
                    b = b.input(q.input, noise(q.region, (k * 8 + s) as u32));
                }
            } else {
                let f = noise(q.region, k as u32);
                b = b.input(q.input, f.clone()).fetch_source(q.input, f);
            }
        }
        b = b.declare_plan(node);
        let t = Instant::now();
        pool.install(|| b.run(node).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / out.pixel_count() as f64
}

fn t2(rotate_deg: f64, scale: f64) -> ParamValue {
    ParamValue::Transform2D(Transform2D {
        translate: [300.0, -200.0],
        rotate_deg,
        scale: [scale, scale],
    })
}

#[test]
#[ignore]
fn speed_table() {
    let spec = |n: &dyn Node| Params::defaults(n.spec().params);
    let e = |s: &str| ParamValue::Enum(s.into());
    let mut rows = Vec::new();
    for (what, filter, rot) in [
        ("Placement identity, bicubic", "bicubic", 0.0),
        ("Placement 45 degrees, bicubic", "bicubic", 45.0),
        ("Placement 45 degrees, bilinear", "bilinear", 45.0),
        ("Placement 45 degrees, nearest", "nearest", 45.0),
    ] {
        let p = spec(&Placement)
            .with("transform", t2(rot, 1.0))
            .with("filter", e(filter));
        rows.push((what.to_string(), ns_per_px(&Placement, &p, 0)));
    }
    for n in [1usize, 3, 8] {
        let items: Vec<Params> = (0..n)
            .map(|i| {
                Params::defaults(ITEM)
                    .with("transform", t2(15.0 * i as f64, 1.0))
                    .with("mode", e("smooth_max"))
            })
            .collect();
        let p = spec(&LayerStack).with("layers", ParamValue::List(items));
        rows.push((
            format!("Layer Stack, {n} turned layers with masks"),
            ns_per_px(&LayerStack, &p, n),
        ));
    }
    for (what, set) in [
        ("Detail Transfer defaults (scale 120 m = 7.5 px)", vec![]),
        (
            "Detail Transfer, match 1, slope adapt 1",
            vec![
                ("match_amplitude", ParamValue::Float(1.0)),
                ("slope_adapt", ParamValue::Float(1.0)),
            ],
        ),
        (
            "Detail Transfer, scale 480 m (30 px), match 1, slope adapt 1",
            vec![
                ("scale", ParamValue::Float(480.0)),
                ("match_amplitude", ParamValue::Float(1.0)),
                ("slope_adapt", ParamValue::Float(1.0)),
            ],
        ),
    ] {
        let mut p = spec(&DetailTransfer);
        for (k, v) in set {
            p.set(k, v);
        }
        rows.push((what.to_string(), ns_per_px(&DetailTransfer, &p, 0)));
    }
    println!("| Case (1 thread, 1024 x 1024 px of 16 m) | ns/px |");
    println!("|---|---|");
    for (w, v) in rows {
        println!("| {w} | {v:.0} |");
    }
}
