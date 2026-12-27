//! After Tidy layout no wire goes under a card, or under the note line of a card, that it is not
//! attached to.
//!
//! The property is checked on every template of `assets/templates` and on [`GRAPHS`] random
//! graphs from fixed seeds, with folded and open cards, with and without previews, at the zooms
//! where wires have 4, 8 and 16 segments. The check is written here on its own (it does not use
//! the check of `route`), and it must find the fault in wires drawn as plain curves.
//!
//! The rest of the file checks the wires in the panel: one undo step, a card moved later, a click
//! and a dropped card on a lane.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::*;
use egui::{Context, Pos2, Rect, pos2, vec2};
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef, links};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::card_preview::{PreviewMode, PreviewModes};
use terrane_panel_graph::model::{self, Geometry, Side};
use terrane_panel_graph::route::{self, CLEAR, LANE_GAP, Route};
use terrane_panel_graph::tidy::tidy;
use terrane_panel_graph::view::{self, View};
use terrane_ui_kit::hit::HitRegistry;

/// Random graphs of the property test.
const GRAPHS: u64 = 500;
/// The template with the most wires under cards before wires had routes.
const WORST: &str = "island-with-climate";
/// The canvas of the pictures: only the scale matters here.
const SCREEN: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1600.0, 1000.0),
};

/// How the cards are shown.
#[derive(Clone, Default)]
struct Look {
    previews: PreviewModes,
    open: BTreeSet<NodeId>,
}

impl Look {
    fn geo<'a>(&'a self, g: &'a GraphDoc, reg: &'a Registry) -> Geometry<'a> {
        Geometry::new(g, reg, &self.previews).with_open(&self.open, None)
    }

    /// Folded, with previews, open, and open with previews.
    fn all(g: &GraphDoc) -> Vec<Look> {
        let ids: Vec<NodeId> = g.nodes.keys().copied().collect();
        let previews = PreviewModes::default().with(&ids, Some(PreviewMode::Grey));
        let open: BTreeSet<NodeId> = ids.into_iter().collect();
        let none = Look::default();
        vec![
            none.clone(),
            Look {
                previews: previews.clone(),
                ..none.clone()
            },
            Look {
                open: open.clone(),
                ..none
            },
            Look { previews, open },
        ]
    }
}

fn shipping_registry() -> Registry {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    reg
}

fn templates() -> Vec<(String, GraphDoc)> {
    let dir = repo_tests().join("../assets/templates");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("templates folder")
        .map(|f| f.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "terrane"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_stem().expect("name").to_string_lossy().into_owned();
            (
                name,
                Project::load(&p).expect("template loads").project.graph,
            )
        })
        .collect()
}

fn template(name: &str) -> GraphDoc {
    let found = templates().into_iter().find(|t| t.0 == name);
    found.expect("template").1
}

fn apply(g: &mut GraphDoc, moves: &[(NodeId, [f32; 2])]) {
    for (id, p) in moves {
        g.nodes.get_mut(id).expect("node").pos = *p;
    }
}

/// Tidy `g` and check that a second Tidy changes nothing.
fn tidied(g: &GraphDoc, reg: &Registry, look: &Look) -> GraphDoc {
    let mut g = g.clone();
    let moves = tidy(&look.geo(&g, reg), None);
    apply(&mut g, &moves);
    assert_eq!(tidy(&look.geo(&g, reg), None), vec![], "a second tidy");
    g
}

/// Whether the segment passes through the inside of `r`: their boxes overlap, and the corners of
/// `r` are on both sides of the line.
fn through(a: Pos2, b: Pos2, r: Rect) -> bool {
    let r = r.shrink(0.01);
    if a.x.max(b.x) <= r.min.x || a.x.min(b.x) >= r.max.x {
        return false;
    }
    if a.y.max(b.y) <= r.min.y || a.y.min(b.y) >= r.max.y {
        return false;
    }
    let d = b - a;
    let sides = [
        r.left_top(),
        r.right_top(),
        r.left_bottom(),
        r.right_bottom(),
    ]
    .map(|c| d.x * (c.y - a.y) - d.y * (c.x - a.x));
    sides.iter().any(|s| *s > 0.0) && sides.iter().any(|s| *s < 0.0)
}

/// The wires that go under a card they are not attached to, at `zoom`; `line` gives the screen
/// points of wire `i`.
fn crossings(
    geo: &Geometry<'_>,
    edges: &[Edge],
    zoom: f32,
    line: impl Fn(usize, &View) -> Option<Vec<Pos2>>,
) -> Vec<String> {
    let v = View {
        pan: vec2(-31.0, 17.0),
        zoom,
    };
    let cards: Vec<(NodeId, Rect)> = geo
        .graph()
        .nodes
        .iter()
        .map(|(id, n)| {
            let mut r = geo.card_rect(*id, n);
            if n.note.is_some() {
                r[3] += terrane_panel_graph::note::LINE_H;
            }
            (*id, v.rect_to_screen(SCREEN, r))
        })
        .collect();
    let mut out = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        let Some(pts) = line(i, &v) else { continue };
        for (id, r) in &cards {
            let own = *id == e.from.node || *id == e.to.node;
            if !own && pts.windows(2).any(|w| through(w[0], w[1], *r)) {
                out.push(format!("wire {e:?} under card {} at zoom {zoom}", id.0));
            }
        }
    }
    out
}

/// The crossings of `routes`, drawn as the panel draws them.
fn routed_crossings(
    geo: &Geometry<'_>,
    edges: &[Edge],
    routes: &[Option<Route>],
    zoom: f32,
) -> Vec<String> {
    crossings(geo, edges, zoom, |i, v| {
        let pts = routes[i].as_ref()?.polyline(v.wire_segments());
        Some(pts.into_iter().map(|p| v.to_screen(SCREEN, p)).collect())
    })
}

/// The crossings of wires that are one curve each, as they were before.
fn plain_crossings(geo: &Geometry<'_>, edges: &[Edge], zoom: f32) -> Vec<String> {
    crossings(geo, edges, zoom, |i, v| {
        let a = geo.port_pos(&edges[i].from, Side::Out)?;
        let b = geo.port_pos(&edges[i].to, Side::In)?;
        let (a, b) = (v.to_screen(SCREEN, a), v.to_screen(SCREEN, b));
        Some(view::wire_points(a, b, v.wire_segments()))
    })
}

/// The lanes of the routes: the output port, the x range and the height.
fn lanes(edges: &[Edge], routes: &[Option<Route>]) -> Vec<(PortRef, [f32; 2], f32)> {
    let mut out = Vec::new();
    for (e, r) in edges.iter().zip(routes) {
        let Some(r) = r.as_ref().filter(|r| r.has_lanes()) else {
            continue;
        };
        for w in r.points().windows(2).filter(|w| w[0][1] == w[1][1]) {
            // a lane is as wide as its column; a level curve between two lanes is not
            if w[1][0] - w[0][0] == model::CARD_W {
                out.push((e.from.clone(), [w[0][0], w[1][0]], w[0][1]));
            }
        }
    }
    out
}

/// Every rule for the graph `g` after Tidy, for one look of its cards.
fn check_tidied(what: &str, g: &GraphDoc, reg: &Registry, look: &Look) {
    let g = tidied(g, reg, look);
    let geo = look.geo(&g, reg);
    // no card on another card or on its note line
    let blocks: Vec<[f32; 4]> = g.nodes.keys().filter_map(|id| geo.block_of(*id)).collect();
    for (i, a) in blocks.iter().enumerate() {
        for b in &blocks[i + 1..] {
            assert!(!model::overlaps(*a, *b), "{what}: cards {a:?} {b:?}");
        }
    }
    // the wires, and the hidden links from left to right
    let routes = route::routes(&geo, &g.edges);
    for zoom in [0.25, 0.5, 1.0, 2.0] {
        let bad = routed_crossings(&geo, &g.edges, &routes, zoom);
        assert!(bad.is_empty(), "{what}: {bad:#?}\n{g:#?}");
    }
    let known = g.edges.iter().zip(&routes);
    let known = known.filter_map(|(e, r)| Some((e, r.as_ref()?)));
    assert_eq!(route::under_cards(&geo, known), 0, "{what}: the probe");
    let hidden = links::hidden_edges(&g);
    for e in &hidden {
        let x = |id: NodeId| g.nodes[&id].pos[0];
        assert!(x(e.from.node) < x(e.to.node), "{what}: link {e:?}");
    }
    let one = |e: &Edge| route::route_one(&geo, &e.from, &e.to);
    let linked: Vec<Option<Route>> = hidden.iter().map(one).collect();
    let bad = routed_crossings(&geo, &hidden, &linked, 1.0);
    assert!(bad.is_empty(), "{what}: hidden links {bad:?}");
    // lanes: clear of the cards, one for each output port, apart from those of other ports
    let lanes = lanes(&g.edges, &routes);
    for (i, (port, x, y)) in lanes.iter().enumerate() {
        for b in &blocks {
            let beside = b[0] < x[1] && x[0] < b[2];
            let clear = y - b[3] >= CLEAR - 0.01 || b[1] - y >= CLEAR - 0.01;
            assert!(
                !beside || clear,
                "{what}: lane of {port:?} at {y}, card {b:?}"
            );
        }
        for (other, ox, oy) in &lanes[i + 1..] {
            if x[0] >= ox[1] || ox[0] >= x[1] {
                continue;
            }
            let d = (y - oy).abs();
            if other == port {
                assert!(d < 0.01, "{what}: two lanes of {port:?}: {y} {oy}\n{g:#?}");
            } else {
                assert!(d >= LANE_GAP - 0.01, "{what}: lanes {port:?} {other:?}");
            }
        }
    }
}

#[test]
fn no_wire_goes_under_a_card_in_any_template_after_tidy() {
    let reg = shipping_registry();
    let all = templates();
    assert!(all.len() >= 13, "{} templates", all.len());
    for (name, g) in &all {
        assert!(!g.edges.is_empty(), "{name}");
        for (i, look) in Look::all(g).iter().enumerate() {
            check_tidied(&format!("{name}, look {i}"), g, &reg, look);
        }
    }
}

#[test]
fn the_check_finds_the_fault_of_plain_curves() {
    let reg = shipping_registry();
    let look = Look::default();
    let mut table = String::new();
    let mut worst = 0;
    for (name, g) in templates() {
        let g = tidied(&g, &reg, &look);
        let geo = look.geo(&g, &reg);
        let n = plain_crossings(&geo, &g.edges, 1.0).len();
        table += &format!("{name}: {n} (of {} wires)\n", g.edges.len());
        if name == WORST {
            worst = n;
        }
        // the probe of the panel agrees with the check of this file
        let ends = |e: &Edge| {
            let a = geo.port_pos(&e.from, Side::Out)?;
            Some(Route::direct(a, geo.port_pos(&e.to, Side::In)?))
        };
        let plain: Vec<Option<Route>> = g.edges.iter().map(ends).collect();
        let wires = g.edges.iter().zip(plain.iter().flatten());
        assert_eq!(
            route::under_cards(&geo, wires),
            routed_crossings(&geo, &g.edges, &plain, 1.0).len(),
            "{name}"
        );
    }
    println!("wires under cards after Tidy, as plain curves at 100 %:\n{table}");
    assert!(worst > 0, "{table}");
}

/// A small fixed random number generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// A random graph of real node types: 2 to 60 nodes with wires between any two of them (many
/// skip columns), several wires into variadic inputs, notes, and Send and Receive nodes.
fn random_graph(seed: u64, reg: &Registry) -> GraphDoc {
    let mut r = Rng(seed);
    let types: Vec<&str> = reg.iter().map(|n| n.spec().type_id).collect();
    let mut g = GraphDoc::new();
    let n = 2 + r.below(59);
    for i in 0..n {
        let link = match r.below(20) {
            0 => Some(links::SEND_TYPE),
            1 => Some(links::RECEIVE_TYPE),
            _ => None,
        };
        let mut node = NodeDoc::new(link.unwrap_or(types[r.below(types.len())]));
        if link.is_some() {
            let channel = format!("c{}", r.below(3));
            node.params
                .set(links::CHANNEL_PARAM, ParamValue::Text(channel));
        }
        if r.chance(30) {
            node.note = Some(format!("Note {i}"));
        }
        node.pos = [r.below(3000) as f32, r.below(2000) as f32];
        g.add_node(node);
    }
    // the receiving end of a link must not lead back to its start: `connect` refuses that, but
    // two nodes that are added with a link can already be a loop only through wires, and there
    // are none yet
    for _ in 0..n * 2 {
        let (a, b) = (NodeId(r.below(n) as u64), NodeId(r.below(n) as u64));
        let spec = |id: NodeId| reg.spec(&g.nodes[&id].type_id).expect("spec");
        let outs = model::ports(spec(a), Side::Out);
        let ins = model::ports(spec(b), Side::In);
        if outs.is_empty() || ins.is_empty() {
            continue;
        }
        let from = &outs[r.below(outs.len())];
        let to = &ins[r.below(ins.len())];
        let to_port = PortRef::new(b, to.id);
        let slot = g.edges.iter().filter(|e| e.to == to_port).count() as u32;
        if slot > 0 && !to.variadic {
            continue;
        }
        // a loop is refused
        let _ = g.connect(Edge {
            from: PortRef::new(a, from.id),
            to: to_port,
            slot,
        });
    }
    g
}

#[test]
fn no_wire_goes_under_a_card_in_random_graphs_after_tidy() {
    let reg = shipping_registry();
    let look = Look::default();
    let (mut wires, mut plain, mut skips, mut hidden) = (0, 0, 0, 0);
    for seed in 0..GRAPHS {
        let g = random_graph(seed, &reg);
        let mut r = Rng(seed ^ 0xABCD);
        // some cards open, some with a preview
        let some = |r: &mut Rng| -> Vec<NodeId> {
            g.nodes.keys().copied().filter(|_| r.chance(25)).collect()
        };
        let mixed = Look {
            open: some(&mut r).into_iter().collect(),
            previews: PreviewModes::default().with(&some(&mut r), Some(PreviewMode::Grey)),
        };
        check_tidied(&format!("seed {seed}"), &g, &reg, &look);
        check_tidied(&format!("seed {seed}, mixed cards"), &g, &reg, &mixed);
        let t = tidied(&g, &reg, &look);
        let geo = look.geo(&t, &reg);
        wires += t.edges.len();
        hidden += links::hidden_edges(&t).len();
        plain += plain_crossings(&geo, &t.edges, 1.0).len();
        skips += t
            .edges
            .iter()
            .filter(|e| t.nodes[&e.to.node].pos[0] - t.nodes[&e.from.node].pos[0] > 300.0)
            .count();
    }
    println!(
        "{GRAPHS} graphs, {wires} wires, {skips} skip a column, {hidden} hidden links, \
         {plain} times under a card as plain curves, 0 as routes"
    );
    // the graphs are a real test
    assert!(wires > 5000 && skips > 2000 && hidden > 100 && plain > 1000);
}

#[test]
fn routes_and_positions_do_not_depend_on_the_order_of_the_wires() {
    let reg = shipping_registry();
    let look = Look::default();
    for seed in 0..50 {
        let g = random_graph(seed, &reg);
        let mut turned = g.clone();
        turned.edges.reverse();
        let moves = tidy(&look.geo(&g, &reg), None);
        assert_eq!(moves, tidy(&look.geo(&turned, &reg), None), "seed {seed}");
        let (mut g, mut t) = (g, turned);
        apply(&mut g, &moves);
        apply(&mut t, &moves);
        let a = route::routes(&look.geo(&g, &reg), &g.edges);
        let mut b = route::routes(&look.geo(&t, &reg), &t.edges);
        b.reverse();
        assert_eq!(a, b, "seed {seed}");
    }
}

#[test]
fn a_card_moved_after_tidy_pushes_wires_away_and_never_breaks_a_route() {
    let reg = shipping_registry();
    let look = Look::default();
    let (mut detours, mut wires, mut under) = (0, 0, 0);
    for (name, g) in templates() {
        let tidy = tidied(&g, &reg, &look);
        let mut r = Rng(7);
        for id in tidy.nodes.keys() {
            for _ in 0..20 {
                let mut g = tidy.clone();
                let at = [r.below(2400) as f32 - 200.0, r.below(600) as f32 - 200.0];
                g.nodes.get_mut(id).expect("node").pos = model::snap(at);
                let geo = look.geo(&g, &reg);
                let routes = route::routes(&geo, &g.edges);
                wires += g.edges.len();
                under += routed_crossings(&geo, &g.edges, &routes, 1.0).len();
                // every wire that is not one plain curve is clear of the cards
                for (e, route) in g.edges.iter().zip(&routes) {
                    let route = route.as_ref().expect("route");
                    let (a, b) = (route.points()[0], route.points()[route.points().len() - 1]);
                    assert_eq!(Some(a), geo.port_pos(&e.from, Side::Out), "{name}");
                    assert_eq!(Some(b), geo.port_pos(&e.to, Side::In), "{name}");
                    if route.has_lanes() {
                        detours += 1;
                        let one = [Some(route.clone())];
                        let edge = std::slice::from_ref(e);
                        let bad = routed_crossings(&geo, edge, &one, 1.0);
                        assert!(bad.is_empty(), "{name}: {bad:?}");
                    }
                }
            }
        }
    }
    println!("{wires} wires after a moved card: {detours} go around, {under} times under a card");
    assert!(detours > 500, "{detours}");
}

/// Two cards far apart with a wire, and cards on the wire at the given places.
fn wire_with_cards(cards: &[[f32; 2]]) -> GraphDoc {
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let b = add(&mut g, "t.chain", [640.0, 0.0]);
    wire(&mut g, a, b);
    for c in cards {
        add(&mut g, "t.mask", *c);
    }
    g
}

fn add(g: &mut GraphDoc, t: &str, pos: [f32; 2]) -> NodeId {
    let mut n = NodeDoc::new(t);
    n.pos = pos;
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, a: NodeId, b: NodeId) {
    g.connect(Edge {
        from: PortRef::new(a, "height"),
        to: PortRef::new(b, "height"),
        slot: 0,
    })
    .expect("test wire");
}

fn only_route(g: &GraphDoc) -> Route {
    let reg = registry(true);
    let look = Look::default();
    let geo = look.geo(g, &reg);
    let e = &g.edges[0];
    let r = route::routes(&geo, &g.edges).remove(0).expect("a route");
    // the function for one pair of ports gives the same route
    assert_eq!(route::route_one(&geo, &e.from, &e.to).as_ref(), Some(&r));
    r
}

#[test]
fn a_wire_goes_past_one_card_and_falls_back_to_a_plain_curve() {
    assert!(!only_route(&wire_with_cards(&[])).has_lanes());
    // a card right on the wire: the lane is just below it (nearer than above)
    let r = only_route(&wire_with_cards(&[[320.0, 0.0]]));
    assert_eq!(r.points()[1..3], [[320.0, 76.0], [488.0, 76.0]]);
    // a second card below it: the lane goes above
    let r = only_route(&wire_with_cards(&[[320.0, 0.0], [320.0, 80.0]]));
    assert_eq!(r.points()[1..3], [[320.0, -8.0], [488.0, -8.0]]);
    // a note line under the card counts as a part of it
    let mut g = wire_with_cards(&[[320.0, 0.0]]);
    g.nodes.get_mut(&NodeId(2)).expect("node").note = Some("Note".into());
    assert_eq!(only_route(&g).points()[1], [320.0, -8.0]);
    // away from the wire: nothing in the way
    assert!(!only_route(&wire_with_cards(&[[320.0, 200.0]])).has_lanes());
    // no room between the output and a card in front of it: a plain curve
    assert!(!only_route(&wire_with_cards(&[[172.0, 0.0]])).has_lanes());
    // backward: a plain curve
    let mut g = wire_with_cards(&[[-300.0, 0.0]]);
    g.nodes.get_mut(&NodeId(1)).expect("node").pos = [-640.0, 0.0];
    let r = only_route(&g);
    assert!(!r.has_lanes());
    let b = r.bounds();
    for p in r.polyline(16) {
        assert!(p[0] >= b[0] && p[0] <= b[2], "the curve is in its bounds");
    }
    // a wire of a port that does not exist has no route
    let reg = registry(true);
    let look = Look::default();
    let geo = look.geo(&g, &reg);
    let none = PortRef::new(NodeId(0), "no.such");
    assert!(route::route_one(&geo, &none, &g.edges[0].to).is_none());
}

// ---- in the panel

fn doc_core(dir: &Path, ctx: &Context, g: GraphDoc, reg: Registry) -> AppCore {
    let mut c = core(dir, reg);
    let mut p = Project::new("Test");
    p.graph = g;
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    for _ in 0..3 {
        frame(ctx, &mut c, window());
    }
    c
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

fn positions(c: &AppCore) -> BTreeMap<NodeId, [f32; 2]> {
    let g = &c.app().doc.project.graph;
    g.nodes.iter().map(|(id, n)| (*id, n.pos)).collect()
}

fn under_cards(c: &mut AppCore) -> u64 {
    let s = state_json(c, false);
    let n = &s["panels"]["graph"]["drawn"]["wires_under_cards"];
    n.as_u64().expect("the probe")
}

/// The screen point of the canvas point `p`.
fn on_screen(ctx: &Context, c: &mut AppCore, p: [f32; 2]) -> Pos2 {
    let s = state_json(c, false);
    let g = &s["panels"]["graph"];
    let f = |v: &serde_json::Value| v.as_f64().expect("a number") as f32;
    let v = View {
        pan: vec2(f(&g["pan"][0]), f(&g["pan"][1])),
        zoom: f(&g["zoom"]) / 100.0,
    };
    // the canvas starts under the header: find its corner from a card
    let hits = HitRegistry::frame(ctx);
    let (id, n) = c.app().doc.project.graph.nodes.iter().next().expect("node");
    let card = hits.node(id.0).expect("card").rect.min;
    card + (vec2(p[0], p[1]) - vec2(n.pos[0], n.pos[1])) * v.zoom
}

#[test]
fn tidy_is_one_undo_step_and_the_wires_follow() {
    let d = tempfile::tempdir().expect("dir");
    let ctx = Context::default();
    let g = template(WORST);
    let mut c = doc_core(d.path(), &ctx, g, shipping_registry());
    let before = positions(&c);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+L"}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/history/undo_label", "eq": "Tidy layout"}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/drawn/wires_under_cards", "eq": 0}]}}
"#,
    );
    let after = positions(&c);
    assert_ne!(before, after);
    let undo = "{\"key\": \"Ctrl+Z\"}\n{\"wait\": {\"frames\": 2}}\n{\"assert\": {\"state\": \"/history/can_undo\", \"eq\": false}}\n";
    run(&ctx, &mut c, d.path(), undo);
    assert_eq!(positions(&c), before);
    run(
        &ctx,
        &mut c,
        d.path(),
        "{\"key\": \"Ctrl+Shift+Z\"}\n{\"wait\": {\"frames\": 2}}\n",
    );
    assert_eq!(positions(&c), after);
    assert_eq!(under_cards(&mut c), 0);
}

#[test]
fn a_click_on_a_lane_selects_the_wire() {
    let d = tempfile::tempdir().expect("dir");
    let ctx = Context::default();
    let g = wire_with_cards(&[[320.0, 0.0]]);
    let lane = [404.0, 76.0];
    let e = g.edges[0].clone();
    let mut c = doc_core(d.path(), &ctx, g, registry(true));
    assert_eq!(under_cards(&mut c), 0);
    let p = on_screen(&ctx, &mut c, lane);
    let click = format!("{{\"click\": {{\"pos\": [{}, {}]}}}}\n", p.x, p.y);
    run(&ctx, &mut c, d.path(), &click);
    assert!(c.app().selection.edges().contains(&e));
}

/// Drag card `node` onto the canvas point `to` and check that it is in the wire in one step.
fn drop_on(cards: &[[f32; 2]], node: u64, to: [f32; 2]) {
    let d = tempfile::tempdir().expect("dir");
    let ctx = Context::default();
    let mut g = wire_with_cards(cards);
    let loose = add(&mut g, "t.chain", [320.0, 260.0]);
    assert_eq!(loose, NodeId(node));
    let mut c = doc_core(d.path(), &ctx, g, registry(true));
    let start = positions(&c);
    let p = on_screen(&ctx, &mut c, to);
    let script = format!(
        r#"{{"drag": {{"from": {{"node": {node}}}, "to": {{"pos": [{}, {}]}}, "steps": 12}}}}
{{"wait": {{"frames": 2}}}}
{{"assert": {{"all": [{{"state": "/doc/edges", "eq": 2}}, {{"state": "/history/len", "eq": 1}}]}}}}
"#,
        p.x, p.y
    );
    run(&ctx, &mut c, d.path(), &script);
    let g = &c.app().doc.project.graph;
    assert_eq!(g.incoming(loose)[0].from.node, NodeId(0));
    assert_eq!(g.incoming(NodeId(1))[0].from.node, loose);
    run(&ctx, &mut c, d.path(), "{\"key\": \"Ctrl+Z\"}\n");
    assert_eq!(c.app().doc.project.graph.edges.len(), 1);
    assert_eq!(positions(&c), start);
}

#[test]
fn a_card_dropped_on_a_wire_or_on_a_lane_goes_into_it() {
    drop_on(&[], 2, [404.0, 37.0]);
    drop_on(&[[320.0, 0.0]], 3, [404.0, 76.0]);
}

#[test]
fn the_routes_are_made_again_only_when_the_cards_or_wires_change() {
    use std::sync::Arc;
    use terrane_app_core::state::AppState;
    use terrane_panel_graph::GraphPanel;
    let mut app = AppState::new(Arc::new(registry(true)));
    let mut p = Project::new("Test");
    p.graph = wire_with_cards(&[[320.0, 0.0]]);
    app.replace_document(Document::from_project(p, None));
    let ctx = Context::default();
    let mut panel = GraphPanel::new();
    let show = |panel: &mut GraphPanel, app: &mut AppState, at: Pos2| {
        let mut raw = window();
        raw.events.push(egui::Event::PointerMoved(at));
        let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, app));
        out.textures_delta.clear();
    };
    show(&mut panel, &mut app, pos2(10.0, 10.0));
    let built = panel.routes().built();
    for i in 0..10 {
        panel.set_view(View {
            pan: vec2(i as f32 * 20.0, 0.0),
            zoom: 0.5 + i as f32 * 0.1,
        });
        show(&mut panel, &mut app, pos2(50.0 * i as f32, 200.0));
    }
    assert_eq!(panel.routes().built(), built, "a moved view or pointer");
    let moved = terrane_app_core::edits::Edit::MoveNodes(vec![(NodeId(2), [320.0, 400.0])]);
    app.commit(terrane_app_core::edits::Transaction::new("Move").with(moved))
        .expect("commit");
    show(&mut panel, &mut app, pos2(10.0, 10.0));
    assert_eq!(panel.routes().built(), built + 1, "a moved card");
    let g = &app.doc.project.graph;
    let mut wires = panel.routes().wires_of(&g.edges);
    assert!(wires.all(|(_, r)| !r.has_lanes()));
}
