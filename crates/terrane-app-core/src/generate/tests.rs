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

/// The newest generated chain of a document.
fn generated(project: &Project) -> Option<Generated> {
    generated_for_selection(project, &[])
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
        let wires = chain(&settings(kind, 7)).wires;
        assert_eq!(
            wires.len(),
            ids.chain.len() - 1,
            "{kind:?}: one wire per link"
        );
        for (from, out, to, input) in wires {
            let fed = source(g, ids.chain[to], input);
            assert_eq!(fed, Some(PortRef::new(ids.chain[from], out)), "{kind:?}");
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

#[test]
fn dunes_are_coloured_as_sand_and_the_others_naturally() {
    let reg = registry();
    for kind in GenKind::ALL {
        let (project, ids) = starter(&settings(kind, 1), &reg).unwrap();
        let pm = &project.graph.nodes[&ids.palette_map.unwrap()];
        let mode = match kind {
            GenKind::Dunes => "gradient",
            _ => "natural",
        };
        assert_eq!(
            pm.params.get("mode"),
            Some(&ParamValue::Enum(mode.into())),
            "{kind:?}"
        );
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
fn mountains_reach_above_the_snow_line_and_islands_above_the_sea() {
    let reg = Arc::new(registry());
    // the Palette Map's Snow Line default: 0.78 of the world range
    const SNOW_LINE: f32 = 0.78;
    for seed in [1, 22465] {
        let s = settings(GenKind::Mountains, seed);
        let top = cpu_height(&s, &reg, 64)
            .iter()
            .map(|b| f32::from_bits(*b))
            .fold(f32::MIN, f32::max);
        let high = s.high_m as f32;
        assert!(
            top > SNOW_LINE * high && top <= 1.05 * high,
            "seed {seed}: {top}"
        );
    }
    let s = settings(GenKind::Island, 1);
    let heights: Vec<f32> = cpu_height(&s, &reg, 64)
        .iter()
        .map(|b| f32::from_bits(*b))
        .collect();
    let sea = s.world().sea_level;
    let under = heights.iter().filter(|h| **h < sea).count() as f32 / heights.len() as f32;
    assert!((0.3..0.95).contains(&under), "share under the sea: {under}");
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
    let tx = reseed(&doc.project, &record, 42);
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
fn generate_replaces_only_an_import_node() {
    let reg = registry();
    let (doc, _, blur, _, height_out) = empty_import_doc();
    for node in [blur, height_out] {
        let err = replace_plan(&doc.project, &reg, node, &settings(GenKind::Hills, 1)).unwrap_err();
        assert!(err.contains("Import node"), "{err}");
    }
}

#[test]
fn generate_drops_the_mask_and_colour_wires_and_lists_them() {
    let reg = registry();
    let (mut doc, import, blur, _, _) = empty_import_doc();
    let g = &mut doc.project.graph;
    let mask_user = g.add_node(NodeDoc::new("basic.blur"));
    connect(g, import, "mask", mask_user, "mask");
    let colour_out = g.add_node(output_node("color", "photo", [0.0, 2.0 * ROW_STEP_Y]));
    connect(g, import, "color", colour_out, "color");
    // Mountains ends at a Landform, which has a Mask output of another meaning
    let plan = replace_plan(&doc.project, &reg, import, &settings(GenKind::Mountains, 1)).unwrap();
    let ports: BTreeSet<&str> = plan.dropped.iter().map(|e| e.from.port.as_str()).collect();
    assert_eq!(ports, BTreeSet::from(["color", "mask"]));
    plan.tx.apply(&mut doc).unwrap();
    let g = &doc.project.graph;
    assert_eq!(
        source(g, mask_user, "mask"),
        None,
        "not the landform footprint"
    );
    assert_eq!(source(g, colour_out, "color"), None);
    let end = *plan.chain.last().unwrap();
    assert_eq!(source(g, blur, "height"), Some(PortRef::new(end, "height")));
}

#[test]
fn generate_keeps_the_low_and_the_sea_level_of_the_document() {
    let reg = registry();
    let (mut doc, import, ..) = empty_import_doc();
    doc.project.world.height_range = (-200.0, 1000.0);
    doc.project.world.sea_level = 15.0;
    let s = GenSettings::for_world(GenKind::Hills, &doc.project.world, 1);
    let plan = replace_plan(&doc.project, &reg, import, &s).unwrap();
    plan.tx.apply(&mut doc).unwrap();
    let w = &doc.project.world;
    assert_eq!((w.height_range, w.sea_level), ((-200.0, 1000.0), 15.0));
    // an Island in a document without a sea brings its own sea level
    let (mut doc, import, ..) = empty_import_doc();
    doc.project.world.sea_level = 0.0;
    let s = GenSettings {
        kind: GenKind::Island,
        ..GenSettings::for_world(GenKind::Island, &doc.project.world, 1)
    };
    let plan = replace_plan(&doc.project, &reg, import, &s).unwrap();
    plan.tx.apply(&mut doc).unwrap();
    let expected = (s.high_m * 0.1) as f32;
    assert_eq!(doc.project.world.sea_level, expected);
}

#[test]
fn two_generations_in_one_document_keep_both_records() {
    let reg = registry();
    let (mut doc, first_import, ..) = empty_import_doc();
    let second_import = doc.project.graph.add_node(NodeDoc::new(IMPORT_TYPE));
    let first = replace_plan(
        &doc.project,
        &reg,
        first_import,
        &settings(GenKind::Hills, 3),
    )
    .unwrap();
    first.tx.apply(&mut doc).unwrap();
    let second = replace_plan(
        &doc.project,
        &reg,
        second_import,
        &settings(GenKind::Dunes, 5),
    )
    .unwrap();
    second.tx.apply(&mut doc).unwrap();
    let all = generated_all(&doc.project);
    assert_eq!(all.len(), 2);
    let hills = generated_for(&doc.project, first.chain[0]).unwrap();
    assert_eq!((hills.kind, hills.seed), (GenKind::Hills, 3));
    let dunes = generated_for(&doc.project, *second.chain.last().unwrap()).unwrap();
    assert_eq!((dunes.kind, dunes.seed), (GenKind::Dunes, 5));
    // a new seed for one chain leaves the other alone
    reseed(&doc.project, &dunes, 77).apply(&mut doc).unwrap();
    assert_eq!(generated_for(&doc.project, first.chain[0]).unwrap().seed, 3);
    assert_eq!(
        generated_for(&doc.project, second.chain[0]).unwrap().seed,
        77
    );
    // Save as heightmap means the chain of the selection, else the newest
    let picked = generated_for_selection(&doc.project, &[first.chain[0]]).unwrap();
    assert_eq!(picked.kind, GenKind::Hills);
    assert_eq!(
        generated_for_selection(&doc.project, &[]).unwrap().kind,
        GenKind::Dunes
    );
}

#[test]
fn a_record_of_the_first_version_still_reads() {
    let reg = registry();
    let (mut project, ids) = starter(&settings(GenKind::Hills, 9), &reg).unwrap();
    let single = serde_json::json!({"kind": "hills", "seed": 9, "nodes": [ids.chain[0].0]});
    project
        .settings
        .insert(GENERATED_SETTING.to_string(), single);
    assert_eq!(generated_for(&project, ids.chain[0]).unwrap().seed, 9);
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

/// Save the height of a generated document of `s` and read the file's import defaults.
fn save_and_probe(s: &GenSettings, world: WorldInfo) -> (Saved, crate::import::ImportDefaults) {
    let reg = Arc::new(registry());
    let (mut project, ids) = starter(s, &reg).unwrap();
    project.world = world;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(save_name(&generated(&project).unwrap()));
    let engine = Arc::new(Engine::new(reg.clone(), Budget::default()));
    let opts = EvalOpts {
        world: project.world.clone(),
        ..EvalOpts::default()
    };
    let target = PortRef::new(*ids.chain.last().unwrap(), "height");
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let job = save_heightmap(&engine, snap, target, opts, &path).unwrap();
    let saved = job.wait(Duration::from_secs(300)).unwrap().unwrap();
    let facts = probe_file(&path).unwrap();
    assert_eq!((facts.size_px, facts.bits), (saved.size_px, Some(16)));
    (saved, defaults(&facts))
}

#[test]
fn a_saved_heightmap_imports_again_with_the_same_world_and_heights() {
    let s = settings(GenKind::Hills, 4);
    assert_eq!(
        save_name(&Generated {
            kind: s.kind,
            seed: 4,
            nodes: vec![]
        }),
        "hills-4.png"
    );
    let (saved, d) = save_and_probe(&s, s.world());
    assert_eq!(saved.size_px, [1024, 1024], "8192 m at 8 m per pixel");
    assert_eq!(saved.range_m, [0.0, 800.0]);
    assert_eq!(d.world_size_m, [8192.0, 8192.0]);
    assert_eq!((d.low_m, d.high_m), (0.0, 800.0));
}

#[test]
fn a_saved_heightmap_keeps_a_deep_world_and_a_set_height_range() {
    // deeper than wide, with a Low below 0 and a High that is not the import default
    let s = GenSettings {
        size_m: [1024.0, 3072.0],
        high_m: 1500.0,
        ..settings(GenKind::Hills, 2)
    };
    let mut world = s.world();
    world.height_range = (-120.0, 1500.0);
    let (saved, d) = save_and_probe(&s, world);
    assert_eq!(saved.size_px, [128, 384]);
    assert_eq!(saved.pixel_m, 8.0);
    assert_eq!(d.world_size_m, [1024.0, 3072.0]);
    assert_eq!((d.low_m, d.high_m), (-120.0, 1500.0));
}

#[test]
fn the_save_grid_gives_the_same_world_on_import_for_every_size() {
    for size in [
        [8192.0, 8192.0],
        [2048.0, 8192.0],
        [8192.0, 2048.0],
        [1024.0, 1024.0],
        [1032.0, 3000.0],
        [65536.0, 65536.0],
        [65536.0, 1024.0],
        [1500.0, 4100.0],
    ] {
        let mut w = GenSettings::default().world();
        w.rect.max = glam::DVec2::new(size[0], size[1]);
        let (across, pixel_m) = save_grid(&w);
        let region = w.grid_region(across);
        assert!(region.w.max(region.h) <= MAX_SAVE_PX, "{size:?}");
        let imported = crate::import::world_size_for([region.w, region.h], pixel_m);
        // exact when an edge is a whole number of pixels, else within one pixel
        for axis in 0..2 {
            let whole = (size[axis] / pixel_m).fract() == 0.0;
            let tolerance = if whole { 1e-6 } else { pixel_m };
            assert!(
                (imported[axis] - size[axis]).abs() < tolerance,
                "{size:?} imports as {imported:?}"
            );
        }
    }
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

#[test]
fn lesson_two_takes_the_generated_path_past_import_settings() {
    use crate::tutorial::condition::LoggedAction;
    let (_, text) = crate::tutorial::LESSON_FILES
        .into_iter()
        .find(|(stem, _)| *stem == "import-and-refine")
        .unwrap();
    let lesson = crate::tutorial::Lesson::parse(text).unwrap();
    let step = |id: &str| &lesson.steps[lesson.step_index(id).unwrap()];
    let reg = registry();
    let (project, _) = starter(&settings(GenKind::Mountains, 1), &reg).unwrap();
    let nodes = |p: &Project| -> Vec<(u64, String)> {
        p.graph
            .nodes
            .iter()
            .map(|(id, n)| (id.0, n.type_id.clone()))
            .collect()
    };
    let before = crate::tutorial::Facts::default();
    let generated = crate::tutorial::Facts {
        nodes: nodes(&project),
        actions: vec![LoggedAction {
            seq: 1,
            id: "file.generate_heightmap".into(),
            ok: true,
        }],
        ..crate::tutorial::Facts::default()
    };
    assert!(step("import").done_when.holds(&generated, Some(&before)));
    for id in ["size", "height"] {
        let skip = step(id).skip_if.as_ref().unwrap();
        assert!(skip.holds(&generated, Some(&generated)), "{id} is skipped");
    }
    // the import path keeps the Import settings steps
    let imported = crate::tutorial::Facts {
        nodes: vec![(0, IMPORT_TYPE.to_string())],
        ..crate::tutorial::Facts::default()
    };
    assert!(step("import").done_when.holds(&imported, Some(&before)));
    let skip = step("size").skip_if.as_ref().unwrap();
    assert!(!skip.holds(&imported, Some(&imported)));
}

/// 64-bit FNV-1a of `bytes`, continued from `hash`.
fn fnv1a(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// The hash of the starter document of `s` (graph, world, settings) and of its 48 px CPU
/// height bits.
fn starter_hash(s: &GenSettings, reg: &Arc<Registry>) -> u64 {
    let (project, _) = starter(s, reg).unwrap();
    let mut hash = 0xCBF2_9CE4_8422_2325;
    hash = fnv1a(
        hash,
        serde_json::to_string(&project.graph).unwrap().as_bytes(),
    );
    hash = fnv1a(
        hash,
        serde_json::to_string(&project.world).unwrap().as_bytes(),
    );
    hash = fnv1a(
        hash,
        serde_json::to_string(&project.settings).unwrap().as_bytes(),
    );
    for bits in cpu_height(s, reg, 48) {
        hash = fnv1a(hash, &bits.to_le_bytes());
    }
    hash
}

/// The hashes of the five kinds of M4 (seeds 1 and 22465), recorded on main 995faad before the
/// six new kinds were added: old documents with a generated chain must re-generate the same.
const M4_KIND_HASHES: [(GenKind, u64, u64); 10] = [
    (GenKind::Hills, 1, 0x52E8_880A_833F_F20B),
    (GenKind::Hills, 22465, 0x6328_7038_F84C_5B78),
    (GenKind::Mountains, 1, 0xCF34_5183_48E0_95A5),
    (GenKind::Mountains, 22465, 0x0625_E805_E6E6_7ED2),
    (GenKind::RidgedRange, 1, 0x856C_EFC7_A19F_1DD9),
    (GenKind::RidgedRange, 22465, 0x7D3A_FBCE_01DC_7184),
    (GenKind::Dunes, 1, 0x8C53_4660_106B_4C3E),
    (GenKind::Dunes, 22465, 0x14E7_EC13_3066_1B50),
    (GenKind::Island, 1, 0x650B_35EB_ABCC_412E),
    (GenKind::Island, 22465, 0x09B8_28A6_61BE_EC3D),
];

#[test]
fn old_kinds_are_bit_equal_to_m4() {
    let reg = Arc::new(registry());
    let mut wrong = Vec::new();
    for (kind, seed, expected) in M4_KIND_HASHES {
        let got = starter_hash(&settings(kind, seed), &reg);
        if got != expected {
            wrong.push(format!("({kind:?}, {seed}, {got:#018x})"));
        }
    }
    assert!(wrong.is_empty(), "changed: {}", wrong.join(", "));
}
