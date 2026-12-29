//! Why a node has no result, on its card: the reason in the info line, the pop-up "Why it failed"
//! and its ways in and out. The texts have their own tests in `terrane-app-core` (`failure`).

mod common;

use std::sync::Arc;
use std::time::Duration;

use egui::{Context, Event, Key, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect};
use egui::{pos2, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::dispatch::{Forwarded, is_enabled};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_panel_graph::view::View;
use terrane_panel_graph::{GraphPanel, PANEL_ID};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::Theme;

const NOISE: NodeId = NodeId(0);
const FIRST: NodeId = NodeId(1);
const SECOND: NodeId = NodeId(2);
const TITLE: &str = "Why it failed";

struct Bench {
    ctx: Context,
    app: AppState,
    panel: GraphPanel,
    copied: Vec<String>,
}

impl Bench {
    /// Noise stands alone; Blur without a wire feeds a second Blur, which is viewed.
    fn new() -> Self {
        let mut p = Project::new("Why");
        for (t, x) in [
            ("trial.noise", 0.0),
            ("trial.blur", 260.0),
            ("trial.blur", 620.0),
        ] {
            let mut n = NodeDoc::new(t);
            n.pos = [x, 0.0];
            p.graph.add_node(n);
        }
        p.graph.connect(wire(FIRST, SECOND)).expect("a wire");
        let mut app = AppState::new(Arc::new(common::registry(false)));
        app.replace_document(Document::from_project(p, None));
        let ctx = Context::default();
        Theme::dark().apply(&ctx);
        let mut b = Self {
            ctx,
            app,
            panel: GraphPanel::new(),
            copied: Vec::new(),
        };
        b.frame(vec![]);
        b.panel.set_view(View {
            pan: vec2(-60.0, -60.0),
            zoom: 1.0,
        });
        b.request();
        b.frame(vec![]);
        b.frame(vec![]);
        b
    }

    fn request(&mut self) {
        let target = PortRef::new(SECOND, "height");
        let doc = &self.app.doc;
        self.app.bridge.request_preview(doc, Some(target), false);
        assert!(self.app.bridge.wait_idle(Duration::from_secs(60)));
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
        for c in out.platform_output.commands {
            if let OutputCommand::CopyText(t) = c {
                self.copied.push(t);
            }
        }
    }

    fn entry(&self, role: HitRole, label: &str, node: Option<NodeId>) -> Option<HitEntry> {
        let hits = HitRegistry::frame(&self.ctx);
        let mut found = hits.entries().iter().filter(|e| {
            e.role == role && e.label == label && node.is_none_or(|n| e.node == Some(n.0))
        });
        found.next().cloned()
    }

    fn reason(&self, node: NodeId) -> Option<HitEntry> {
        self.entry(HitRole::Button, TITLE, Some(node))
    }

    fn open(&self) -> bool {
        self.entry(HitRole::Popover, TITLE, None).is_some()
    }

    fn click(&mut self, at: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    /// The action `graph.failure`, as the app sends it to the panel.
    fn act(&mut self) {
        let action = Action::WhyFailed;
        self.app
            .post_to_panel(PANEL_ID, Box::new(Forwarded { action }));
        self.frame(vec![]);
        self.frame(vec![]);
    }
}

fn wire(from: NodeId, to: NodeId) -> Edge {
    Edge {
        from: PortRef::new(from, "height"),
        to: PortRef::new(to, "height"),
        slot: 0,
    }
}

#[test]
fn a_failed_card_says_why_in_its_info_line() {
    let b = Bench::new();
    let first = b.reason(FIRST).expect("the reason of the first blur");
    assert_eq!(first.value.as_deref(), Some("No Height input"));
    assert!(first.rect.height() >= 24.0, "{:?}", first.rect);
    let second = b.reason(SECOND).expect("the second one waits");
    let name = b.app.registry().spec("trial.blur").expect("spec").label;
    assert_eq!(second.value, Some(format!("{name} failed")));
    assert!(b.reason(NOISE).is_none());
    // the card tells it to a screen reader too
    let hits = HitRegistry::frame(&b.ctx);
    let card = hits.node(FIRST.0).expect("the card");
    assert_eq!(card.value.as_deref(), Some("Error: No Height input"));
    for e in hits.entries() {
        let text = e.value.as_deref().unwrap_or_default();
        assert!(!text.contains("NodeId") && !text.contains('`'), "{text}");
    }
}

#[test]
fn a_click_on_the_reason_opens_and_closes_the_pop_up() {
    let mut b = Bench::new();
    let at = b.reason(FIRST).expect("the reason").rect.center();
    b.click(at, PointerButton::Primary);
    assert!(b.open());
    assert_eq!(b.app.selection.primary(), Some(FIRST));
    // beside the card, not over it
    let card = HitRegistry::frame(&b.ctx).node(FIRST.0).expect("card").rect;
    let popup = b.entry(HitRole::Popover, TITLE, None).expect("open").rect;
    assert!(!popup.intersects(card), "{popup:?} {card:?}");
    let why = b.entry(HitRole::Label, "Why", None).expect("the row");
    assert_eq!(why.value.as_deref(), Some("The input Height has no wire."));
    b.click(at, PointerButton::Primary);
    assert!(!b.open(), "the second click closes it");
    // the word in the header opens it, a click on the canvas closes it
    let word = pos2(card.right() - 12.0, card.top() + 14.0);
    b.click(word, PointerButton::Primary);
    assert!(b.open());
    b.click(pos2(640.0, 760.0), PointerButton::Primary);
    assert!(!b.open());
    // the rest of the card only selects
    b.click(card.center(), PointerButton::Primary);
    assert!(!b.open());
}

#[test]
fn the_keyboard_opens_copies_and_closes() {
    let mut b = Bench::new();
    assert!(!is_enabled(&b.app, "graph.failure"), "nothing is selected");
    b.app.selection.select(NOISE);
    assert!(!is_enabled(&b.app, "graph.failure"), "it has no failure");
    b.act();
    assert!(!b.open());
    b.app.selection.select(FIRST);
    assert!(is_enabled(&b.app, "graph.failure"));
    b.act();
    assert!(b.open());
    let copy = b.entry(HitRole::Button, "Copy details", None);
    assert!(
        copy.expect("the button").focused,
        "no fix: Copy has the focus"
    );
    b.key(Key::Enter);
    assert_eq!(b.copied.len(), 1);
    assert!(
        b.copied[0].contains("Why: The input Height has no wire."),
        "{:?}",
        b.copied
    );
    assert!(b.open());
    b.key(Key::Escape);
    assert!(!b.open());
    assert_eq!(b.app.selection.primary(), Some(FIRST));
    // the command palette opens over it
    b.act();
    assert!(b.open());
    b.app.ui.palette_open = true;
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(!b.open());
}

#[test]
fn the_fix_of_a_blocked_node_goes_to_the_node_that_failed_first() {
    let mut b = Bench::new();
    b.app.selection.select(SECOND);
    b.act();
    let name = b.app.registry().spec("trial.blur").expect("spec").label;
    let fix = b.entry(HitRole::Button, &format!("Select {name}"), None);
    assert!(fix.expect("the fix").focused);
    b.key(Key::Enter);
    assert!(!b.open());
    let queue = b.app.take_queue();
    assert!(
        matches!(&queue[..], [Action::Select(ids)] if *ids == [FIRST]),
        "{queue:?}"
    );
}

#[test]
fn the_card_menu_has_the_item_only_when_the_node_failed() {
    let mut b = Bench::new();
    let card = |b: &Bench, n: NodeId| HitRegistry::frame(&b.ctx).node(n.0).expect("card").rect;
    let at = card(&b, NOISE).center();
    b.click(at, PointerButton::Secondary);
    assert!(b.entry(HitRole::MenuItem, "Bypass", None).is_some());
    assert!(b.entry(HitRole::MenuItem, TITLE, None).is_none());
    b.key(Key::Escape);
    let at = card(&b, FIRST).center();
    b.click(at, PointerButton::Secondary);
    let item = b.entry(HitRole::MenuItem, TITLE, None).expect("the item");
    b.click(item.rect.center(), PointerButton::Primary);
    assert!(b.open());
}

#[test]
fn a_repair_takes_the_reason_and_the_pop_up_away() {
    let mut b = Bench::new();
    b.app.selection.select(FIRST);
    b.act();
    assert!(b.open());
    let tx = Transaction::new("Wire").with(Edit::Connect(wire(NOISE, FIRST)));
    b.app.commit(tx).expect("the wire");
    // the request after the edit, before any result came
    let target = PortRef::new(SECOND, "height");
    b.app
        .bridge
        .request_preview(&b.app.doc, Some(target), false);
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(!b.open());
    assert!(b.reason(FIRST).is_none() && b.reason(SECOND).is_none());
}
