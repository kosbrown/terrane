use std::sync::Arc;
use std::time::Duration;

use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::EvalOpts;
use terrane_core::graph::GraphSnapshot;

use super::export::{ExportSettings, ImageFormat, colour_source, export_color_image};
use super::water_look::{NO_WATER, sources_for};
use super::*;
use crate::generate::{GenKind, GenSettings, starter};
use crate::import::PALETTE_MAP_TYPE;
use crate::state::document::Document;

pub(super) fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// A generated document of `kind` (the chain, a Palette Map, the height and colour Outputs).
fn generated(kind: GenKind) -> Project {
    let s = GenSettings {
        kind,
        ..GenSettings::default()
    };
    starter(&s, &registry()).expect("starter").0
}

/// `project` with the plan of `kind` applied.
fn styled(project: &Project, kind: MapStyleKind) -> (Project, StylePlan) {
    let reg = Arc::new(registry());
    let plan = plan(project, &reg, kind).expect("plan");
    let mut state = AppState::new(reg);
    state.replace_document(Document::from_project(project.clone(), None));
    state.commit(plan.tx.clone()).expect("commit");
    (state.doc.project.clone(), plan)
}

fn source(g: &GraphDoc, node: NodeId, port: &str) -> Option<PortRef> {
    g.edges
        .iter()
        .find(|e| e.to.node == node && e.to.port == port)
        .map(|e| e.from.clone())
}

fn count_type(g: &GraphDoc, type_id: &str) -> usize {
    g.nodes.values().filter(|n| n.type_id == type_id).count()
}

fn frames(p: &Project) -> Vec<FrameDoc> {
    frames_of(&p.settings)
}

#[test]
fn kinds_round_trip_their_ids_and_action_ids() {
    for k in MapStyleKind::ALL {
        assert_eq!(MapStyleKind::parse(k.id()), Some(k));
        assert_eq!(MapStyleKind::of_action(k.action_id()), Some(k));
        assert!(crate::action::info(k.action_id()).is_some(), "{k:?}");
        assert!(k.hover().ends_with('.'), "{k:?}");
    }
    assert_eq!(MapStyleKind::parse("sketch"), None);
}

#[test]
fn every_recipe_uses_installed_nodes_with_valid_values() {
    let reg = registry();
    let project = generated(GenKind::Island);
    let height = height_end(&project.graph).expect("height end");
    let inputs = StyleInputs {
        water: WaterPorts {
            node: water_node(&project.graph, &height).expect("island water"),
        },
        height,
        world: project.world.clone(),
    };
    for kind in MapStyleKind::ALL {
        let chain = recipe(kind, &inputs);
        assert!(!chain.nodes.is_empty(), "{kind:?}");
        chain
            .check(&reg)
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert!(
            chain.nodes.iter().all(|n| n.note.is_some()),
            "{kind:?}: every node says what it does"
        );
    }
}

#[test]
fn the_check_names_a_wrong_parameter() {
    let reg = registry();
    let mut c = StyleChain::new();
    let mut n = NodeDoc::new(PALETTE_MAP_TYPE);
    n.params.set("hue", ParamValue::Float(1.0));
    c.add(n, 0, 0, "test");
    let e = c.check(&reg).expect_err("unknown parameter");
    assert!(e.contains("`hue`"), "{e}");
    let mut c = StyleChain::new();
    c.add(NodeDoc::new("color.nothing"), 0, 0, "test");
    assert!(c.check(&reg).is_err());
}

#[test]
fn a_style_on_hills_adds_water_on_a_branch_and_keeps_the_height_output() {
    let before = generated(GenKind::Hills);
    let height = height_end(&before.graph).expect("height end");
    for kind in MapStyleKind::ALL {
        let (after, plan) = styled(&before, kind);
        let g = &after.graph;
        assert_eq!(height_end(g), Some(height.clone()), "{kind:?}: height kept");
        assert_eq!(count_type(g, WATER_BODIES_TYPE), 1, "{kind:?}");
        let out = colour_output(g).expect("colour output");
        assert_eq!(out, plan.colour_out);
        assert_eq!(source(g, out, "color").map(|p| p.node), Some(plan.last));
        let record = applied(&after).expect("record");
        assert_eq!(record.kind, kind);
        assert_eq!(record.nodes, plan.nodes);
        assert!(
            frames(&after)
                .iter()
                .any(|f| f.title == kind.frame_title() && f.nodes.contains(&plan.last)),
            "{kind:?}: the style's frame"
        );
    }
}

/// The Water Bodies of a style keeps off the lava of the nearest Lava Flow that is not muted.
#[test]
fn the_water_of_a_style_keeps_off_the_lava() {
    let mut p = generated(GenKind::Hills);
    let out = height_end(&p.graph).expect("height end");
    let writes_height =
        |e: &Edge| e.from == out && is_output_writing(&p.graph, e.to.node, "height");
    let last = p.graph.edges.iter().find(|e| writes_height(e)).cloned();
    let last = last.expect("height wire");
    p.graph.disconnect(&last);
    let near = p.graph.add_node(NodeDoc::new("landform.lava_flow"));
    let far = p.graph.add_node(NodeDoc::new("landform.lava_flow"));
    let height = |n: NodeId| PortRef::new(n, "height");
    for (from, to) in [
        (out, height(far)),
        (height(far), height(near)),
        (height(near), last.to),
    ] {
        p.graph.connect(Edge { from, to, slot: 0 }).expect("wire");
    }
    let lava = |p: &Project, kind| {
        let (after, _) = styled(p, kind);
        let water = after.graph.nodes.iter();
        let mut water = water.filter(|(_, n)| n.type_id == WATER_BODIES_TYPE);
        let id = *water.next().expect("water").0;
        source(&after.graph, id, "lava")
    };
    for kind in MapStyleKind::ALL {
        assert_eq!(lava(&p, kind), Some(PortRef::new(near, "lava")), "{kind:?}");
    }
    let natural = MapStyleKind::Natural;
    // the last node moves the ground, so the lava does not fit it
    let mut moved = p.clone();
    let tile = moved.graph.add_node(NodeDoc::new("compose.seamless_tile"));
    let last =
        moved.graph.edges.iter().find(|e| {
            e.from == height(near) && is_output_writing(&moved.graph, e.to.node, "height")
        });
    let last = last.cloned().expect("height wire");
    moved.graph.disconnect(&last);
    for (from, to) in [(height(near), height(tile)), (height(tile), last.to)] {
        moved
            .graph
            .connect(Edge { from, to, slot: 0 })
            .expect("wire");
    }
    assert_eq!(lava(&moved, natural), None);
    p.graph.nodes.get_mut(&near).expect("near").bypass = true;
    assert_eq!(lava(&p, natural), Some(PortRef::new(far, "lava")));
    p.graph.nodes.get_mut(&far).expect("far").bypass = true;
    assert_eq!(lava(&p, natural), None);
}

#[test]
fn the_colour_nodes_of_the_user_are_kept_in_a_frame() {
    let before = generated(GenKind::Hills);
    let palette = before
        .graph
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == PALETTE_MAP_TYPE)
        .map(|(id, _)| *id)
        .expect("starter palette map");
    let (after, plan) = styled(&before, MapStyleKind::Natural);
    assert_eq!(plan.kept, vec![palette]);
    assert!(after.graph.nodes.contains_key(&palette), "not deleted");
    let earlier: Vec<FrameDoc> = frames(&after)
        .into_iter()
        .filter(|f| f.title == EARLIER_FRAME)
        .collect();
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0].nodes, vec![palette]);
    assert!(
        !frames(&after)
            .iter()
            .any(|f| f.title != EARLIER_FRAME && f.nodes.contains(&palette)),
        "moved out of its old frame"
    );
}

#[test]
fn an_island_reuses_the_water_bodies_of_its_chain() {
    let before = generated(GenKind::Island);
    assert_eq!(count_type(&before.graph, WATER_BODIES_TYPE), 1);
    let (after, plan) = styled(&before, MapStyleKind::InverseGrey);
    assert_eq!(count_type(&after.graph, WATER_BODIES_TYPE), 1);
    let water = height_end(&after.graph).expect("height").node;
    assert_eq!(after.graph.nodes[&water].type_id, WATER_BODIES_TYPE);
    assert!(
        after
            .graph
            .edges
            .iter()
            .any(|e| e.from.node == water && plan.nodes.contains(&e.to.node)),
        "the style reads the water of the chain"
    );
}

#[test]
fn another_style_replaces_the_nodes_of_the_first() {
    let first = generated(GenKind::Hills);
    let (once, a) = styled(&first, MapStyleKind::Natural);
    let (twice, b) = styled(&once, MapStyleKind::OldMap);
    for n in &a.nodes {
        assert!(!twice.graph.nodes.contains_key(n), "{n:?} removed");
    }
    assert_eq!(applied(&twice).map(|r| r.kind), Some(MapStyleKind::OldMap));
    assert_eq!(
        count_type(&twice.graph, WATER_BODIES_TYPE),
        1,
        "water reused"
    );
    assert_eq!(colour_output(&twice.graph), Some(b.colour_out));
    assert!(b.kept.is_empty(), "the style's own nodes are not kept");
    assert!(
        !frames(&twice)
            .iter()
            .any(|f| f.title == MapStyleKind::Natural.frame_title()),
        "the old style's frame goes"
    );
    // the same style again resets it: same number of nodes
    let (thrice, _) = styled(&twice, MapStyleKind::OldMap);
    assert_eq!(thrice.graph.nodes.len(), twice.graph.nodes.len());
}

#[test]
fn a_document_without_a_colour_output_gets_one() {
    let mut p = generated(GenKind::Hills);
    let out = colour_output(&p.graph).expect("starter colour output");
    p.graph.remove_node(out);
    let (after, plan) = styled(&p, MapStyleKind::Natural);
    assert_eq!(colour_output(&after.graph), Some(plan.colour_out));
    assert_ne!(plan.colour_out, out);
}

#[test]
fn a_document_without_a_height_output_is_refused() {
    let mut p = generated(GenKind::Hills);
    let h = p
        .graph
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, "height"))
        .map(|(id, _)| *id)
        .expect("height output");
    p.graph.remove_node(h);
    assert!(!can_apply(&p));
    let e = plan(&p, &registry(), MapStyleKind::Natural).expect_err("refused");
    assert_eq!(e, NO_HEIGHT_OUTPUT);
}

#[test]
fn apply_is_one_undo_step_that_restores_the_document() {
    let before = generated(GenKind::Hills);
    let mut state = AppState::new(Arc::new(registry()));
    state.replace_document(Document::from_project(before.clone(), None));
    assert_eq!(apply(&mut state, MapStyleKind::InverseGrey), Outcome::Done);
    assert_eq!(state.history.undo_label(), Some(UNDO_LABEL));
    assert_ne!(state.doc.project.graph, before.graph);
    let doc = &mut state.doc;
    state.history.undo(doc).expect("undo");
    // the id counter does not go back (ids are never used again), the graph does
    assert_eq!(state.doc.project.graph.nodes, before.graph.nodes);
    assert_eq!(state.doc.project.graph.edges, before.graph.edges);
    assert_eq!(state.doc.project.settings, before.settings);
}

#[test]
fn every_style_exports_a_colour_image_of_the_asked_size() {
    let reg = Arc::new(registry());
    let engine = Arc::new(Engine::new(reg.clone(), Budget::default()));
    let dir = tempfile::tempdir().expect("tmp");
    let before = generated(GenKind::Island);
    for kind in MapStyleKind::ALL {
        let (after, plan) = styled(&before, kind);
        let source = colour_source(&after.graph, None).expect("colour source");
        assert_eq!(source.node, plan.last);
        let opts = EvalOpts {
            world: after.world.clone(),
            ..EvalOpts::default()
        };
        let settings = ExportSettings {
            size_px: 64,
            ..ExportSettings::default()
        };
        let snap = GraphSnapshot::new(after.graph.clone(), 1);
        let path = dir.path().join(kind.id());
        let job = export_color_image(&engine, snap, source, None, None, opts, settings, &path)
            .expect("job");
        let done = job
            .wait(Duration::from_secs(300))
            .expect("in time")
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert_eq!(done.path, path.with_extension("png"));
        assert_eq!(done.size_px, [64, 64]);
        let bytes = std::fs::read(&done.path).expect("file");
        assert_eq!(&bytes[1..4], b"PNG");
        // The island has land and sea, so the map has light and dark parts: a picture of one
        // colour means that a layer covers all of it (for example a mask in the wrong slot).
        let img = terrane_core::io::image_in::decode_png(&bytes).expect("decode");
        let c = img.channels as usize;
        let luma: Vec<f32> = img
            .data
            .chunks(c)
            .map(|p| (p[0] + p[1] + p[2]) / 3.0)
            .collect();
        let (lo, hi) = luma
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(
            hi - lo > 0.25,
            "{kind:?}: the picture is almost one colour (from {lo} to {hi})"
        );
    }
}

/// A Palette Map of a recipe with a manual range that reads a Noise of the recipe sets the
/// range of that noise: the default manual range (0 to 4,096 m) makes a noise from 0 to 1 one
/// colour.
#[test]
fn a_manual_ramp_on_a_noise_has_the_range_of_the_noise() {
    let project = generated(GenKind::Island);
    let height = height_end(&project.graph).expect("height end");
    let inputs = StyleInputs {
        water: WaterPorts {
            node: water_node(&project.graph, &height).expect("island water"),
        },
        height,
        world: project.world.clone(),
    };
    let float = |n: &NodeDoc, id: &str| match n.params.get(id) {
        Some(ParamValue::Float(v)) => Some(*v),
        _ => None,
    };
    for kind in MapStyleKind::ALL {
        let chain = recipe(kind, &inputs);
        for w in chain.wires.iter().filter(|w| w.input == "value") {
            let StyleFrom::Node(from, _) = w.from else {
                continue;
            };
            let (noise, ramp) = (&chain.nodes[from], &chain.nodes[w.to]);
            let manual = ramp.params.get("range") == Some(&ParamValue::Enum("manual".into()));
            if noise.type_id != crate::generate::NOISE_TYPE
                || ramp.type_id != PALETTE_MAP_TYPE
                || !manual
            {
                continue;
            }
            let base = float(noise, "base").unwrap_or(0.0);
            let amp = float(noise, "amplitude").expect("amplitude");
            let (lo, hi) = (float(ramp, "low"), float(ramp, "high"));
            assert!(
                lo.is_some_and(|l| l <= base + 0.5 * amp)
                    && hi.is_some_and(|h| h >= base + 0.5 * amp && h <= base + 2.0 * amp),
                "{kind:?}: node {} reads a noise of {base} + {amp} with the range {lo:?} .. {hi:?}",
                w.to
            );
        }
    }
}

/// Version 1.1.2 and older move the masks of the upper layers into the empty slots, so a
/// Color Layers node of a recipe must have a mask in every slot below its top mask.
#[test]
fn no_recipe_has_an_empty_mask_slot_under_a_mask() {
    let project = generated(GenKind::Island);
    let height = height_end(&project.graph).expect("height end");
    let inputs = StyleInputs {
        water: WaterPorts {
            node: water_node(&project.graph, &height).expect("island water"),
        },
        height,
        world: project.world.clone(),
    };
    for kind in MapStyleKind::ALL {
        let chain = recipe(kind, &inputs);
        for (i, n) in chain.nodes.iter().enumerate() {
            if n.type_id != old_map::COLOR_LAYERS_TYPE {
                continue;
            }
            let slots: BTreeSet<u32> = chain
                .wires
                .iter()
                .filter(|w| w.to == i && w.input == "layer_masks")
                .map(|w| w.slot)
                .collect();
            let count = slots.len() as u32;
            assert!(
                slots.iter().all(|&s| s < count),
                "{kind:?}: node {i} has the mask slots {slots:?}"
            );
        }
    }
}

#[test]
fn the_viewport_drapes_the_style_on_the_height() {
    // The viewport pairs a height with the colour that was made from it
    // (`view_pair::pair_for`): the walk from the colour Output goes through each node's
    // primary input, so a recipe's last node must reach the height there, not a Noise node.
    let reg = registry();
    for doc_kind in [GenKind::Hills, GenKind::Island] {
        let before = generated(doc_kind);
        for kind in MapStyleKind::ALL {
            let (after, plan) = styled(&before, kind);
            let g = &after.graph;
            let height_out = g
                .nodes
                .iter()
                .find(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, "height"))
                .map(|(id, _)| PortRef::new(*id, "height"))
                .expect("height output");
            let pair = crate::view_pair::pair_for(g, &reg, &height_out, None);
            assert_eq!(
                pair.color,
                Some(PortRef::new(plan.colour_out, "color")),
                "{doc_kind:?} {kind:?}: the viewport shows another colour"
            );
        }
    }
}

/// The nodes upstream of the height Output (the height chain), with their documents.
fn height_chain(g: &GraphDoc) -> Vec<(NodeId, NodeDoc)> {
    let out = g
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, "height"))
        .map(|(id, _)| *id)
        .expect("height output");
    let mut seen = vec![out];
    let mut i = 0;
    while i < seen.len() {
        let to = seen[i];
        for e in g.edges.iter().filter(|e| e.to.node == to) {
            if !seen.contains(&e.from.node) {
                seen.push(e.from.node);
            }
        }
        i += 1;
    }
    seen.sort();
    seen.into_iter()
        .map(|id| (id, g.nodes[&id].clone()))
        .collect()
}

#[test]
fn undo_and_redo_of_each_style_keep_the_height_chain() {
    let before = generated(GenKind::Island);
    let chain = height_chain(&before.graph);
    let mut state = AppState::new(Arc::new(registry()));
    state.replace_document(Document::from_project(before.clone(), None));
    for kind in MapStyleKind::ALL {
        assert_eq!(apply(&mut state, kind), Outcome::Done);
        let styled = state.doc.project.clone();
        assert_eq!(height_chain(&styled.graph), chain, "{kind:?}: height chain");
        let doc = &mut state.doc;
        state.history.undo(doc).expect("undo");
        assert_ne!(state.doc.project.graph, styled.graph, "{kind:?}: undo");
        let doc = &mut state.doc;
        state.history.redo(doc).expect("redo");
        assert_eq!(state.doc.project.graph, styled.graph, "{kind:?}: redo");
        assert_eq!(
            state.doc.project.settings, styled.settings,
            "{kind:?}: redo"
        );
        assert_eq!(applied(&state.doc.project).map(|r| r.kind), Some(kind));
    }
    // Each apply after the first replaced the style before it: one style frame, one
    // colour Output, one Water Bodies node.
    let g = &state.doc.project.graph;
    assert_eq!(count_type(g, WATER_BODIES_TYPE), 1);
    let colour_outputs = g
        .nodes
        .values()
        .filter(|n| n.type_id == OUTPUT_TYPE && writes(n, "color"))
        .count();
    assert_eq!(colour_outputs, 1);
    let style_frames = frames(&state.doc.project)
        .iter()
        .filter(|f| MapStyleKind::ALL.iter().any(|k| f.title == k.frame_title()))
        .count();
    assert_eq!(style_frames, 1);
}

/// How much lighter the slopes to the light (north-west) are than the slopes away from it, in an
/// exported island: 1 without shading.
fn light_on_slopes(project: &Project, relief: bool, dir: &std::path::Path) -> f32 {
    let engine = Arc::new(Engine::new(Arc::new(registry()), Budget::default()));
    let source = colour_source(&project.graph, None).expect("colour source");
    let height = relief::height_for(&project.graph, &registry(), &source, &[]).expect("height");
    let opts = EvalOpts {
        world: project.world.clone(),
        ..EvalOpts::default()
    };
    let settings = ExportSettings {
        size_px: 128,
        format: ImageFormat::Png,
        relief,
        waves: false,
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let path = dir.join(format!("relief-{relief}"));
    let done = export_color_image(
        &engine,
        snap.clone(),
        source,
        Some(height.clone()),
        None,
        opts.clone(),
        settings,
        &path,
    )
    .expect("job")
    .wait(Duration::from_secs(300))
    .expect("in time")
    .expect("exported");
    assert_eq!(done.relief, relief);
    let img = terrane_core::io::image_in::decode_png(&std::fs::read(done.path).expect("file"))
        .expect("decode");
    let (c, w) = (img.channels as usize, img.w as usize);
    let luma: Vec<f32> = img
        .data
        .chunks(c)
        .map(|p| (p[0] + p[1] + p[2]) / 3.0)
        .collect();
    let token = terrane_core::eval::request::CancelToken::new();
    let h = crate::generate::evaluate_field(&engine, &snap, &height, 128, &opts, &token)
        .expect("height");
    let ground = h.data();
    let mut sums = [(0.0_f32, 0.0_f32); 2];
    for y in 1..w - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            // ground that rises to the south-east looks to the north-west
            let rise = (ground[i + 1] - ground[i - 1]) + (ground[i + w] - ground[i - w]);
            if ground[i] > 0.0 && rise.abs() > 40.0 {
                let side = &mut sums[usize::from(rise < 0.0)];
                *side = (side.0 + luma[i], side.1 + 1.0);
            }
        }
    }
    let [lit, dark] = sums.map(|(sum, n)| sum / n);
    lit / dark
}

#[test]
fn the_relief_makes_the_slopes_to_the_light_lighter_than_the_others() {
    let project = generated(GenKind::Island);
    let dir = tempfile::tempdir().expect("tmp");
    let flat = light_on_slopes(&project, false, dir.path());
    let shaded = light_on_slopes(&project, true, dir.path());
    assert!(shaded > 1.25 * flat, "flat {flat}, shaded {shaded}");
}

#[test]
fn the_relief_needs_a_height_and_a_colour_without_light() {
    let project = generated(GenKind::Island);
    let g = &project.graph;
    let colour = colour_source(g, None).expect("colour source");
    let reg = registry();
    let height = relief::height_for(g, &reg, &colour, &[]).expect("height");
    assert_eq!(Some(&height), height_end(g).as_ref());
    for kind in MapStyleKind::ALL {
        let (after, plan) = styled(&project, kind);
        let colour = colour_source(&after.graph, None).expect("colour source");
        assert_eq!(
            relief::height_for(&after.graph, &reg, &colour, &plan.nodes),
            Err(FINISHED_LOOK),
            "{kind:?}"
        );
    }
    // the result has a relief shade, so a second one is refused
    let mut lit = g.clone();
    let out =
        relief::add_relief(&mut lit, &reg, &colour, &height, &project.world, 3.0).expect("added");
    assert_eq!(
        relief::height_for(&lit, &reg, &out, &[]),
        Err(FINISHED_LOOK)
    );
    // a muted one adds no light
    for n in lit.nodes.values_mut() {
        n.bypass = n.type_id == old_map::RELIEF_SHADE_TYPE;
    }
    assert_eq!(
        relief::height_for(&lit, &reg, &out, &[]),
        Ok(height.clone())
    );
    let mut bare = g.clone();
    bare.edges
        .retain(|e| e.to.port != "height" || e.from != height);
    assert_eq!(
        relief::height_for(&bare, &reg, &colour, &[]),
        Err(NO_HEIGHT_OUTPUT)
    );
}

#[test]
fn the_relief_uses_known_nodes_and_keeps_a_manual_range() {
    let project = generated(GenKind::Island);
    let reg = registry();
    let palette = |g: &GraphDoc| {
        g.nodes
            .values()
            .find(|n| n.type_id == PALETTE_MAP_TYPE)
            .and_then(|n| n.params.get("range").cloned())
    };
    for (before, after) in [("auto", "land"), ("world", "land"), ("manual", "manual")] {
        let mut g = project.graph.clone();
        for n in g.nodes.values_mut() {
            if n.type_id == PALETTE_MAP_TYPE {
                n.params.set("range", ParamValue::Enum(before.into()));
            }
        }
        let colour = colour_source(&g, None).expect("colour source");
        let height = height_end(&g).expect("height");
        relief::add_relief(&mut g, &reg, &colour, &height, &project.world, 3.0).expect("added");
        assert_eq!(palette(&g), Some(ParamValue::Enum(after.into())));
        let added = |id: &&NodeId| !project.graph.nodes.contains_key(id);
        for n in g.nodes.keys().filter(added).map(|id| &g.nodes[id]) {
            let spec = reg.spec(&n.type_id).expect("installed");
            for (id, value) in n.params.iter() {
                let p = spec.params.iter().find(|p| p.id == id).expect("parameter");
                p.check(value)
                    .unwrap_or_else(|e| panic!("{}: {id}: {e}", n.type_id));
            }
        }
        for e in &g.edges {
            let to = reg.spec(&g.nodes[&e.to.node].type_id).expect("installed");
            let known = to.inputs.iter().any(|i| i.id == e.to.port);
            let mask = to.framework_input(&e.to.port).is_some();
            assert!(known || mask, "{:?}", e.to);
        }
    }
}

fn template(name: &str) -> Project {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/templates");
    let path = std::path::Path::new(dir).join(format!("{name}.terrane"));
    Project::load(&path).expect("template").project
}

#[test]
fn a_map_sheet_is_a_finished_look_unless_it_is_muted() {
    let reg = registry();
    for name in ["topographic-map", "life-and-civilization", "weather-map"] {
        let mut g = template(name).graph;
        let colour = colour_source(&g, None).expect("colour source");
        let relief = |g: &GraphDoc| relief::height_for(g, &reg, &colour, &[]).err();
        let waves = |g: &GraphDoc| sources_for(g, &reg, &colour, None).err();
        assert_eq!(relief(&g), Some(FINISHED_LOOK), "{name}");
        assert_eq!(waves(&g), Some(FINISHED_LOOK), "{name}");
        for n in g.nodes.values_mut() {
            n.bypass = n.type_id == MAP_SHEET_TYPE;
        }
        assert_ne!(relief(&g), Some(FINISHED_LOOK), "{name}: muted");
        assert_ne!(waves(&g), Some(FINISHED_LOOK), "{name}: muted");
    }
}

#[test]
fn the_relief_spares_only_water_that_the_colour_shows() {
    let project = template("island-and-coast");
    let reg = registry();
    let masks = |g: &GraphDoc, colour: &PortRef| {
        let height = height_end(g).expect("height");
        let mut g = g.clone();
        relief::add_relief(&mut g, &reg, colour, &height, &project.world, 3.0).expect("added");
        assert!(g.check(&reg).is_empty(), "{:?}", g.check(&reg));
        g.edges.iter().filter(|e| e.to.port == "fx.mask").count()
    };
    let g = &project.graph;
    let shown = colour_source(g, None).expect("colour source");
    assert_eq!(masks(g, &shown), 2, "both shades leave the water alone");
    // the colours of the ground alone show the dry floor of the sea, so it gets shade
    let palette = g.nodes.iter().find(|(_, n)| n.type_id == PALETTE_MAP_TYPE);
    let ground = PortRef::new(*palette.expect("palette").0, "color");
    assert_eq!(masks(g, &ground), 0);
    // a palette that paints only the salt water shows water, too
    let mut salt = g.clone();
    let height = height_end(g).expect("height");
    let bodies = water_node(g, &height).expect("water");
    salt.connect(Edge {
        from: PortRef::new(bodies, "salt_water"),
        to: PortRef::new(ground.node, "salt_water"),
        slot: 0,
    })
    .expect("salt wire");
    assert_eq!(masks(&salt, &ground), 2);
}

#[test]
fn a_wide_low_world_gets_as_much_shade_as_a_steep_one() {
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::region::Region;
    let waves = |px: f64, height: f32| {
        Field::from_fn(
            FieldKind::Height,
            Region::on_grid(px, 0, 0, 64, 64),
            |x, _, _| height * (x as f32 * 0.4).sin(),
        )
    };
    let steep = relief::exaggeration(&waves(30.0, 40.0), 0.0);
    let wide = relief::exaggeration(&waves(90.0, 40.0), 0.0);
    assert!((wide / steep - 3.0).abs() < 0.01, "{steep} {wide}");
    // flat ground: no shade to make, no division by zero
    assert_eq!(relief::exaggeration(&waves(30.0, 0.0), 0.0), 1.0);
}

/// Export the colour of `project` as EXR with the asked looks; the decoded pixels and whether
/// the image has waves.
fn exported(
    engine: &Arc<Engine>,
    project: &Project,
    (relief, waves): (bool, bool),
    path: &std::path::Path,
) -> (Vec<f32>, bool) {
    let source = colour_source(&project.graph, None).expect("colour source");
    let water = sources_for(
        &project.graph,
        &registry(),
        &source,
        applied(project).map(|r| r.kind),
    )
    .ok();
    let height = height_end(&project.graph);
    let opts = EvalOpts {
        world: project.world.clone(),
        ..EvalOpts::default()
    };
    let settings = ExportSettings {
        size_px: WAVES_TEST_PX,
        format: ImageFormat::Exr,
        relief,
        waves,
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 1);
    let done = export_color_image(engine, snap, source, height, water, opts, settings, path)
        .expect("job")
        .wait(Duration::from_secs(300))
        .expect("in time")
        .expect("exported");
    assert_eq!(done.size_px, [WAVES_TEST_PX; 2]);
    let bytes = std::fs::read(&done.path).expect("file");
    let img = terrane_core::io::image_in::decode_exr(&bytes).expect("decode");
    assert_eq!(img.channels, 4);
    (img.data, done.waves)
}

const WAVES_TEST_PX: u32 = 128;

/// The water type of each pixel of the images of [`exported`].
fn water_type(engine: &Engine, project: &Project, bodies: NodeId) -> Vec<f32> {
    let opts = EvalOpts {
        world: project.world.clone(),
        quality: terrane_core::ctx::Quality::Final,
        context_res: super::export::context_res_for(WAVES_TEST_PX),
        ..EvalOpts::default()
    };
    let kind = crate::generate::evaluate_field(
        engine,
        &GraphSnapshot::new(project.graph.clone(), 1),
        &PortRef::new(bodies, "water_type"),
        WAVES_TEST_PX,
        &opts,
        &terrane_core::eval::request::CancelToken::new(),
    )
    .expect("water type");
    let n = WAVES_TEST_PX as usize;
    // the first row of a file is the north, the first row of a field is the south
    kind.data().chunks(n).rev().flatten().copied().collect()
}

#[test]
fn waves_change_the_image_only_on_and_near_the_water() {
    /// How far from water a pixel may change (the foam and the soft edge of rivers).
    const NEAR_PX: usize = 3;
    let engine = Arc::new(Engine::new(Arc::new(registry()), Budget::default()));
    let dir = tempfile::tempdir().expect("tmp");
    let (project, _) = styled(&generated(GenKind::Island), MapStyleKind::Natural);
    let (flat, no) = exported(&engine, &project, (false, false), &dir.path().join("flat"));
    let (waves, yes) = exported(&engine, &project, (false, true), &dir.path().join("waves"));
    assert!(!no);
    assert!(yes);

    let height = height_end(&project.graph).expect("height end");
    let bodies = water_node(&project.graph, &height).expect("island water");
    let n = WAVES_TEST_PX as usize;
    let kind = water_type(&engine, &project, bodies);
    let near_water = |i: usize| {
        let (x, y) = (i % n, i / n);
        (y.saturating_sub(NEAR_PX)..=(y + NEAR_PX).min(n - 1)).any(|y| {
            (x.saturating_sub(NEAR_PX)..=(x + NEAR_PX).min(n - 1)).any(|x| kind[y * n + x] >= 0.5)
        })
    };
    let (mut wet, mut changed, mut dry) = (0, 0, 0);
    for (i, (a, b)) in flat.chunks(4).zip(waves.chunks(4)).enumerate() {
        assert_eq!(a[3], b[3], "pixel {i}: alpha is kept");
        assert!(b.iter().all(|v| v.is_finite()), "pixel {i}: {b:?}");
        if kind[i] >= 0.5 {
            wet += 1;
            changed += usize::from(a != b);
        } else if !near_water(i) {
            dry += 1;
            assert_eq!(a, b, "dry pixel {i} changed");
        }
    }
    assert!(wet > 100 && dry > 100, "{wet} wet, {dry} dry");
    assert!(changed * 10 > wet * 9, "{changed} of {wet} changed");
}

#[test]
fn a_project_without_water_bodies_exports_without_waves() {
    let engine = Arc::new(Engine::new(Arc::new(registry()), Budget::default()));
    let dir = tempfile::tempdir().expect("tmp");
    let project = generated(GenKind::Hills);
    assert_eq!(count_type(&project.graph, WATER_BODIES_TYPE), 0);
    let source = colour_source(&project.graph, None).expect("colour source");
    assert_eq!(
        sources_for(&project.graph, &registry(), &source, None).err(),
        Some(NO_WATER)
    );
    let (asked, waves) = exported(&engine, &project, (false, true), &dir.path().join("asked"));
    assert!(!waves);
    let (flat, _) = exported(&engine, &project, (false, false), &dir.path().join("flat"));
    assert!(asked == flat, "the same image");
}

#[test]
fn only_the_finished_looks_have_no_waves() {
    let before = generated(GenKind::Hills);
    for kind in MapStyleKind::ALL {
        let (after, _) = styled(&before, kind);
        let source = colour_source(&after.graph, None).expect("colour source");
        let water = sources_for(&after.graph, &registry(), &source, Some(kind));
        match kind {
            MapStyleKind::Natural => assert!(water.is_ok()),
            _ => assert_eq!(water.err(), Some(FINISHED_LOOK), "{kind:?}"),
        }
    }
}

#[test]
fn the_relief_gives_no_shade_to_the_sea_and_the_lakes() {
    let engine = Arc::new(Engine::new(Arc::new(registry()), Budget::default()));
    let dir = tempfile::tempdir().expect("tmp");
    let project = template("island-and-coast");
    let (plain, _) = exported(&engine, &project, (false, false), &dir.path().join("plain"));
    let (relief, _) = exported(&engine, &project, (true, false), &dir.path().join("relief"));
    let bodies = project.graph.nodes.iter();
    let bodies = bodies.filter(|(_, n)| n.type_id == WATER_BODIES_TYPE);
    let bodies = *bodies.map(|(id, _)| id).next().expect("water");
    let kind = water_type(&engine, &project, bodies);
    let (mut water, mut land, mut shaded) = (0, 0, 0);
    for (i, kind) in kind.iter().enumerate() {
        let of = |img: &[f32]| img[i * 4..][..4].to_vec();
        if *kind >= 2.0 {
            water += 1;
            assert_eq!(of(&relief), of(&plain), "water pixel {i}");
        } else {
            land += 1;
            shaded += usize::from(of(&relief) != of(&plain));
        }
    }
    assert!(water > 1000 && land > 1000, "{water} water, {land} land");
    assert!(shaded * 10 > land * 9, "{shaded} of {land} shaded");
}

#[test]
fn waves_go_over_the_relief_and_leave_the_land_of_it_alone() {
    let engine = Arc::new(Engine::new(Arc::new(registry()), Budget::default()));
    let dir = tempfile::tempdir().expect("tmp");
    let project = generated(GenKind::Island);
    let at = |name: &str| dir.path().join(name);
    let (plain, _) = exported(&engine, &project, (false, false), &at("plain"));
    let (relief, no) = exported(&engine, &project, (true, false), &at("relief"));
    let (waves, _) = exported(&engine, &project, (false, true), &at("waves"));
    let (both, yes) = exported(&engine, &project, (true, true), &at("both"));
    assert!(!no && yes);
    // only the results in the cache are charged: the export gave its own memory back
    assert_eq!(engine.budget().used(), engine.cache().bytes());
    // the painted picture did not come into the cache
    let (again, _) = exported(&engine, &project, (true, false), &at("again"));
    assert!(
        again == relief,
        "the relief without waves is the same as before"
    );

    let (mut land, mut shaded, mut sea) = (0, 0, 0);
    for (i, both) in both.chunks(4).enumerate() {
        let of = |img: &[f32]| img[i * 4..][..4] == *both;
        if of(&relief) {
            land += 1;
            shaded += usize::from(!of(&plain));
        } else if of(&waves) {
            // the open water covers the shade
            sea += 1;
        }
    }
    assert!(land > 1000 && sea > 1000, "{land} land, {sea} sea");
    assert!(shaded * 10 > land * 9, "{shaded} of {land} shaded");
}
