//! The filters of the Nodes tab with the keyboard: filter words in the search field, the Filter
//! button with its popover and menus, the chips, After and Before, a small window, a running
//! lesson and the action `library.filter`.

mod common;

use common::*;
use egui::{Context, Event, Key};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::metrics;

const FIELD: &str = "Find a node";

struct Bench {
    ctx: Context,
    c: AppCore,
    size: (f32, f32),
    _dir: tempfile::TempDir,
}

impl Bench {
    /// An empty document with every product node.
    fn new(size: (f32, f32)) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut b = Bench {
            ctx: Context::default(),
            c: core(dir.path(), reg),
            size,
            _dir: dir,
        };
        // without the start (About, then the tutorial offer, a popover too)
        b.c.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            json!(false),
        );
        b.frames(2);
        let p = terrane_core::project::format::Project::new("Filters");
        let doc = terrane_app_core::state::document::Document::from_project(p, None);
        b.c.app_mut().replace_document(doc);
        b.frames(4);
        b
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut raw = window_of(self.size.0, self.size.1);
        raw.events = events;
        frame(&self.ctx, &mut self.c, raw);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    fn act(&mut self, a: Action) {
        self.c.app_mut().queue(a);
        self.frames(3);
    }

    fn insert(&mut self, type_id: &str) {
        let a = Action::from_id("graph.insert", &json!({"type_id": type_id}));
        self.act(a.expect("parses"));
    }

    fn key(&mut self, key: Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        self.frame(vec![event(true), event(false)]);
        self.frames(3);
    }

    fn write(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
        self.frames(3);
    }

    fn nodes(&mut self) -> Value {
        let probes = self.c.extensions();
        let probes = probes.get::<terrane_app_core::automation::probes::ScriptProbes>();
        let sidebar = probes.and_then(|p| p.get("sidebar").cloned());
        sidebar.expect("a probe")["nodes"].clone()
    }

    fn filters(&mut self) -> Value {
        self.nodes()["filters"].clone()
    }

    fn entries(&self) -> Vec<HitEntry> {
        HitRegistry::frame(&self.ctx).entries().to_vec()
    }

    fn has(&self, label: &str) -> bool {
        self.entries().iter().any(|e| e.label == label)
    }

    fn focused(&self) -> String {
        let hits = HitRegistry::frame(&self.ctx);
        hits.focused().map(|e| e.label.clone()).unwrap_or_default()
    }

    fn types(&self) -> Vec<String> {
        let nodes = self.c.app().doc.project.graph.nodes.values();
        nodes.map(|n| n.type_id.clone()).collect()
    }
}

#[test]
fn a_finished_filter_word_becomes_a_chip() {
    let mut b = Bench::new((1600.0, 1000.0));
    b.act(Action::LibrarySearch);
    assert_eq!(b.focused(), FIELD);
    // a space finishes a word
    b.write("map:3d ");
    assert_eq!(b.filters()["chips"], json!(["3D picture"]));
    assert_eq!(b.nodes()["query"], "");
    // Enter finishes a word and adds no node
    b.write("in:mask");
    assert!(b.filters()["count"] == 1, "not yet: {}", b.filters());
    b.key(Key::Enter);
    let f = b.filters();
    assert_eq!(f["chips"], json!(["3D picture", "Input: Mask"]));
    assert_eq!(f["words"], "map:3d in:mask");
    assert!(b.has("Remove filter Input: Mask"));
    assert!(b.types().is_empty());
    assert_eq!(b.focused(), FIELD);
    // the filter leaves the list of the Main and Optional nodes, all rows open
    assert_eq!(b.nodes()["shown"], f["matches"]);
    // a wrong word adds nothing
    b.write("in:zzz");
    b.key(Key::Enter);
    assert!(b.types().is_empty());
    assert_eq!(b.filters()["count"], 2);
    // Escape clears the text; Backspace in the empty field takes the last chip
    b.key(Key::Escape);
    assert_eq!(b.nodes()["query"], "");
    assert_eq!(b.focused(), FIELD);
    b.key(Key::Backspace);
    assert_eq!(b.filters()["words"], "map:3d");
    // a text searches in the filtered list, and Enter adds the node
    b.write("camera");
    b.key(Key::Enter);
    assert_eq!(b.types().len(), 1);
    assert_eq!(b.filters()["words"], "map:3d", "the filter stays");
}

#[test]
fn the_popover_works_with_the_keyboard() {
    let mut b = Bench::new((1600.0, 1000.0));
    b.insert("basic.noise");
    let selected = b.c.app().selection.primary();
    assert!(selected.is_some());
    b.act(Action::LibrarySearch);
    b.key(Key::Tab);
    assert_eq!(b.focused(), "Filter");
    b.key(Key::Enter);
    assert_eq!(b.filters()["open"], true);
    assert_eq!(b.focused(), "Graph type");
    // open the menu and take the second entry
    b.key(Key::Enter);
    assert_eq!(b.filters()["menu"], "Graph type");
    assert_eq!(b.focused(), "Any");
    b.key(Key::ArrowDown);
    assert_eq!(b.focused(), "Topographic map");
    b.key(Key::Enter);
    let f = b.filters();
    assert_eq!((&f["menu"], &f["open"]), (&Value::Null, &json!(true)));
    assert_eq!(f["words"], "map:topographic");
    assert_eq!(b.focused(), "Graph type");
    // Escape closes one level at a time and gives the focus back
    b.key(Key::Enter);
    b.key(Key::Escape);
    let f = b.filters();
    assert_eq!((&f["menu"], &f["open"]), (&Value::Null, &json!(true)));
    assert_eq!(b.focused(), "Graph type");
    b.key(Key::Escape);
    assert_eq!(b.filters()["open"], false);
    assert_eq!(b.focused(), "Filter");
    assert_eq!(b.c.app().selection.primary(), selected, "still selected");
    assert_eq!(b.filters()["words"], "map:topographic");
}

#[test]
fn after_and_before_insert_with_their_wires() {
    let mut b = Bench::new((1600.0, 1000.0));
    b.insert("basic.noise");
    b.act(Action::LibrarySearch);
    b.write("after:selected ");
    assert_eq!(b.filters()["chips"], json!(["After Noise"]));
    b.write("Hydraulic Erosion");
    b.key(Key::Enter);
    let g = b.c.app().doc.project.graph.clone();
    assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
    // the new node is selected, so Before goes into the wire that it has
    b.write("before:selected ");
    assert_eq!(b.filters()["chips"], json!(["Before Hydraulic Erosion"]));
    b.write("Landform");
    b.key(Key::Enter);
    let g = b.c.app().doc.project.graph.clone();
    assert_eq!((g.nodes.len(), g.edges.len()), (3, 2), "{:?}", g.edges);
    let up = |id: u64| {
        let edges = g.incoming(terrane_core::graph::NodeId(id));
        edges.iter().map(|e| e.from.node.0).collect::<Vec<_>>()
    };
    assert_eq!((up(1), up(2)), (vec![2], vec![0]));
    // one undo step
    b.act(Action::Undo);
    let g = &b.c.app().doc.project.graph;
    assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
    // with nothing selected the filter waits
    b.act(Action::Select(Vec::new()));
    let f = b.filters();
    assert_eq!(f["chips"], json!(["Before: no node"]));
    assert_eq!(f["matches"], b.c.app().registry().len());
}

#[test]
fn all_controls_fit_in_a_small_window() {
    // the smallest window at 100 % and at 150 % interface size
    for size in [(1100.0, 700.0), (733.0, 467.0)] {
        let mut b = Bench::new(size);
        b.insert("basic.noise");
        let words = "map:civilization fn:water use:plants in:height after:selected ready:yes";
        let a = Action::from_id("library.filter", &json!({"words": words}));
        b.act(a.expect("parses"));
        assert_eq!(b.filters()["count"], 6);
        b.act(Action::LibrarySearch);
        b.key(Key::Tab);
        b.key(Key::Enter);
        // the scrolling to the focus is an animation
        b.frames(40);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
        let entries = b.entries();
        let popover = entries.iter().find(|e| e.role == HitRole::Popover);
        let popover = popover.expect("the popover").rect;
        assert!(screen.contains_rect(popover), "{size:?}: {popover:?}");
        let sidebar = HitRegistry::frame(&b.ctx)
            .pane("sidebar")
            .expect("open")
            .rect;
        for e in &entries {
            if e.label.starts_with("Remove filter") || e.label == "Filter" {
                // the lowest window scrolls the whole sidebar; the button with the focus shows
                if e.role != HitRole::Popover && (size.1 >= 700.0 || e.label == "Filter") {
                    assert!(sidebar.contains_rect(e.rect), "{sidebar:?}: {e:?}");
                }
                assert!(e.rect.height() >= metrics::MIN_TARGET, "{e:?}");
            }
        }
        // Tab reaches the last control, which scrolls into view
        for _ in 0..16 {
            if b.focused() == "Clear filters" {
                break;
            }
            b.key(Key::Tab);
        }
        assert_eq!(b.focused(), "Clear filters", "{size:?}");
        let now = b.entries().into_iter().find(|e| e.role == HitRole::Popover);
        assert_eq!(now.map(|e| e.rect), Some(popover), "it keeps its size");
        let clear = b.entries().into_iter().find(|e| e.label == "Clear filters");
        let clear = clear.expect("the button").rect;
        assert!(
            popover.contains(clear.center()),
            "{size:?}: {popover:?} {clear:?}"
        );
        b.key(Key::Enter);
        assert_eq!(b.filters()["count"], 0);
        b.key(Key::Escape);
        assert_eq!(b.focused(), "Filter");
    }
}

#[test]
fn an_empty_list_says_how_to_go_on() {
    let mut b = Bench::new((1600.0, 1000.0));
    b.act(Action::LibraryFilter("fn:output in:path out:path".into()));
    let f = b.filters();
    assert_eq!((&f["count"], &f["matches"]), (&json!(3), &json!(0)));
    let clear = b.entries().into_iter().find(|e| e.label == "Clear filters");
    assert!(clear.is_some(), "a button in the list");
    // a wrong word changes nothing and says so
    b.act(Action::LibraryFilter("fn:zzz".into()));
    assert_eq!(b.filters()["count"], 3);
    assert_eq!(b.c.app().pending_toasts().len() + toasts(&mut b), 1);
    b.act(Action::LibraryFilter(String::new()));
    assert_eq!(b.filters()["count"], 0);
}

/// The messages on the screen.
fn toasts(b: &mut Bench) -> usize {
    let entries = b.entries();
    entries.iter().filter(|e| e.role == HitRole::Toast).count()
}

#[test]
fn the_filters_wait_while_a_lesson_runs() {
    let mut b = Bench::new((1600.0, 1000.0));
    b.act(Action::LibraryFilter("fn:erosion".into()));
    let some = b.nodes()["shown"].as_u64().expect("rows");
    assert!(some > 0);
    b.act(Action::StartLesson {
        lesson: "first-terrain".into(),
        from_start: true,
    });
    b.frames(4);
    assert!(b.c.app().ui.lesson_running);
    let f = b.filters();
    assert_eq!((&f["paused"], &f["count"]), (&json!(true), &json!(1)));
    assert_eq!(f["matches"], b.c.app().registry().len(), "all nodes");
    assert!(!b.has("Remove filter Erosion and rock"));
}
