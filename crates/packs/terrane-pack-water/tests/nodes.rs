//! N12 definition of done for Water Bodies, on synthetic terrains through `MemBackend`
//! (`prepare` at S on the prepare region, then the tile phase on fine regions):
//!
//! - lake levels equal the spill levels of synthetic basins (two basins with notches of known
//!   height);
//! - at context ratio 16 a lake ends at its fine shore, does not fill a hollow behind a thin
//!   ridge, and is identical whether a region is evaluated whole or in four tiles;
//! - a dam raises a lake and its overflow is traced as a stream;
//! - a lake shape forces a lake on a slope;
//! - HR10 flood options: the default keeps the old bits (goldens); From point fills only its
//!   basin, to its spill level exactly, and a point on a slope gives no water and a warning;
//!   Below level wets exactly the ground below the level (joined to the edge or not); Smooth
//!   over mask spans a Laplace surface over the mask; tiles equal the whole region;
//!
//! - HL3 Coastline Shaper: Smooth shore through the conformance harness (Shore profile, the
//!   default, runs in the pack's unit tests); a coast shaped in four tiles equals the whole,
//!   with an exposure map wired. The profile tests (Dean's law within 1 %, the cliff's scarp)
//!   are unit tests of `coastline.rs`.
//!
//! The meander definition of done (sinuosity above 1.3 with a cutoff) is a unit test of
//! `meander.rs`.

#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, LevelInfo, MemBackend, PrepareCtx};
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_water::bodies::{WaterBodies, WaterState};
use terrane_pack_water::coastline::{CoastlineShaper, Settings as CoastSettings};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::check_node;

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
    flood_mask: Option<Arc<Terrain>>,
    /// Rain (mm in a year) and mean temperature (degrees C), the same everywhere.
    climate: Option<(f32, f32)>,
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
            flood_mask: None,
            climate: None,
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
        if let Some(m) = &self.flood_mask {
            let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                let c = r.pixel_center(x as i64, y as i64);
                m(c.x, c.y) as f32
            });
            b = b.input("flood_mask", mask);
        }
        if let Some((rain, warmth)) = self.climate {
            b = b
                .input("rainfall", Field::filled(FieldKind::Scalar, r, rain))
                .input("temperature", Field::filled(FieldKind::Scalar, r, warmth));
        }
        b
    }

    fn prepare(&self) -> GlobalState {
        self.prepare_with_warnings().0
    }

    /// `prepare` and the warnings it gave.
    fn prepare_with_warnings(&self) -> (GlobalState, Vec<String>) {
        let pr = prepare_region(&self.world, self.s);
        let mut b = self.backend(pr, false);
        let g = b.run_prepare(&WaterBodies).unwrap();
        (g, b.warnings().to_vec())
    }

    fn with(mut self, set: &[(&str, ParamValue)]) -> Self {
        for (k, v) in set {
            self.params = self.params.clone().with(*k, v.clone());
        }
        self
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

/// A dry climate makes the lakes salt, a wet one or none keeps them fresh, and no
/// stream leaves a salt lake. The lakes themselves stay.
#[test]
fn lakes_of_a_dry_climate_are_salt() {
    let run = |climate| {
        let mut run = Run::new(256, two_basins).with(&[
            ("sea", ParamValue::Enum("custom".into())),
            ("sea_level", ParamValue::Float(60.0)),
            ("stream_width", ParamValue::Float(200.0)),
        ]);
        run.climate = climate;
        let g = run.prepare();
        let r = Region::on_grid(64.0, 0, 0, 256, 256);
        run.eval(&g, r)
    };
    let (none, wet, dry) = (
        run(None),
        run(Some((1500.0, 8.0))),
        run(Some((150.0, 22.0))),
    );
    let count = |b: &MemBackend, kind: f32| {
        let t = out(b, "water_type");
        t.data().iter().filter(|v| **v == kind).count()
    };
    assert!(count(&none, 2.0) > 100 && count(&none, 3.0) > 100);
    assert_eq!(count(&none, 4.0), 0);
    assert_eq!((count(&dry, 2.0), count(&dry, 4.0)), (0, count(&none, 2.0)));
    for id in [
        "height",
        "lakes",
        "sea",
        "flow",
        "lake_id",
        "shore_distance",
    ] {
        assert_eq!(out(&none, id).data(), out(&dry, id).data(), "{id}");
    }
    // no stream leaves a salt lake
    let (after, before) = (count(&dry, 1.0), count(&none, 1.0));
    assert!(after < before, "{after} {before}");
    for id in ["fresh_water", "salt_water", "water_type", "streams"] {
        assert_eq!(out(&none, id).data(), out(&wet, id).data(), "{id}");
    }
    // without salt lakes the salt water is the sea; every water is salt or fresh
    assert_eq!(out(&none, "salt_water").data(), out(&none, "sea").data());
    for b in [&none, &dry] {
        let (salt, fresh, water) = (out(b, "salt_water"), out(b, "fresh_water"), out(b, "water"));
        for ((s, f), w) in salt.data().iter().zip(fresh.data()).zip(water.data()) {
            assert_eq!(s.max(*f), *w);
        }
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

fn two_basins(x: f64, y: f64) -> f64 {
    let a = basin((5000.0, 8000.0), 1500.0, 150.0);
    let b = basin((11000.0, 8000.0), 1500.0, 170.0);
    a(x, y).or_else(|| b(x, y)).unwrap_or_else(|| outside(x, y))
}

/// A 16 x 16 px region at 16 m centred on `c`.
fn around(c: (f64, f64)) -> Region {
    Region::on_grid(
        16.0,
        (c.0 / 16.0) as i64 - 8,
        (c.1 / 16.0) as i64 - 8,
        16,
        16,
    )
}

/// The outputs on `r` whole and in four tiles have the same bits.
fn assert_tiles_equal_whole(run: &Run, g: &GlobalState, r: Region) {
    let whole = run.eval(g, r);
    let (hw, hh) = (r.w / 2, r.h / 2);
    for (ox, oy) in [(0, 0), (hw, 0), (0, hh), (hw, hh)] {
        let [wx, wy] = r.world_px();
        let t = Region::on_grid(r.px, wx + ox as i64, wy + oy as i64, hw, hh);
        let tile = run.eval(g, t);
        for id in [
            "water_depth",
            "water_surface",
            "lakes",
            "lake_id",
            "water_type",
            "shore_distance",
        ] {
            let (a, b) = (out(&whole, id), out(&tile, id));
            for y in 0..hh {
                for x in 0..hw {
                    let va = a.data()[((y + oy) * r.w + x + ox) as usize];
                    let vb = b.data()[(y * hw + x) as usize];
                    assert_eq!(
                        va.to_bits(),
                        vb.to_bits(),
                        "`{id}` tile {ox},{oy} px {x},{y}"
                    );
                }
            }
        }
    }
}

fn point(x: f64, y: f64) -> ParamValue {
    ParamValue::Vec2([x, y])
}

#[test]
fn flood_from_point_fills_only_its_basin_to_its_spill_level() {
    let run = Run::new(256, two_basins).with(&[
        ("flood", ParamValue::Enum("point".into())),
        ("flood_point", point(11000.0, 8000.0)),
    ]);
    let (g, warnings) = run.prepare_with_warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    let st = g.get::<WaterState>().unwrap();
    assert_eq!(st.lakes, 1);
    assert_eq!(st.coarse.bodies[0].level, 170.0, "not the spill level");
    // The chosen basin is water at exactly its spill level; the other basin stays dry.
    let e = run.eval(&g, around((11000.0, 8000.0)));
    let (depth, surface) = (out(&e, "water_depth"), out(&e, "water_surface"));
    for (d, z) in depth.data().iter().zip(surface.data()) {
        assert!(*d > 0.0);
        assert_eq!(*z, 170.0);
    }
    let e = run.eval(&g, around((5000.0, 8000.0)));
    assert!(out(&e, "lakes").data().iter().all(|v| *v == 0.0));
    // The whole basin, tiled.
    assert_tiles_equal_whole(&run, &g, Region::on_grid(32.0, 300, 200, 128, 128));
}

#[test]
fn flood_from_a_point_on_a_slope_gives_no_water_and_a_warning() {
    let run = Run::new(256, valley).with(&[
        ("flood", ParamValue::Enum("point".into())),
        ("flood_point", point(6000.0, 9000.0)),
    ]);
    let (g, warnings) = run.prepare_with_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("no hollow"), "{}", warnings[0]);
    let st = g.get::<WaterState>().unwrap();
    assert_eq!(st.lakes, 0);
    let e = run.eval(&g, around((6000.0, 9000.0)));
    assert!(out(&e, "lakes").data().iter().all(|v| *v == 0.0));
    // A point outside the world says so.
    let run = run.with(&[("flood_point", point(-50.0, 9000.0))]);
    let (_, warnings) = run.prepare_with_warnings();
    assert!(warnings[0].contains("outside the world"), "{warnings:?}");
}

/// A plane rising from 50 m at x = 0 to about 300 m at the east edge, with a round pit at
/// (10000, 8192) down to 20 m (radius 800 m).
fn plane_with_pit(x: f64, y: f64) -> f64 {
    let plane = 50.0 + x * (250.0 / 16384.0);
    let r = fmath::hypot64(x - 10000.0, y - 8192.0);
    if r < 800.0 {
        plane.min(20.0 + (plane - 20.0) * r / 800.0)
    } else {
        plane
    }
}

/// Wet (lake) pixels and pixels whose fine ground is below `level`, on `r`.
fn wet_and_low(run: &Run, g: &GlobalState, r: Region, level: f64) -> (usize, usize) {
    let e = run.eval(g, r);
    let wet = out(&e, "lakes").data().iter().filter(|v| **v > 0.5).count();
    let mut low = 0;
    for y in 0..r.h as i64 {
        for x in 0..r.w as i64 {
            let p = r.pixel_center(x, y);
            if plane_with_pit(p.x, p.y) < level {
                low += 1;
            }
        }
    }
    (wet, low)
}

#[test]
fn below_level_wets_exactly_the_ground_below_the_level() {
    let level = 100.0;
    let run = Run::new(256, plane_with_pit).with(&[
        ("flood", ParamValue::Enum("level".into())),
        ("flood_level", ParamValue::Float(level)),
    ]);
    let g = run.prepare();
    // The low west part (x < 3277 m) and the pit.
    let west = Region::on_grid(32.0, 0, 200, 160, 64);
    let pit = Region::on_grid(32.0, (10000 - 1024) / 32, (8192 - 1024) / 32, 64, 64);
    for r in [west, pit] {
        let (wet, low) = wet_and_low(&run, &g, r, level);
        assert!(low > 100);
        assert_eq!(wet, low, "{r:?}");
    }
    let e = run.eval(&g, pit);
    let z = out(&e, "water_surface");
    let d = out(&e, "lakes");
    assert!(
        z.data()
            .iter()
            .zip(d.data())
            .all(|(z, d)| *d == 0.0 || *z == 100.0)
    );
    assert_tiles_equal_whole(&run, &g, Region::on_grid(32.0, 60, 220, 96, 64));
    // Joined to the edge: the pit is enclosed and stays dry; the west is still all water.
    let run = run.with(&[("flood_edge", ParamValue::Bool(true))]);
    let g = run.prepare();
    let (wet, low) = wet_and_low(&run, &g, west, level);
    assert_eq!(wet, low);
    let (wet, _) = wet_and_low(&run, &g, pit, level);
    assert_eq!(wet, 0, "the enclosed pit is wet");
    assert_tiles_equal_whole(&run, &g, Region::on_grid(32.0, 60, 220, 96, 64));
}

/// A plane through 100 m at the centre with `slope` metres per metre eastwards, and a bumpy dip
/// inside r < 1000 m around the centre.
fn dip_in_plane(slope: f64) -> impl Fn(f64, f64) -> f64 + Sync + 'static {
    move |x, y| {
        let plane = 100.0 + slope * (x - 8192.0);
        let r = fmath::hypot64(x - 8192.0, y - 8192.0);
        if r < 1000.0 {
            let bumps = 2.0 * fmath::sin64(x * 0.02) * fmath::cos64(y * 0.017);
            plane - (25.0 - bumps) * (1.0 - r / 1000.0)
        } else {
            plane
        }
    }
}

fn disc_mask(x: f64, y: f64) -> f64 {
    let r = fmath::hypot64(x - 8192.0, y - 8192.0);
    if r < 1300.0 { 1.0 } else { 0.0 }
}

/// Runs Smooth over mask on the dip with the disc mask and checks the water on a 3.2 km square
/// at 16 m: inside r < 900 m every pixel is wet and the surface is within `tolerance` of the
/// plane; outside the mask there is no standing water. Then four tiles equal the whole.
fn check_smooth_over_mask(slope: f64, tolerance: f64) {
    let mut run =
        Run::new(256, dip_in_plane(slope)).with(&[("flood", ParamValue::Enum("mask".into()))]);
    run.flood_mask = Some(Arc::new(disc_mask));
    let (g, warnings) = run.prepare_with_warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    let r = Region::on_grid(16.0, (8192 - 1600) / 16, (8192 - 1600) / 16, 200, 200);
    let e = run.eval(&g, r);
    let (depth, surface) = (out(&e, "water_depth"), out(&e, "water_surface"));
    let lakes = out(&e, "lakes");
    let mut wet = 0;
    for y in 0..r.h as i64 {
        for x in 0..r.w as i64 {
            let p = r.pixel_center(x, y);
            let i = (y * r.w as i64 + x) as usize;
            let rr = fmath::hypot64(p.x - 8192.0, p.y - 8192.0);
            let plane = 100.0 + slope * (p.x - 8192.0);
            if rr < 900.0 {
                wet += 1;
                assert!(depth.data()[i] > 0.0, "dry at {p:?}");
                let dz = (surface.data()[i] as f64 - plane).abs();
                assert!(dz < tolerance, "surface off the plane by {dz} at {p:?}");
            }
            if rr > 1300.0 {
                assert_eq!(
                    lakes.data()[i],
                    0.0,
                    "standing water outside the mask at {p:?}"
                );
            }
        }
    }
    assert!(wet > 9000);
    assert_tiles_equal_whole(&run, &g, Region::on_grid(32.0, 220, 220, 64, 64));
}

#[test]
fn smooth_over_mask_on_ground_of_constant_height_is_flat() {
    // The mask border is a ring of constant height (100 m): the Laplace surface is constant.
    check_smooth_over_mask(0.0, 1e-2);
}

#[test]
fn smooth_over_mask_on_a_tilted_border_follows_the_tilt() {
    // The border ground is a plane rising 10 m per km: the Laplace surface is that plane,
    // lowered a little by the lowest-neighbour border values (at most one 64 m cell of slope).
    check_smooth_over_mask(0.01, 0.7);
}

#[test]
fn smooth_over_mask_without_a_mask_warns_and_adds_no_water() {
    let run = Run::new(128, dip_in_plane(0.01)).with(&[("flood", ParamValue::Enum("mask".into()))]);
    let (g, warnings) = run.prepare_with_warnings();
    assert!(
        warnings.iter().any(|w| w.contains("Flood mask")),
        "{warnings:?}"
    );
    let e = run.eval(&g, around((8192.0, 8192.0)));
    assert!(out(&e, "lakes").data().iter().all(|v| *v == 0.0));
}

// ---------------------------------------------------------------------------------------------
// Conformance (plan 2.3, rules 1-11) with each flood option as the default parameter set, so
// set 0 of the harness runs that option (the random sets draw the option at random).

/// Water Bodies with other parameter defaults (a test copy of the spec, same type id).
struct WithDefaults(&'static NodeSpec);

impl WithDefaults {
    fn new(set: &[(&str, ParamKind)]) -> Self {
        let params: Vec<ParamSpec> = WaterBodies
            .spec()
            .params
            .iter()
            .map(|p| match set.iter().find(|(id, _)| *id == p.id) {
                Some((_, kind)) => ParamSpec { kind: *kind, ..*p },
                None => *p,
            })
            .collect();
        let spec = NodeSpec {
            params: Box::leak(params.into_boxed_slice()),
            ..*WaterBodies.spec()
        };
        Self(Box::leak(Box::new(spec)))
    }
}

impl Node for WithDefaults {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        WaterBodies.halo_m(p, px, input)
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            param_sets_quick: 2,
            param_sets_full: 4,
            ..WaterBodies.conformance()
        }
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        WaterBodies.prepare(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        WaterBodies.eval(ctx)
    }
}

fn flood_default(mode: &'static str) -> (&'static str, ParamKind) {
    let Some(ParamKind::Enum { options, .. }) = WaterBodies
        .spec()
        .params
        .iter()
        .find(|p| p.id == "flood")
        .map(|p| p.kind)
    else {
        panic!("no flood parameter");
    };
    (
        "flood",
        ParamKind::Enum {
            options,
            default: mode,
        },
    )
}

fn conformance_with(set: &[(&str, ParamKind)]) {
    let node = Arc::new(WithDefaults::new(set));
    let t = std::time::Instant::now();
    let r = check_node(node, Tier::from_env());
    println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
    assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
}

#[test]
fn conformance_flood_from_point() {
    // The centre of the harness world: a point in a hollow or on a slope, both are valid.
    conformance_with(&[flood_default("point")]);
}

#[test]
fn conformance_flood_below_level() {
    conformance_with(&[flood_default("level")]);
}

#[test]
fn conformance_flood_below_level_joined_to_the_edge() {
    conformance_with(&[
        flood_default("level"),
        ("flood_edge", ParamKind::Bool { default: true }),
    ]);
}

#[test]
fn conformance_flood_smooth_over_mask() {
    conformance_with(&[flood_default("mask")]);
}

// ---------------------------------------------------------------------------------------------
// Hillshade images of the goldens, and goldens of the three new flood options (M2.5 gap fixer,
// round 2), so they can be looked at: the hillshade of `water_surface` (the ground where dry,
// the water level where wet) with a vertical exaggeration of 10 (the synthetic terrains are a
// few hundred metres high over 16 km).

/// Golden tolerance of the new flood goldens (plan 9: 2/65535 of the range).
const FLOOD_GOLDEN_TOL: f32 = 2.0 / 65535.0;

fn water_hillshade_png(surface: &Field) -> Vec<u8> {
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};
    let o = ShadeOpts {
        z_scale: 10.0,
        ..ShadeOpts::default()
    };
    encode_png(
        surface.region.w,
        surface.region.h,
        1,
        &hillshade(surface, o),
    )
    .unwrap()
}

/// Checks `water_surface` and `water_depth` of `e` against `<prefix>_<id>.tgf` and the
/// hillshade of the surface against `<prefix>_water_surface.hillshade.png`.
fn check_flood_goldens(prefix: &str, e: &MemBackend) {
    let goldens = terrane_testkit::golden::Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for id in ["water_surface", "water_depth"] {
        goldens
            .check_field(&format!("{prefix}_{id}"), out(e, id), FLOOD_GOLDEN_TOL)
            .unwrap_or_else(|err| panic!("{err}"));
    }
    goldens
        .check_bytes(
            &format!("{prefix}_water_surface.hillshade.png"),
            &water_hillshade_png(out(e, "water_surface")),
        )
        .unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn hillshade_of_the_default_golden() {
    let run = golden_run();
    let g = run.prepare();
    let e = run.eval(&g, Region::on_grid(64.0, 0, 0, 256, 256));
    let goldens = terrane_testkit::golden::Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    goldens
        .check_bytes(
            "bodies_default_water_surface.hillshade.png",
            &water_hillshade_png(out(&e, "water_surface")),
        )
        .unwrap_or_else(|err| panic!("{err}"));
}

/// From point in the east basin of the two basins: only that basin holds water, at 170 m.
#[test]
fn golden_of_flood_from_point() {
    let run = Run::new(128, two_basins).with(&[
        ("flood", ParamValue::Enum("point".into())),
        ("flood_point", point(11000.0, 8000.0)),
    ]);
    let g = run.prepare();
    let e = run.eval(&g, Region::on_grid(64.0, 0, 0, 256, 256));
    let depth = out(&e, "water_depth");
    let [wx, wy] = Region::on_grid(64.0, 0, 0, 256, 256).world_px();
    let at = |x: f64, y: f64| {
        let (i, j) = ((x / 64.0) as i64 - wx, (y / 64.0) as i64 - wy);
        depth.data()[(j * 256 + i) as usize]
    };
    assert!(at(11000.0, 8000.0) > 0.0, "the chosen basin is dry");
    assert_eq!(at(5000.0, 8000.0), 0.0, "the other basin is wet");
    check_flood_goldens("bodies_point", &e);
}

/// Below level 100 m on the plane with a pit: the low west strip and the pit are wet.
#[test]
fn golden_of_flood_below_level() {
    let run = Run::new(128, plane_with_pit).with(&[
        ("flood", ParamValue::Enum("level".into())),
        ("flood_level", ParamValue::Float(100.0)),
    ]);
    let g = run.prepare();
    let e = run.eval(&g, Region::on_grid(64.0, 0, 0, 256, 256));
    let wet = out(&e, "lakes").data().iter().filter(|v| **v > 0.5).count();
    assert!(wet > 1000, "{wet} wet pixels");
    check_flood_goldens("bodies_level", &e);
}

/// Smooth over mask on the tilted dip with the disc mask, on a 3.2 km square at 16 m.
#[test]
fn golden_of_flood_smooth_over_mask() {
    let mut run =
        Run::new(256, dip_in_plane(0.01)).with(&[("flood", ParamValue::Enum("mask".into()))]);
    run.flood_mask = Some(Arc::new(disc_mask));
    let g = run.prepare();
    let r = Region::on_grid(16.0, (8192 - 1600) / 16, (8192 - 1600) / 16, 200, 200);
    let e = run.eval(&g, r);
    assert!(out(&e, "water_depth").data().iter().any(|d| *d > 0.0));
    check_flood_goldens("bodies_mask", &e);
}

// ---------------------------------------------------------------------------------------------
// HL3 Coastline Shaper.

/// Coastline Shaper with Smooth shore as the default mode, for the conformance harness.
struct SmoothShore(&'static NodeSpec);

impl SmoothShore {
    fn new() -> Self {
        let params: Vec<ParamSpec> = CoastlineShaper
            .spec()
            .params
            .iter()
            .map(|p| match p.kind {
                ParamKind::Enum { options, .. } if p.id == "mode" => ParamSpec {
                    kind: ParamKind::Enum {
                        options,
                        default: "smooth",
                    },
                    ..*p
                },
                _ => *p,
            })
            .collect();
        let spec = NodeSpec {
            params: Box::leak(params.into_boxed_slice()),
            ..*CoastlineShaper.spec()
        };
        Self(Box::leak(Box::new(spec)))
    }
}

impl Node for SmoothShore {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        CoastlineShaper.halo_m(p, px, input)
    }
    fn conformance(&self) -> ConformanceCfg {
        CoastlineShaper.conformance()
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        CoastlineShaper.eval(ctx)
    }
}

#[test]
fn conformance_coastline_smooth_shore() {
    let node = Arc::new(SmoothShore::new());
    let t = std::time::Instant::now();
    let r = check_node(node, Tier::from_env());
    println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
    assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
}

/// A wavy coast around x = 2000 m with a bay, in world metres.
fn wavy_coast(x: f64, y: f64) -> f64 {
    let shore = 2000.0 + 150.0 * fmath::sin_cos64(y / 300.0).0;
    0.03 * (x - shore) + 2.0 * fmath::sin_cos64(x / 97.0).0 * fmath::sin_cos64(y / 131.0).1
}

/// Runs Coastline Shaper on `out` over [`wavy_coast`], with an exposure map rising to the
/// south.
fn shape_coast(out: Region) -> MemBackend {
    let p = Params::defaults(CoastlineShaper.spec().params);
    let halo = CoastSettings::from_params(&p).unwrap().halo_px(out.px);
    let work = out.expand_px(halo);
    let height = fine_field(work, &wavy_coast);
    let exposure = Field::from_fn(FieldKind::Mask, out, |_, y, _| {
        (out.pixel_center(0, i64::from(y)).y / 4096.0).clamp(0.0, 1.0) as f32
    });
    let mut b = MemBackend::new(CoastlineShaper.spec(), out)
        .with_params(&p)
        .unwrap()
        .input("height", height)
        .input("exposure", exposure);
    b.run(&CoastlineShaper).unwrap();
    b
}

#[test]
fn coastline_tiles_equal_the_whole() {
    let whole = Region::on_grid(16.0, 64, 0, 128, 128);
    let w = shape_coast(whole);
    for (tx, ty) in [(0, 0), (64, 0), (0, 64), (64, 64)] {
        let tile = Region::on_grid(16.0, 64 + tx, ty, 64, 64);
        let t = shape_coast(tile);
        for id in ["height", "shoreline", "beach"] {
            let expected = out(&w, id).crop(&tile).unwrap();
            assert_eq!(
                out(&t, id).data(),
                expected.data(),
                "{id} in tile {tx},{ty}"
            );
        }
    }
}
