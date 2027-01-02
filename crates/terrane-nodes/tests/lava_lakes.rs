//! Lava Flow and then Water Bodies: lava ends at the water of the lakes, with no dry pit beside
//! or below it, and the crater of the volcano stays as it is. The nodes run through the engine,
//! so a picture finer than the simulation reads its inputs from a finer picture.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{GraphSnapshot, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::project::spec::GraphSpec;
use terrane_core::registry::Registry;

/// A volcano with two lakes on its sides, in a plain with flat lakes. `BASE` is the height of the
/// plain.
const SCENE: &str = "terrane-spec 1
name \"lava and lakes\"
world rect 0 0 16384 16384
world height -1000 2600
world sea 0
world seed 0

ground: basic.noise
  seed = 4
  period = 9000.0
  amplitude = AMPLITUDE
  base = BASE

volcano: landform.volcano
  shape = steep_cone
  size = 5200.0
  natural_height = false
  height = 1700.0
  seed = 3

h1: landform.landform
  kind = impact
  size = 2400.0
  height = 420.0
  base_level = 0.0
  mode = add
  placement = {\"rotate_deg\":0.0,\"scale\":[1.0,1.0],\"translate\":[2300.0,-2300.0]}

h2: landform.landform
  kind = impact
  size = 700.0
  height = 120.0
  base_level = 0.0
  mode = add
  placement = {\"rotate_deg\":0.0,\"scale\":[1.0,1.0],\"translate\":[-1900.0,1900.0]}

lava: landform.lava_flow
  flows = 10
  length = 9000.0
  runny = 0.8

sea: water.water_bodies

ground.height -> volcano.base
volcano.height -> h1.base
h1.height -> h2.base
h2.height -> lava.height
volcano.crater -> lava.vents
lava.height -> sea.height
lava.lava -> sea.lava
";

struct Scene {
    project: Project,
    engine: Engine,
}

impl Scene {
    fn new(
        base: f64,
        amplitude: f64,
        lava: &[(&str, ParamValue)],
        water: &[(&str, ParamValue)],
    ) -> Self {
        let text = SCENE
            .replace("BASE", &format!("{base:?}"))
            .replace("AMPLITUDE", &format!("{amplitude:?}"));
        Scene::of(&text, lava, water)
    }

    fn of(text: &str, lava: &[(&str, ParamValue)], water: &[(&str, ParamValue)]) -> Self {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let reg = Arc::new(reg);
        let mut project = GraphSpec::parse(text).unwrap().to_project(&reg).unwrap();
        for (ty, set) in [("landform.lava_flow", lava), ("water.water_bodies", water)] {
            let (_, node) = (project.graph.nodes.iter_mut())
                .find(|(_, n)| n.type_id == ty)
                .unwrap();
            for (id, v) in set {
                node.params.set(*id, v.clone());
            }
        }
        Scene {
            project,
            engine: Engine::new(reg, Budget::new(2 << 30)),
        }
    }

    /// An output at `res` pixels across, with a simulation of `sim` pixels.
    fn get(&self, type_id: &str, port: &str, res: u32, sim: u32) -> Vec<f32> {
        let p = &self.project;
        let node = *p
            .graph
            .nodes
            .iter()
            .find(|(_, n)| n.type_id == type_id)
            .unwrap()
            .0;
        let opts = EvalOpts {
            world: p.world.clone(),
            ..EvalOpts::build(sim)
        };
        let out = self.engine.evaluate_full(
            &GraphSnapshot::new(p.graph.clone(), 0),
            &PortRef::new(node, port),
            p.world.grid_region(res),
            &opts,
            &CancelToken::new(),
        );
        let Data::Field(f) = out.result.unwrap() else {
            panic!("{port} is no field")
        };
        assert!(f.data().iter().all(|v| v.is_finite()));
        f.data().to_vec()
    }

    fn look(&self, res: u32, sim: u32) -> Look {
        let (lava, water) = ("landform.lava_flow", "water.water_bodies");
        Look {
            n: res as usize,
            height: self.get(lava, "height", res, sim),
            lava: self.get(lava, "lava", res, sim),
            lake: self.get(water, "lakes", res, sim),
            surface: self.get(water, "water_surface", res, sim),
        }
    }
}

struct Look {
    n: usize,
    height: Vec<f32>,
    lava: Vec<f32>,
    lake: Vec<f32>,
    surface: Vec<f32>,
}

impl Look {
    fn around(&self, i: usize, m: usize) -> impl Iterator<Item = usize> + '_ {
        let (x, y) = (i % self.n, i / self.n);
        let range = move |v: usize| v.saturating_sub(m)..(v + m + 1).min(self.n);
        range(y).flat_map(move |y| range(x).map(move |x| y * self.n + x))
    }

    /// How far lava pixel `i` lies below the lake water right beside it (m); 0 when it does not.
    fn below(&self, i: usize) -> f32 {
        if self.lava[i] <= 0.0 || self.lake[i] > 0.0 {
            return 0.0;
        }
        (self.around(i, 1))
            .filter(|j| self.lake[*j] > 0.0)
            .map(|j| self.surface[j] - self.height[i])
            .fold(0.0, f32::max)
    }

    /// Pixels with lava and lake water, and the pixels of lava more than `step` metres below the
    /// water beside them.
    fn faults(&self, step: f32) -> (usize, usize) {
        let all = 0..self.lava.len();
        let both = |i: &usize| self.lava[*i] > 0.0 && self.lake[*i] > 0.0;
        (
            all.clone().filter(both).count(),
            all.filter(|i| self.below(*i) > step).count(),
        )
    }

    /// The pixels where lava and a lake touch.
    fn shore(&self) -> usize {
        (0..self.lava.len())
            .filter(|i| self.lava[*i] > 0.5 && self.around(*i, 2).any(|j| self.lake[j] > 0.0))
            .count()
    }
}

fn set(id: &str, v: f64) -> Vec<(&str, ParamValue)> {
    vec![(id, ParamValue::Float(v))]
}

#[test]
fn no_lava_lies_in_a_lake_or_below_the_water_beside_it() {
    // lakes only, and the sea with lakes
    for (base, amplitude) in [(260.0, 30.0), (40.0, 160.0)] {
        for sim in [256, 512] {
            let l = Scene::new(base, amplitude, &[], &[]).look(sim, sim);
            assert!(l.shore() > 20, "{base} {sim}: {}", l.shore());
            assert_eq!(l.faults(0.01), (0, 0), "{base} {sim}");
        }
    }
    // the old way
    let off = [("stop_at_sea", ParamValue::Bool(false))];
    let (_, pits) = Scene::new(260.0, 30.0, &off, &[])
        .look(512, 512)
        .faults(5.0);
    assert!(pits > 50, "{pits}");
}

#[test]
fn a_finer_picture_has_no_dry_pit() {
    for k in [2, 4] {
        let l = Scene::new(260.0, 30.0, &[], &[]).look(256 * k, 256);
        // at most the edge of the shore: one pixel of the simulation, and a small step
        let wrong = (0..l.lava.len())
            .filter(|i| l.lava[*i] > 0.0 && l.lake[*i] > 0.0)
            .filter(|i| l.around(*i, k as usize).all(|j| l.lake[j] > 0.0))
            .count();
        let (_, low) = l.faults(2.0);
        assert!(
            l.shore() > 40 && wrong == 0 && low <= 4,
            "{k}: {wrong} {low}"
        );
    }
}

#[test]
fn ropes_do_not_change_the_level_of_the_lakes() {
    let run = |v: f64| Scene::new(260.0, 30.0, &set("roughness", v), &[]).look(512, 512);
    let smooth = run(0.0);
    for l in [run(0.5), run(1.0)] {
        let mut both = 0;
        for i in 0..l.lake.len() {
            if l.lake[i] > 0.0 && smooth.lake[i] > 0.0 {
                both += 1;
                assert_eq!(l.surface[i].to_bits(), smooth.surface[i].to_bits());
            }
        }
        assert!(both > 1000);
    }
}

#[test]
fn the_crater_with_the_vent_stays_as_it_is() {
    let off = [("stop_at_sea", ParamValue::Bool(false))];
    let (new, old) = (
        Scene::new(260.0, 30.0, &[], &[]).look(512, 512),
        Scene::new(260.0, 30.0, &off, &[]).look(512, 512),
    );
    let mut lava = 0;
    for i in new.around(256 * 512 + 256, 12) {
        lava += usize::from(new.lava[i] > 0.5);
        assert_eq!(new.lava[i].to_bits(), old.lava[i].to_bits());
        assert_eq!(new.height[i].to_bits(), old.height[i].to_bits());
        assert_eq!((new.lake[i], old.lake[i]), (0.0, 0.0));
    }
    assert!(lava > 20, "{lava}");
}

#[test]
fn no_lava_lies_below_the_water_of_a_crater() {
    let text = (SCENE.replace("BASE", "260.0")).replace("AMPLITUDE", "30.0");
    let caldera = text.replace("steep_cone", "caldera");
    let no_wire = caldera.replace("volcano.crater -> lava.vents\n", "");
    let empty = set("crater_lake", 0.0);
    for (text, lava) in [(&no_wire, &vec![]), (&text, &empty), (&caldera, &empty)] {
        let l = Scene::of(text, lava, &[]).look(512, 512);
        // the crater has water
        assert!(l.lake[256 * 512 + 256] > 0.0);
        assert_eq!(l.faults(0.01), (0, 0));
    }
    // the old way: a flow lies deep in the crater
    let off = [("stop_at_sea", ParamValue::Bool(false))];
    let (_, pits) = Scene::of(&no_wire, &off, &[]).look(512, 512).faults(500.0);
    assert!(pits > 50, "{pits}");
}

#[test]
fn other_settings_of_water_bodies_give_finite_maps() {
    let point = vec![("flood", ParamValue::Enum("point".into()))];
    let level = vec![
        ("flood", ParamValue::Enum("level".into())),
        ("flood_level", ParamValue::Float(300.0)),
    ];
    for water in [set("min_area", 1.0), point, level] {
        Scene::new(260.0, 30.0, &[], &water).look(256, 256);
    }
}
