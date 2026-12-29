//! Where a held wire fits: the rings, the weak ports and the veil over cards, on the canvas
//! itself with every installed pack. What fits has its own tests in `terrane-app-core`
//! (`wiring::combine`), which compare it with the drop.

mod common;

use std::sync::Arc;

use egui::epaint::{ClippedShape, Shape};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::GraphPanel;
use terrane_panel_graph::view::View;
use terrane_ui_kit::hit::HitRegistry;
use terrane_ui_kit::theme::Theme;
use terrane_ui_kit::tokens::Tokens;

const LAND: u64 = 0;
const EROSION: u64 = 1;
const NOISE: u64 = 2;
const TINT: u64 = 3;

struct Bench {
    ctx: Context,
    app: AppState,
    panel: GraphPanel,
    shapes: Vec<ClippedShape>,
}

impl Bench {
    /// Landform feeds Thermal Erosion; Noise has no wire, and Palette Map stands below.
    fn new() -> Self {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut p = Project::new("Fit");
        for (t, pos) in [
            ("landform.landform", [0.0, 0.0]),
            ("erosion.thermal_erosion", [320.0, 0.0]),
            ("basic.noise", [0.0, 320.0]),
            ("color.palette_map", [640.0, 0.0]),
        ] {
            let mut n = NodeDoc::new(t);
            n.pos = pos;
            p.graph.add_node(n);
        }
        p.graph
            .connect(Edge {
                from: PortRef::new(NodeId(LAND), "height"),
                to: PortRef::new(NodeId(EROSION), "height"),
                slot: 0,
            })
            .expect("a wire");
        let mut app = AppState::new(Arc::new(reg));
        app.replace_document(Document::from_project(p, None));
        let ctx = Context::default();
        Theme::dark().apply(&ctx);
        let mut b = Self {
            ctx,
            app,
            panel: GraphPanel::new(),
            shapes: Vec::new(),
        };
        b.frame(vec![]);
        b.panel.set_view(View {
            pan: vec2(-60.0, -60.0),
            zoom: 1.0,
        });
        b.frame(vec![]);
        b.frame(vec![]);
        b
    }

    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let (panel, app) = (&mut self.panel, &mut self.app);
        let mut out = self.ctx.run_ui(raw, |ui| panel.canvas_ui(ui, app));
        out.textures_delta.clear();
        self.shapes = out.shapes;
    }

    fn port(&self, node: u64, port: &str) -> Pos2 {
        let reg = HitRegistry::frame(&self.ctx);
        let found = reg.port(node, port);
        found
            .unwrap_or_else(|| panic!("{node} {port}"))
            .rect
            .center()
    }

    fn press(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    /// Take a wire at a port and hold it over the empty canvas.
    fn hold(&mut self, node: u64, port: &str) {
        let at = self.port(node, port);
        self.frame(vec![Event::PointerMoved(at)]);
        self.press(at, true);
        for to in [at + vec2(20.0, 60.0), pos2(400.0, 700.0)] {
            self.frame(vec![Event::PointerMoved(to)]);
        }
        self.frame(vec![]);
    }

    /// The centres of the rings: circles without a fill in the accent colour.
    fn rings(&self) -> Vec<Pos2> {
        let accent = Tokens::dark().accent;
        fn circles(s: &Shape, out: &mut Vec<egui::epaint::CircleShape>) {
            match s {
                Shape::Circle(c) => out.push(*c),
                Shape::Vec(v) => v.iter().for_each(|s| circles(s, out)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        for s in &self.shapes {
            circles(&s.shape, &mut all);
        }
        let ring = |c: &&egui::epaint::CircleShape| {
            c.stroke.color == accent && c.fill == egui::Color32::TRANSPARENT
        };
        all.iter().filter(ring).map(|c| c.center).collect()
    }

    fn text_alpha(&self, text: &str) -> Vec<u8> {
        let of = |s: &ClippedShape| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                let format = &t.galley.job.sections[0].format;
                Some(format.color.a())
            }
            _ => None,
        };
        self.shapes.iter().filter_map(of).collect()
    }
}

fn near(rings: &[Pos2], at: Pos2) -> bool {
    rings.iter().any(|r| r.distance(at) < 1.0)
}

#[test]
fn a_held_wire_marks_the_ports_that_take_it() {
    let mut b = Bench::new();
    assert!(b.rings().is_empty());
    let wired = b.port(EROSION, "in:height");
    b.hold(NOISE, "out:height");
    let rings = b.rings();
    // the wired input too: the two grounds come together
    assert!(near(&rings, wired), "{rings:?}");
    // an output takes no wire from an output, and it is weak; the end of the wire is not
    let out = b.port(EROSION, "out:height");
    assert!(!near(&rings, out), "{rings:?}");
    assert!(!near(&rings, b.port(NOISE, "out:height")));
    let strong = b.text_alpha("Height").into_iter().filter(|a| *a == 255);
    let weak = b.text_alpha("Height").into_iter().filter(|a| *a < 128);
    assert!(strong.count() >= 2 && weak.count() >= 1);
    // after the drop the marks go
    b.press(pos2(400.0, 700.0), false);
    b.frame(vec![]);
    assert!(b.rings().is_empty());
    assert!(b.text_alpha("Height").iter().all(|a| *a == 255));
}

#[test]
fn a_port_that_is_folded_away_has_its_ring_on_the_folded_row() {
    let mut b = Bench::new();
    // a color goes to no port of the erosion without a Convert node; a mask fits its Area and its
    // Mask, which are folded away: one ring for both
    let mut n = NodeDoc::new("datamaps.slope");
    n.pos = [0.0, 520.0];
    let slope = b.app.doc.project.graph.next_id;
    let op = terrane_core::graph::GraphOp::AddNode {
        id: NodeId(slope),
        node: n,
    };
    let patch = terrane_core::graph::GraphPatch { ops: vec![op] };
    let tx = terrane_app_core::edits::Transaction::new("Add")
        .with(terrane_app_core::edits::Edit::Graph(patch));
    b.app.commit(tx).expect("added");
    b.frame(vec![]);
    b.frame(vec![]);
    let height = b.port(EROSION, "in:height");
    b.hold(slope, "out:mask");
    let on_card = |r: &&Pos2| (r.x - height.x).abs() < 1.0 && r.y < 300.0;
    let rings = b.rings();
    let rings: Vec<&Pos2> = rings.iter().filter(on_card).collect();
    assert_eq!(rings.len(), 1, "{rings:?}");
    assert!(rings[0].y > height.y + 1.0, "below the shown ports");
}

#[test]
fn a_wire_that_is_picked_up_marks_the_input_that_it_comes_from() {
    let mut b = Bench::new();
    let input = b.port(EROSION, "in:height");
    b.hold(EROSION, "in:height");
    assert!(near(&b.rings(), input));
    assert!(!near(&b.rings(), b.port(LAND, "out:height")));
}

#[test]
fn a_wire_from_an_input_marks_the_outputs() {
    let mut b = Bench::new();
    b.hold(TINT, "in:value");
    let rings = b.rings();
    for n in [LAND, EROSION, NOISE] {
        assert!(near(&rings, b.port(n, "out:height")), "{n}: {rings:?}");
    }
    assert!(!near(&rings, b.port(TINT, "in:value")));
}

#[test]
fn a_wire_that_would_make_a_loop_has_no_ring() {
    let mut b = Bench::new();
    // the erosion comes after the landform, so its result cannot go back there
    let land = HitRegistry::frame(&b.ctx).node(LAND).expect("a card").rect;
    let land = land.expand(2.0);
    b.hold(EROSION, "out:height");
    assert!(b.rings().iter().all(|r| !land.contains(*r)));
    b.press(pos2(400.0, 700.0), false);
    // the noise can
    b.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    b.hold(NOISE, "out:height");
    assert!(b.rings().iter().any(|r| land.contains(*r)));
}
