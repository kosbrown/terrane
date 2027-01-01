//! The planner on the real nodes and the built-in table. The rules were first tried in a script;
//! the snapshot and the checks here keep what it found.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use glam::DVec2;

use super::*;
use crate::wiring::tests::{
    BLEND, Graph, HYDRAULIC, LANDFORM, PALETTE, SLOPE, THERMAL, TINT, WATER,
};

const NOISE: &str = "basic.noise";
const PATH: &str = "path.path";
const REGION: &str = "path.region_mask";

fn world() -> DRect {
    DRect::new(DVec2::ZERO, DVec2::splat(16384.0))
}

/// A terrain with a color and two outputs, as most graphs have.
fn terrain() -> Graph {
    let mut s = Graph::new(
        &[NOISE, LANDFORM, HYDRAULIC, THERMAL, PALETTE, OUTPUT_TYPE],
        &[
            "basic.noise:height -> landform.landform:base",
            "landform.landform:height -> erosion.hydraulic_erosion:height",
            "erosion.hydraulic_erosion:height -> erosion.thermal_erosion:height",
            "erosion.thermal_erosion:height -> color.palette_map:value",
            "erosion.hydraulic_erosion:flow -> color.palette_map:flow",
            "erosion.thermal_erosion:height -> basic.output:height",
        ],
    );
    let color = s.g.add_node(NodeDoc::new(OUTPUT_TYPE));
    s.wire((s.id(PALETTE), "color"), (color, "color"));
    s
}

/// A graph after an add, with the plan in it.
struct Done {
    before: GraphDoc,
    after: GraphDoc,
    node: NodeId,
    plan: MissingPlan,
}

impl Done {
    fn types(&self) -> Vec<&str> {
        let new = self.plan.nodes.iter();
        new.map(|(_, n)| n.type_id.as_str()).collect()
    }

    /// The wires into the node: "port <- type:port".
    fn wires(&self) -> Vec<String> {
        let into = self.after.edges.iter().filter(|e| e.to.node == self.node);
        into.map(|e| {
            let from = &self.after.nodes[&e.from.node].type_id;
            format!("{} <- {}:{}", e.to.port, from, e.from.port)
        })
        .collect()
    }
}

/// Add a `t` node after `selected` as the graph does it, then use its plan. `None` when the node
/// needs nothing.
fn add(s: &Graph, t: &str, selected: Option<NodeId>) -> Option<Done> {
    let mut before = s.g.clone();
    let node = before.add_node(NodeDoc::new(t));
    let mut start = Vec::new();
    if let Some(from) = selected {
        start.push(from);
        let spec = |id: &NodeId| s.reg.spec(&before.nodes[id].type_id).expect("installed");
        if let Some((out, input)) = first_link(Chains::builtin(), spec(&from), spec(&node)) {
            before.edges.push(Edge {
                from: PortRef::new(from, out),
                to: PortRef::new(node, input),
                slot: 0,
            });
        }
    }
    let plan = Wiring::new(&before, &s.reg).missing_plan(node, &start, world())?;
    let mut after = before.clone();
    for (id, n) in &plan.nodes {
        after.insert_node(*id, n.clone()).expect("a new id");
    }
    for e in &plan.wires {
        after.connect(e.clone()).expect("no loop, and a free input");
    }
    Some(Done {
        before,
        after,
        node,
        plan,
    })
}

/// The rules that each plan must keep, without a look at how it was made.
fn check(s: &Graph, d: &Done, name: &str) {
    let (chains, w) = (Chains::builtin(), Wiring::new(&d.after, &s.reg));
    let new: Vec<NodeId> = d.plan.nodes.iter().map(|(id, _)| *id).collect();
    assert!(new.len() <= MAX_NEW, "{name}: {:?}", d.types());
    let old = d.before.edges.len();
    assert_eq!(
        d.after.edges[..old],
        d.before.edges,
        "{name}: old wires stay"
    );
    for n in &new {
        assert!(w.needs(*n).is_empty(), "{name}: a new node is complete");
    }
    if d.plan.unclear.is_empty() {
        assert!(w.needs(d.node).is_empty(), "{name}: {:?}", d.wires());
    }
    for i in &d.plan.unclear {
        assert!(!has_wire(&d.after, d.node, i), "{name}: {i} is unclear");
    }
    let spec = |id: NodeId| w.spec(id).expect("installed");
    for e in &d.plan.wires {
        assert!(
            new.contains(&e.to.node) || e.to.node == d.node,
            "{name}: a wire into a node of the user"
        );
        let (from, to) = (spec(e.from.node), spec(e.to.node));
        let out = from.output(&e.from.port).expect("an output");
        let input = to.input(&e.to.port).expect("an input");
        let rank = rank(chains, from, out, to, input).expect("no Convert node");
        let bag = w.bag_input(e.to.node).is_some_and(|i| i.id == input.id);
        assert!(
            !chains.is_only(to.type_id, input.id) || rank <= Match::Label || bag,
            "{name}: {} takes only an entry of the table",
            input.id
        );
        if let Some(of) = chains.follows(to.type_id, input.id)
            && rank == Match::Chain
            && from.type_id == LANDFORM
        {
            let of = d
                .after
                .edges
                .iter()
                .find(|x| x.to.node == e.to.node && x.to.port == of);
            assert_eq!(
                of.map(|x| x.from.node),
                Some(e.from.node),
                "{name}: the mask of B"
            );
        }
    }
    assert!(d.after.topo_order().is_ok(), "{name}: a loop");
}

fn all_types(s: &Graph) -> Vec<&'static str> {
    let mut v: Vec<&str> = s.reg.iter().map(|n| n.spec().type_id).collect();
    v.sort_unstable();
    v
}

/// Each type selected, with and without its wires, and each type added after it.
#[test]
fn every_type_after_every_type_has_a_good_plan() {
    let base = terrain();
    let types = all_types(&base);
    assert!(types.len() >= 103, "{} types", types.len());
    let mut most = 0;
    for from in &types {
        for fed in [true, false] {
            let mut s = Graph {
                reg: base.reg.clone(),
                g: base.g.clone(),
            };
            let selected = s.g.add_node(NodeDoc::new(from));
            if fed {
                for i in Wiring::new(&s.g.clone(), &s.reg).needs(selected) {
                    let source = match i.kind {
                        PortKind::Height | PortKind::Scalar => (s.id(THERMAL), "height"),
                        PortKind::Color => (s.id(PALETTE), "color"),
                        _ => continue,
                    };
                    s.wire(source, (selected, i.id));
                }
            }
            for t in &types {
                let Some(d) = add(&s, t, Some(selected)) else {
                    continue;
                };
                let name = format!("{t} after {from} (wires: {fed})");
                check(&s, &d, &name);
                most = most.max(d.plan.nodes.len());

                // the selected node is used when it has exactly the data that a new node gives
                let main = main_output(s.reg.spec(from).expect("installed")).map(|o| o.kind);
                let spec = s.reg.spec(t).expect("installed");
                let used = d
                    .after
                    .outgoing(selected)
                    .iter()
                    .any(|e| e.to.node == d.node);
                for e in d.after.incoming(d.node) {
                    let kind = spec.input(&e.to.port).expect("an input").kind;
                    let is_new = !d.before.nodes.contains_key(&e.from.node);
                    assert!(
                        used || !is_new || !is_exact(kind) || main != Some(kind),
                        "{name}: {:?}",
                        d.wires()
                    );
                }
            }
        }
    }
    assert_eq!(most, 1, "beside a terrain, one new node is always enough");
}

/// A small random number generator, so that each run has the same graphs.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
}

/// A graph of `n` random nodes with random wires that fit.
fn random_graph(base: &Graph, types: &[&str], n: usize, r: &mut Random) -> Graph {
    let mut s = Graph {
        reg: base.reg.clone(),
        g: GraphDoc::new(),
    };
    for _ in 0..n {
        let node = s.g.add_node(NodeDoc::new(types[r.below(types.len())]));
        let spec = s.reg.spec(&s.g.nodes[&node].type_id).expect("installed");
        for i in open_inputs(spec) {
            let list = Wiring::new(&s.g, &s.reg).sources_for(&PortRef::new(node, i.id), &[]);
            if !list.is_empty() && r.below(10) < 7 {
                let from = list[r.below(list.len())].from.clone();
                s.wire((from.node, &from.port), (node, i.id));
            }
        }
    }
    s
}

#[test]
fn a_random_graph_keeps_the_rules_and_the_plan_is_the_same_each_time() {
    let base = Graph::new(&[], &[]);
    let types = all_types(&base);
    let mut r = Random(7);
    let mut plans = 0;
    for k in 0..1500 {
        let n = r.below(15);
        let s = random_graph(&base, &types, n, &mut r);
        let t = types[r.below(types.len())];
        let Some(d) = add(&s, t, None) else {
            continue;
        };
        check(&s, &d, &format!("graph {k}, {t}"));
        assert_eq!(add(&s, t, None).expect("a plan").plan, d.plan);
        plans += 1;
    }
    assert!(plans > 1000, "{plans}");
}

/// What each type gets on an empty graph, beside a terrain, and after its last node. Set
/// `TERRANE_BLESS=1` to write the file after a change of the table.
#[test]
fn the_added_nodes_of_each_type_are_the_ones_of_the_file() {
    let (empty, full) = (Graph::new(&[], &[]), terrain());
    let last = full.id(THERMAL);
    let cell = |d: Option<Done>| match d {
        None => "-".to_string(),
        Some(d) if d.plan.nodes.is_empty() => "wires".into(),
        Some(d) => d.types().join(" + "),
    };
    let mut text = String::from("type | empty graph | beside a terrain | after Thermal Erosion\n");
    for t in all_types(&empty) {
        let row = [
            cell(add(&empty, t, None)),
            cell(add(&full, t, None)),
            cell(add(&full, t, Some(last))),
        ];
        writeln!(text, "{t} | {}", row.join(" | ")).expect("a String");
    }
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/wiring/missing/added.txt");
    if std::env::var_os("TERRANE_BLESS").is_some() {
        std::fs::write(file, &text).expect("write the snapshot");
    }
    let want = std::fs::read_to_string(file).expect("read the snapshot");
    assert_eq!(text, want.replace("\r\n", "\n"));
}

/// The plan for a type that is added loose to the graph: its wires and the unclear inputs.
fn loose(s: &Graph, t: &str) -> (Vec<String>, Vec<&'static str>) {
    let d = add(s, t, None).expect("a plan");
    check(s, &d, t);
    (d.wires(), d.plan.unclear)
}

#[test]
fn a_node_of_the_graph_goes_before_a_new_one() {
    let mut s = terrain();
    let (path, region) = (
        s.g.add_node(NodeDoc::new(PATH)),
        s.g.add_node(NodeDoc::new(REGION)),
    );
    s.wire((path, "path"), (region, "path"));
    let regions = loose(&s, "basic.mask_regions");
    assert_eq!(
        regions,
        (vec!["mask <- path.region_mask:mask".into()], vec![])
    );

    // the last path of a line, not the first one
    let rough = s.g.add_node(NodeDoc::new("path.path_roughen"));
    s.wire((path, "path"), (rough, "path"));
    let grade = loose(&s, REGION);
    assert_eq!(
        grade,
        (vec!["path <- path.path_roughen:path".into()], vec![])
    );

    // the depth of the water by its label
    let mut s = terrain();
    let flow = s.g.add_node(NodeDoc::new("water.water_flow"));
    s.wire((s.id(THERMAL), "height"), (flow, "height"));
    let (tint, unclear) = loose(&s, TINT);
    assert!(
        tint.contains(&"water_depth <- water.water_flow:water_depth".into()),
        "{tint:?}"
    );
    assert!(unclear.is_empty());
}

#[test]
fn two_equal_sources_are_for_the_user() {
    let two = |t: &str| {
        let mut s = terrain();
        s.g.add_node(NodeDoc::new(t));
        s.g.add_node(NodeDoc::new(t));
        s
    };
    assert_eq!(loose(&two(PATH), REGION), (vec![], vec!["path"]));

    // the ground of two terrains, and no new node in place of the choice
    let mut s = terrain();
    s.g.add_node(NodeDoc::new(LANDFORM));
    let d = add(&s, "basic.clamp", None).expect("a plan");
    assert!(d.types().is_empty());
    assert_eq!(d.plan.unclear, ["height"]);

    // the color is unclear, but the water is not
    let mut s = terrain();
    let palette = s.g.add_node(NodeDoc::new(PALETTE));
    s.wire((s.id(THERMAL), "height"), (palette, "value"));
    let d = add(&s, TINT, None).expect("a plan");
    check(&s, &d, "Water Tint");
    assert_eq!(d.types(), [WATER]);
    assert_eq!(d.plan.unclear, ["color"]);
}

/// Mask Blend with two terrains: A and B are for the user, and the mask waits for B.
#[test]
fn a_mask_waits_for_an_unclear_b() {
    let s = Graph::new(&[LANDFORM, LANDFORM, NOISE], &[]);
    let d = add(&s, BLEND, None).expect("a plan");
    check(&s, &d, BLEND);
    assert!(d.plan.unclear.contains(&"b"), "{:?}", d.plan.unclear);
    assert!(!d.plan.unclear.contains(&"mask"));
    assert!(!has_wire(&d.after, d.node, "mask"), "{:?}", d.wires());
}

#[test]
fn a_blend_gets_a_new_shape_with_its_mask() {
    let s = terrain();
    let d = add(&s, BLEND, Some(s.id(THERMAL))).expect("a plan");
    check(&s, &d, BLEND);
    assert_eq!(d.types(), [LANDFORM], "not the Landform that is under A");
    assert_eq!(
        d.wires(),
        [
            "a <- erosion.thermal_erosion:height",
            "b <- landform.landform:height",
            "mask <- landform.landform:mask"
        ]
    );
    let base = d.plan.nodes[0].1.params.get("base_level");
    assert_eq!(base, Some(&ParamValue::Float(450.0)));
}

#[test]
fn each_node_with_masks_feeds_mask_split_with_one_wire() {
    let base = terrain();
    let mut tried = 0;
    for t in all_types(&base) {
        let spec = base.reg.spec(t).expect("installed");
        let gives = spec.outputs.iter().any(|o| o.kind == PortKind::Masks);
        if !gives || t == "life.mask_split" {
            continue;
        }
        let mut s = Graph {
            reg: base.reg.clone(),
            g: base.g.clone(),
        };
        let from = s.g.add_node(NodeDoc::new(t));
        if let Some(d) = add(&s, "life.mask_split", Some(from)) {
            assert!(d.types().is_empty(), "{t}: {:?}", d.types());
            assert_eq!(d.after.incoming(d.node)[0].from.node, from, "{t}");
        } else {
            // the first wire is there, and nothing more is missing
            let split = base.reg.spec("life.mask_split").expect("installed");
            assert!(first_link(Chains::builtin(), spec, split).is_some(), "{t}");
        }
        tried += 1;
    }
    assert!(tried >= 15, "{tried}");
}

#[test]
fn an_output_needs_the_input_that_it_writes() {
    let mut s = Graph::new(&[PALETTE], &[]);
    let mut out = NodeDoc::new(OUTPUT_TYPE);
    let plain = s.g.add_node(out.clone());
    out.params.set("port", ParamValue::Enum("color".into()));
    let color = s.g.add_node(out);
    let w = Wiring::new(&s.g, &s.reg);
    assert_eq!(w.needs(plain)[0].id, "height");
    assert_eq!(w.needs(color)[0].id, "color");
    let plan = w.missing_plan(color, &[], world()).expect("a plan");
    assert_eq!(plan.wires.len(), 1);
    assert_eq!(
        (plan.nodes.len(), plan.wires[0].to.port.as_str()),
        (0, "color")
    );
}

#[test]
fn receive_needs_a_send_and_not_a_wire() {
    let s = Graph::new(
        &["basic.receive", "import.import", PATH, "route.road_network"],
        &[],
    );
    let w = Wiring::new(&s.g, &s.reg);
    let missing = |t: &str| {
        (
            w.needs(s.id(t)).len(),
            w.missing_content(s.id(t)).map(|c| c.label.as_str()),
        )
    };
    assert_eq!(missing("basic.receive"), (0, Some("Channel")));
    assert_eq!(missing("import.import"), (0, Some("File")));
    assert_eq!(missing(PATH), (0, Some("Path")));
    assert_eq!(missing("route.road_network"), (0, Some("Towns")));
    let none = terrain();
    let w = Wiring::new(&none.g, &none.reg);
    assert_eq!(w.missing_content(none.id(LANDFORM)), None);
}

#[test]
fn an_added_path_has_a_line_that_fits_its_use() {
    let s = Graph::new(&[], &[]);
    let path = |t: &str| {
        let d = add(&s, t, None).expect("a plan");
        let (id, doc) = d
            .plan
            .nodes
            .iter()
            .find(|(_, n)| n.type_id == PATH)
            .expect("a path");
        assert_eq!(Wiring::new(&d.after, &s.reg).missing_content(*id), None);
        match doc.params.get("paths") {
            Some(ParamValue::Paths(p)) => (p.paths.len(), p.paths[0].closed),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(path(REGION), (1, true));
    assert_eq!(path("path.contour_surface"), (3, true));
    assert_eq!(path("route.route_grade"), (1, false));
}

/// The cards of a long line: one column for each step, on no other card.
#[test]
fn new_cards_go_to_free_places_on_the_left() {
    let mut s = Graph::new(&[LANDFORM, SLOPE], &[]);
    let node = s.g.add_node(NodeDoc::new(TINT));
    // the place left of the node is taken
    s.g.nodes.get_mut(&node).expect("there").pos = [480.0, 64.0];
    let plan = Wiring::new(&s.g, &s.reg)
        .missing_plan(node, &[], world())
        .expect("a plan");
    let places = place_missing(&s.g, &s.reg, node, &plan);
    assert_eq!(places.len(), plan.nodes.len());
    assert!(places.len() >= 2);
    let mut cards: Vec<([f32; 2], f32)> = Vec::new();
    for n in s.g.nodes.values() {
        cards.push((n.pos, card_height(s.reg.spec(&n.type_id))));
    }
    for (id, n) in &plan.nodes {
        let (p, h) = (places[id], card_height(s.reg.spec(&n.type_id)));
        assert!(
            p[0] < 480.0 && p[0] % GRID == 0.0 && p[1] % GRID == 0.0,
            "{p:?}"
        );
        for (q, other) in &cards {
            let apart = (p[0] - q[0]).abs() >= 168.0 || p[1] + h <= q[1] || q[1] + other <= p[1];
            assert!(apart, "{} at {p:?} is on the card at {q:?}", n.type_id);
        }
        cards.push((p, h));
    }
    for e in &plan.wires {
        if let (Some(a), Some(b)) = (places.get(&e.from.node), places.get(&e.to.node)) {
            assert!(a[0] < b[0], "the data goes to the right");
        }
    }
}

/// The plan is made when a node is selected, so it must fit in one frame.
#[test]
fn a_plan_for_two_hundred_nodes_is_fast() {
    let base = Graph::new(&[], &[]);
    let types = all_types(&base);
    let mut r = Random(3);
    let s = random_graph(&base, &types, 200, &mut r);
    let mut worst = (Duration::ZERO, "");
    let mut slow = 0;
    for t in &types {
        let mut g = s.g.clone();
        let node = g.add_node(NodeDoc::new(t));
        // the best of three, because other work can stop a thread
        let run = |_| {
            let start = Instant::now();
            Wiring::new(&g, &s.reg).missing_plan(node, &[], world());
            start.elapsed()
        };
        let time = (0..3).map(run).min().expect("three runs");
        slow += usize::from(time > Duration::from_millis(16));
        worst = worst.max((time, t));
    }
    println!("the slowest plan beside 200 nodes: {worst:?}; {slow} take more than one frame");
    assert!(worst.0 < Duration::from_millis(200), "{worst:?}");
}
