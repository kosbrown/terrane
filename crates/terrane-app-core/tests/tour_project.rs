//! The project of the tour of all nodes (`assets/tour/`): it opens without a warning, has a node
//! of every type of the tour, and each step has something to show. Every node of the tour runs
//! with finite values, "Before" and "After" are not the same picture, and each try value of the
//! guide pages is a legal value that changes the node.
//!
//! The quick test runs at 256 px. The ignored test runs at 1024 px, the size of the preview in
//! the app, and prints a line for each node (time, change against "Before", change by each try
//! value):
//!
//! ```sh
//! cargo test -p terrane-app-core --test tour_project -- --ignored --nocapture
//! ```
//!
//! `TOUR_ONLY=basic.blur,water.river_channel` picks node types.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use terrane_app_core::guide::chains::Chains;
use terrane_app_core::guide::pages::{self, NodeDocs};
use terrane_app_core::guide::tour::{self, Tour};
use terrane_app_core::wiring::Wiring;
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::Unit;
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Memory budget of the evaluation engine.
const BUDGET_BYTES: u64 = 3 << 30;
/// Resolution of the preview (its default in the app).
const PREVIEW_RES: u32 = 1024;
/// Simulation resolution of the preview (its default in the app).
const SIM_RES: u32 = 1024;
/// A pixel that differs less than this (in the unit of the field) has not changed.
const SAME: f32 = 1e-4;
/// The quick test may take this long on a slow machine, in seconds.
const TIME_LIMIT_S: f64 = 300.0;

/// Settings that are the size of a shape in a picture. The shape must be at least 2 pixels.
const SIZES: [&str; 9] = [
    "width",
    "berm_width",
    "scale",
    "radius",
    "tile_size",
    "spacing",
    "crevasse_spacing",
    "plate_size",
    "streak_spacing",
];

/// Nodes that give out what comes in: a point on a wire, a name for a wire, one of more inputs,
/// and a file.
const PASSES: [&str; 4] = [
    "basic.wire_point",
    "basic.send",
    "basic.switch",
    "basic.output",
];

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/tour")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

/// The project, with the path of its picture as the app makes it.
fn project() -> Project {
    let loaded = Project::load(&dir().join(&Tour::builtin().project)).unwrap();
    assert!(
        loaded.report.warnings.is_empty(),
        "{:?}",
        loaded.report.warnings
    );
    let mut p = loaded.project;
    for n in p.graph.nodes.values_mut() {
        if let Some(ParamValue::FilePath(f)) = n.params.get("file").cloned() {
            let full = dir().join(f);
            assert!(full.is_file(), "{}", full.display());
            let full = ParamValue::FilePath(full.display().to_string());
            n.params.set("file", full);
        }
    }
    p
}

struct Runner {
    reg: Arc<Registry>,
    doc: Project,
    exec: ParallelExecutor,
    opts: EvalOpts,
    res: u32,
}

impl Runner {
    fn new(res: u32) -> Self {
        let (reg, doc) = (registry(), project());
        let budget = Budget::new(BUDGET_BYTES);
        let opts = EvalOpts {
            world: doc.world.clone(),
            resources: doc.resource_table(),
            preview_sim_res: Some(SIM_RES),
            ..EvalOpts::default()
        };
        Runner {
            exec: ParallelExecutor::new(Arc::new(Engine::new(reg.clone(), budget))),
            reg,
            doc,
            opts,
            res,
        }
    }

    /// The resolution for a node: small shapes ("Go closer") need the size of the preview.
    fn res_of(&self, type_id: &str) -> u32 {
        let small = Tour::builtin().closer.contains_key(type_id);
        if small { PREVIEW_RES } else { self.res }
    }

    fn port(&self, g: &GraphDoc, port: &PortRef, res: u32) -> Result<Data, String> {
        let out = tiled::evaluate(
            &self.exec,
            &GraphSnapshot::new(g.clone(), 0),
            port,
            self.doc.world.grid_region(res),
            &self.opts,
            &TiledOpts::default(),
            &CancelToken::new(),
        );
        out.result
            .map_err(|e| format!("{port:?}: {e:?} {:?}", out.report.status.get(&port.node)))
    }

    /// Every output of a node.
    fn outputs(&self, g: &GraphDoc, id: NodeId) -> Result<Vec<Data>, String> {
        let spec = self.reg.spec(&g.nodes[&id].type_id).unwrap();
        let res = self.res_of(spec.type_id);
        let port = |o: &str| self.port(g, &PortRef::new(id, o), res);
        spec.outputs.iter().map(|o| port(o.id)).collect()
    }

    /// The node of a tour step: (errors, a line about it).
    fn step(&self, type_id: &str) -> (Vec<String>, String) {
        let g = &self.doc.graph;
        let mut errors = Vec::new();
        let Some((id, node)) = tour::node_of(g, type_id) else {
            return (
                vec![format!("{type_id}: not in the project")],
                String::new(),
            );
        };
        let spec = self.reg.spec(type_id).unwrap();
        let t0 = Instant::now();
        let shown = Tour::builtin().output_of(g, &self.reg, id);
        let shown = shown.map(|p| p.port);
        let of_try = Tour::builtin().output_of_try(g, &self.reg, id);
        let of_try = of_try.map(|p| p.port);
        let now = match self.outputs(g, id) {
            Ok(o) => o,
            Err(e) => return (vec![format!("{type_id}: {e}")], String::new()),
        };
        let mut line = format!("{type_id} [{}] {:.1} s", id.0, t0.elapsed().as_secs_f64());
        for d in &now {
            if !finite(d) {
                errors.push(format!("{type_id}: a value is not finite"));
            }
        }
        if let (Some(from), Some(o)) = (tour::before(g, &self.reg, id), shown.as_ref()) {
            let at = spec.outputs.iter().position(|x| x.id == *o).unwrap();
            match self.port(g, &from, self.res_of(type_id)) {
                Ok(b) => {
                    let (changed, text) = change(&b, &now[at]);
                    line += &format!("; before: {text}");
                    if !changed && !PASSES.contains(&type_id) {
                        errors.push(format!("{type_id}: Before and After are the same"));
                    }
                }
                Err(e) => errors.push(format!("{type_id}: before: {e}")),
            }
        }
        let page = pages::page(spec, &self.reg, Chains::builtin(), NodeDocs::builtin());
        for t in page.main_settings.iter().flat_map(|l| &l.tries) {
            let (first, value) = &t.set[0];
            let name = format!("try {first} = {}", t.label);
            let old = value_now(node.params.get(first), spec.param(first).unwrap());
            if old == *value {
                errors.push(format!(
                    "{type_id}: {name}: the tour has this value already"
                ));
            }
            let mut now_set = Params::defaults(spec.params);
            for (setting, v) in node.params.iter() {
                now_set.set(setting, v.clone());
            }
            if t.hidden(&spec.params.iter().collect::<Vec<_>>(), now_set) {
                errors.push(format!(
                    "{type_id}: {name}: the setting is hidden in the tour"
                ));
            }
            let mut tried = g.clone();
            let params = &mut tried.nodes.get_mut(&id).unwrap().params;
            for (setting, v) in &t.set {
                params.set(*setting, v.clone());
            }
            let t0 = Instant::now();
            match self.outputs(&tried, id) {
                Ok(after) => {
                    let all: Vec<(bool, String)> =
                        now.iter().zip(&after).map(|(a, b)| change(a, b)).collect();
                    // Output changes its files and Camera View its picture, not a result
                    let writes = ["basic.output", "render.camera_view"].contains(&type_id);
                    if !writes && !all.iter().any(|(c, _)| *c) {
                        errors.push(format!("{type_id}: {name}: nothing changes"));
                    }
                    let s = t0.elapsed().as_secs_f64();
                    let of_shown = (of_try.as_ref())
                        .and_then(|o| spec.outputs.iter().position(|x| x.id == *o));
                    let text = of_shown.map_or("", |i| all[i].1.as_str());
                    let seen = of_shown.is_none_or(|i| all[i].0);
                    if !writes && !seen {
                        errors.push(format!("{type_id}: {name}: the view does not change"));
                    }
                    line += &format!("; {name}: {text} ({s:.1} s)");
                }
                Err(e) => errors.push(format!("{type_id}: {name}: {e}")),
            }
        }
        (errors, line)
    }

    fn all(&self) -> Vec<String> {
        let only = std::env::var("TOUR_ONLY").unwrap_or_default();
        let mut errors = Vec::new();
        for t in Tour::builtin().nodes() {
            if !only.is_empty() && !only.split(',').any(|o| o == t) {
                continue;
            }
            let (e, line) = self.step(t);
            eprintln!("{line}");
            for e in &e {
                eprintln!("  ERROR {e}");
            }
            errors.extend(e);
        }
        errors
    }
}

fn value_now(v: Option<&ParamValue>, p: &ParamSpec) -> ParamValue {
    v.cloned().unwrap_or_else(|| p.default_value())
}

fn finite(d: &Data) -> bool {
    match d {
        Data::Field(f) => f.data().iter().all(|v| v.is_finite()),
        Data::Masks(m) => (m.maps.values()).all(|f| f.data().iter().all(|v| v.is_finite())),
        _ => true,
    }
}

/// Whether `b` differs from `a`, and how much: the part of the values that changed with the
/// mean and the largest change.
fn change(a: &Data, b: &Data) -> (bool, String) {
    let (Data::Field(x), Data::Field(y)) = (a, b) else {
        let changed = a != b;
        return (changed, format!("changed: {changed}"));
    };
    if x.kind != y.kind || x.data().len() != y.data().len() {
        return (true, format!("{:?} to {:?}", x.kind, y.kind));
    }
    let diff = x.data().iter().zip(y.data()).map(|(p, q)| q - p);
    let (mut count, mut sum, mut max) = (0usize, 0.0f64, 0.0f32);
    for d in diff {
        count += usize::from(d.abs() > SAME);
        sum += f64::from(d);
        if d.abs() > max.abs() {
            max = d;
        }
    }
    let n = x.data().len().max(1) as f64;
    let share = 100.0 * count as f64 / n;
    let text = format!("{share:.1} % changed, mean {:.3}, max {max:.3}", sum / n);
    (count > 0, text)
}

#[test]
fn the_project_fits_the_program_and_has_every_node_of_the_tour() {
    let (reg, doc, tour) = (registry(), project(), Tour::builtin());
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let mut errors = Vec::new();
    for t in tour.nodes() {
        let Some((id, n)) = tour::node_of(&doc.graph, t) else {
            errors.push(format!("{t}: not in assets/tour/{}", tour.project));
            continue;
        };
        if n.note.as_deref().is_none_or(|n| n.trim().is_empty()) {
            errors.push(format!("{t}: node {} has no note", id.0));
        }
    }
    // no card of the tour has the line "Missing: ..." under it
    let wiring = Wiring::new(&doc.graph, &reg);
    for (id, n) in &doc.graph.nodes {
        let needs: Vec<&str> = wiring.needs(*id).iter().map(|i| i.label).collect();
        if !needs.is_empty() || wiring.missing_content(*id).is_some() {
            errors.push(format!("{}: node {} misses {needs:?}", n.type_id, id.0));
        }
    }
    for t in tour
        .closer
        .keys()
        .chain(tour.show.keys())
        .chain(tour.try_show.keys())
        .chain(tour.ground.keys())
    {
        if tour.index_of(t).is_none() {
            errors.push(format!(
                "closer, show, try_show or ground: {t} is not in the tour"
            ));
        }
    }
    let outputs = tour.show.iter().chain(&tour.try_show);
    for (t, output) in outputs {
        let spec = reg.spec(t).unwrap();
        if !spec.outputs.iter().any(|o| o.id == output.as_str()) {
            errors.push(format!("show or try_show: {t} has no output {output}"));
        }
    }
    // a page that says "Go closer" has the button
    for t in tour.nodes() {
        let look = NodeDocs::builtin().section(t);
        let look = look.and_then(|d| d.text.as_ref()?.look.as_deref());
        if look.is_some_and(|l| l.starts_with("Go closer")) && !tour.closer.contains_key(t) {
            errors.push(format!("closer: {t} says \"Go closer\" and has no place"));
        }
    }
    // lines and points have a ground below them
    for t in tour.nodes() {
        let node = tour::node_of(&doc.graph, t);
        let Some((id, out)) =
            node.and_then(|(id, _)| Some((id, tour.output_of(&doc.graph, &reg, id)?)))
        else {
            continue;
        };
        let kind = reg
            .spec(t)
            .unwrap()
            .outputs
            .iter()
            .find(|o| o.id == out.port);
        let lines = kind.is_some_and(|o| matches!(o.kind, PortKind::Path | PortKind::Points));
        if lines && tour.ground_of(&doc.graph, &reg, id, &out).is_none() {
            errors.push(format!("ground: {t} has lines and no height below them"));
        }
    }
    for (t, o) in &tour.show {
        if reg.spec(t).is_none_or(|s| s.output(o).is_none()) {
            errors.push(format!("show: {t} has no output {o}"));
        }
    }
    let frames = doc.settings["graph.frames"].as_array().unwrap();
    let framed: usize = (frames.iter())
        .map(|f| f["nodes"].as_array().map_or(0, Vec::len))
        .sum();
    assert_eq!(
        framed,
        doc.graph.nodes.len(),
        "a node is outside the frames"
    );
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// A size of 2 pixels or less does not show, so its settings seem to do nothing.
#[test]
fn a_size_setting_is_at_least_two_pixels_of_the_resolution_of_its_node() {
    let (reg, doc) = (registry(), project());
    let world = doc.world.rect.max[0] - doc.world.rect.min[0];
    let mut errors = Vec::new();
    for (id, n) in &doc.graph.nodes {
        // the plants are points: their distance is not a shape in a picture
        let (Some(res), false) = (n.override_res, n.type_id.starts_with("life.")) else {
            continue;
        };
        let pixel = world / f64::from(res);
        for size in SIZES {
            let Some(p) = reg.spec(&n.type_id).unwrap().param(size) else {
                continue;
            };
            let metres = matches!(
                p.kind,
                ParamKind::Float {
                    unit: Unit::Metres,
                    ..
                }
            );
            let (ParamValue::Float(v), true) = (value_now(n.params.get(size), p), metres) else {
                continue;
            };
            if v < 2.0 * pixel {
                errors.push(format!(
                    "node {} ({}): {size} is {v} m, a pixel is {pixel} m",
                    id.0, n.type_id
                ));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// Save As writes the strokes of a drawn node too: the user keeps a copy of the tour.
#[test]
fn a_saved_copy_keeps_the_strokes() {
    let p = project();
    assert!(!p.resources.is_empty(), "the tour has drawn nodes");
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("copy.terrane");
    p.save(&file).unwrap();
    let copy = Project::load(&file).unwrap();
    assert!(
        copy.report.warnings.is_empty(),
        "{:?}",
        copy.report.warnings
    );
    let strokes = |p: &Project| {
        let layers = p.resources.ids().into_iter();
        layers
            .map(|id| format!("{:?}", p.resources.get(id)))
            .collect::<Vec<_>>()
    };
    assert_eq!(strokes(&copy.project), strokes(&p));
    assert_eq!(copy.project.graph, p.graph);
}

/// Nodes of 1.2.7 without results yet: their steps run, but a try value changes nothing. Take a
/// node off this list as soon as it has results. The list must be empty before the release.
const UNFINISHED: [&str; 4] = [
    "resources.mineral_deposits:",
    "resources.natural_ways:",
    "resources.resource_map:",
    "resources.settlements:",
];

#[test]
fn every_node_runs_and_every_try_value_changes_it() {
    let t0 = Instant::now();
    let mut errors = Runner::new(256).all();
    errors.retain(|e| !(e.contains(": try ") && UNFINISHED.iter().any(|t| e.starts_with(t))));
    let s = t0.elapsed().as_secs_f64();
    eprintln!("all steps: {s:.0} s");
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert!(s < TIME_LIMIT_S, "{s:.0} s; at most {TIME_LIMIT_S} s");
}

#[test]
#[ignore = "runs every node of the tour at 1024 px; see the module docs"]
fn every_node_runs_at_the_size_of_the_preview() {
    let errors = Runner::new(PREVIEW_RES).all();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
