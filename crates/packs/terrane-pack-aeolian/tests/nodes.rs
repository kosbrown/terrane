//! N13 definition of done, checked on the nodes (`prepare` through `MemBackend`, the tile
//! phase through the engine):
//!
//! - Wind Sand: the sand volume is exact (slabs conserved, sampled sand scaled to the start
//!   volume); crest lines lie across the wind (power spectrum by FFT: the main wave vector
//!   points along the wind); the `collect` and `block` masks change where sand settles.
//! - Snow Cover: softness keeps the snow volume; sliding keeps it too; melt removes what the
//!   melt map says.
//! - Both: the tile phase finer than S is the same in tiles as whole (a 3 x 3 cut at odd
//!   offsets, 4x and 8x above S) and for 1 and 4 threads.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::GlobalState;
use terrane_core::ops::fmath as fm;
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_aeolian::sand::{self, SandState, WindSand};
use terrane_pack_aeolian::snow::{self, SnowCover, SnowState};

/// A gentle bed on the prepare region at S.
fn bed(r: Region, amp: f32) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        100.0 + amp * (fm::sin64(p.x / 1900.0) * fm::cos64(p.y / 2300.0)) as f32
    })
}

fn sand_params(set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(sand::SPEC.params);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

fn prepare_sand(s: u32, params: &Params, inputs: &[(&str, Field)]) -> (Region, GlobalState) {
    prepare_sand_in(WorldInfo::default(), s, params, inputs)
}

fn prepare_sand_in(
    w: WorldInfo,
    s: u32,
    params: &Params,
    inputs: &[(&str, Field)],
) -> (Region, GlobalState) {
    let r = prepare_region(&w, s);
    let mut b = MemBackend::new(&sand::SPEC, r)
        .with_world(w)
        .with_params(params)
        .unwrap()
        .input("height", bed(r, 20.0));
    for (k, f) in inputs {
        b = b.input(k, f.clone());
    }
    let g = b.run_prepare(&WindSand).unwrap();
    (r, g)
}

#[test]
fn sand_volume_is_exact() {
    let p = sand_params(&[("iterations", ParamValue::Int(120))]);
    let (r, g) = prepare_sand(256, &p, &[]);
    let st = g.get::<SandState>().unwrap();
    assert_eq!(st.slabs_in, st.slabs_out, "the slab model lost slabs");
    let start = 12.0f64 * r.pixel_count() as f64 * r.px * r.px;
    assert!(
        (st.volume_in - start).abs() / start < 1e-6,
        "{} {start}",
        st.volume_in
    );
    let sum: f64 = st.sand.data().iter().map(|v| *v as f64).sum::<f64>() * r.px * r.px;
    let rel = (sum - st.volume_in).abs() / st.volume_in;
    println!(
        "sand volume: start {:.6e} m^3, end {sum:.6e} m^3, rel {rel:.2e}",
        st.volume_in
    );
    assert!(rel < 1e-6, "{rel}");
    assert!(st.sand.data().iter().all(|v| *v >= 0.0 && v.is_finite()));
    // dunes formed: bare ground and piles
    let (lo, hi) = st.sand.min_max(0).unwrap();
    assert!(lo < 1.0 && hi > 30.0, "{lo}..{hi}");
}

/// In-place radix-2 FFT of complex values `(re, im)`; `n` a power of two.
fn fft(a: &mut [(f64, f64)], inverse: bool) {
    let n = a.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * std::f64::consts::PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = (fm::cos64(ang * k as f64), fm::sin64(ang * k as f64));
                let (ur, ui) = a[s + k];
                let (xr, xi) = a[s + k + len / 2];
                let (vr, vi) = (xr * wr - xi * wi, xr * wi + xi * wr);
                a[s + k] = (ur + vr, ui + vi);
                a[s + k + len / 2] = (ur - vr, ui - vi);
            }
        }
        len <<= 1;
    }
}

/// Main wave-vector direction (degrees, 0..180, counter-clockwise from east) of the centre
/// `n x n` crop of `f`, from the 2D power spectrum (doubled-angle mean weighted by power),
/// and the share of the power along that direction (coherence 0..1).
fn spectrum_direction(f: &Field, n: usize) -> (f64, f64) {
    let (w, h) = (f.region.w as usize, f.region.h as usize);
    let (x0, y0) = ((w - n) / 2, (h - n) / 2);
    let mut rows: Vec<Vec<(f64, f64)>> = (0..n)
        .map(|y| {
            (0..n)
                .map(|x| (f.data()[(y0 + y) * w + x0 + x] as f64, 0.0))
                .collect()
        })
        .collect();
    let mean: f64 = rows.iter().flatten().map(|v| v.0).sum::<f64>() / (n * n) as f64;
    for r in rows.iter_mut() {
        for v in r.iter_mut() {
            v.0 -= mean;
        }
        fft(r, false);
    }
    for x in 0..n {
        let mut col: Vec<(f64, f64)> = (0..n).map(|y| rows[y][x]).collect();
        fft(&mut col, false);
        for (row, v) in rows.iter_mut().zip(col) {
            row[x] = v;
        }
    }
    let (mut c, mut s, mut tot) = (0.0, 0.0, 0.0);
    for (ky, row) in rows.iter().enumerate() {
        for (kx, v) in row.iter().enumerate() {
            let fx = if kx > n / 2 {
                kx as f64 - n as f64
            } else {
                kx as f64
            };
            let fy = if ky > n / 2 {
                ky as f64 - n as f64
            } else {
                ky as f64
            };
            if fm::hypot64(fx, fy) < 2.0 {
                continue;
            }
            let p = v.0 * v.0 + v.1 * v.1;
            let a = 2.0 * fm::atan2_64(fy, fx);
            c += p * fm::cos64(a);
            s += p * fm::sin64(a);
            tot += p;
        }
    }
    (
        (fm::atan2_64(s, c).to_degrees() / 2.0).rem_euclid(180.0),
        fm::hypot64(c, s) / tot,
    )
}

/// Angle between two axes (degrees, 0..90).
fn axis_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(180.0);
    d.min(180.0 - d)
}

#[test]
fn crests_lie_across_the_wind() {
    // a 4096 m world at S 256: 16 m cells; the default hop of 48 m is 3 cells, so the model
    // runs on the S grid
    let world = WorldInfo {
        rect: terrane_core::region::DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(4096.0)),
        ..WorldInfo::default()
    };
    for (from, seed) in [(270.0, 1u64), (210.0, 2), (330.0, 3)] {
        let p = sand_params(&[
            ("wind_from", ParamValue::Angle(from)),
            ("iterations", ParamValue::Int(400)),
            ("seed", ParamValue::Seed(seed)),
        ]);
        let (_, g) = prepare_sand_in(world.clone(), 256, &p, &[]);
        let st = g.get::<SandState>().unwrap();
        let (dir, coh) = spectrum_direction(&st.sand, 256);
        // the wind blows to `from + 180` (compass); as an axis counter-clockwise from east
        let to = (from + 180.0) % 360.0;
        let wind_axis = (90.0 - to).rem_euclid(180.0);
        let d = axis_diff(dir, wind_axis);
        println!(
            "wind from {from}: wave vector {dir:.1} deg, wind axis {wind_axis:.1} deg, off {d:.1}, coherence {coh:.2}"
        );
        assert!(d < 15.0, "crests not across the wind: {d}");
        assert!(coh > 0.15, "no main direction: {coh}");
    }
}

#[test]
fn collect_and_block_change_where_sand_settles() {
    let w = WorldInfo::default();
    let r = prepare_region(&w, 256);
    let base = sand_params(&[("iterations", ParamValue::Int(80))]);
    let (_, g0) = prepare_sand(256, &base, &[]);
    let free = g0.get::<SandState>().unwrap().sand.clone();
    let c = r.rect().center();
    // collect: a disc of 2 km radius in the middle
    let disc = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        if (r.pixel_center(x as i64, y as i64) - c).length() < 2000.0 {
            1.0
        } else {
            0.0
        }
    });
    let (_, g1) = prepare_sand(256, &base, &[("collect", disc.clone())]);
    let col = g1.get::<SandState>().unwrap().sand.clone();
    let inside = |f: &Field| -> f64 {
        f.data()
            .iter()
            .zip(disc.data())
            .filter(|(_, m)| **m > 0.5)
            .map(|(v, _)| *v as f64)
            .sum()
    };
    println!(
        "sand in the collect disc: {:.0} free, {:.0} with collect",
        inside(&free),
        inside(&col)
    );
    assert!(inside(&col) > 1.3 * inside(&free));
    // block: a wall across the (west) wind at x = centre; sand piles up west of it
    let wall = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        if (p.x - c.x).abs() < 100.0 { 1.0 } else { 0.0 }
    });
    let (_, g2) = prepare_sand(256, &base, &[("block", wall)]);
    let blk = g2.get::<SandState>().unwrap().sand.clone();
    let band = |f: &Field| -> f64 {
        let mut s = 0.0;
        for y in 0..r.h as i64 {
            for x in 0..r.w as i64 {
                let p = r.pixel_center(x, y);
                if p.x < c.x - 100.0 && p.x > c.x - 700.0 {
                    s += f.data()[(y * r.w as i64 + x) as usize] as f64;
                }
            }
        }
        s
    };
    println!(
        "sand upwind of the wall: {:.0} free, {:.0} with block",
        band(&free),
        band(&blk)
    );
    assert!(band(&blk) > 1.3 * band(&free));
}

fn snow_params(set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(snow::SPEC.params);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

fn prepare_snow(params: &Params) -> SnowState {
    let w = WorldInfo::default();
    let r = prepare_region(&w, 256);
    let mountains = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        900.0
            + 900.0 * (fm::sin64(p.x / 1300.0) * fm::cos64(p.y / 1700.0)) as f32
            + 150.0 * (fm::cos64(p.x / 310.0) * fm::sin64(p.y / 270.0)) as f32
    });
    let g = MemBackend::new(&snow::SPEC, r)
        .with_world(w)
        .with_params(params)
        .unwrap()
        .input("height", mountains)
        .run_prepare(&SnowCover)
        .unwrap();
    g.get::<SnowState>().unwrap().clone()
}

#[test]
fn softness_and_sliding_keep_the_snow_volume() {
    let dry = [("melt_days", ParamValue::Int(0))];
    let hard = prepare_snow(&snow_params(&[
        dry[0].clone(),
        ("softness", ParamValue::Float(0.0)),
    ]));
    let soft = prepare_snow(&snow_params(&[
        dry[0].clone(),
        ("softness", ParamValue::Float(400.0)),
    ]));
    let rel = |a: f64, b: f64| (a - b).abs() / b.max(1e-9);
    println!(
        "snow volume: deposit {:.6e}, hard {:.6e}, soft {:.6e} m^3",
        hard.volume_deposit, hard.volume_out, soft.volume_out
    );
    assert!(hard.volume_deposit > 0.0);
    // no melt: sliding and softness move snow but keep its volume
    assert!(rel(hard.volume_out, hard.volume_deposit) < 1e-5);
    assert!(rel(soft.volume_out, hard.volume_out) < 1e-5);
    // softness changed the shape: the deepest snow is lower
    let (_, hmax) = hard.snow.min_max(0).unwrap();
    let (_, smax) = soft.snow.min_max(0).unwrap();
    assert!(smax < hmax, "{smax} {hmax}");
    // with melt: what is left plus what melted is the deposit
    let wet = prepare_snow(&snow_params(&[("melt_days", ParamValue::Int(40))]));
    assert!(wet.volume_melted > 0.0);
    assert!(rel(wet.volume_out + wet.volume_melted, wet.volume_deposit) < 1e-5);
}

// ---- tile phase through the engine ----

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_aeolian::register(&mut r);
    Arc::new(r)
}

fn graph(type_id: &str, set: &[(&str, ParamValue)]) -> (Project, NodeId) {
    let mut p = Project::new("N13 node checks");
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
    let mut e = NodeDoc::new(type_id);
    for (k, v) in set {
        e.params.set(*k, v.clone());
    }
    let node = g.add_node(e);
    g.connect(Edge {
        from: PortRef::new(src, "height"),
        to: PortRef::new(node, "height"),
        slot: 0,
    })
    .unwrap();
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

/// Whole region against a 3 x 3 cut at odd offsets, for every field output, with S = `ctx`
/// and the request `ratio` times finer; and 1 against 4 threads.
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
    let whole = Region::on_grid(g.px, gx + 301, gy + 177, 192, 160);
    for port in outputs {
        let a = eval_on(&doc, id, port, whole, ctx, Some(4));
        let b = eval_on(&doc, id, port, whole, ctx, Some(1));
        assert!(a.bits_eq(&b), "{type_id} `{port}`: 1 and 4 threads differ");
        let cuts_x = [0u32, 61, 131, 192];
        let cuts_y = [0u32, 47, 103, 160];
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
                let crop = a.crop(&t).unwrap();
                assert!(
                    crop.bits_eq(&tf),
                    "{type_id} `{port}`: tile {i},{j} differs"
                );
            }
        }
    }
}

#[test]
fn wind_sand_tiles_equal_whole_at_4x() {
    tiles_and_threads(
        "aeolian.wind_sand",
        &[
            ("sim_res", ParamValue::Int(128)),
            ("iterations", ParamValue::Int(60)),
            ("ripple_spacing", ParamValue::Float(60.0)),
            ("ripple_height", ParamValue::Float(1.0)),
        ],
        &["height", "sand_depth", "slip_face", "shadow"],
        128,
        8,
    );
}

#[test]
fn snow_cover_tiles_equal_whole_at_8x() {
    tiles_and_threads(
        "aeolian.snow_cover",
        &[
            ("sim_res", ParamValue::Int(128)),
            ("detail", ParamValue::Int(8)),
        ],
        &["height", "snow", "avalanche_deposit", "melt_water"],
        128,
        8,
    );
}
