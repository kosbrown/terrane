//! N18 definition of done, checked on the nodes:
//!
//! - colour mass is conserved by the routing (kernel, random terrain, with and without the
//!   optional inputs), and moved colour shows downhill of its source only;
//! - stain streaks follow the flow on a tilted plane (along an axis and at 30°);
//! - salt rings in a synthetic basin (at S and at 4x above S);
//! - tiles equal the whole result and 1 and 4 threads give the same bits at 4x above S
//!   (through the engine);
//! - rule 4 (structural): trails and streaks keep their place between S = 256 and 512.
//!
//! The conformance rules 1-11 (rule 3b included) run in `src/lib.rs`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{GlobalState, Node, STREAM_OVERLAP_DILATE, STREAM_OVERLAP_MIN_COVER};
use terrane_core::ops::{fmath, hash};
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_pack_weather::common::tan_deg;
use terrane_pack_weather::pigment::{self, PigmentCfg, PigmentTransport, route_pigment};
use terrane_pack_weather::staining::{self, MineralStaining};
use terrane_testkit::metrics::{box_down, field_diff, stream_overlap};

fn never() -> Result<(), terrane_core::error::NodeError> {
    Ok(())
}

fn params(spec: &NodeSpec, set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(spec.params);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

/// `prepare` on `s`, then the tile phase on `r`.
fn run(
    node: &dyn Node,
    p: &Params,
    s: Region,
    r: Region,
    inputs: &dyn Fn(Region) -> Vec<(&'static str, Field)>,
) -> MemBackend {
    let spec = node.spec();
    let mut b = MemBackend::new(spec, s).with_params(p).unwrap();
    for (id, f) in inputs(s) {
        b = b.input(id, f);
    }
    let g: GlobalState = b.run_prepare(node).unwrap();
    let mut e = MemBackend::new(spec, r).with_params(p).unwrap().global(g);
    for (id, f) in inputs(r) {
        e = e.input(id, f);
    }
    e.run(node).unwrap();
    e
}

// ---- Pigment Transport ----

fn rough_terrain(w: u32, h: u32) -> Vec<f32> {
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            300.0 * fmath::sin(x * 0.07) * fmath::cos(y * 0.05)
                + 40.0 * hash::hash_unit(3, 1, x as i64, y as i64, 0)
                - 0.5 * x
        })
        .collect()
}

#[test]
fn colour_mass_is_conserved_by_routing() {
    let (w, h) = (96u32, 80u32);
    let n = (w * h) as usize;
    let z = rough_terrain(w, h);
    let col: Vec<[f32; 4]> = (0..n)
        .map(|i| {
            let u = |s: u32| hash::hash_unit(9, s, i as i64, 0, 0);
            [u(1), u(2), u(3), 1.0]
        })
        .collect();
    let wear: Vec<f32> = (0..n)
        .map(|i| hash::hash_unit(4, 7, i as i64, 1, 0))
        .collect();
    let dep: Vec<f32> = (0..n)
        .map(|i| hash::hash_unit(4, 8, i as i64, 1, 0))
        .collect();
    for (pickup, travel, focus) in [(0.35, 800.0, 1.1), (1.0, 50.0, 4.0), (0.1, 5000.0, 0.6)] {
        let cfg = PigmentCfg {
            pickup,
            travel_m: travel,
            settle_tan: tan_deg(8.0),
            focus,
        };
        for (wr, dp) in [(None, None), (Some(&wear[..]), Some(&dep[..]))] {
            let run = route_pigment(&z, &col, wr, dp, w, h, 20.0, &cfg, never).unwrap();
            for j in 0..4 {
                let after = run.total_kept[j] + run.lost[j];
                let rel = (after - run.total_in[j]).abs() / run.total_in[j];
                assert!(rel < 1e-12, "channel {j}: relative error {rel}");
            }
            assert!(run.lost[0] > 0.0 && run.lost[0] < run.total_in[0]);
        }
    }
}

/// A cone; a red band high on its flanks; grey elsewhere.
fn cone_inputs(r: Region) -> Vec<(&'static str, Field)> {
    let c = 64.0 * 8.0;
    let dist = |x: u32, y: u32| {
        let p = r.pixel_center(x as i64, y as i64);
        ((p.x - c) * (p.x - c) + (p.y - c) * (p.y - c)).sqrt()
    };
    let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        (600.0 - dist(x, y) * 1.2) as f32
    });
    let mut col = Field::with_channels(FieldKind::Color, r, 4);
    for y in 0..r.h {
        for x in 0..r.w {
            let d = dist(x, y);
            let rgb = if (80.0..140.0).contains(&d) {
                [0.6, 0.05, 0.03]
            } else {
                [0.2, 0.2, 0.2]
            };
            let o = ((y * r.w + x) * 4) as usize;
            col.data_mut()[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 1.0]);
        }
    }
    vec![("height", h), ("color", col)]
}

#[test]
fn moved_colour_shows_downhill_only() {
    let s = Region::on_grid(8.0, 0, 0, 128, 128);
    let p = params(
        &pigment::SPEC,
        &[
            ("pickup", ParamValue::Float(0.8)),
            ("travel", ParamValue::Float(400.0)),
        ],
    );
    let b = run(&PigmentTransport, &p, s, s, &cone_inputs);
    let out = b.output_field("color").unwrap();
    let inp = &cone_inputs(s)[1].1;
    let c = 64.0 * 8.0;
    let mut red_below = 0.0f32;
    for y in 0..128 {
        for x in 0..128 {
            let q = s.pixel_center(x, y);
            let d = ((q.x - c) * (q.x - c) + (q.y - c) * (q.y - c)).sqrt();
            let o = ((y * 128 + x) * 4) as usize;
            let red = out.data()[o] - out.data()[o + 1];
            if d < 70.0 {
                // uphill of the band: unchanged grey
                for j in 0..3 {
                    assert!(
                        (out.data()[o + j] - inp.data()[o + j]).abs() < 1e-3,
                        "uphill pixel {x},{y} changed"
                    );
                }
            } else if (160.0..400.0).contains(&d) {
                red_below = red_below.max(red);
            }
        }
    }
    assert!(red_below > 0.05, "no red below the band: {red_below}");
    let pig = b.output_field("pigment").unwrap();
    assert!(pig.data().iter().all(|v| (0.0..=1.0).contains(v)));
}

// ---- Mineral Staining: streaks ----

/// A plane rising towards the compass-free direction `(cos a, sin a)` (east = 0°) with slope
/// 0.4, and a disc of source of radius 4 cells at the centre of the S grid.
fn plane_inputs(a_deg: f64) -> impl Fn(Region) -> Vec<(&'static str, Field)> {
    let (sn, cs) = fmath::sin_cos64(fmath::to_radians64(a_deg));
    move |r: Region| {
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (0.4 * (p.x * cs + p.y * sn)) as f32 + 1000.0
        });
        let src = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let (dx, dy) = (p.x - 512.0, p.y - 512.0);
            let d = (dx * dx + dy * dy).sqrt();
            if d < 16.0 { 1.0 } else { 0.0 }
        });
        vec![("height", h), ("source", src)]
    }
}

#[test]
fn streaks_follow_flow_on_a_tilted_plane() {
    let s = Region::on_grid(4.0, 0, 0, 256, 256);
    let p = params(
        &staining::SPEC,
        &[
            ("coverage", ParamValue::Float(1.0)),
            ("source_slope", ParamValue::Angle(10.0)),
            ("streak_length", ParamValue::Float(300.0)),
            ("streak_spacing", ParamValue::Float(8.0)),
            ("salt", ParamValue::Float(0.0)),
        ],
    );
    for a in [0.0f64, 30.0, 135.0] {
        let b = run(&MineralStaining, &p, s, s, &plane_inputs(a));
        let st = b.output_field("stain").unwrap();
        let (sn, cs) = fmath::sin_cos64(fmath::to_radians64(a));
        // largest value at `t` metres along the uphill direction, within `n0..n1` metres across
        let at = |t: f64, n0: f64, n1: f64| {
            let mut m = 0.0f32;
            let mut n = n0;
            while n <= n1 {
                let x = 512.0 + t * cs - n * sn;
                let y = 512.0 + t * sn + n * cs;
                m = m.max(st.get((x / 4.0) as u32, (y / 4.0) as u32, 0).unwrap());
                n += 2.0;
            }
            m
        };
        assert!(
            at(0.0, -16.0, 16.0) > 0.5,
            "{a}°: source {}",
            at(0.0, -16.0, 16.0)
        );
        for t in [80.0, 160.0, 240.0] {
            let down = at(-t, -20.0, 20.0);
            assert!(down > 0.15, "{a}°: downhill {t} m: {down}");
            // nothing beside the streak, nothing uphill
            let side = at(-t, 40.0, 120.0).max(at(-t, -120.0, -40.0));
            assert!(side < 0.01, "{a}°: beside the streak {t} m: {side}");
            assert!(at(t, -20.0, 20.0) < 0.01, "{a}°: uphill {t} m");
        }
        // the streak fades with distance
        assert!(at(-80.0, -20.0, 20.0) > at(-240.0, -20.0, 20.0));
        assert!(
            b.output_field("salt")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 0.0)
        );
    }
}

// ---- Mineral Staining: salt rings ----

fn bowl_inputs(r: Region) -> Vec<(&'static str, Field)> {
    let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        let (dx, dy) = (p.x - 100.0, p.y - 100.0);
        (0.002 * (dx * dx + dy * dy)) as f32 + 50.0
    });
    vec![("height", h)]
}

/// Number of rings (runs above 0.5 separated by values below 0.2) on the row through the
/// centre, from the centre out to the rim.
fn rings_on_radius(salt: &Field, centre_x: u32, y: u32, rim: u32) -> usize {
    let mut count = 0;
    let mut high = false;
    for x in centre_x + 20..rim {
        let v = salt.get(x, y, 0).unwrap();
        if !high && v > 0.5 {
            high = true;
            count += 1;
        } else if high && v < 0.2 {
            high = false;
        }
    }
    count
}

#[test]
fn salt_rings_in_a_synthetic_basin() {
    let p = params(
        &staining::SPEC,
        &[
            ("ring_spacing", ParamValue::Float(2.0)),
            ("rings", ParamValue::Int(6)),
            ("coverage", ParamValue::Float(0.0)),
        ],
    );
    // at S (1 m pixels): the bowl spills at 70 m (edge centres), 20 m deep
    let s = Region::on_grid(1.0, 0, 0, 200, 200);
    let b = run(&MineralStaining, &p, s, s, &bowl_inputs);
    let salt = b.output_field("salt").unwrap();
    let n = rings_on_radius(salt, 100, 100, 200);
    assert!(n >= 4, "{n} rings at S");
    assert!(
        salt.get(100, 100, 0).unwrap() > 0.6,
        "no crust on the floor"
    );
    assert_eq!(salt.get(0, 0, 0).unwrap(), 0.0, "salt outside the basin");
    assert_eq!(salt.get(199, 199, 0).unwrap(), 0.0);
    // the tile phase at 4x above S keeps sharp rings (the depth uses the fine height)
    let s4 = Region::on_grid(4.0, 0, 0, 50, 50);
    let b4 = run(&MineralStaining, &p, s4, s, &bowl_inputs);
    let salt4 = b4.output_field("salt").unwrap();
    let n4 = rings_on_radius(salt4, 100, 100, 200);
    assert!(n4 >= 4, "{n4} rings at 4x");
    // salt whitens the colour
    let c = b.output_field("color").unwrap();
    let o = (100 * 200 + 100) * 4;
    assert!(c.data()[o] > 0.5);
}

// ---- tile phase through the engine ----

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_color::register(&mut r);
    terrane_pack_weather::register(&mut r);
    Arc::new(r)
}

fn graph(type_id: &str, set: &[(&str, ParamValue)]) -> (Project, NodeId) {
    let mut p = Project::new("N18 node checks");
    let g: &mut GraphDoc = &mut p.graph;
    let mut n = NodeDoc::new("basic.noise");
    for (k, v) in [
        ("seed", ParamValue::Seed(5)),
        ("period", ParamValue::Float(4000.0)),
        ("amplitude", ParamValue::Float(1500.0)),
        ("base", ParamValue::Float(900.0)),
    ] {
        n.params.set(k, v);
    }
    let src = g.add_node(n);
    let colors = g.add_node(NodeDoc::new("color.palette_map"));
    let mut e = NodeDoc::new(type_id);
    for (k, v) in set {
        e.params.set(*k, v.clone());
    }
    let node = g.add_node(e);
    for (from, out, to, inp) in [
        (src, "height", colors, "value"),
        (src, "height", node, "height"),
        (colors, "color", node, "color"),
    ] {
        g.connect(Edge {
            from: PortRef::new(from, out),
            to: PortRef::new(to, inp),
            slot: 0,
        })
        .unwrap();
    }
    (p, node)
}

fn eval_on(
    doc: &Project,
    id: NodeId,
    port: &str,
    region: Region,
    ctx: u32,
    threads: Option<u32>,
) -> Field {
    let engine = Engine::new(registry(), Budget::new(2 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        threads,
        bypass_cache: true,
        ..EvalOpts::build(ctx)
    };
    match engine
        .evaluate(
            &snap,
            &PortRef::new(id, port),
            region,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("`{port}`: {e:?}"))
    {
        Data::Field(f) => (*f).clone(),
        d => panic!("`{port}`: not a field: {d:?}"),
    }
}

/// Whole region against a 3 x 3 cut at odd offsets, for every output, with S = `ctx` and the
/// request `ratio` times finer; and 1 against 4 threads.
fn tiles_and_threads(
    type_id: &str,
    set: &[(&str, ParamValue)],
    outputs: &[&str],
    ctx: u32,
    ratio: u32,
) {
    let (doc, id) = graph(type_id, set);
    let res = ctx * ratio;
    let g = doc.world.grid_region(res);
    let [gx, gy] = g.world_px();
    let whole = Region::on_grid(g.px, gx + 301, gy + 177, 160, 128);
    for port in outputs {
        let a = eval_on(&doc, id, port, whole, ctx, Some(4));
        assert!(a.all_finite(), "{type_id} `{port}`: not finite");
        let b = eval_on(&doc, id, port, whole, ctx, Some(1));
        assert!(a.bits_eq(&b), "{type_id} `{port}`: 1 and 4 threads differ");
        let cuts_x = [0u32, 61, 107, 160];
        let cuts_y = [0u32, 47, 93, 128];
        for j in 0..3 {
            for i in 0..3 {
                let t = Region::on_grid(
                    g.px,
                    gx + 301 + cuts_x[i] as i64,
                    gy + 177 + cuts_y[j] as i64,
                    cuts_x[i + 1] - cuts_x[i],
                    cuts_y[j + 1] - cuts_y[j],
                );
                let tf = eval_on(&doc, id, port, t, ctx, Some(4));
                assert!(
                    a.crop(&t).unwrap().bits_eq(&tf),
                    "{type_id} `{port}`: tile {i},{j} differs"
                );
            }
        }
    }
}

#[test]
fn pigment_transport_tiles_equal_whole_at_4x() {
    tiles_and_threads(
        "weather.pigment_transport",
        &[("sim_res", ParamValue::Int(128))],
        &["color", "pigment"],
        128,
        4,
    );
}

#[test]
fn mineral_staining_tiles_equal_whole_at_4x() {
    tiles_and_threads(
        "weather.mineral_staining",
        &[
            ("sim_res", ParamValue::Int(128)),
            ("min_depth", ParamValue::Float(0.0)),
        ],
        &["color", "stain", "salt"],
        128,
        4,
    );
}

/// Rule 4 for simulations (structural) on the primary `color` output: the colour at
/// S = 512 lies inside the colour at S = 256 (dilated by 2 coarse cells) for at least
/// 80 % of its pixels, and the box-filtered fine colour stays close to the coarse one.
/// Returns (cover, relative RMS).
fn structural(type_id: &str, port: &str) -> (f64, f64) {
    let at = |res: u32| {
        let (doc, id) = graph(type_id, &[("sim_res", ParamValue::Int(res as i64))]);
        let r = doc.world.grid_region(res);
        eval_on(&doc, id, port, r, res, Some(4))
    };
    let coarse = at(256);
    let fine = at(512);
    let d = field_diff(&coarse, &box_down(&fine, 2).unwrap()).unwrap();
    let cover = stream_overlap(&coarse, &fine, 0.5, STREAM_OVERLAP_DILATE).unwrap();
    println!("{type_id} {port}: cover {cover:.4} rms {:.4}", d.rel_rms());
    (cover, d.rel_rms())
}

#[test]
fn trails_and_streaks_keep_their_place_between_resolutions() {
    let min = f64::from(STREAM_OVERLAP_MIN_COVER);
    let (c, rms) = structural("weather.pigment_transport", "color");
    assert!(
        c >= min && rms < 0.01,
        "pigment colour moved: cover {c}, rms {rms}"
    );
    let (c, rms) = structural("weather.mineral_staining", "color");
    assert!(
        c >= min && rms < 0.06,
        "stained colour moved: cover {c}, rms {rms}"
    );
}
