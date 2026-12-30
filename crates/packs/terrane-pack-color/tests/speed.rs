//! Speed figures of the color nodes (plan 2.3 rule 11) for the docs page and the handoff note:
//! best of 3 single-thread `eval` runs on 1024 x 1024 pixels of 16 m, in ns per pixel.
//! Ignored by default (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-color --test speed -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_color::{
    color_layers, lava_tint, lookup_map, palette_map, photo_gradient, water_tint,
};

const N: u32 = 1024;

fn region() -> Region {
    Region::on_grid(16.0, 33, 21, N, N)
}

fn height(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (fx, fy) = (x as f32 * 0.013, y as f32 * 0.011);
        1500.0 + 900.0 * (fx - fx.floor() - 0.5).abs() + 600.0 * (fy - fy.floor() - 0.5).abs()
    })
}

fn color(r: Region, k: u32) -> Field {
    Field::from_fn(FieldKind::Color, r, |x, y, c| {
        if c == 3 {
            1.0
        } else {
            ((x * (3 + k) + y * (5 + c as u32)) % 97) as f32 / 97.0
        }
    })
}

fn time(node: &dyn Node, make: impl Fn() -> MemBackend) -> f64 {
    let pool = EvalPool::new("speed", 1, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut b = make();
        let t = Instant::now();
        pool.install(|| b.run(node).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / (N * N) as f64
}

fn with(p: Params, set: &[(&str, ParamValue)]) -> Params {
    set.iter().fold(p, |p, (k, v)| p.with(*k, v.clone()))
}

#[test]
#[ignore]
fn speed_table() {
    let r = region();
    let e = |s: &str| ParamValue::Enum(s.into());
    let coarse = height(Region::on_grid(64.0, 0, 0, 256, 256));
    let pm = |set: &[(&str, ParamValue)]| {
        let p = with(Params::defaults(palette_map::SPEC.params), set);
        let natural = p.choice("mode").unwrap() == "natural";
        let h = height(if natural { r.expand_px(1) } else { r });
        let c = coarse.clone();
        time(&palette_map::PaletteMap, move || {
            MemBackend::new(&palette_map::SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("value", h.clone())
                .input("flow", Field::filled(FieldKind::Mask, r, 0.1))
                .coarse_input("value", c.clone())
        })
    };
    println!("Palette Map gradient: {:.1} ns/px", pm(&[]));
    println!(
        "Palette Map gradient, palette: {:.1} ns/px",
        pm(&[(
            "palette",
            ParamValue::PaletteRef(Some("gen.temperate-forest.granite.05".into()))
        )])
    );
    println!(
        "Palette Map natural: {:.1} ns/px",
        pm(&[("mode", e("natural"))])
    );
    let lp = Params::defaults(lookup_map::SPEC.params);
    let h = height(r);
    println!(
        "Lookup Map: {:.1} ns/px",
        time(&lookup_map::LookupMap, || {
            MemBackend::new(&lookup_map::SPEC, r)
                .with_params(&lp)
                .unwrap()
                .input("x", h.clone())
                .input("y", h.clone())
                .coarse_input("x", coarse.clone())
                .coarse_input("y", coarse.clone())
        })
    );
    for n in [2usize, 16] {
        let list = ParamValue::List(
            (0..n)
                .map(|i| {
                    Params::defaults(color_layers::ITEM)
                        .with("blend", e(color_layers::BLEND_OPTIONS[i % 10].0))
                        .with("opacity", ParamValue::Float(0.7))
                })
                .collect(),
        );
        let p = Params::defaults(color_layers::SPEC.params).with("layers", list);
        let layers: Vec<Field> = (0..n as u32).map(|k| color(r, k)).collect();
        let base = color(r, 99);
        let mask = Field::filled(FieldKind::Mask, r, 0.5);
        let ns = time(&color_layers::ColorLayers, || {
            let mut b = MemBackend::new(&color_layers::SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("base", base.clone());
            for l in &layers {
                b = b
                    .input("layers", l.clone())
                    .input("layer_masks", mask.clone());
            }
            b
        });
        println!("Color Layers, {n} layers: {ns:.1} ns/px");
    }
    let pp = Params::defaults(photo_gradient::SPEC.params);
    let img = color(Region::on_grid(64.0, 0, 0, 256, 256), 1);
    println!(
        "Photo Gradient (image input, 256 x 256 context): {:.1} ns/px",
        time(&photo_gradient::PhotoGradient, || {
            MemBackend::new(&photo_gradient::SPEC, r)
                .with_params(&pp)
                .unwrap()
                .input("value", h.clone())
                .input("image", color(r, 1))
                .coarse_input("image", img.clone())
                .coarse_input("value", coarse.clone())
        })
    );
    let wp = Params::defaults(water_tint::SPEC.params);
    let depth = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 0.02 - 5.0);
    println!(
        "Water Tint (80 % water): {:.1} ns/px",
        time(&water_tint::WaterTint, || {
            MemBackend::new(&water_tint::SPEC, r)
                .with_params(&wp)
                .unwrap()
                .input("color", color(r, 2))
                .input("water_depth", depth.clone())
        })
    );
    for cracks in [0.0, 1.0] {
        let p = Params::defaults(lava_tint::SPEC.params).with("cracks", ParamValue::Float(cracks));
        let ns = time(&lava_tint::LavaTint, || {
            MemBackend::new(&lava_tint::SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("color", color(r, 2))
                .input("lava", Field::filled(FieldKind::Mask, r, 1.0))
                .input("heat", Field::filled(FieldKind::Mask, r, 0.6))
        });
        println!("Lava Tint, Cracks {cracks} (100 % lava): {ns:.1} ns/px");
    }
}
