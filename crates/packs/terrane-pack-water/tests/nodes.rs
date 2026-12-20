//! N12 definition of done for Water Bodies, on synthetic terrains through `MemBackend`
//! (`prepare` at S on the prepare region, then the tile phase on fine regions):
//!
//! - lake levels equal the spill levels of synthetic basins (two basins with notches of known
//!   height);
//! - at context ratio 16 a lake ends at its fine shore, does not fill a hollow behind a thin
//!   ridge, and is identical whether a region is evaluated whole or in four tiles;
//! - a dam raises a lake and its overflow is traced as a stream;
//! - a lake shape forces a lake on a slope;
//!
//! The meander definition of done (sinuosity above 1.3 with a cutoff) is a unit test of
//! `meander.rs`.

#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;
use terrane_core::ctx::{LevelInfo, MemBackend};
use terrane_core::data::Data;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_water::bodies::{WaterBodies, WaterState};

type Terrain = dyn Fn(f64, f64) -> f64 + Sync;

/// A coarse field: the mean of 4 x 4 samples per pixel (a fine terrain seen at S).
fn coarse_field(r: Region, f: &Terrain) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let c = r.pixel_center(x as i64, y as i64);
        let mut s = 0.0;
        for j in 0..4 {
            for i in 0..4 {
                let dx = (i as f64 + 0.5) / 4.0 - 0.5;
                let dy = (j as f64 + 0.5) / 4.0 - 0.5;
                s += f(c.x + dx * r.px, c.y + dy * r.px);
            }
        }
        (s / 16.0) as f32
    })
}

fn fine_field(r: Region, f: &Terrain) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let c = r.pixel_center(x as i64, y as i64);
        f(c.x, c.y) as f32
    })
}

fn params(set: &[(&str, ParamValue)]) -> Params {
    let mut p =
        Params::defaults(WaterBodies.spec().params).with("sea", ParamValue::Enum("none".into()));
    for (k, v) in set {
        p = p.with(*k, v.clone());
    }
    p
}

struct Run {
    world: WorldInfo,
    params: Params,
    terrain: Arc<Terrain>,
    dam: Option<Arc<Terrain>>,
    shapes: Option<PathSet>,
    s: u32,
}

impl Run {
    fn new(s: u32, terrain: impl Fn(f64, f64) -> f64 + Sync + 'static) -> Self {
        Self {
            world: WorldInfo::default(),
            params: params(&[("sim_res", ParamValue::Int(s as i64))]),
            terrain: Arc::new(terrain),
            dam: None,
            shapes: None,
            s,
        }
    }

    fn backend(&self, r: Region, fine: bool) -> MemBackend {
        let field = |f: &Terrain| {
            if fine {
                fine_field(r, f)
            } else {
                coarse_field(r, f)
            }
        };
        let mut b = MemBackend::new(WaterBodies.spec(), r)
            .with_world(self.world.clone())
            .with_params(&self.params)
            .unwrap()
            .input("height", field(&*self.terrain));
        if let Some(d) = &self.dam {
            b = b.input("dam", field(&**d));
        }
        if let Some(p) = &self.shapes {
            b = b.input("lake_shapes", Data::Paths(Arc::new(p.clone())));
        }
        b
    }

    fn prepare(&self) -> GlobalState {
        let pr = prepare_region(&self.world, self.s);
        self.backend(pr, false).run_prepare(&WaterBodies).unwrap()
    }

    /// The tile phase on `r` (final level), the input covering the node's halo.
    fn eval(&self, g: &GlobalState, r: Region) -> MemBackend {
        let halo = WaterBodies.halo_m(&self.params, r.px, "height") / r.px;
        let hr = r.expand_px(halo.ceil() as u32);
        let mut b = self.backend(hr, true);
        b.set_region(r);
        let mut b = b.global(g.clone()).with_level(LevelInfo::FINAL);
        b.run(&WaterBodies).unwrap();
        b
    }
}

fn out<'a>(b: &'a MemBackend, id: &str) -> &'a Field {
    b.output_field(id).unwrap_or_else(|| panic!("no `{id}`"))
}

/// A round basin at `c` with a floor rising from 100 m, a wall of 200 m from `r_wall` to
/// `r_wall + 200` m, a notch of height `notch` towards +x, and ground falling away outside.
fn basin(c: (f64, f64), r_wall: f64, notch: f64) -> impl Fn(f64, f64) -> Option<f64> {
    move |x, y| {
        let (dx, dy) = (x - c.0, y - c.1);
        let r = (dx * dx + dy * dy).sqrt();
        if r > r_wall + 200.0 {
            return None;
        }
        let in_notch = dx > 0.0 && dy.abs() < 300.0;
        let floor = 100.0 + 0.05 * r;
        Some(if in_notch {
            floor.min(notch)
        } else if r < r_wall {
            floor.min(200.0)
        } else {
            200.0
        })
    }
}

/// Ground outside basins: falls towards the map edge from 140 m.
fn outside(x: f64, y: f64) -> f64 {
    let m = 16384.0;
    let d = x.min(y).min(m - x).min(m - y).max(0.0);
    40.0 + 100.0 * (d / 8192.0)
}

#[test]
fn lake_levels_equal_the_spill_levels_of_synthetic_basins() {
    let a = basin((5000.0, 8000.0), 1500.0, 150.0);
    let b = basin((11000.0, 8000.0), 1500.0, 170.0);
    let run = Run::new(256, move |x, y| {
        a(x, y).or_else(|| b(x, y)).unwrap_or_else(|| outside(x, y))
    });
    let g = run.prepare();
    let st = g.get::<WaterState>().unwrap();
    for (c, spill) in [((5000.0, 8000.0), 150.0f32), ((11000.0, 8000.0), 170.0)] {
        let pr = st.coarse.region;
        let x = ((c.0 - pr.rect().min.x) / pr.px) as usize;
        let y = ((c.1 - pr.rect().min.y) / pr.px) as usize;
        let l = st.coarse.label[y * pr.w as usize + x];
        assert!(l != 0, "no lake at {c:?}");
        let level = st.coarse.bodies[(l - 1) as usize].level;
        println!("basin {c:?}: level {level} spill {spill}");
        assert!(
            (level - spill).abs() < 0.5,
            "level {level} != spill {spill}"
        );
        // And the fine surface at the basin centre.
        let r = Region::on_grid(
            16.0,
            (c.0 / 16.0) as i64 - 8,
            (c.1 / 16.0) as i64 - 8,
            16,
            16,
        );
        let e = run.eval(&g, r);
        let ws = out(&e, "water_surface").data()[8 * 16 + 8];
        assert!((ws - spill).abs() < 0.5, "surface {ws} != spill {spill}");
    }
}

/// The ratio-16 basin: floor `100 + 0.05 r` (150 m at r = 1000), a notch at 150 m towards +x,
/// and on the -x side a 30 m wide ridge (165 m) at r = 1000..1030 with a 120 m hollow behind it
/// out to r = 1180.
fn ridge_basin(x: f64, y: f64) -> f64 {
    let (dx, dy) = (x - 8192.0, y - 8192.0);
    let r = (dx * dx + dy * dy).sqrt();
    let th = fmath::atan2_64(dy, dx);
    let west = (th.abs() - PI).abs() < 0.5;
    if r > 1600.0 {
        return outside(x, y);
    }
    let floor = 100.0 + 0.05 * r;
    if dx > 0.0 && dy.abs() < 250.0 {
        return floor.min(150.0);
    }
    if west && (1000.0..1030.0).contains(&r) {
        return 165.0;
    }
    if west && (1030.0..1180.0).contains(&r) {
        return 120.0;
    }
    if r < 1400.0 { floor.min(200.0) } else { 200.0 }
}

#[test]
fn at_ratio_16_a_lake_ends_at_its_fine_shore_skips_the_hollow_and_is_tile_invariant() {
    // S = 128 on a 16384 m world: 128 m cells; the tile phase at 8 m (ratio 16).
    let run = Run::new(128, ridge_basin);
    let g = run.prepare();
    let st = g.get::<WaterState>().unwrap();
    let pr = st.coarse.region;
    // At S the ridge is averaged away: the coarse lake reaches into the hollow's cells.
    let hx = ((8192.0 - 1100.0 - pr.rect().min.x) / pr.px) as usize;
    let hy = ((8192.0 - pr.rect().min.y) / pr.px) as usize;
    let coarse_hollow = st.coarse.label[hy * pr.w as usize + hx];
    println!("coarse label in the hollow: {coarse_hollow}");
    assert!(
        coarse_hollow != 0,
        "the test needs the coarse lake to reach the hollow"
    );
    // A fine region over the west shore, ridge and hollow: 256 x 256 px at 8 m.
    let r = Region::on_grid(
        8.0,
        (8192.0 - 1400.0) as i64 / 8,
        (8192.0 - 1024.0) as i64 / 8,
        256,
        256,
    );
    let whole = run.eval(&g, r);
    let depth = out(&whole, "water_depth");
    let ws = out(&whole, "water_surface");
    let (mut wet_bowl, mut bowl, mut wet_dry_ground, mut wet_hollow) = (0, 0, 0, 0);
    for y in 0..r.h as i64 {
        for x in 0..r.w as i64 {
            let p = r.pixel_center(x, y);
            let (dx, dy) = (p.x - 8192.0, p.y - 8192.0);
            let rr = (dx * dx + dy * dy).sqrt();
            let h = ridge_basin(p.x, p.y);
            let i = (y as u32 * r.w + x as u32) as usize;
            let wet = depth.data()[i] > 0.0;
            if rr < 990.0 {
                bowl += 1;
                if wet && (ws.data()[i] - 150.0).abs() < 0.5 {
                    wet_bowl += 1;
                }
            }
            if h >= 150.0 && wet {
                wet_dry_ground += 1;
            }
            if h == 120.0 && wet {
                wet_hollow += 1;
            }
        }
    }
    println!(
        "bowl {wet_bowl}/{bowl}, wet above the level {wet_dry_ground}, wet hollow {wet_hollow}"
    );
    assert!(bowl > 1000);
    assert_eq!(wet_bowl, bowl, "the bowl is not filled to 150 m");
    assert_eq!(wet_dry_ground, 0, "water on ground above the level");
    assert_eq!(wet_hollow, 0, "the hollow behind the ridge is wet");
    // Four tiles give the same bits.
    for (ox, oy) in [(0, 0), (128, 0), (0, 128), (128, 128)] {
        let [wx, wy] = r.world_px();
        let t = Region::on_grid(8.0, wx + ox, wy + oy, 128, 128);
        let tile = run.eval(&g, t);
        for id in [
            "water_depth",
            "water_surface",
            "lakes",
            "lake_id",
            "height",
            "shore_distance",
        ] {
            let a = out(&whole, id);
            let b = out(&tile, id);
            for y in 0..128u32 {
                for x in 0..128u32 {
                    let va = a.data()[((y + oy as u32) * r.w + x + ox as u32) as usize];
                    let vb = b.data()[(y * 128 + x) as usize];
                    assert_eq!(
                        va.to_bits(),
                        vb.to_bits(),
                        "`{id}` differs at tile {ox},{oy} px {x},{y}"
                    );
                }
            }
        }
    }
}

/// A valley sloping down towards +x (the map edge) with sides rising in y.
fn valley(x: f64, y: f64) -> f64 {
    300.0 - 0.015 * x + 0.02 * (y - 8192.0).abs()
}

#[test]
fn a_dam_raises_a_lake_and_its_overflow_is_traced() {
    let mut run = Run::new(256, valley);
    // A 60 m wall across the valley at x = 8000 (200 m thick, 4 km long).
    run.dam = Some(Arc::new(|x: f64, y: f64| {
        if (7900.0..8100.0).contains(&x) && (y - 8192.0).abs() < 2000.0 {
            60.0
        } else {
            0.0
        }
    }));
    let g = run.prepare();
    let st = g.get::<WaterState>().unwrap();
    println!(
        "dam lakes {}, overflows {}",
        st.dam_lakes,
        st.overflows.len()
    );
    assert!(st.dam_lakes >= 1, "no dam lake");
    assert!(!st.overflows.is_empty(), "no overflow traced");
    let longest = st.overflows.iter().map(Vec::len).max().unwrap_or(0);
    assert!(longest >= 2, "overflow trace too short");
    // Behind the dam there is water, and the overflow runs as a stream below it.
    let r = Region::on_grid(32.0, 7000 / 32, (8192 - 2048) / 32, 64, 128);
    let e = run.eval(&g, r);
    let lakes = out(&e, "lakes");
    let wet = lakes.data().iter().filter(|v| **v > 0.5).count();
    assert!(wet > 50, "no lake behind the dam ({wet} px)");
    let start = st.overflows[0][0];
    let below = Region::on_grid(
        32.0,
        (start.x / 32.0) as i64 - 32,
        (start.y / 32.0) as i64 - 32,
        64,
        64,
    );
    let e = run.eval(&g, below);
    let streams = out(&e, "streams")
        .data()
        .iter()
        .filter(|v| **v > 0.0)
        .count();
    assert!(streams > 0, "no stream at the overflow");
}

fn square(c: (f64, f64), half: f64) -> PathSet {
    let knot = |x: f64, y: f64| Knot::at(glam::DVec2::new(x, y));
    let mut set = PathSet::default();
    set.paths.push(PathCurve {
        knots: vec![
            knot(c.0 - half, c.1 - half),
            knot(c.0 + half, c.1 - half),
            knot(c.0 + half, c.1 + half),
            knot(c.0 - half, c.1 + half),
        ],
        closed: true,
        kind: CurveKind::Polyline,
    });
    set
}

#[test]
fn a_lake_shape_forces_a_lake() {
    let mut run = Run::new(256, valley);
    run.shapes = Some(square((5000.0, 10000.0), 600.0));
    let g = run.prepare();
    let r = Region::on_grid(16.0, (5000 - 400) / 16, (10000 - 400) / 16, 50, 50);
    let e = run.eval(&g, r);
    let lakes = out(&e, "lakes").data();
    let wet = lakes.iter().filter(|v| **v > 0.5).count();
    assert_eq!(
        wet,
        lakes.len(),
        "the lake shape is not all lake ({wet}/{})",
        lakes.len()
    );
    // Without the shape the slope holds no water.
    let bare = Run::new(256, valley);
    let g = bare.prepare();
    let e = bare.eval(&g, r);
    assert!(out(&e, "lakes").data().iter().all(|v| *v == 0.0));
}

// ---------------------------------------------------------------------------------------------
// HR10: flood options. The goldens of `default_flood_keeps_the_old_bits` were blessed with the
// code before the flood parameter existed (commit "M2.5 HR10: Water Bodies goldens before the
// flood options"), so the default must keep their bits.

/// Two basins (spill 150 m and 170 m), sea at 60 m by the edge and a lake shape on the slope.
fn golden_run() -> Run {
    let a = basin((5000.0, 8000.0), 1500.0, 150.0);
    let b = basin((11000.0, 8000.0), 1500.0, 170.0);
    let mut run = Run::new(128, move |x, y| {
        a(x, y).or_else(|| b(x, y)).unwrap_or_else(|| outside(x, y))
    });
    run.params = run
        .params
        .clone()
        .with("sea", ParamValue::Enum("custom".into()))
        .with("sea_level", ParamValue::Float(60.0));
    run.shapes = Some(square((8192.0, 13000.0), 500.0));
    run
}

#[test]
fn default_flood_keeps_the_old_bits() {
    let run = golden_run();
    let g = run.prepare();
    let e = run.eval(&g, Region::on_grid(64.0, 0, 0, 256, 256));
    let goldens = terrane_testkit::golden::Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for id in [
        "water_surface",
        "water_depth",
        "lake_id",
        "water_type",
        "streams",
        "shore_distance",
    ] {
        goldens
            .check_field(&format!("bodies_default_{id}"), out(&e, id), 0.0)
            .unwrap_or_else(|err| panic!("{err}"));
    }
}
