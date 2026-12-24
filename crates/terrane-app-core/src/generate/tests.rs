use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use terrane_core::eval::budget::Budget;
use terrane_core::graph::GraphSnapshot;

use super::*;
use crate::import::{IMPORT_TYPE, defaults, probe_file};
use crate::state::document::Document;

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

fn settings(kind: GenKind, seed: u64) -> GenSettings {
    GenSettings {
        kind,
        seed,
        ..GenSettings::default()
    }
}

/// The node wired into `port` of `node`.
fn source(g: &GraphDoc, node: NodeId, port: &str) -> Option<PortRef> {
    g.edges
        .iter()
        .find(|e| e.to.node == node && e.to.port == port)
        .map(|e| e.from.clone())
}

/// The CPU height of `s` at `res` pixels, with a fresh engine and no cache.
fn cpu_height(s: &GenSettings, reg: &Arc<Registry>, res: u32) -> Vec<u32> {
    let (project, target) = preview_graph(s, reg).unwrap();
    let engine = Engine::new(reg.clone(), Budget::default());
    let opts = EvalOpts {
        world: project.world.clone(),
        bypass_cache: true,
        ..EvalOpts::default()
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let region = project.world.grid_region(res);
    let data = engine
        .evaluate(&snap, &target, region, &opts, &CancelToken::new())
        .unwrap();
    let f = data.as_field().unwrap();
    f.data().iter().map(|v| v.to_bits()).collect()
}

#[test]
fn every_kind_builds_a_valid_wired_document() {
    let reg = registry();
    for kind in GenKind::ALL {
        assert!(kind.available(&reg), "{kind:?}");
        let (project, ids) = starter(&settings(kind, 7), &reg).unwrap();
        let g = &project.graph;
        assert!(g.check(&reg).is_empty(), "{kind:?}: {:?}", g.check(&reg));
        let types: Vec<&str> = ids
            .chain
            .iter()
            .map(|n| g.nodes[n].type_id.as_str())
            .collect();
        assert_eq!(types, kind.node_types(), "{kind:?}");
        let end = *ids.chain.last().unwrap();
        assert_eq!(
            source(g, ids.height_out, "height"),
            Some(PortRef::new(end, "height"))
        );
        let pm = ids.palette_map.unwrap();
        assert_eq!(source(g, pm, "value"), Some(PortRef::new(end, "height")));
        assert_eq!(
            source(g, ids.colour_out.unwrap(), "color"),
            Some(PortRef::new(pm, "color"))
        );
        if ids.chain.len() == 2 {
            let base = source(g, ids.chain[1], kind_input(kind)).unwrap();
            assert_eq!(base, PortRef::new(ids.chain[0], "height"), "{kind:?}");
        }
        let record = generated(&project).unwrap();
        assert_eq!(
            (record.kind, record.seed, record.nodes.clone()),
            (kind, 7, ids.chain.clone())
        );
        for (i, n) in ids.chain.iter().enumerate() {
            assert_eq!(
                g.nodes[n].params.get("seed"),
                Some(&ParamValue::Seed(7 + i as u64))
            );
        }
        let titles: Vec<String> = crate::refine::frames_of(&project.settings)
            .into_iter()
            .map(|f| f.title)
            .collect();
        assert_eq!(titles, [GENERATE_FRAME, "Colour", "Outputs"]);
    }
}

fn kind_input(kind: GenKind) -> &'static str {
    match kind {
        GenKind::Dunes => "height",
        _ => "base",
    }
}

#[test]
fn defaults_match_the_import_command() {
    let s = GenSettings::default();
    assert_eq!(s.size_m, [8192.0, 8192.0]);
    assert_eq!(s.high_m, 800.0);
    let w = s.world();
    assert_eq!(w.height_range, (0.0, 800.0));
    assert_eq!(w.sea_level, 0.0);
    assert_eq!(settings(GenKind::Island, 1).world().sea_level, 80.0);
}

#[test]
fn settings_are_clamped_to_their_ranges() {
    let s = GenSettings {
        kind: GenKind::Hills,
        size_m: [10.0, f64::NAN],
        high_m: 1e9,
        seed: SEED_LIMIT + 3,
    }
    .clamped();
    assert_eq!(s.size_m, [WORLD_EDGE_RANGE_M.0, DEFAULT_WORLD_M]);
    assert_eq!(s.high_m, HIGH_RANGE_M.1);
    assert_eq!(s.seed, 3);
}

#[test]
fn the_same_seed_gives_bit_identical_heights_and_another_seed_does_not() {
    let reg = Arc::new(registry());
    for kind in GenKind::ALL {
        let res = 48;
        let a = cpu_height(&settings(kind, 11), &reg, res);
        let b = cpu_height(&settings(kind, 11), &reg, res);
        assert_eq!(a, b, "{kind:?}: same seed");
        let c = cpu_height(&settings(kind, next_seed(11)), &reg, res);
        assert_ne!(a, c, "{kind:?}: another seed");
    }
}

#[test]
fn every_kind_has_relief_within_the_world_heights() {
    let reg = Arc::new(registry());
    for kind in GenKind::ALL {
        let s = settings(kind, 3);
        let bits = cpu_height(&s, &reg, 48);
        let (lo, hi) = bits
            .iter()
            .map(|b| f32::from_bits(*b))
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let span = hi - lo;
        // visibly 3D: at least a twentieth of the height range between the lowest and highest
        assert!(span > 0.05 * s.high_m as f32, "{kind:?}: span {span}");
        assert!(
            lo > -0.1 * s.high_m as f32 && hi < 1.25 * s.high_m as f32,
            "{kind:?}: {lo}..{hi}"
        );
    }
}

#[test]
fn new_seed_is_a_fixed_walk_that_never_repeats_at_once() {
    let mut seed = FIRST_SEED;
    let mut seen = BTreeSet::new();
    for _ in 0..50 {
        let next = next_seed(seed);
        assert_ne!(next, seed);
        assert!(next < SEED_LIMIT);
        assert_eq!(next, next_seed(seed), "deterministic");
        seen.insert(next);
        seed = next;
    }
    assert!(seen.len() > 45, "a walk, not a short loop");
}

#[test]
fn reseed_sets_every_chain_seed_in_one_undo_step() {
    let reg = registry();
    let (project, ids) = starter(&settings(GenKind::Mountains, 5), &reg).unwrap();
    let mut doc = Document::from_project(project, None);
    let before = doc.project.clone();
    let record = generated(&doc.project).unwrap();
    let tx = reseed(&record, 42);
    assert_eq!(tx.label, RESEED_LABEL);
    let inverse = tx.apply(&mut doc).unwrap();
    for (i, n) in ids.chain.iter().enumerate() {
        let seed = doc.project.graph.nodes[n].params.get("seed").cloned();
        assert_eq!(seed, Some(ParamValue::Seed(42 + i as u64)));
    }
    assert_eq!(generated(&doc.project).unwrap().seed, 42);
    crate::edits::apply_all(&inverse, &mut doc).unwrap();
    assert_eq!(doc.project.graph.nodes, before.graph.nodes);
    assert_eq!(doc.project.settings, before.settings);
}

/// A document with an Import node that has no file: Import -> Blur -> height Output, and the
/// Import's height also into a Palette Map -> colour Output.
fn empty_import_doc() -> (Document, NodeId, NodeId, NodeId, NodeId) {
    let mut p = Project::new("empty import");
    let g = &mut p.graph;
    let import = g.add_node(NodeDoc::new(IMPORT_TYPE));
    let mut blur = NodeDoc::new("basic.blur");
    blur.pos = [NODE_STEP_X, 0.0];
    let blur = g.add_node(blur);
    let height_out = g.add_node(output_node("height", "height", [2.0 * NODE_STEP_X, 0.0]));
    let pm = g.add_node(palette_map_node());
    let colour_out = g.add_node(output_node(
        "color",
        "colour",
        [2.0 * NODE_STEP_X, ROW_STEP_Y],
    ));
    connect(g, import, "height", blur, "height");
    connect(g, blur, "height", height_out, "height");
    connect(g, import, "height", pm, "value");
    connect(g, pm, "color", colour_out, "color");
    (
        Document::from_project(p, None),
        import,
        blur,
        pm,
        height_out,
    )
}

#[test]
fn generate_replaces_an_empty_import_node_and_keeps_the_refine_nodes_wired() {
    let reg = registry();
    let (mut doc, import, blur, pm, height_out) = empty_import_doc();
    let before = doc.project.clone();
    let s = settings(GenKind::Mountains, 9);
    let plan = replace_plan(&doc.project, &reg, import, &s).unwrap();
    assert_eq!(plan.tx.label, UNDO_LABEL);
    let inverse = plan.tx.apply(&mut doc).unwrap();
    let g = &doc.project.graph;
    assert!(!g.nodes.contains_key(&import), "the Import node is gone");
    let end = *plan.chain.last().unwrap();
    assert_eq!(g.nodes[&end].type_id, LANDFORM_TYPE);
    assert_eq!(
        g.nodes[&end].pos, before.graph.nodes[&import].pos,
        "in the Import's place"
    );
    assert_eq!(source(g, blur, "height"), Some(PortRef::new(end, "height")));
    assert_eq!(source(g, pm, "value"), Some(PortRef::new(end, "height")));
    assert_eq!(
        source(g, height_out, "height").map(|p| p.node),
        Some(blur),
        "Output kept"
    );
    assert!(g.check(&reg).is_empty(), "{:?}", g.check(&reg));
    assert_eq!(doc.project.world.height_range, (0.0, 800.0));
    assert_eq!(generated(&doc.project).unwrap().nodes, plan.chain);
    // the Refine chips work on the generated chain: Blur is found there
    let found = crate::refine::existing(g, &reg, end, crate::refine::RefineKind::Blur);
    assert_eq!(found, Some(blur));
    // one undo step brings the Import node and all its wires back
    crate::edits::apply_all(&inverse, &mut doc).unwrap();
    assert_eq!(doc.project.graph.nodes, before.graph.nodes);
    let edges = |g: &GraphDoc| g.edges.iter().cloned().collect::<BTreeSet<Edge>>();
    assert_eq!(edges(&doc.project.graph), edges(&before.graph));
    assert_eq!(doc.project.world, before.world);
    assert_eq!(doc.project.settings, before.settings);
}

#[test]
fn generate_wires_a_free_height_output_when_the_import_fed_nothing() {
    let reg = registry();
    let mut p = Project::new("lonely import");
    let import = p.graph.add_node(NodeDoc::new(IMPORT_TYPE));
    let out = p
        .graph
        .add_node(output_node("height", "height", [NODE_STEP_X, 0.0]));
    let mut doc = Document::from_project(p, None);
    let plan = replace_plan(&doc.project, &reg, import, &settings(GenKind::Hills, 1)).unwrap();
    plan.tx.apply(&mut doc).unwrap();
    let end = *plan.chain.last().unwrap();
    assert_eq!(
        source(&doc.project.graph, out, "height"),
        Some(PortRef::new(end, "height"))
    );
}

#[test]
fn the_save_target_follows_refine_nodes_to_the_height_output() {
    let reg = registry();
    let (mut doc, import, blur, _, _) = empty_import_doc();
    let plan = replace_plan(&doc.project, &reg, import, &settings(GenKind::Hills, 1)).unwrap();
    plan.tx.apply(&mut doc).unwrap();
    let record = generated(&doc.project).unwrap();
    let target = save_target(&doc.project.graph, &reg, &record).unwrap();
    assert_eq!(target, PortRef::new(blur, "height"));
}

#[test]
fn a_saved_heightmap_imports_again_with_the_same_world_and_heights() {
    let reg = Arc::new(registry());
    let (project, ids) = starter(&settings(GenKind::Hills, 4), &reg).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(save_name(&generated(&project).unwrap()));
    assert!(path.ends_with("hills-4.png"));
    let engine = Arc::new(Engine::new(reg.clone(), Budget::default()));
    let opts = EvalOpts {
        world: project.world.clone(),
        ..EvalOpts::default()
    };
    let target = PortRef::new(*ids.chain.last().unwrap(), "height");
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let job = save_heightmap(&engine, snap, target, opts, &path).unwrap();
    let saved = job.wait(Duration::from_secs(120)).unwrap().unwrap();
    assert_eq!(saved.size_px, [1024, 1024], "8192 m at 8 m per pixel");
    assert_eq!(saved.range_m, [0.0, 800.0]);
    let facts = probe_file(&path).unwrap();
    assert_eq!((facts.size_px, facts.bits), ([1024, 1024], Some(16)));
    let d = defaults(&facts);
    assert_eq!(d.world_size_m, [8192.0, 8192.0]);
    assert_eq!((d.low_m, d.high_m), (0.0, 800.0));
}

#[test]
fn save_resolution_follows_the_world_at_the_import_pixel_size() {
    let mut w = GenSettings::default().world();
    assert_eq!(save_resolution(&w), 1024);
    w.rect.max = glam::DVec2::new(65536.0, 1024.0);
    assert_eq!(save_resolution(&w), MAX_SAVE_PX);
    w.rect.max = glam::DVec2::new(1024.0, 1024.0);
    assert_eq!(save_resolution(&w), MIN_SAVE_PX);
}

#[test]
fn a_missing_pack_is_a_clear_error() {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let empty = Registry::new();
    let err = starter(&settings(GenKind::Dunes, 1), &empty).unwrap_err();
    assert!(err.contains("Dunes") && err.contains(NOISE_TYPE), "{err}");
    assert!(starter(&settings(GenKind::Dunes, 1), &reg).is_ok());
}

#[test]
fn the_thumbnail_is_brighter_where_the_ground_is_higher() {
    let mut f = Field::new(
        terrane_core::field::FieldKind::Height,
        terrane_core::region::Region::on_grid(1.0, 0, 0, 4, 1),
    );
    f.data_mut().copy_from_slice(&[0.0, 0.0, 100.0, 100.0]);
    let grey = shaded_thumbnail(&f, (0.0, 100.0));
    assert_eq!(grey.len(), 4);
    assert!(grey[3] > grey[0]);
}
