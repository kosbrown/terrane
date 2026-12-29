//! N15 node tests: points identical across tile splits, stamping independent of the tiling,
//! mask merge rules, species masks under user keys and in `species_0..7`, density responding
//! to water, snow, sand and dead-zone inputs.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::points::PointSet;
use terrane_core::region::{DRect, Region};
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_life::cover::{self, COVER_SPEC, HABITAT_SPEC, HabitatLayers, PlantCover};
use terrane_pack_life::fragment::{self, FragmentScatter, RockScatter};
use terrane_pack_life::masks::{COLLECTOR_SPEC, MaskCollector, MaskSplit, SPLIT_SPEC};

/// A 512 m world.
fn world() -> WorldInfo {
    WorldInfo {
        rect: DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(512.0)),
        seed: 5,
        ..WorldInfo::default()
    }
}

/// A named input built from a region.
type InputFn<'a> = (&'a str, fn(Region) -> Field);

/// Hilly terrain with a steep scarp, on any region (a function of world position).
fn terrain(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        let s = fmath::tanh(((p.x - 256.0) / 25.0) as f32);
        300.0
            + 60.0 * s
            + 12.0 * fmath::sin((p.y * 0.031) as f32)
            + 8.0 * fmath::cos((p.x * 0.017 + p.y * 0.011) as f32)
    })
}

/// A mask that is 1 on the left quarter of the world.
fn left_quarter(r: Region) -> Field {
    Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        if r.pixel_center(x as i64, y as i64).x < 128.0 {
            1.0
        } else {
            0.0
        }
    })
}

/// Runs `node` on `r` with every field input given by `inputs` (made on the node's padded
/// input region) and the coarse inputs on the whole world at 2 m.
fn run(
    node: &dyn Node,
    spec: &'static NodeSpec,
    params: &Params,
    r: Region,
    inputs: &[InputFn],
    masks: Option<MaskSet>,
) -> MemBackend {
    let w = world();
    let coarse_r = w.grid_region(256).expand_px(13);
    let normal = Params::normalize(spec.params, params).unwrap();
    let mut b = MemBackend::new(spec, r)
        .with_world(w)
        .with_params(params)
        .unwrap();
    for (id, f) in inputs {
        let halo = node.halo_m(&normal, r.px, id);
        let padded = r.expand_px((halo / r.px - 1e-9).ceil().max(0.0) as u32);
        b = b.input(id, f(padded));
        if spec.context_inputs.contains(id) {
            b = b.coarse_input(id, f(coarse_r));
        }
    }
    if let Some(m) = masks {
        b = b.input("masks", m);
    }
    b.run(node).unwrap();
    b
}

fn points(b: &MemBackend) -> PointSet {
    b.output("points")
        .and_then(|d| d.as_points())
        .map(|p| (**p).clone())
        .unwrap()
}

fn field(b: &MemBackend, id: &str) -> Field {
    (**b.output_field(id).unwrap()).clone()
}

/// Whole against a 2 x 2 split with odd cuts: every field output equal bit for bit.
fn assert_tiles_equal(
    node: &dyn Node,
    spec: &'static NodeSpec,
    p: &Params,
    whole: Region,
    inputs: &[InputFn],
) {
    let a = run(node, spec, p, whole, inputs, None);
    let [x0, y0] = whole.world_px();
    let (cx, cy) = (whole.w / 2 + 3, whole.h / 2 - 5);
    let tiles = [
        Region::on_grid(whole.px, x0, y0, cx, cy),
        Region::on_grid(whole.px, x0 + cx as i64, y0, whole.w - cx, cy),
        Region::on_grid(whole.px, x0, y0 + cy as i64, cx, whole.h - cy),
        Region::on_grid(
            whole.px,
            x0 + cx as i64,
            y0 + cy as i64,
            whole.w - cx,
            whole.h - cy,
        ),
    ];
    let pa = points(&a);
    for t in tiles {
        let b = run(node, spec, p, t, inputs, None);
        assert_eq!(
            points(&b),
            pa,
            "{}: points differ on tile {t:?}",
            spec.type_id
        );
        for o in spec.outputs {
            if let Some(Data::Field(f)) = b.output(o.id) {
                let want = a.output_field(o.id).unwrap().crop(&t).unwrap();
                assert!(
                    f.bits_eq(&want),
                    "{}: `{}` differs on tile {t:?}",
                    spec.type_id,
                    o.id
                );
            }
        }
    }
}

#[test]
fn fragment_points_and_stamps_are_identical_across_tile_splits() {
    let whole = Region::on_grid(0.5, 300, 280, 180, 170);
    let p = Params::defaults(fragment::SPEC.params)
        .with("spacing", ParamValue::Float(4.0))
        .with("size", ParamValue::Float(2.5));
    let ins: &[InputFn] = &[("height", terrain)];
    assert_tiles_equal(&FragmentScatter, &fragment::SPEC, &p, whole, ins);
    let rock = Params::defaults(fragment::ROCK_SPEC.params);
    assert_tiles_equal(&RockScatter, &fragment::ROCK_SPEC, &rock, whole, ins);
    // the fragments really are drawn (not the average) and raise the ground
    let b = run(&FragmentScatter, &fragment::SPEC, &p, whole, ins, None);
    let d = field(&b, "debris_depth");
    let covered = d.data().iter().filter(|v| **v > 0.0).count();
    assert!(covered > 500, "{covered} covered pixels");
    let h = field(&b, "height");
    let g = terrain(whole);
    assert!(h.data().iter().zip(g.data()).all(|(a, b)| a >= b));
    assert!(!points(&b).is_empty());
}

#[test]
fn fragments_roll_to_the_foot_of_the_scarp() {
    // amount 1 on steep ground, long roll: the debris piles up below the scarp (x < 256)
    let r = Region::on_grid(1.0, 150, 100, 220, 300);
    let p = Params::defaults(fragment::SPEC.params)
        .with("spacing", ParamValue::Float(3.0))
        .with("amount", ParamValue::Float(1.0))
        .with("roll", ParamValue::Float(80.0));
    let b = run(
        &FragmentScatter,
        &fragment::SPEC,
        &p,
        r,
        &[("height", terrain)],
        None,
    );
    let pts = points(&b);
    let below = pts.pos.iter().filter(|q| q[0] < 230.0).count();
    let face = pts
        .pos
        .iter()
        .filter(|q| (240.0..272.0).contains(&q[0]))
        .count();
    assert!(below > 3 * face.max(1), "below {below}, on the face {face}");
    let p0 = Params::defaults(fragment::SPEC.params)
        .with("spacing", ParamValue::Float(3.0))
        .with("amount", ParamValue::Float(1.0))
        .with("roll", ParamValue::Float(0.0));
    let b0 = run(
        &FragmentScatter,
        &fragment::SPEC,
        &p0,
        r,
        &[("height", terrain)],
        None,
    );
    let face0 = points(&b0)
        .pos
        .iter()
        .filter(|q| (240.0..272.0).contains(&q[0]))
        .count();
    assert!(face0 > face, "without rolling they stay on the face");
}

#[test]
fn fragment_masks_are_merged_into_the_input_set() {
    let r = Region::on_grid(0.5, 400, 400, 64, 64);
    let mut set = MaskSet::default();
    set.insert(
        "debris",
        Arc::new(Field::filled(FieldKind::Mask, r.expand_px(3), 0.25)),
    )
    .unwrap();
    set.insert(
        "debris_depth",
        Arc::new(Field::filled(FieldKind::Scalar, r.expand_px(3), 1.0)),
    )
    .unwrap();
    set.insert(
        "user.keep",
        Arc::new(Field::filled(FieldKind::Mask, r.expand_px(3), 0.5)),
    )
    .unwrap();
    let p = Params::defaults(fragment::SPEC.params)
        .with("spacing", ParamValue::Float(2.0))
        .with("distribution", ParamValue::Enum("even".into()));
    let b = run(
        &FragmentScatter,
        &fragment::SPEC,
        &p,
        r,
        &[("height", terrain)],
        Some(set),
    );
    let m = b.output("masks").and_then(|d| d.as_masks()).unwrap();
    let deb = field(&b, "debris");
    let dep = field(&b, "debris_depth");
    for (i, v) in m.get("debris").unwrap().data().iter().enumerate() {
        assert_eq!(*v, deb.data()[i].max(0.25));
    }
    for (i, v) in m.get("debris_depth").unwrap().data().iter().enumerate() {
        assert_eq!(*v, dep.data()[i] + 1.0);
    }
    assert!(m.get("user.keep").unwrap().data().iter().all(|v| *v == 0.5));
    assert!(m.maps.values().all(|f| f.region == r));
}

#[test]
fn large_pixels_draw_the_average() {
    // 8 m pixels, 3 m fragments: the expected average, no single fragments
    let r = Region::on_grid(8.0, 0, 0, 64, 64);
    let p = Params::defaults(fragment::SPEC.params)
        .with("distribution", ParamValue::Enum("even".into()));
    let b = run(
        &FragmentScatter,
        &fragment::SPEC,
        &p,
        r,
        &[("height", terrain)],
        None,
    );
    let d = field(&b, "debris");
    let (lo, hi) = d.min_max(0).unwrap();
    assert!(lo > 0.05 && hi < 0.9 && (hi - lo) < 1e-3, "{lo}..{hi}");
    let dep = field(&b, "debris_depth");
    assert!(dep.data().iter().all(|v| *v > 0.0 && *v < 2.0));
}

fn cover_params() -> Params {
    Params::defaults(COVER_SPEC.params).with("spacing", ParamValue::Float(6.0))
}

/// Rule 4 for Plant Cover (its harness check is off because `biome` is a category and the
/// canopy is stamped crowns): the density at 2 m matches the 1 m density box-filtered.
#[test]
fn plant_density_is_coherent_across_resolutions() {
    let ins: &[InputFn] = &[("height", terrain), ("water", left_quarter)];
    let fine = run(
        &PlantCover,
        &COVER_SPEC,
        &cover_params(),
        Region::on_grid(1.0, 0, 0, 512, 512),
        ins,
        None,
    );
    let coarse = run(
        &PlantCover,
        &COVER_SPEC,
        &cover_params(),
        Region::on_grid(2.0, 0, 0, 256, 256),
        ins,
        None,
    );
    let (f, c) = (field(&fine, "density"), field(&coarse, "density"));
    let (fd, cd) = (f.data(), c.data());
    assert_eq!((fd.len(), cd.len()), (512 * 512, 256 * 256));
    let mut sq = 0.0f64;
    for y in 0..256 {
        for x in 0..256 {
            let i = 2 * y * 512 + 2 * x;
            let down = (fd[i] + fd[i + 1] + fd[i + 512] + fd[i + 513]) / 4.0;
            let d = f64::from(down - cd[y * 256 + x]);
            sq += d * d;
        }
    }
    let rms = (sq / (256.0 * 256.0)).sqrt();
    assert!(rms < 0.02, "rms {rms}");
    assert!(cd.iter().any(|v| *v > 0.1));
}

#[test]
fn plant_points_and_canopy_are_identical_across_tile_splits() {
    let whole = Region::on_grid(1.0, 120, 130, 150, 140);
    let ins: &[InputFn] = &[("height", terrain), ("water", left_quarter)];
    assert_tiles_equal(&PlantCover, &COVER_SPEC, &cover_params(), whole, ins);
    let hp = Params::defaults(HABITAT_SPEC.params).with("spacing", ParamValue::Float(6.0));
    assert_tiles_equal(&HabitatLayers, &HABITAT_SPEC, &hp, whole, ins);
    let b = run(&PlantCover, &COVER_SPEC, &cover_params(), whole, ins, None);
    let c = field(&b, "canopy_height");
    assert!(c.data().iter().filter(|v| **v > 5.0).count() > 1000);
    let pts = points(&b);
    assert!(pts.len() > 1000, "{}", pts.len());
    assert!(pts.is_consistent());
}

#[test]
fn species_masks_appear_under_user_keys_and_in_species_outputs() {
    let r = Region::on_grid(1.0, 200, 200, 48, 48);
    let b = run(
        &PlantCover,
        &COVER_SPEC,
        &cover_params(),
        r,
        &[("height", terrain)],
        None,
    );
    let m = b.output("masks").and_then(|d| d.as_masks()).unwrap();
    let species = cover::biome("temperate").unwrap().species();
    assert_eq!(species.len(), 8);
    for (k, s) in species.iter().enumerate() {
        let key = format!("user.species.{}", s.name);
        let a = m.get(&key).unwrap_or_else(|| panic!("no {key}"));
        let o = field(&b, &format!("species_{k}"));
        assert!(a.bits_eq(&o), "{key} differs from species_{k}");
    }
    assert!(m.get("vegetation").is_some() && m.get("trees").is_some());
    let total: f32 = (0..8)
        .map(|k| field(&b, &format!("species_{k}")).data()[100])
        .sum();
    assert!((field(&b, "density").data()[100] - total.min(1.0)).abs() < 1e-6);
    // a preset with fewer species leaves the last outputs at 0
    let p = cover_params().with("biome", ParamValue::Enum("arid".into()));
    let b = run(
        &PlantCover,
        &COVER_SPEC,
        &p,
        r,
        &[("height", terrain)],
        None,
    );
    assert!(field(&b, "species_7").data().iter().all(|v| *v == 0.0));
    // biome: dominant species + 1
    let bio = field(&b, "biome");
    assert!(bio.data().iter().all(|v| v.fract() == 0.0 && *v <= 6.0));
    // habitat layers: user.layer.k and user.species.<name>
    let hp = Params::defaults(HABITAT_SPEC.params);
    let h = run(
        &HabitatLayers,
        &HABITAT_SPEC,
        &hp,
        r,
        &[("height", terrain)],
        None,
    );
    let m = h.output("masks").and_then(|d| d.as_masks()).unwrap();
    for key in [
        "user.species.tree",
        "user.species.shrub",
        "user.species.grass",
        "user.layer.0",
        "user.layer.1",
        "user.layer.2",
        "vegetation",
        "trees",
    ] {
        assert!(m.get(key).is_some(), "{key}");
    }
    assert!(m.get("user.layer.3").is_none());
    assert!(
        m.get("user.layer.0")
            .unwrap()
            .bits_eq(&field(&h, "layer_0"))
    );
}

/// The mean density over the region with one cover input set to 1 everywhere.
fn mean_density(spec: &'static NodeSpec, node: &dyn Node, p: &Params, cover: Option<&str>) -> f32 {
    fn one(r: Region) -> Field {
        Field::filled(FieldKind::Mask, r, 1.0)
    }
    let r = Region::on_grid(1.0, 200, 200, 40, 40);
    let mut ins: Vec<InputFn> = vec![("height", terrain)];
    if let Some(c) = cover {
        ins.push((c, one));
    }
    let b = run(node, spec, p, r, &ins, None);
    let d = field(&b, "density");
    d.data().iter().sum::<f32>() / d.data().len() as f32
}

#[test]
fn density_responds_to_water_snow_sand_and_dead_zone() {
    let cp = cover_params();
    let base = mean_density(&COVER_SPEC, &PlantCover, &cp, None);
    assert!(base > 0.2, "{base}");
    for c in ["water", "snow", "sand", "dead_zone"] {
        let v = mean_density(&COVER_SPEC, &PlantCover, &cp, Some(c));
        assert!(v < 0.01 * base, "plant cover, {c}: {v} vs {base}");
    }
    // habitat layers: the weights scale the effect (water also adds moisture: water effect
    // off, so weight 0 gives the plain result)
    let hp = Params::defaults(HABITAT_SPEC.params).with("water_gain", ParamValue::Float(0.0));
    let base = mean_density(&HABITAT_SPEC, &HabitatLayers, &hp, None);
    for (c, wid) in [
        ("water", "water_weight"),
        ("snow", "snow_weight"),
        ("sand", "sand_weight"),
        ("dead_zone", "dead_zone_weight"),
    ] {
        let full = hp.clone().with(wid, ParamValue::Float(1.0));
        let half = hp.clone().with(wid, ParamValue::Float(0.5));
        let none = hp.clone().with(wid, ParamValue::Float(0.0));
        let vf = mean_density(&HABITAT_SPEC, &HabitatLayers, &full, Some(c));
        let vh = mean_density(&HABITAT_SPEC, &HabitatLayers, &half, Some(c));
        let vn = mean_density(&HABITAT_SPEC, &HabitatLayers, &none, Some(c));
        assert!(vf < 0.01 * base, "{c} full: {vf}");
        assert!(vh > vf && vh < vn, "{c} half: {vh} between {vf} and {vn}");
        assert!(
            (vn - base).abs() < 1e-5 * base.max(1.0),
            "{c} weight 0: {vn} vs {base}"
        );
    }
}

#[test]
fn colder_heights_change_the_species() {
    // boreal species dominate high up in the temperate preset: beech/oak low, pine high
    let e = cover::cover_engine(
        &Params::normalize(COVER_SPEC.params, &cover_params()).unwrap(),
        0,
        0.0,
    )
    .unwrap();
    let mut low = [0.0; 8];
    let mut high = [0.0; 8];
    e.point_densities(13.0 - 6.5 * 0.3, 0.5, 5.0, 1.0, &mut low);
    e.point_densities(13.0 - 6.5 * 1.6, 0.4, 5.0, 1.0, &mut high);
    // oak (0) wins low, pine (2) wins high
    assert!(low[0] > low[2]);
    assert!(high[2] > high[0]);
}

#[test]
fn habitat_table_rules() {
    assert_eq!(cover::table_species(&[]).unwrap().len(), 3);
    let r = |n: &str, l: i64| cover::row(n, l, 5.0, 5.0, 0.5, 0.3, 40.0, 5.0, [0.1; 4]);
    assert!(
        cover::table_species(&[r("a", 0), r("a", 1)]).is_err(),
        "twice"
    );
    assert!(cover::table_species(&[r("Bad Name", 0)]).is_err());
    assert!(cover::table_species(&[r("a.b", 0)]).is_err());
    let five: Vec<Params> = (0..5).map(|i| r(&format!("s{i}"), 2)).collect();
    assert!(cover::table_species(&five).is_err(), "5 in one layer");
    let full: Vec<Params> = (0..16).map(|i| r(&format!("s{i}"), i / 4)).collect();
    assert_eq!(cover::table_species(&full).unwrap().len(), 16);
    let more: Vec<Params> = (0..17).map(|i| r(&format!("s{i}"), i % 4)).collect();
    assert!(cover::table_species(&more).is_err());
}

fn mask_set(r: Region, items: &[(&str, f32)]) -> MaskSet {
    let mut s = MaskSet::default();
    for (k, v) in items {
        s.insert(
            k.to_string(),
            Arc::new(Field::filled(FieldKind::Mask, r, *v)),
        )
        .unwrap();
    }
    s
}

#[test]
fn mask_collector_takes_max_of_masks_and_sum_of_depths() {
    let r = Region::on_grid(1.0, 3, 4, 8, 6);
    let a = mask_set(
        r.expand_px(2),
        &[("snow", 0.3), ("snow_depth", 1.5), ("user.a", 0.2)],
    );
    let b = mask_set(r, &[("snow", 0.7), ("snow_depth", 0.5), ("sand", 0.4)]);
    let c = mask_set(r, &[("snow", 0.1), ("user.a.depth", 2.0), ("user.a", 0.9)]);
    let go = |order: [&MaskSet; 3]| {
        let mut m = MemBackend::new(&COLLECTOR_SPEC, r)
            .input("masks", order[0].clone())
            .input("masks_3", order[1].clone())
            .input("masks_6", order[2].clone());
        m.run(&MaskCollector).unwrap();
        m.output("masks")
            .and_then(|d| d.as_masks())
            .cloned()
            .unwrap()
    };
    let out = go([&a, &b, &c]);
    let at = |k: &str| out.get(k).unwrap().data()[0];
    assert_eq!(at("snow"), 0.7);
    assert_eq!(at("snow_depth"), 2.0);
    assert_eq!(at("sand"), 0.4);
    assert_eq!(at("user.a"), 0.9);
    assert_eq!(at("user.a.depth"), 2.0);
    assert!(out.maps.values().all(|f| f.region == r));
    // any order gives the same bits
    let other = go([&c, &a, &b]);
    for (k, f) in &out.maps {
        assert!(f.bits_eq(other.get(k).unwrap()), "{k}");
    }
    // no input: an empty set
    let mut m = MemBackend::new(&COLLECTOR_SPEC, r);
    m.run(&MaskCollector).unwrap();
    assert!(
        m.output("masks")
            .and_then(|d| d.as_masks())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn mask_split_gives_every_fixed_key_depth_and_a_chosen_key() {
    let r = Region::on_grid(1.0, 0, 0, 4, 4);
    let set = mask_set(
        r,
        &[
            ("snow", 0.5),
            ("snow_depth", 2.0),
            ("sand_depth", 0.25),
            ("user.species.oak", 0.75),
        ],
    );
    let p = Params::defaults(SPLIT_SPEC.params)
        .with("key", ParamValue::Text("user.species.oak".into()));
    let mut b = MemBackend::new(&SPLIT_SPEC, r)
        .with_params(&p)
        .unwrap()
        .input("masks", set.clone());
    b.run(&MaskSplit).unwrap();
    assert_eq!(field(&b, "snow").data()[0], 0.5);
    assert_eq!(field(&b, "snow_depth").kind, FieldKind::Scalar);
    assert_eq!(field(&b, "water").data()[0], 0.0);
    assert_eq!(field(&b, "depth").data()[0], 2.25);
    assert_eq!(field(&b, "selected").data()[0], 0.75);
    for k in terrane_core::maskset::FIXED_KEYS {
        assert!(b.output_field(k).is_some(), "{k}");
    }
    // a half-typed name gives a notice; the other outputs stay
    for half in ["user", "user.", "user.species.", "Bad"] {
        let p = Params::defaults(SPLIT_SPEC.params).with("key", ParamValue::Text(half.into()));
        let mut b = MemBackend::new(&SPLIT_SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("masks", set.clone());
        b.run(&MaskSplit).unwrap();
        let notice = format!("No mask has the name {half}. Selected is empty.");
        assert!(b.warnings().contains(&notice), "{half}");
        assert_eq!(field(&b, "selected").data()[0], 0.0);
        assert_eq!(field(&b, "snow").data()[0], 0.5);
    }
}
