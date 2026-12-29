use std::path::Path;
use std::sync::Arc;

use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{GraphPatch, GraphSnapshot, NodeDoc};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

use super::*;
use crate::engine_bridge::{default_target, output_of};
use crate::guide::catalog::{self, Catalog};
use crate::tutorial::{Condition, LESSON_FILES, Lesson};
use crate::view_pair::pair_for;

/// Pixels of the maps that the tests calculate, and of their simulations.
const RES: u32 = 64;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn maps() -> &'static [MapType] {
    let m = Maps::builtin();
    assert_eq!(m.types.len(), 4, "the file parses");
    &m.types
}

fn template(map: &MapType) -> Project {
    let stem = map.template.to_lowercase().replace(' ', "-");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
    let p = dir.join(format!("{stem}.terrane"));
    Project::load(&p)
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
        .project
}

fn lesson(map: &MapType) -> Lesson {
    let file = LESSON_FILES.iter().find(|(id, _)| *id == map.lesson);
    Lesson::parse(file.expect("the lesson of the map").1).expect("lesson")
}

#[test]
fn the_map_types_parse() {
    assert!(Maps::parse("{}").is_err());
    let newer = MAPS_JSON.replacen("\"version\": 1", "\"version\": 2", 1);
    assert!(Maps::parse(&newer).unwrap_err().contains("version 2"));
    let ids: Vec<&str> = maps().iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["topographic", "render3d", "weather", "civilization"]);
    let counts: Vec<usize> = maps().iter().map(|m| m.nodes.len()).collect();
    assert_eq!(counts, [8, 12, 15, 24]);
}

#[test]
fn a_map_type_agrees_with_the_catalog() {
    let c = Catalog::builtin();
    for m in maps() {
        let named = c.graphs.iter().find(|g| g.id == m.id).expect(&m.id);
        assert_eq!(named.label, m.label);
        for n in &m.nodes {
            let entry = c.entry(&n.type_id).expect(&n.type_id);
            assert_eq!(
                entry.graphs.get(&m.id),
                Some(&catalog::Role::Main),
                "{} {}: the filter Map finds the nodes of the lesson",
                m.id,
                n.type_id
            );
        }
    }
}

/// Every sentence is short, and every part has a reason.
#[test]
fn the_reasons_are_short_sentences() {
    for m in maps() {
        let nodes = m.nodes.iter();
        let texts = nodes.flat_map(|n| {
            let choices = n.choices.iter().map(|c| &c.text);
            std::iter::once(&n.why).chain(choices)
        });
        for text in texts.chain(m.left_out.iter().map(|l| &l.why)) {
            assert!(text.ends_with('.'), "{text}");
            for s in text.split(['.', ':']) {
                let words = s.split_whitespace().count();
                assert!(words <= 20, "{}: {words} words in {s:?}", m.id);
            }
        }
    }
}

#[test]
fn the_parts_of_a_map_name_real_nodes_once() {
    let reg = registry();
    for m in maps() {
        let mut keys: Vec<&str> = m.nodes.iter().map(|n| n.key.as_str()).collect();
        let framed = m.frames.iter().flat_map(|f| &f.nodes);
        let mut framed: Vec<&str> = framed.map(String::as_str).collect();
        keys.sort_unstable();
        framed.sort_unstable();
        assert_eq!(keys, framed, "{}: each node is in one frame", m.id);
        keys.dedup();
        assert_eq!(keys.len(), m.nodes.len(), "{}: a key is there twice", m.id);
        for n in &m.nodes {
            assert!(reg.spec(&n.type_id).is_some(), "{}", n.type_id);
            assert!(
                n.role == Role::Optional || n.without.is_none(),
                "{} {}: the map does not work without it",
                m.id,
                n.key
            );
            for c in &n.choices {
                let spec = |key: &str| {
                    let n = m.nodes.iter().find(|n| n.key == key).expect(key);
                    reg.spec(&n.type_id).expect(key)
                };
                match &c.what {
                    ChoiceUse::Node { type_id } => assert!(reg.spec(type_id).is_some()),
                    ChoiceUse::Setting { key, param } => {
                        assert!(spec(key).param(param).is_some(), "{key} {param}");
                    }
                    ChoiceUse::Output { key, port } => {
                        assert!(spec(key).output(port).is_some(), "{key} {port}");
                    }
                }
            }
        }
        for l in &m.left_out {
            assert!(reg.spec(&l.type_id).is_some(), "{}", l.type_id);
        }
    }
}

#[test]
fn a_template_has_the_keys_the_notes_and_the_wires_of_its_map() {
    let notes: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_str(include_str!("../../../../../assets/guide/map_notes.json"))
            .expect("notes");
    for m in maps() {
        let doc = template(m);
        assert_eq!(doc.name, m.template);
        let g = MapGraph::new(m, &doc.graph, &doc.settings);
        assert_eq!(doc.graph.nodes.len(), m.nodes.len());
        for n in &m.nodes {
            let node = &doc.graph.nodes[&g.node(&n.key).expect(&n.key)];
            assert_eq!(node.type_id, n.type_id, "{} {}", m.id, n.key);
            assert_eq!(node.note.as_ref(), notes[&m.id].get(&n.key));
            assert!(!g.is_out(n), "{} {}: the template uses it", m.id, n.key);
        }
        let sorted = |mut e: Vec<Edge>| {
            e.sort_by_key(|e| format!("{e:?}"));
            e
        };
        assert_eq!(sorted(g.wires.clone()), sorted(doc.graph.edges.clone()));
    }
}

/// The graph of `map` after `ops`.
fn patched(graph: &GraphDoc, ops: Vec<GraphOp>) -> GraphDoc {
    let mut g = graph.clone();
    GraphPatch { ops }.apply(&mut g).expect("the edits apply");
    g
}

#[test]
fn use_it_again_brings_back_the_graph() {
    for m in maps() {
        let doc = template(m);
        let edges = |g: &GraphDoc| {
            let mut e: Vec<String> = g.edges.iter().map(|e| format!("{e:?}")).collect();
            e.sort_unstable();
            e
        };
        for n in m.nodes.iter().filter(|n| n.without.is_some()) {
            let ops = MapGraph::new(m, &doc.graph, &doc.settings).toggle(n);
            let without = patched(&doc.graph, ops.expect("something to change"));
            assert_ne!(without, doc.graph);
            let g = MapGraph::new(m, &without, &doc.settings);
            assert!(g.is_out(n), "{} {}", m.id, n.key);
            let again = patched(&without, g.toggle(n).expect("something to bring back"));
            assert!(!MapGraph::new(m, &again, &doc.settings).is_out(n));
            assert_eq!(again.nodes, doc.graph.nodes, "{} {}", m.id, n.key);
            assert_eq!(edges(&again), edges(&doc.graph), "{} {}", m.id, n.key);
        }
    }
}

#[test]
fn a_wire_that_the_user_made_in_the_meantime_stays() {
    let m = &maps()[0];
    let doc = template(m);
    let lakes = m.nodes.iter().find(|n| n.key == "lakes").expect("node");
    let g = MapGraph::new(m, &doc.graph, &doc.settings);
    let mut without = patched(&doc.graph, g.toggle(lakes).expect("edits"));
    let sheet = g.node("sheet").expect("sheet");
    let mine = Edge {
        from: PortRef::new(g.node("hills").expect("hills"), "height"),
        to: PortRef::new(sheet, "water"),
        slot: 0,
    };
    without.edges.push(mine.clone());
    let ops = MapGraph::new(m, &without, &doc.settings).toggle(lakes);
    let again = patched(&without, ops.expect("the other wire comes back"));
    assert!(again.edges.contains(&mine));
}

#[test]
fn a_deleted_node_and_another_document_have_no_edits() {
    let m = &maps()[0];
    let mut doc = template(m);
    let blur = m.nodes.iter().find(|n| n.key == "smooth").expect("node");
    assert_eq!(
        MapGraph::new(m, &doc.graph, &Map::new()).toggle(blur),
        None,
        "no keys"
    );
    let id = keys(&doc.settings)["smooth"];
    doc.graph.nodes.remove(&id);
    let g = MapGraph::new(m, &doc.graph, &doc.settings);
    assert_eq!((g.node("smooth"), g.toggle(blur)), (None, None));
}

/// The civilization map, whose layers have masks from several nodes.
fn civilization() -> (&'static MapType, Project) {
    let m = &maps()[3];
    (m, template(m))
}

fn part<'a>(m: &'a MapType, key: &str) -> &'a MapNode {
    m.nodes.iter().find(|n| n.key == key).expect(key)
}

/// The inspector takes a layer out together with its wires: the other layers move down.
fn without_layer(graph: &mut GraphDoc, layers: NodeId, slot: u32) {
    let node = graph.nodes.get_mut(&layers).expect("layers");
    let Some(ParamValue::List(mut list)) = node.params.get(LAYERS).cloned() else {
        panic!("a list");
    };
    list.remove(slot as usize);
    node.params.set(LAYERS, ParamValue::List(list));
    let in_list = |e: &Edge| e.to.node == layers && [LAYERS, LAYER_MASKS].contains(&&*e.to.port);
    graph.edges.retain(|e| !(in_list(e) && e.slot == slot));
    for e in graph.edges.iter_mut().filter(|e| in_list(e)) {
        e.slot -= u32::from(e.slot > slot);
    }
}

#[test]
fn a_layer_is_found_after_the_user_moved_it() {
    let (m, mut doc) = civilization();
    let layers = keys(&doc.settings)[LAYERS];
    without_layer(&mut doc.graph, layers, 1);
    for (key, now) in [("country", 1), ("border_line", 2)] {
        let g = MapGraph::new(m, &doc.graph, &doc.settings);
        let ops = g.toggle(part(m, key)).expect("edits");
        let off = patched(&doc.graph, ops);
        let Some(ParamValue::List(list)) = off.nodes[&layers].params.get(LAYERS) else {
            panic!("a list");
        };
        let hidden: Vec<usize> = (0..list.len())
            .filter(|i| list[*i].get(VISIBLE) == Some(&ParamValue::Bool(false)))
            .collect();
        assert_eq!(hidden, [now], "{key}");
    }
    // the layer itself is gone: there is nothing to hide
    without_layer(&mut doc.graph, layers, 1);
    let g = MapGraph::new(m, &doc.graph, &doc.settings);
    assert_eq!(g.toggle(part(m, "country")), None);
}

#[test]
fn a_wire_to_a_node_of_the_user_stays() {
    let (m, mut doc) = civilization();
    let flat = keys(&doc.settings)["flat"];
    let own = doc.graph.add_node(NodeDoc::new("basic.output"));
    let mine = Edge {
        from: PortRef::new(flat, "mask"),
        to: PortRef::new(own, "mask"),
        slot: 0,
    };
    doc.graph.edges.push(mine.clone());
    let toggle = |g: &GraphDoc| {
        let ops = MapGraph::new(m, g, &doc.settings).toggle(part(m, "flat"));
        patched(g, ops.expect("edits"))
    };
    let without = toggle(&doc.graph);
    assert!(without.edges.contains(&mine));
    assert!(MapGraph::new(m, &without, &doc.settings).is_out(part(m, "flat")));
    assert_eq!(toggle(&without).edges.len(), doc.graph.edges.len());
}

#[test]
fn a_new_node_of_the_type_takes_the_key_of_a_deleted_one() {
    let m = &maps()[0];
    let mut doc = template(m);
    let old = keys(&doc.settings)["smooth"];
    doc.graph.nodes.remove(&old);
    doc.graph
        .edges
        .retain(|e| e.from.node != old && e.to.node != old);
    assert!(!live_keys(&doc.graph, &doc.settings).contains_key("smooth"));
    let new = doc.graph.add_node(NodeDoc::new("basic.blur"));
    assert_eq!(live_keys(&doc.graph, &doc.settings)["smooth"], new);
    // a node that has a key does not get a second one
    let output = keys(&doc.settings)["map_out"];
    doc.graph.nodes.remove(&output);
    assert!(!live_keys(&doc.graph, &doc.settings).contains_key("map_out"));
}

#[test]
fn no_wire_comes_back_to_a_node_of_another_type() {
    let m = &maps()[0];
    let doc = template(m);
    let lakes = part(m, "lakes");
    let g = MapGraph::new(m, &doc.graph, &doc.settings);
    let mut without = patched(&doc.graph, g.toggle(lakes).expect("edits"));
    let id = g.node("lakes").expect("lakes");
    without.nodes.get_mut(&id).expect("node").type_id = "basic.blur".into();
    let g = MapGraph::new(m, &without, &doc.settings);
    assert_eq!(g.toggle(lakes), None, "a Blur has no water");
}

/// The graph after the user deleted the node of `key`, with the clean-up of the graph.
fn deleted(doc: &Project, g: &GraphDoc, key: &str) -> GraphDoc {
    let id = keys(&doc.settings)[key];
    let mut ops = vec![GraphOp::RemoveNode { id }];
    crate::wiring::clean_up(g, &registry(), &mut ops);
    patched(g, ops)
}

/// When a layer is deleted, the layers above it move down. A mask comes back to its own layer.
#[test]
fn a_mask_comes_back_to_its_layer_after_another_layer_is_deleted() {
    let m = maps().iter().find(|m| m.id == "civilization").expect("map");
    let doc = template(m);
    let flat = part(m, "flat");
    let mask = keys(&doc.settings)["flat"];
    let slots = |g: &GraphDoc| -> Vec<u32> {
        let own = g.edges.iter().filter(|e| e.from.node == mask);
        own.map(|e| e.slot).collect()
    };
    assert_eq!(slots(&doc.graph), [1]);
    let toggle = |g: &GraphDoc| {
        let ops = MapGraph::new(m, g, &doc.settings).toggle(flat);
        patched(g, ops.expect("edits"))
    };
    let first =
        doc.graph.edges.iter().find(|e| {
            e.to.port == LAYERS && e.slot == 0 && e.to.node == keys(&doc.settings)[LAYERS]
        });
    let first = first.expect("the first layer").from.node;
    let (key, _) = keys(&doc.settings)
        .into_iter()
        .find(|(_, id)| *id == first)
        .expect("its key");
    // out, then the layer below goes; and the other order
    let a = toggle(&deleted(&doc, &toggle(&doc.graph), &key));
    assert_eq!(slots(&a), [0]);
    let b = toggle(&toggle(&deleted(&doc, &doc.graph, &key)));
    assert_eq!(slots(&b), [0]);
}

/// A new node takes the key of a deleted one, but its layer went with the old node.
#[test]
fn no_wire_comes_back_to_a_layer_that_is_gone() {
    let m = maps().iter().find(|m| m.id == "render3d").expect("map");
    let doc = template(m);
    let mut g = deleted(&doc, &doc.graph, "snow_color");
    g.add_node(NodeDoc::new("color.palette_map"));
    let g = MapGraph::new(m, &g, &doc.settings);
    assert!(g.node("snow_color").is_some());
    assert_eq!(g.toggle(part(m, "snow_color")), None);
}

#[test]
fn a_node_page_finds_the_node_in_the_maps() {
    let about: Vec<(&str, &str)> = Maps::builtin()
        .about("life.habitat_layers")
        .iter()
        .map(|(m, i)| (m.id.as_str(), i.word()))
        .collect();
    assert_eq!(about, [("civilization", "Not in this graph")]);
    assert_eq!(Maps::builtin().about("basic.output").len(), 8);
    assert!(Maps::builtin().about("form3d.cut").is_empty());
}

/// An engine for the small maps of the tests.
struct Small {
    engine: Arc<Engine>,
}

impl Small {
    fn new() -> Self {
        let reg = registry();
        let engine = Arc::new(Engine::new(reg, Budget::new(1 << 30)));
        Self { engine }
    }

    fn data(
        &self,
        doc: &Project,
        g: &GraphDoc,
        node: NodeId,
        port: &str,
    ) -> terrane_core::data::Data {
        let snap = GraphSnapshot::new(g.clone(), 0);
        let opts = EvalOpts {
            world: doc.world.clone(),
            resources: doc.resource_table(),
            ..EvalOpts::build(RES)
        };
        let region = doc.world.grid_region(RES);
        let target = PortRef::new(node, port);
        self.engine
            .evaluate(&snap, &target, region, &opts, &CancelToken::new())
            .unwrap_or_else(|e| panic!("{node:?} {port}: {e}"))
    }

    fn field(&self, doc: &Project, g: &GraphDoc, node: NodeId, port: &str) -> Arc<Field> {
        let data = self.data(doc, g, node, port);
        data.as_field().expect("a field").clone()
    }
}

/// The largest difference between two pixels of a channel.
fn spread(f: &Field) -> f32 {
    let n = usize::from(f.kind.channels());
    let range = |c: usize| {
        let v = f.data().iter().skip(c).step_by(n);
        let (lo, hi) = v.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        hi - lo
    };
    (0..n).map(range).fold(0.0, f32::max)
}

/// The map works without each optional node: its picture still has what the map is about.
#[test]
fn every_map_works_without_its_optional_nodes() {
    let small = Small::new();
    for m in maps() {
        let doc = template(m);
        let g0 = MapGraph::new(m, &doc.graph, &doc.settings);
        // the pictures of the map, by the key of the node that makes them
        let pictures: &[&str] = match m.id.as_str() {
            "topographic" | "civilization" => &["sheet"],
            "render3d" => &["camera"],
            _ => &["sheet", "clouds"],
        };
        let full: Vec<Arc<Field>> = pictures
            .iter()
            .map(|k| small.field(&doc, &doc.graph, g0.node(k).expect(k), "color"))
            .collect();
        for n in m.nodes.iter().filter(|n| n.without.is_some()) {
            let at = format!("{} without {}", m.id, n.key);
            let g = patched(&doc.graph, g0.toggle(n).expect("edits"));
            for (key, full) in pictures.iter().zip(&full) {
                let f = small.field(&doc, &g, g0.node(key).expect(key), "color");
                assert!(f.data().iter().all(|v| v.is_finite()), "{at}");
                assert!(spread(&f) > 0.2, "{at}: {key} has colors: {}", spread(&f));
                assert_eq!(f.data().len(), full.data().len());
            }
            if m.id == "render3d" {
                let f = small.field(&doc, &g, g0.node("camera").expect("camera"), "height");
                assert!(spread(&f) > 500.0, "{at}: there are mountains");
            }
            if m.id == "civilization" {
                let towns = small.data(&doc, &g, g0.node("towns").expect("towns"), "points");
                let roads = small.data(&doc, &g, g0.node("roads").expect("roads"), "roads");
                assert!(
                    !towns.as_points().expect("points").is_empty(),
                    "{at}: towns"
                );
                assert!(
                    !roads.as_paths().expect("paths").paths.is_empty(),
                    "{at}: roads"
                );
            }
        }
    }
}

/// What the 3D view shows in the first step and in each step that opens a node has a shape, and
/// the map is there in the first or in the second step.
#[test]
fn every_view_of_a_lesson_shows_the_thing_that_the_step_names() {
    let reg = registry();
    for m in maps() {
        let doc = template(m);
        let g = MapGraph::new(m, &doc.graph, &doc.settings);
        let lesson = lesson(m);
        let mut color_in_view = {
            let first = default_target(&doc.graph, &reg).expect("a first view");
            pair_for(&doc.graph, &reg, &first, None).color.is_some()
        };
        for (i, step) in lesson.steps.iter().enumerate() {
            for c in step.done_when.walk() {
                let Condition::NodeViewed { key: Some(key), .. } = c else {
                    continue;
                };
                let id = g.node(key).expect(key);
                let port = output_of(&doc.graph, &reg, id).expect("an output to view");
                let pair = pair_for(&doc.graph, &reg, &PortRef::new(id, port), None);
                let at = format!("{} step {} ({key})", lesson.id, i + 1);
                assert!(pair.shape.is_some(), "{at}: a shape");
                // the ground without its map is what these two steps show
                let plain = ["water", "lakes"].contains(&key.as_str());
                assert!(plain || pair.color.is_some(), "{at}: a color");
                color_in_view |= i <= 2 && pair.color.is_some();
            }
        }
        assert!(color_in_view, "{}: the map shows at the start", lesson.id);
    }
}
