//! The water of the three worlds of the trial (docs/dev/v127/trial) as the shared reader of the
//! resource nodes sees it: people do not live on wide water and do not walk through it, and a
//! river stays a river.
//!
//! By hand: `TRIAL_OUT=/some/folder cargo test --release -p terrane-nodes --test water_trial --
//! --ignored --nocapture`. With `TRIAL_OUT` it also writes pictures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{GraphSnapshot, PortRef};
use terrane_core::project::spec::GraphSpec;
use terrane_core::registry::Registry;
use terrane_pack_resources::land::{self, LandInput};

const RES: u32 = 1024;
/// Water is wide where all cells are wet up to this many cells away.
const WIDE: usize = 4;

#[test]
#[ignore = "builds three worlds; prints numbers for the report"]
fn wide_water_is_no_land() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/dev/v127/trial");
    let out = std::env::var_os("TRIAL_OUT").map(PathBuf::from);
    let mut registry = Registry::new();
    terrane_nodes::register_all(&mut registry);
    let registry = Arc::new(registry);
    let mut shares = Vec::new();
    for name in ["main", "dry", "small"] {
        let text = std::fs::read_to_string(root.join(format!("{name}.tspec"))).unwrap();
        let project = GraphSpec::parse(&text)
            .unwrap()
            .to_project(&registry)
            .unwrap();
        let engine = Engine::new(registry.clone(), Budget::new(8 << 30));
        let region = project.world.grid_region(RES);
        let opts = EvalOpts {
            world: project.world.clone(),
            ..EvalOpts::build(RES)
        };
        let get = |type_id: &str, port: &str| {
            let mut nodes = project.graph.nodes.iter();
            let node = *nodes.find(|(_, n)| n.type_id == type_id).unwrap().0;
            let r = engine.evaluate_full(
                &GraphSnapshot::new(project.graph.clone(), 0),
                &PortRef::new(node, port),
                region,
                &opts,
                &CancelToken::new(),
            );
            r.result.unwrap()
        };
        let Data::Field(height) = get("water.water_bodies", "height") else {
            panic!("no height")
        };
        let Data::Masks(masks) = get("water.water_bodies", "masks") else {
            panic!("no masks")
        };
        let input = LandInput {
            height: &height,
            masks: Some(&masks),
            soil: None,
            rainfall: None,
            snowfall: None,
            temperature: None,
            exposure: None,
            volcanic: None,
            rain_mm: 800.0,
            temp_c: 10.0,
        };
        let l = land::read(&input, &project.world, &|| Ok(())).unwrap();
        let on = |k: &str| land::key_on(Some(&masks), k, region);
        let fresh = on("fresh_water").unwrap();
        let salt = on("salt_water").unwrap_or_else(|| vec![0.0; l.len()]);
        let wet: Vec<bool> = (0..l.len())
            .map(|i| !l.sea[i] && (fresh[i] > 0.5 || salt[i] > 0.5))
            .collect();
        let w = region.w as usize;
        let h = region.h as usize;
        let wide = |i: usize| {
            let (x, y) = (i % w, i / w);
            let ys = y.saturating_sub(WIDE)..=(y + WIDE).min(h - 1);
            wet[i] && {
                ys.flat_map(|v| {
                    (x.saturating_sub(WIDE)..=(x + WIDE).min(w - 1)).map(move |u| v * w + u)
                })
                .all(|j| wet[j])
            }
        };
        let count = |f: &dyn Fn(usize) -> bool| (0..l.len()).filter(|i| f(*i)).count();
        let all = count(&wide);
        let walk = count(&|i| wide(i) && l.land[i]);
        println!(
            "{name:6} wide water {all}, of it land {walk}; wet {} lake {} salt {} stream {}",
            count(&|i| wet[i]),
            count(&|i| l.lake[i]),
            count(&|i| l.salt_lake[i]),
            count(&|i| l.stream[i]),
        );
        shares.push(walk as f64 / all.max(1) as f64);
        let Some(dir) = &out else { continue };
        let img = image::RgbImage::from_fn(region.w, region.h, |x, y| {
            // row 0 of a field is in the south
            let i = ((region.h - 1 - y) * region.w + x) as usize;
            image::Rgb(match i {
                _ if l.sea[i] => [196, 214, 226],
                _ if l.salt_lake[i] => [150, 200, 190],
                _ if l.lake[i] => [150, 190, 222],
                _ if wide(i) => [220, 40, 40],
                _ if l.stream[i] => [40, 90, 170],
                _ => [236, 232, 220],
            })
        });
        img.save(dir.join(format!("water-{name}.png"))).unwrap();
    }
    assert!(shares.iter().all(|s| *s < 0.01), "{shares:?}");
}
