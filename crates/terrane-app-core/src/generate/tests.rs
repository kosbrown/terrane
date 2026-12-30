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
        let links = wires
            .iter()
            .filter(|w| w.0 + 1 == w.2 && w.1 == Chain::HEIGHT_OUT)
            .count();
        assert_eq!(links, ids.chain.len() - 1, "{kind:?}: one wire per link");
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
fn the_thumbnail_shows_the_sea_in_blue_grey_and_the_land_in_grey() {
    let mut f = Field::new(
        terrane_core::field::FieldKind::Height,
        terrane_core::region::Region::on_grid(1.0, 0, 0, 4, 1),
    );
    f.data_mut().copy_from_slice(&[10.0, 10.0, 60.0, 60.0]);
    let rgb = shaded_thumbnail_rgb(&f, (0.0, 100.0), 50.0);
    assert_eq!(rgb.len(), 12);
    let pixel = |i: usize| [rgb[3 * i], rgb[3 * i + 1], rgb[3 * i + 2]];
    let [r, g, b] = pixel(1);
    assert!(b > g && g > r, "sea {:?}", pixel(1));
    let [r, g, b] = pixel(3);
    assert!(r == g && g == b, "land {:?}", pixel(3));
    // without a sea above the lowest point, the picture is the grey thumbnail
    let grey = shaded_thumbnail(&f, (0.0, 100.0));
    let plain = shaded_thumbnail_rgb(&f, (0.0, 100.0), 0.0);
    let as_rgb: Vec<u8> = grey.iter().flat_map(|v| [*v; 3]).collect();
    assert_eq!(plain, as_rgb);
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
            finished: None,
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
/// The kinds with Hydraulic Erosion (all but Dunes) were recorded again for its `impl_version` 3
/// (2026-12-30: the sediment of a lake covers its bed, no walls in lakes).
const M4_KIND_HASHES: [(GenKind, u64, u64); 10] = [
    (GenKind::Hills, 1, 0x4F1F_3ECD_0376_A1B8),
    (GenKind::Hills, 22465, 0x538A_2673_ADA2_74DB),
    (GenKind::Mountains, 1, 0xEB6B_3667_9FBE_D4EC),
    (GenKind::Mountains, 22465, 0x4E4C_CCE4_7845_5E87),
    (GenKind::RidgedRange, 1, 0xBC00_DB91_FB77_8F8C),
    (GenKind::RidgedRange, 22465, 0xC329_C279_F757_B231),
    (GenKind::Dunes, 1, 0x8C53_4660_106B_4C3E),
    (GenKind::Dunes, 22465, 0x14E7_EC13_3066_1B50),
    (GenKind::Island, 1, 0xF648_7519_9044_0827),
    (GenKind::Island, 22465, 0x55ED_425A_AB2C_AB04),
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

// ---- the six kinds of the owner's request (docs/dev/gen-kinds/design.md, section 8.2) -------

/// The new kinds, in `GenKind::ALL` order.
const NEW_KINDS: [GenKind; 6] = [
    GenKind::Uniform,
    GenKind::Continent,
    GenKind::Archipelago,
    GenKind::Atoll,
    GenKind::World,
    GenKind::Equirectangular,
];

/// The test seeds of the new kinds.
const TEST_SEEDS: [u64; 3] = [1, 7, 22465];

/// A height map on the CPU: the values row by row, and the size in pixels.
struct Heights {
    values: Vec<f32>,
    w: usize,
    h: usize,
}

impl Heights {
    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.w + x]
    }

    /// True for every pixel above `level`.
    fn above(&self, level: f32) -> Vec<bool> {
        self.values.iter().map(|v| *v > level).collect()
    }

    /// The share of pixels above `level`.
    fn share_above(&self, level: f32) -> f32 {
        let n = self.values.iter().filter(|v| **v > level).count();
        n as f32 / self.values.len() as f32
    }

    fn mean(values: impl Iterator<Item = f32>) -> f32 {
        let (sum, n) = values.fold((0.0, 0), |(s, n), v| (s + f64::from(v), n + 1));
        (sum / f64::from(n.max(1))) as f32
    }

    /// The mean of the pixels in the box `x0..x1`, `y0..y1`.
    fn box_mean(&self, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> f32 {
        Self::mean(
            y.flat_map(|j| x.clone().map(move |i| (i, j)))
                .map(|(i, j)| self.at(i, j)),
        )
    }

    /// The seam step across the x edges (columns `w - 1` and 0) over the 90th percentile of the
    /// steps between neighbouring columns inside; with `rows`, the same across the y edges. The
    /// step of two columns is their mean absolute difference. A join of unrelated columns is
    /// many times a step inside; one column pair varies by height (steep and flat ground), so
    /// the seam is compared with the larger steps inside, not with their mean.
    fn seam_ratio(&self, rows: bool) -> f32 {
        let (n, m) = if rows {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        };
        let get = |line: usize, k: usize| {
            if rows {
                self.at(k, line)
            } else {
                self.at(line, k)
            }
        };
        let step = |a: usize, b: usize| Self::mean((0..m).map(|k| (get(a, k) - get(b, k)).abs()));
        let seam = step(n - 1, 0);
        let mut inside: Vec<f32> = (0..n - 1).map(|line| step(line, line + 1)).collect();
        inside.sort_by(f32::total_cmp);
        let p90 = inside[(inside.len() - 1) * 9 / 10];
        seam / p90.max(f32::EPSILON)
    }
}

/// The CPU height of `port` of node `index` of the chain of `s`, at `res` pixels across.
fn chain_output(
    s: &GenSettings,
    reg: &Arc<Registry>,
    res: u32,
    index: usize,
    port: &str,
) -> Heights {
    let (project, ids) = starter(s, reg).unwrap();
    let engine = Engine::new(reg.clone(), Budget::default());
    let opts = EvalOpts {
        world: project.world.clone(),
        bypass_cache: true,
        ..EvalOpts::default()
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let region = project.world.grid_region(res);
    let target = PortRef::new(ids.chain[index], port);
    let data = engine
        .evaluate(&snap, &target, region, &opts, &CancelToken::new())
        .unwrap();
    let f = data.as_field().unwrap();
    Heights {
        values: f.data().to_vec(),
        w: f.w() as usize,
        h: f.h() as usize,
    }
}

/// The CPU end height of `s` at `res` pixels across.
fn end_height(s: &GenSettings, reg: &Arc<Registry>, res: u32) -> Heights {
    let last = s.kind.node_types().len() - 1;
    chain_output(s, reg, res, last, "height")
}

/// The settings of a new document of `kind` (2:1 for the map kinds).
fn kind_settings(kind: GenKind, seed: u64) -> GenSettings {
    GenSettings {
        seed,
        ..GenSettings::for_kind(kind)
    }
}

/// The sizes of the 8-connected groups of `true` pixels, largest first; with `wrap`, on the
/// torus (the right edge joins the left one and the top the bottom).
fn components(land: &[bool], w: usize, h: usize, wrap: bool) -> Vec<usize> {
    let mut seen = vec![false; land.len()];
    let mut sizes = Vec::new();
    for start in 0..land.len() {
        if !land[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut size = 0;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                let (mut nx, mut ny) = (x + dx, y + dy);
                if wrap {
                    nx = nx.rem_euclid(w as i64);
                    ny = ny.rem_euclid(h as i64);
                } else if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if land[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        sizes.push(size);
    }
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes
}

/// The share of the border pixels that are not land.
fn border_sea_share(land: &[bool], w: usize, h: usize) -> f32 {
    let border: Vec<usize> = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]))
        .collect();
    let sea = border.iter().filter(|i| !land[**i]).count();
    sea as f32 / border.len() as f32
}

#[test]
fn the_kinds_of_m4_keep_their_places_and_words() {
    let old = [
        (GenKind::Hills, "hills", "Hills"),
        (GenKind::Mountains, "mountains", "Mountains"),
        (GenKind::RidgedRange, "ridged_range", "Ridged range"),
        (GenKind::Dunes, "dunes", "Dunes"),
        (GenKind::Island, "island", "Island"),
    ];
    for (i, (kind, id, label)) in old.into_iter().enumerate() {
        assert_eq!(GenKind::ALL[i], kind);
        assert_eq!((kind.id(), kind.label()), (id, label));
    }
    assert_eq!(GenKind::ALL[5..], NEW_KINDS);
}

#[test]
fn new_kind_ids_parse_and_round_trip() {
    let ids = [
        "uniform",
        "continent",
        "archipelago",
        "atoll",
        "world",
        "equirectangular",
    ];
    for (kind, id) in NEW_KINDS.into_iter().zip(ids) {
        assert_eq!(kind.id(), id);
        assert_eq!(GenKind::parse(id), Some(kind));
        let record = Generated {
            kind,
            seed: 3,
            nodes: vec![NodeId(1)],
        };
        let value = serde_json::to_value(&record).unwrap();
        assert_eq!(value["kind"], id);
        assert_eq!(serde_json::from_value::<Generated>(value).unwrap(), record);
        assert_eq!(save_name(&record), format!("{id}-3.png"));
    }
    assert_eq!(GenKind::World.label(), "World map");
}

#[test]
fn new_kinds_build_valid_chains_at_the_range_corners() {
    let reg = registry();
    let edges = [WORLD_EDGE_RANGE_M.0, WORLD_EDGE_RANGE_M.1];
    for kind in NEW_KINDS {
        for width in edges {
            for depth in edges {
                for high in [HIGH_RANGE_M.0, HIGH_RANGE_M.1] {
                    let s = GenSettings {
                        kind,
                        size_m: [width, depth],
                        high_m: high,
                        seed: 5,
                    };
                    let (project, _) = starter(&s, &reg).unwrap();
                    let issues = project.graph.check(&reg);
                    assert!(
                        issues.is_empty(),
                        "{kind:?} {width}x{depth} {high}: {issues:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_sea_kinds_have_a_sea_and_the_map_kinds_want_two_to_one() {
    for kind in GenKind::ALL {
        let sea = matches!(
            kind,
            GenKind::Island
                | GenKind::Continent
                | GenKind::Archipelago
                | GenKind::Atoll
                | GenKind::World
                | GenKind::Equirectangular
        );
        assert_eq!(kind.has_sea(), sea, "{kind:?}");
        let map = matches!(kind, GenKind::World | GenKind::Equirectangular);
        assert_eq!(kind.preferred_aspect().is_some(), map, "{kind:?}");
    }
}

#[test]
fn equirectangular_new_document_is_two_to_one() {
    for kind in [GenKind::World, GenKind::Equirectangular] {
        assert_eq!(GenSettings::for_kind(kind).size_m, [8192.0, 4096.0]);
    }
    assert_eq!(
        GenSettings::for_kind(GenKind::Atoll).size_m,
        [8192.0, 8192.0]
    );
}

#[test]
fn sea_kinds_set_their_sea_level_in_an_open_document() {
    let mut world = GenSettings::default().world();
    world.sea_level = 15.0;
    for kind in [
        GenKind::Continent,
        GenKind::Archipelago,
        GenKind::Atoll,
        GenKind::World,
        GenKind::Equirectangular,
    ] {
        let s = GenSettings::for_world(kind, &world, 1);
        let expected = (s.high_m * sea_share(kind)) as f32;
        assert_eq!(s.applied_to(&world).sea_level, expected, "{kind:?}");
    }
    // Island keeps its rule: a document sea stays
    let s = GenSettings::for_world(GenKind::Island, &world, 1);
    assert_eq!(s.applied_to(&world).sea_level, 15.0);
    // Uniform has no sea of its own: the document's stays
    let s = GenSettings::for_world(GenKind::Uniform, &world, 1);
    assert_eq!(s.applied_to(&world).sea_level, 15.0);
}

#[test]
fn continent_range_reads_the_continent_mask() {
    let c = chain(&settings(GenKind::Continent, 1));
    assert!(c.wires.contains(&(1, "mask", 2, "profile_mask")));
    assert!(c.wires.contains(&(1, "height", 2, "base")));
}

#[test]
fn uniform_has_no_sea_and_no_central_shape() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Uniform, seed);
        let m = end_height(&s, &reg, 128);
        let high = s.high_m as f32;
        let sea = s.world().sea_level;
        assert!(
            m.values.iter().all(|v| *v >= sea),
            "seed {seed}: under the sea"
        );
        let (w, h) = (m.w, m.h);
        let quarters = [
            m.box_mean(0..w / 2, 0..h / 2),
            m.box_mean(w / 2..w, 0..h / 2),
            m.box_mean(0..w / 2, h / 2..h),
            m.box_mean(w / 2..w, h / 2..h),
        ];
        let (lo, hi) = quarters
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(*q), hi.max(*q)));
        assert!(hi - lo < 0.1 * high, "seed {seed}: quarters {quarters:?}");
        let middle = m.box_mean(w / 3..2 * w / 3, h / 3..2 * h / 3);
        let all = Heights::mean(m.values.iter().copied());
        assert!(
            (middle - all).abs() < 0.1 * high,
            "seed {seed}: {middle} vs {all}"
        );
    }
}

#[test]
fn uniform_tiles_in_both_axes() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let m = end_height(&kind_settings(GenKind::Uniform, seed), &reg, 128);
        for rows in [false, true] {
            let ratio = m.seam_ratio(rows);
            assert!(
                ratio < 1.25,
                "seed {seed}, rows {rows}: seam step ratio {ratio}"
            );
        }
        // the check sees a seam: the same noise without Seamless Tile does not join
        let plain = chain_output(
            &kind_settings(GenKind::Uniform, seed),
            &reg,
            128,
            0,
            "height",
        );
        for rows in [false, true] {
            let ratio = plain.seam_ratio(rows);
            assert!(ratio > 2.0, "seed {seed}, rows {rows}: plain noise {ratio}");
        }
    }
}

#[test]
fn continent_is_one_landmass_in_the_sea() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Continent, seed);
        let m = end_height(&s, &reg, 128);
        let sea = s.world().sea_level;
        let land = m.above(sea);
        let share = m.share_above(sea);
        assert!((0.2..0.55).contains(&share), "seed {seed}: land {share}");
        let parts = components(&land, m.w, m.h, false);
        let total: usize = parts.iter().sum();
        assert!(
            parts[0] as f32 >= 0.8 * total as f32,
            "seed {seed}: largest {} of {total}",
            parts[0]
        );
        let border = border_sea_share(&land, m.w, m.h);
        assert!(border >= 0.95, "seed {seed}: border sea {border}");
        let top = m.values.iter().copied().fold(f32::MIN, f32::max);
        assert!(top > 0.78 * s.high_m as f32, "seed {seed}: top {top}");
    }
}

#[test]
fn archipelago_has_many_islands_of_different_sizes() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Archipelago, seed);
        let m = end_height(&s, &reg, 128);
        let sea = s.world().sea_level;
        let land = m.above(sea);
        let share = m.share_above(sea);
        assert!((0.06..0.3).contains(&share), "seed {seed}: land {share}");
        let parts = components(&land, m.w, m.h, false);
        let islands: Vec<usize> = parts.iter().copied().filter(|n| *n >= 4).collect();
        assert!(islands.len() >= 6, "seed {seed}: islands {islands:?}");
        let total: usize = parts.iter().sum();
        assert!(
            (parts[0] as f32) < 0.6 * total as f32,
            "seed {seed}: {parts:?}"
        );
        let median = islands[islands.len() / 2];
        assert!(islands[0] >= 4 * median, "seed {seed}: {islands:?}");
        let border = border_sea_share(&land, m.w, m.h);
        assert!(border >= 0.95, "seed {seed}: border sea {border}");
        let top = m.values.iter().copied().fold(f32::MIN, f32::max);
        assert!(top > 0.6 * s.high_m as f32, "seed {seed}: top {top}");
    }
}

/// The mean height in rings of normalised radius around the world centre, in the Atoll
/// footprint's frame (its turn and stretch): bins of 0.1 from 0 to 2.
fn atoll_radial_means(s: &GenSettings, m: &Heights) -> Vec<f32> {
    let edge = s.size_m[0].min(s.size_m[1]);
    let radius = 0.28 * edge;
    let (sin, cos) = fmath::sin_cos64(fmath::to_radians64(seed_turn_deg(s.seed)));
    let mut sums = vec![(0.0f64, 0u32); 20];
    for y in 0..m.h {
        for x in 0..m.w {
            let px = ((x as f64 + 0.5) / m.w as f64 - 0.5) * s.size_m[0];
            let py = ((y as f64 + 0.5) / m.h as f64 - 0.5) * s.size_m[1];
            // into the footprint frame: turn back, then undo the stretch
            let along = (cos * px + sin * py) / (radius * ATOLL_STRETCH[0]);
            let across = (-sin * px + cos * py) / (radius * ATOLL_STRETCH[1]);
            let bin = ((along * along + across * across).sqrt() * 10.0) as usize;
            if let Some(b) = sums.get_mut(bin) {
                b.0 += f64::from(m.at(x, y));
                b.1 += 1;
            }
        }
    }
    sums.iter()
        .map(|(sum, n)| (sum / f64::from((*n).max(1))) as f32)
        .collect()
}

#[test]
fn atoll_is_a_ring_around_a_shallow_lagoon() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Atoll, seed);
        let m = end_height(&s, &reg, 128);
        let high = s.high_m as f32;
        let sea = s.world().sea_level;
        let rings = atoll_radial_means(&s, &m);
        let lagoon = Heights::mean(rings[..6].iter().copied());
        assert!(
            lagoon < sea && lagoon > sea - 0.15 * high,
            "seed {seed}: lagoon {lagoon}, sea {sea}, rings {rings:?}"
        );
        // the rim (normalised radius 0.6 to 0.9) is the highest ring
        let ring = rings[6..9].iter().copied().fold(f32::MIN, f32::max);
        let highest = rings.iter().copied().fold(f32::MIN, f32::max);
        assert_eq!(ring, highest, "seed {seed}: rings {rings:?}");
        let outside = Heights::mean(rings[13..].iter().copied());
        assert!(outside < sea - 0.3 * high, "seed {seed}: outside {outside}");
        let share = m.share_above(sea);
        assert!((0.003..0.08).contains(&share), "seed {seed}: land {share}");
    }
}

#[test]
fn atoll_rim_breaks_into_islets_and_the_lagoon_is_sea() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Atoll, seed);
        let m = end_height(&s, &reg, 128);
        let land = m.above(s.world().sea_level);
        let islets = components(&land, m.w, m.h, false);
        assert!(islets.len() >= 3, "seed {seed}: islets {islets:?}");
        let types = chain_output(&s, &reg, 128, 2, "water_type");
        let centre = types.at(types.w / 2, types.h / 2);
        assert_eq!(
            centre,
            terrane_pack_water::bodies::TYPE_SEA,
            "seed {seed}: the lagoon joins the sea"
        );
    }
}

#[test]
fn world_map_is_a_third_land_and_wraps() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::World, seed);
        let m = end_height(&s, &reg, 128);
        let sea = s.world().sea_level;
        let share = m.share_above(sea);
        assert!((0.2..0.4).contains(&share), "seed {seed}: land {share}");
        let parts = components(&m.above(sea), m.w, m.h, true);
        let big = parts
            .iter()
            .filter(|n| **n as f32 >= 0.01 * m.values.len() as f32)
            .count();
        assert!(big >= 2, "seed {seed}: {parts:?}");
        for rows in [false, true] {
            let ratio = m.seam_ratio(rows);
            assert!(
                ratio < 1.25,
                "seed {seed}, rows {rows}: seam step ratio {ratio}"
            );
        }
    }
}

#[test]
fn equirectangular_is_a_third_land_and_wraps() {
    let reg = Arc::new(registry());
    for seed in TEST_SEEDS {
        let s = kind_settings(GenKind::Equirectangular, seed);
        let m = end_height(&s, &reg, 128);
        let share = m.share_above(s.world().sea_level);
        assert!((0.2..0.4).contains(&share), "seed {seed}: land {share}");
        let ratio = m.seam_ratio(false);
        assert!(
            ratio < 1.25,
            "seed {seed}: east-west seam step ratio {ratio}"
        );
    }
}

#[test]
fn equirectangular_poles_are_one_point() {
    let reg = Arc::new(registry());
    let deviation = |v: &[f32]| {
        let mean = Heights::mean(v.iter().copied());
        Heights::mean(v.iter().map(|x| (x - mean) * (x - mean))).sqrt()
    };
    for seed in TEST_SEEDS {
        let m = end_height(&kind_settings(GenKind::Equirectangular, seed), &reg, 128);
        let row = |y: usize| &m.values[y * m.w..(y + 1) * m.w];
        // a row near the equator goes once round the planet; a pole row is a small circle
        // (half a pixel from the pole), so only the finest detail varies along it
        let equator = deviation(row(m.h / 2));
        for y in [0, m.h - 1] {
            let pole = deviation(row(y));
            assert!(
                pole < 0.25 * equator,
                "seed {seed}, row {y}: {pole} vs {equator}"
            );
        }
    }
}

/// The CPU output `port` of node `node` of `project` at `res` pixels across.
fn project_output(
    project: &Project,
    reg: &Arc<Registry>,
    node: NodeId,
    port: &str,
    res: u32,
) -> Heights {
    let engine = Engine::new(reg.clone(), Budget::default());
    let opts = EvalOpts {
        world: project.world.clone(),
        bypass_cache: true,
        ..EvalOpts::default()
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let target = PortRef::new(node, port);
    let region = project.world.grid_region(res);
    let data = engine
        .evaluate(&snap, &target, region, &opts, &CancelToken::new())
        .unwrap();
    let f = data.as_field().unwrap();
    Heights {
        values: f.data().to_vec(),
        w: f.w() as usize,
        h: f.h() as usize,
    }
}

/// Calibration of the coast constants (design section 7) for seeds 1 to 16: the raw height
/// share before the Remap that leaves the wanted land share (30 % for World map and
/// Equirectangular, 15 % for Archipelago), and the land share, islet count and lagoon water of
/// Atoll for candidate ring heights. Run with `--ignored --nocapture`.
#[test]
#[ignore = "prints the calibration of the coast constants"]
fn calibrate_the_coasts() {
    let reg = Arc::new(registry());
    let quantile = |mut v: Vec<f32>, q: f32| {
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f32 * q) as usize]
    };
    let cases = [
        (GenKind::World, 1, WORLD_RAW_TOP as f32, 0.7),
        (GenKind::Equirectangular, 0, EQUIRECT_RAW_TOP as f32, 0.7),
        (GenKind::Archipelago, 1, ARCHIPELAGO_RAW_TOP as f32, 0.85),
    ];
    for (kind, raw_index, raw_top, q) in cases {
        let mut cuts = Vec::new();
        for seed in 1..=16 {
            let s = kind_settings(kind, seed);
            let raw = chain_output(&s, &reg, 128, raw_index, "height");
            cuts.push(quantile(raw.values, q) / (raw_top * s.high_m as f32));
        }
        let median = quantile(cuts.clone(), 0.5);
        println!("{kind:?}: coast_in by seed {cuts:?}, median {median}");
    }
    for share in [0.6, 0.62, 0.64] {
        let (mut land, mut islets, mut lagoon_sea) = (Vec::new(), Vec::new(), 0);
        for seed in 1..=16 {
            let s = kind_settings(GenKind::Atoll, seed);
            let (mut project, ids) = starter(&s, &reg).unwrap();
            let ring = project.graph.nodes.get_mut(&ids.chain[1]).unwrap();
            ring.params
                .set("height", ParamValue::Float(share * s.high_m));
            let m = project_output(&project, &reg, ids.chain[2], "height", 128);
            let sea = s.world().sea_level;
            land.push(m.share_above(sea));
            islets.push(components(&m.above(sea), m.w, m.h, false).len() as f32);
            let types = project_output(&project, &reg, ids.chain[2], "water_type", 128);
            if types.at(types.w / 2, types.h / 2) == terrane_pack_water::bodies::TYPE_SEA {
                lagoon_sea += 1;
            }
        }
        println!(
            "Atoll at {share}: land {land:?} median {}; islets {islets:?} min {}; lagoon is sea in {lagoon_sea} of 16",
            quantile(land.clone(), 0.5),
            quantile(islets.clone(), 0.0)
        );
    }
}

/// Writes the end heights of the six new kinds, seeds 1 to 3, as raw little-endian f32 files
/// (`<id>-<seed>-<w>x<h>.f32`, plus the sea level and High in `<id>-<seed>.txt`) into the
/// folder in `TERRANE_GEN_DUMP`, at 1,024 pixels (2,048 for the two map kinds), for a look at
/// the results. Run with `--ignored`.
#[test]
#[ignore = "writes height files for a look at the kinds"]
fn dump_the_new_kinds() {
    let Ok(dir) = std::env::var("TERRANE_GEN_DUMP") else {
        return;
    };
    let reg = Arc::new(registry());
    let only = std::env::var("TERRANE_GEN_KIND").ok();
    for kind in &GenKind::ALL[5..] {
        if only.as_deref().is_some_and(|k| k != kind.id()) {
            continue;
        }
        let res = if kind.preferred_aspect().is_some() {
            2048
        } else {
            1024
        };
        for seed in 1..=3 {
            let s = kind_settings(*kind, seed);
            let (project, ids) = starter(&s, &reg).unwrap();
            let end = *ids.chain.last().unwrap();
            let m = project_output(&project, &reg, end, "height", res);
            let id = kind.id();
            let bytes: Vec<u8> = m.values.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/{id}-{seed}-{}x{}.f32", m.w, m.h), bytes).unwrap();
            let info = format!("{} {}\n", s.world().sea_level, s.high_m);
            std::fs::write(format!("{dir}/{id}-{seed}.txt"), info).unwrap();
        }
    }
}

/// The streak ratio of a height map: the largest mean, over 24 pixels along a row, of the
/// absolute second difference across the rows, inside the left `band` share of the width,
/// divided by the same in the middle 40 % (with `rows`, the same turned by 90 degrees: the
/// bottom band). A join that steps from row to row leaves short streaks along the rows,
/// which raise it well above 1; plain noise gives about 1.
fn streak_ratio(m: &Heights, band: f32, rows: bool) -> f32 {
    let (w, h) = if rows { (m.h, m.w) } else { (m.w, m.h) };
    let at = |x: usize, y: usize| {
        if rows { m.at(y, x) } else { m.at(x, y) }
    };
    const RUN: usize = 24;
    let peak = |x0: usize, x1: usize| {
        let mut best = 0.0f32;
        for y in 1..h - 1 {
            let d: Vec<f32> = (x0..x1)
                .map(|x| (at(x, y + 1) - 2.0 * at(x, y) + at(x, y - 1)).abs())
                .collect();
            for run in d.windows(RUN) {
                best = best.max(run.iter().sum::<f32>() / RUN as f32);
            }
        }
        best
    };
    let b = (band * w as f32) as usize;
    peak(0, b) / peak((0.3 * w as f32) as usize, (0.7 * w as f32) as usize)
}

/// Look round 1: Uniform's join was a best cut, which on even relief left streaks and smears
/// in the border band (ratio 1.3 to 2.9 at 1,024 px). The cross-fade keeps it near 1.
#[test]
fn uniform_border_band_has_no_streaks() {
    let reg = Arc::new(registry());
    for seed in [1, 2, 3] {
        let m = end_height(&kind_settings(GenKind::Uniform, seed), &reg, 512);
        for rows in [false, true] {
            let ratio = streak_ratio(&m, UNIFORM_TILE_BORDER_PERCENT as f32 / 100.0, rows);
            assert!(
                ratio < 1.25,
                "seed {seed}, rows {rows}: streak ratio {ratio}"
            );
        }
    }
}

/// Look round 1: the two map kinds had no mountains (the Remap's raw top was the full height,
/// which the noise never reaches, so the summits stayed under 0.45 of the height).
#[test]
fn map_kinds_have_mountains() {
    let reg = Arc::new(registry());
    for kind in [GenKind::World, GenKind::Equirectangular] {
        for seed in [1, 2, 3, 7, 22465] {
            let s = kind_settings(kind, seed);
            let m = end_height(&s, &reg, 128);
            let h = s.high_m as f32;
            let top = m.values.iter().copied().fold(f32::MIN, f32::max);
            // at 128 px; the finer octaves of a full-size map add about 0.1 of the height
            assert!(top > 0.6 * h, "{kind:?} seed {seed}: top {top} of {h}");
            let sea = s.world().sea_level;
            let land = m.share_above(sea);
            let high = m.share_above(sea + 0.2 * h);
            // hills and mountains are a part of the land, not all of it
            assert!(
                (0.01..0.3).contains(&(high / land)),
                "{kind:?} seed {seed}: high land {high} of {land}"
            );
        }
    }
}

/// Look round 1: the land share of the two map kinds moved too much with the seed (World map
/// 31 to 40 %, Equirectangular 25 to 49 % for seeds 1 to 3). It stays near 30 % now.
#[test]
fn map_kinds_land_share_is_near_a_third_for_every_seed() {
    let reg = Arc::new(registry());
    for kind in [GenKind::World, GenKind::Equirectangular] {
        let mut shares = Vec::new();
        for seed in 1..=8 {
            let s = kind_settings(kind, seed);
            let m = end_height(&s, &reg, 128);
            let share = m.share_above(s.world().sea_level);
            assert!(
                (0.2..0.4).contains(&share),
                "{kind:?} seed {seed}: land {share}"
            );
            shares.push(share);
        }
        let mean = Heights::mean(shares.iter().copied());
        assert!((0.27..0.33).contains(&mean), "{kind:?}: mean land {mean}");
    }
}

// ---- verification of the six kinds (the verify step of docs/dev/gen-kinds) ---------------

/// The largest absolute height in `m` that is not finite or is outside `range` widened by
/// `slack`, if any.
fn out_of_range(m: &Heights, range: (f32, f32), slack: f32) -> Option<f32> {
    m.values
        .iter()
        .copied()
        .find(|v| !v.is_finite() || *v < range.0 - slack || *v > range.1 + slack)
}

/// Each new kind takes the place of an Import node without a file, takes every Refine chip
/// after its chain and gets a new seed: the graph stays valid and the height Output evaluates.
#[test]
fn new_kinds_replace_an_import_take_the_refine_chips_and_a_new_seed() {
    use crate::refine::{RefineCtx, RefineKind, RefinePlan, frames_of};
    let reg = Arc::new(registry());
    for kind in NEW_KINDS {
        let (mut doc, import, blur, pm, height_out) = empty_import_doc();
        let s = GenSettings::for_world(kind, &doc.project.world, 3);
        let plan = replace_plan(&doc.project, &reg, import, &s).unwrap();
        plan.tx.apply(&mut doc).unwrap();
        let end = *plan.chain.last().unwrap();
        let g = &doc.project.graph;
        assert!(g.check(&reg).is_empty(), "{kind:?}: {:?}", g.check(&reg));
        assert_eq!(source(g, blur, "height"), Some(PortRef::new(end, "height")));
        assert_eq!(source(g, pm, "value"), Some(PortRef::new(end, "height")));
        assert_eq!(generated(&doc.project).unwrap().kind, kind);
        for chip in RefineKind::ALL {
            let frames = frames_of(&doc.project.settings);
            let ctx = RefineCtx { pixel_m: None };
            match crate::refine::plan(&doc.project.graph, &reg, end, chip, ctx, &frames) {
                Ok(RefinePlan::Insert { tx, .. }) => {
                    tx.apply(&mut doc).unwrap();
                }
                Ok(RefinePlan::Existing(_)) => {}
                Err(e) => panic!("{kind:?} {chip:?}: {e}"),
            }
            let g = &doc.project.graph;
            assert!(
                g.check(&reg).is_empty(),
                "{kind:?} {chip:?}: {:?}",
                g.check(&reg)
            );
        }
        // the Refine chips sit after the chain: each is found from its last node
        for chip in [RefineKind::Blur, RefineKind::ThermalErosion] {
            let found = crate::refine::existing(&doc.project.graph, &reg, end, chip);
            assert!(found.is_some(), "{kind:?} {chip:?}");
        }
        let fed = source(&doc.project.graph, height_out, "height").unwrap();
        let m = project_output(&doc.project, &reg, fed.node, &fed.port, 64);
        assert_eq!(out_of_range(&m, (-1.0e4, 1.0e4), 0.0), None, "{kind:?}");
        // New seed
        let record = generated(&doc.project).unwrap();
        let seed = next_seed(record.seed);
        reseed(&doc.project, &record, seed).apply(&mut doc).unwrap();
        assert_eq!(generated(&doc.project).unwrap().seed, seed);
        let again = project_output(&doc.project, &reg, end, "height", 64);
        let before = {
            let mut d = doc.project.clone();
            for (i, n) in record.nodes.iter().enumerate() {
                d.graph
                    .nodes
                    .get_mut(n)
                    .unwrap()
                    .params
                    .set("seed", ParamValue::Seed(node_seed(record.seed, i)));
            }
            project_output(&d, &reg, end, "height", 64)
        };
        assert_ne!(
            again.values, before.values,
            "{kind:?}: New seed changed nothing"
        );
    }
}

/// The new kinds scale with the world and the height: on a world twice as large and twice as
/// high, the land share stays near the same and the top follows the height.
#[test]
fn new_kinds_scale_with_the_world_size_and_height() {
    let reg = Arc::new(registry());
    for kind in NEW_KINDS {
        let small = kind_settings(kind, 2);
        let large = GenSettings {
            size_m: [2.0 * small.size_m[0], 2.0 * small.size_m[1]],
            high_m: 2.0 * small.high_m,
            ..small
        };
        let stats = |s: &GenSettings| {
            let m = end_height(s, &reg, 128);
            let world = s.world();
            assert_eq!(
                out_of_range(&m, world.height_range, 0.05 * s.high_m as f32),
                None,
                "{kind:?} {s:?}"
            );
            let top = m.values.iter().copied().fold(f32::MIN, f32::max) / s.high_m as f32;
            let land = if kind.has_sea() {
                m.share_above(world.sea_level)
            } else {
                1.0
            };
            (top, land)
        };
        let (top_a, land_a) = stats(&small);
        let (top_b, land_b) = stats(&large);
        assert!(
            (top_a - top_b).abs() < 0.15,
            "{kind:?}: top share {top_a} vs {top_b}"
        );
        assert!(
            (land_a - land_b).abs() < 0.1,
            "{kind:?}: land share {land_a} vs {land_b}"
        );
    }
}

/// The joins hold at a finer grid and on another world size: World map and Equirectangular
/// east to west (World map also north to south), Uniform both ways; Equirectangular's pole rows
/// are nearly one height.
#[test]
fn the_joins_hold_at_512_px_and_on_a_larger_world() {
    let reg = Arc::new(registry());
    for kind in [GenKind::Uniform, GenKind::World, GenKind::Equirectangular] {
        let base = kind_settings(kind, 5);
        let larger = GenSettings {
            size_m: [2.0 * base.size_m[0], 2.0 * base.size_m[1]],
            ..base
        };
        for s in [base, larger] {
            let m = end_height(&s, &reg, 512);
            let both = kind != GenKind::Equirectangular;
            for rows in [false, true] {
                if rows && !both {
                    continue;
                }
                let ratio = m.seam_ratio(rows);
                assert!(ratio < 1.25, "{kind:?} {:?} rows {rows}: {ratio}", s.size_m);
            }
            if kind == GenKind::Equirectangular {
                let dev = |y: usize| {
                    let row = &m.values[y * m.w..(y + 1) * m.w];
                    let mean = Heights::mean(row.iter().copied());
                    Heights::mean(row.iter().map(|x| (x - mean) * (x - mean))).sqrt()
                };
                let equator = dev(m.h / 2);
                for y in [0, m.h - 1] {
                    // a pole row is a circle of about 50 m: only the finest octaves vary on it
                    assert!(dev(y) < 0.2 * equator, "row {y}: {} vs {equator}", dev(y));
                }
            }
        }
    }
}

/// The new kinds evaluate on the CPU at 256 and 1,024 px (and 4,096 px with `--ignored`), with
/// finite heights in the world's range.
fn evaluate_at(res: u32) {
    let reg = Arc::new(registry());
    for kind in NEW_KINDS {
        let s = kind_settings(kind, 1);
        let m = end_height(&s, &reg, res);
        assert_eq!(m.w as u32, res, "{kind:?}");
        let range = s.world().height_range;
        assert_eq!(
            out_of_range(&m, range, 0.05 * s.high_m as f32),
            None,
            "{kind:?} at {res}"
        );
    }
}

#[test]
fn new_kinds_evaluate_at_256_and_1024_px() {
    evaluate_at(256);
    evaluate_at(1024);
}

#[test]
#[ignore = "slow: every new kind at 4,096 px on the CPU"]
fn new_kinds_evaluate_at_4096_px() {
    evaluate_at(4096);
}

/// New seed on a new kind gives the terrain the sheet makes for the new seed (it was the old
/// seed's turn with new noise); a turn the user has set stays; Island keeps New seed of M4.
#[test]
fn new_seed_gives_the_terrain_of_the_new_seed() {
    let reg = Arc::new(registry());
    // Island: only the node seeds move, as on main
    let (project, _) = starter(&kind_settings(GenKind::Island, 1), &reg).unwrap();
    let record = generated(&project).unwrap();
    let tx = reseed(&project, &record, 22465);
    let params = tx
        .edits
        .iter()
        .filter(|e| matches!(e, crate::edits::Edit::SetParam { .. }))
        .count();
    assert_eq!(params, record.nodes.len());
    for kind in NEW_KINDS {
        let (project, ids) = starter(&kind_settings(kind, 1), &reg).unwrap();
        let mut doc = Document::from_project(project, None);
        let record = generated(&doc.project).unwrap();
        reseed(&doc.project, &record, 22465)
            .apply(&mut doc)
            .unwrap();
        let (fresh, fresh_ids) = starter(&kind_settings(kind, 22465), &reg).unwrap();
        for (n, f) in ids.chain.iter().zip(&fresh_ids.chain) {
            let (got, want) = (&doc.project.graph.nodes[n], &fresh.graph.nodes[f]);
            assert_eq!(got.params, want.params, "{kind:?} node {n:?}");
        }
    }
    // a placement the user changed is kept
    let (project, ids) = starter(&kind_settings(GenKind::Continent, 1), &reg).unwrap();
    let mut doc = Document::from_project(project, None);
    let mine = ParamValue::Transform2D(Transform2D {
        rotate_deg: 12.0,
        ..Transform2D::default()
    });
    doc.project
        .graph
        .nodes
        .get_mut(&ids.chain[1])
        .unwrap()
        .params
        .set("placement", mine.clone());
    let record = generated(&doc.project).unwrap();
    reseed(&doc.project, &record, 22465)
        .apply(&mut doc)
        .unwrap();
    assert_eq!(
        doc.project.graph.nodes[&ids.chain[1]]
            .params
            .get("placement"),
        Some(&mine)
    );
}

/// Save as heightmap writes each new kind (on the smallest world, 128 px) as a 16-bit PNG that
/// File > Import heightmap reads with the same size. Slow and memory-hungry at the Final
/// quality of a save (World map's Seamless Tile), so run alone with `--ignored`.
#[test]
#[ignore = "slow: a Final-quality save of every new kind"]
fn new_kinds_save_as_heightmap() {
    for kind in NEW_KINDS {
        let mut s = kind_settings(kind, 3);
        s.size_m = [
            WORLD_EDGE_RANGE_M.0 * s.size_m[0] / s.size_m[1],
            WORLD_EDGE_RANGE_M.0,
        ];
        let (saved, d) = save_and_probe(&s, s.world());
        assert_eq!(saved.size_px[1], 128, "{kind:?}");
        assert_eq!(d.world_size_m, [s.size_m[0], s.size_m[1]], "{kind:?}");
        assert_eq!(saved.range_m, [0.0, s.high_m as f32], "{kind:?}");
    }
}
