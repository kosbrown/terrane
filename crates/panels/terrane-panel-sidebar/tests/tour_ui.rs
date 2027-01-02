//! The tour of all nodes in the real core with the real packs: it starts from the Tutorials
//! window with the keyboard, each of the 111 steps shows its node, Skip chapter goes through the
//! 14 chapters, a step is found with the search, the place is kept, a try button is one undo
//! step, and the card stays inside a small window. The pictures of the tour are looked at with
//! the UI script `tests/ui/tour_of_all_nodes.jsonl`.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::Context;
use std::time::Instant;

use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::guide::tour::{self, Tour, TourPlace};
use terrane_app_core::state::AppState;
use terrane_core::graph::{NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::{HitRegistry, HitRole};

const SIZE: (f32, f32) = (1600.0, 1000.0);

struct Rig {
    ctx: Context,
    core: AppCore,
    dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let core = Self::core(dir.path());
        let ctx = Context::default();
        let mut rig = Rig { ctx, core, dir };
        rig.run("{\"action\": \"help.welcome\"}\n{\"wait\": {\"until\": {\"label\": \"Welcome to Terrane\", \"role\": \"sheet\"}}, \"timeout\": 10}\n{\"key\": \"Escape\"}\n{\"wait\": {\"until\": {\"label\": \"Not now\", \"role\": \"button\"}}, \"timeout\": 10}\n{\"click\": {\"label\": \"Not now\", \"role\": \"button\"}}\n{\"wait\": {\"frames\": 3}}");
        rig
    }

    fn core(dir: &Path) -> AppCore {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let state = AppState::new(Arc::new(reg))
            .with_config_dir(Some(dir.join("config")))
            .with_autosave_dir(dir.join("autosave"));
        AppCore::new(panels(), HostInfo::default()).with_state(state)
    }

    fn run(&mut self, script: &str) {
        self.run_at(script, SIZE);
    }

    fn run_at(&mut self, script: &str, size: (f32, f32)) {
        let mut r = runner(script, self.dir.path());
        let (code, h) = drive_at(&self.ctx, &mut self.core, &mut r, 60_000, size);
        assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    }

    /// Start the tour at a node (`None`: where it stopped) and wait for its card.
    fn start(&mut self, node: Option<&str>) {
        let args = node.map_or(String::new(), |n| {
            format!(", \"args\": {{\"type_id\": \"{n}\"}}")
        });
        self.run(&format!(
            "{{\"action\": \"help.tour\"{args}}}\n{SHOWN}\n{{\"wait\": {{\"frames\": 4}}}}"
        ));
    }

    /// Press `key` (Tab or Shift+Tab) until this control has the focus.
    fn tab_to(&mut self, key: &str, label: &str, role: HitRole) {
        let mut seen = Vec::new();
        for _ in 0..40 {
            let reg = HitRegistry::frame(&self.ctx);
            let found = reg.by_role(role);
            if found.iter().any(|e| e.label == label && e.focused) {
                return;
            }
            seen.extend(reg.focused().map(|e| e.label.clone()));
            self.run(&press(key));
        }
        panic!("{key} does not reach {label}: {seen:?}");
    }

    fn app(&self) -> &AppState {
        self.core.app()
    }

    /// The node of the tour that is selected, and the output in the view.
    fn shown(&self) -> (String, Option<PortRef>) {
        let app = self.app();
        let ids: Vec<NodeId> = app.selection.nodes().iter().copied().collect();
        assert_eq!(ids.len(), 1, "one node is selected");
        let node = &app.doc.project.graph.nodes[&ids[0]];
        (node.type_id.clone(), app.viewed.clone())
    }

    fn param(&self, type_id: &str, param: &str) -> Option<ParamValue> {
        let (_, n) = tour::node_of(&self.app().doc.project.graph, type_id).expect("node");
        n.params.get(param).cloned()
    }

    fn place(&self) -> TourPlace {
        TourPlace::from_prefs(&self.app().prefs.extra)
    }
}

const SHOWN: &str = r#"{"wait": {"until": {"all": [{"state": "/panels/tutorial/tour/running", "eq": true}, {"state": "/panels/tutorial/tour/opening", "eq": false}, {"label": "Tutorial", "role": "popover"}]}}, "timeout": 30}"#;

fn press(key: &str) -> String {
    format!("{{\"key\": \"{key}\"}}\n{{\"wait\": {{\"frames\": 3}}}}\n")
}

/// The button of the tour in the Tutorials window comes after the lessons. Each step keeps the
/// focus on Next, so Enter goes through the whole tour.
#[test]
fn the_keyboard_starts_the_tour_and_goes_through_every_node() {
    let mut rig = Rig::new();
    rig.run("{\"action\": \"help.tutorials\"}\n{\"wait\": {\"until\": {\"state\": \"/panels/tutorial/window\", \"eq\": true}}, \"timeout\": 5}\n{\"wait\": {\"frames\": 3}}");
    // the button of the tour is the control before the search field
    rig.tab_to("Tab", "Find a node", HitRole::Search);
    rig.run(&press("Shift+Tab"));
    rig.run(&format!(
        "{{\"key\": \"Enter\"}}\n{SHOWN}\n{{\"wait\": {{\"frames\": 4}}}}"
    ));
    let tour = Tour::builtin();
    let total = tour.len();
    for (i, type_id) in tour.nodes().enumerate() {
        let (now, viewed) = rig.shown();
        assert_eq!(now, type_id, "step {}", i + 1);
        let graph = &rig.app().doc.project.graph;
        let (id, _) = tour::node_of(graph, type_id).expect("node");
        let output = tour.output_of(graph, rig.app().registry(), id);
        let input = tour::before(graph, rig.app().registry(), id);
        let port = output.or(input).expect("a view");
        // lines come on their ground when it is on the screen (see the test of the lines)
        let ground = tour.ground_of(graph, rig.app().registry(), id, &port);
        assert_eq!(viewed, Some(ground.unwrap_or(port)), "{type_id}");
        assert_eq!(rig.place().seen_of(tour.nodes()), i + 1);
        let last = i + 1 == total;
        let label = if last { "Finish" } else { "Next" };
        rig.run(&format!("{{\"assert\": {{\"target\": {{\"label\": \"{label}\", \"role\": \"button\"}}, \"focused\": true}}}}\n{}", press("Enter")));
    }
    assert!(rig.place().is_done(tour));
    rig.run(r#"{"assert": {"state": "/panels/tutorial/open", "eq": false}}"#);
}

/// A Path has no height of its own: the view shows a ground first, and then the lines on it.
/// The ground has no color from another node.
#[test]
fn the_lines_of_a_path_come_on_their_ground() {
    let mut rig = Rig::new();
    let tour = Tour::builtin();
    for type_id in ["path.path", "route.road_network"] {
        rig.run(&format!(
            "{{\"action\": \"help.tour\", \"args\": {{\"type_id\": \"{type_id}\"}}}}\n{SHOWN}\n{{\"wait\": {{\"until\": {{\"state\": \"/panels/tutorial/step_id\", \"eq\": \"{type_id}\"}}}}, \"timeout\": 30}}"
        ));
        let graph = &rig.app().doc.project.graph;
        let (id, _) = tour::node_of(graph, type_id).expect("node");
        let lines = tour
            .output_of(graph, rig.app().registry(), id)
            .expect("lines");
        let ground = tour.ground_of(graph, rig.app().registry(), id, &lines);
        assert!(ground.is_some());
        assert_eq!(rig.app().ui.plain_height, ground, "{type_id}");
        let start = Instant::now();
        while rig.shown().1.as_ref() != Some(&lines) {
            assert_eq!(rig.shown().1, ground, "{type_id}");
            assert!(start.elapsed().as_secs() < 60, "{type_id}: no lines");
            rig.run("{\"wait\": {\"frames\": 2}}");
        }
    }
    // the tour ends: heights have their color again
    rig.run("{\"key\": \"F6\"}\n{\"click\": {\"label\": \"Close tutorial\", \"role\": \"button\"}}\n{\"wait\": {\"until\": {\"state\": \"/panels/tutorial/open\", \"eq\": false}}, \"timeout\": 5}");
    assert_eq!(rig.app().ui.plain_height, None);
}

#[test]
fn skip_chapter_goes_through_the_chapters() {
    let mut rig = Rig::new();
    let tour = Tour::builtin();
    assert_eq!(tour.chapters.len(), 14);
    rig.start(tour.nodes().next());
    for (i, chapter) in tour.chapters.iter().enumerate() {
        assert_eq!(rig.shown().0, chapter.nodes[0], "chapter {}", i + 1);
        if i + 1 < tour.chapters.len() {
            rig.run("{\"action\": \"tutorial.skip\"}\n{\"wait\": {\"frames\": 4}}");
        }
    }
    // the last chapter has no such button
    rig.run(r#"{"assert": {"not": {"label": "Skip chapter", "role": "button"}}}"#);
    // Back crosses the border of a chapter
    rig.run("{\"action\": \"tutorial.back\"}\n{\"wait\": {\"frames\": 4}}");
    let before = tour.chapters[12].nodes.last().expect("a node");
    assert_eq!(&rig.shown().0, before);
}

#[test]
fn a_node_is_found_and_the_tour_goes_on_after_a_close_and_a_restart() {
    let mut rig = Rig::new();
    rig.run("{\"action\": \"help.tutorials\"}\n{\"wait\": {\"until\": {\"state\": \"/panels/tutorial/window\", \"eq\": true}}, \"timeout\": 5}\n{\"wait\": {\"frames\": 3}}\n{\"assert\": {\"label\": \"0 of 111 nodes seen\"}}");
    rig.tab_to("Tab", "Find a node", HitRole::Search);
    rig.run("{\"type\": \"coastline\"}\n{\"wait\": {\"frames\": 4}}");
    rig.tab_to("Tab", "Coastline Shaper", HitRole::Row);
    rig.run(&format!(
        "{{\"key\": \"Enter\"}}\n{SHOWN}\n{{\"wait\": {{\"frames\": 4}}}}"
    ));
    assert_eq!(rig.shown().0, "water.coastline_shaper");
    rig.run(&format!(
        "{}{}",
        "{\"action\": \"tutorial.next\"}\n{\"wait\": {\"frames\": 4}}\n",
        "{\"action\": \"tutorial.close\"}\n{\"wait\": {\"frames\": 4}}\n{\"assert\": {\"state\": \"/panels/tutorial/open\", \"eq\": false}}"
    ));
    let next = rig.place().last.expect("a place");
    assert_ne!(next, "water.coastline_shaper");
    assert_eq!(rig.place().seen_of(Tour::builtin().nodes()), 2);
    rig.start(None);
    assert_eq!(rig.shown().0, next);
    // a new start of the program: the place is in the settings, the project opens again
    let mut again = Rig {
        ctx: Context::default(),
        core: Rig::core(rig.dir.path()),
        dir: rig.dir,
    };
    again.run("{\"wait\": {\"seconds\": 1}}\n{\"key\": \"Escape\"}\n{\"wait\": {\"frames\": 3}}");
    again.start(None);
    assert_eq!(again.shown().0, next);
}

#[test]
fn a_saved_copy_is_the_tour_from_then_on() {
    let mut rig = Rig::new();
    rig.start(Some("basic.blur"));
    let copy = rig.dir.path().join("my-tour.terrane");
    rig.core.app_mut().queue(Action::SaveTo(copy.clone()));
    rig.run("{\"wait\": {\"seconds\": 1}}");
    assert!(copy.is_file());
    assert_eq!(rig.place().file.as_ref(), Some(&copy));
    rig.run("{\"action\": \"tutorial.close\"}\n{\"wait\": {\"frames\": 4}}\n{\"action\": \"file.new\"}\n{\"wait\": {\"frames\": 8}}");
    assert!(rig.app().doc.path.is_none());
    rig.start(None);
    assert_eq!(rig.app().doc.path.as_ref(), Some(&copy));
    assert_eq!(rig.shown().0, "basic.blur");
    // another document ends the tour
    rig.run("{\"action\": \"file.new\"}\n{\"wait\": {\"frames\": 8}}\n{\"assert\": {\"state\": \"/panels/tutorial/open\", \"eq\": false}}");
}

#[test]
fn before_and_after_show_the_input_and_the_output() {
    let mut rig = Rig::new();
    rig.start(Some("basic.blur"));
    let after = rig.shown().1.expect("a view");
    rig.run("{\"click\": {\"label\": \"Before\"}}\n{\"wait\": {\"frames\": 4}}");
    let before = rig.shown().1.expect("a view");
    let graph = &rig.app().doc.project.graph;
    assert_eq!(
        Some(before.clone()),
        tour::before(graph, rig.app().registry(), after.node)
    );
    assert_ne!(before, after);
    rig.run("{\"click\": {\"label\": \"After\"}}\n{\"wait\": {\"frames\": 4}}");
    assert_eq!(rig.shown().1, Some(after.clone()));
    // a try changes what comes out of the node, so the view shows it
    rig.run("{\"click\": {\"label\": \"Before\"}}\n{\"wait\": {\"frames\": 4}}");
    rig.run(&press("F6").repeat(3));
    rig.tab_to("Shift+Tab", "Try 1,000 m", HitRole::Button);
    rig.run(&press("Enter"));
    assert_eq!(
        rig.param("basic.blur", "radius"),
        Some(ParamValue::Float(1000.0))
    );
    assert_eq!(rig.shown().1, Some(after));
    // the next node starts with After
    rig.run("{\"click\": {\"label\": \"Before\"}}\n{\"wait\": {\"frames\": 4}}\n{\"action\": \"tutorial.next\"}\n{\"wait\": {\"frames\": 4}}\n{\"assert\": {\"state\": \"/panels/tutorial/tour/before\", \"eq\": false}}");
}

/// The user can view another output in the graph. Before and After are both off then, and a click
/// on the one that was on shows its view again.
#[test]
fn before_and_after_work_again_after_another_view() {
    let mut rig = Rig::new();
    rig.start(Some("basic.blur"));
    let after = rig.shown().1.expect("a view");
    let click = |label: &str| {
        format!("{{\"click\": {{\"label\": \"{label}\"}}}}\n{{\"wait\": {{\"frames\": 4}}}}")
    };
    rig.run(&click("Before"));
    let before = rig.shown().1.expect("a view");
    let graph = &rig.app().doc.project.graph;
    let (other, _) = tour::node_of(graph, "basic.noise").expect("node");
    let other = PortRef::new(other, "height");
    assert_ne!(other, before);
    for (label, port) in [("Before", &before), ("After", &after), ("After", &after)] {
        rig.core.app_mut().viewed = Some(other.clone());
        rig.run("{\"wait\": {\"frames\": 3}}");
        let on = |label: &str| {
            let reg = HitRegistry::frame(&rig.ctx);
            let segments = reg.by_role(HitRole::Segment);
            segments
                .iter()
                .any(|e| e.label == label && e.selected == Some(true))
        };
        assert!(!on("Before") && !on("After"));
        rig.run(&click(label));
        assert_eq!(rig.shown().1.as_ref(), Some(port), "{label}");
    }
}

/// The keys scroll also when the control with the focus is not on the screen any more: "Try Tiles"
/// is near the end of its page, so Page Up takes it out of the card.
#[test]
fn the_page_scrolls_on_when_the_focused_button_is_out_of_sight() {
    let mut rig = Rig::new();
    rig.start(Some("basic.output"));
    rig.run(&press("F6").repeat(3));
    rig.tab_to("Shift+Tab", "Try Tiles", HitRole::Button);
    // the page ends above the buttons of the card
    let shows = |rig: &Rig, label: &str| {
        let reg = HitRegistry::frame(&rig.ctx);
        let buttons = reg.by_role(HitRole::Button);
        let top = |l: &str| buttons.iter().find(|e| e.label == l).map(|e| e.rect.top());
        top(label).is_some_and(|y| y < top("Finish").expect("a button"))
    };
    assert!(shows(&rig, "Try Tiles"));
    for key in ["PageUp", "PageDown"] {
        for _ in 0..4 {
            rig.run(&press(key));
            // the page moves for some frames
            rig.run("{\"wait\": {\"seconds\": 0.5}}\n{\"assert\": {\"state\": \"/panels/tutorial/card_focus\", \"eq\": true}}");
        }
        assert_eq!(shows(&rig, "Try Tiles"), key == "PageDown", "{key}");
    }
}

/// The document stays the tour when the user saves it again under another name.
#[test]
fn a_second_copy_goes_on_with_the_tour() {
    let mut rig = Rig::new();
    rig.start(Some("basic.blur"));
    let copies = ["one", "two"].map(|n| rig.dir.path().join(format!("{n}.terrane")));
    rig.core.app_mut().queue(Action::SaveTo(copies[0].clone()));
    rig.run("{\"wait\": {\"seconds\": 1}}\n{\"action\": \"tutorial.close\"}\n{\"wait\": {\"frames\": 4}}\n{\"action\": \"file.new\"}\n{\"wait\": {\"frames\": 8}}");
    assert_eq!(rig.app().doc.path, None);
    rig.start(None);
    assert_eq!(rig.app().doc.path.as_ref(), Some(&copies[0]));
    rig.core.app_mut().queue(Action::SaveTo(copies[1].clone()));
    rig.run("{\"wait\": {\"seconds\": 1}}\n{\"assert\": {\"state\": \"/panels/tutorial/tour/running\", \"eq\": true}}");
    assert_eq!(rig.app().doc.path.as_ref(), Some(&copies[1]));
    assert_eq!(rig.place().file.as_ref(), Some(&copies[1]));
}

/// A copy that does not load, or that has no node of the tour any more, does not block the tour:
/// it opens the project that comes with the program. The file of the user stays as it is.
#[test]
fn a_copy_that_cannot_be_the_tour_is_left_alone() {
    let empty = terrane_core::project::format::Project::new("Empty");
    let d = tempfile::tempdir().expect("temp dir");
    empty.save(&d.path().join("e.terrane")).expect("save");
    let empty = std::fs::read(d.path().join("e.terrane")).expect("read");
    for bytes in [b"no project".to_vec(), empty] {
        let mut rig = Rig::new();
        rig.start(Some("basic.blur"));
        let copy = rig.dir.path().join("copy.terrane");
        rig.core.app_mut().queue(Action::SaveTo(copy.clone()));
        rig.run("{\"wait\": {\"seconds\": 1}}\n{\"action\": \"tutorial.close\"}\n{\"wait\": {\"frames\": 4}}\n{\"action\": \"file.new\"}\n{\"wait\": {\"frames\": 8}}");
        assert_eq!(rig.app().doc.path, None);
        std::fs::write(&copy, &bytes).expect("write");
        rig.start(None);
        assert_eq!(rig.shown().0, "basic.blur");
        assert_eq!(rig.app().doc.path, None);
        assert_eq!(rig.place().file, None);
        assert_eq!(std::fs::read(&copy).expect("read"), bytes);
    }
}

/// "Discard changes?" comes before the tour: with Cancel the lesson goes on.
#[test]
fn a_lesson_goes_on_when_the_tour_does_not_start() {
    let mut rig = Rig::new();
    let lesson = "{\"assert\": {\"all\": [{\"state\": \"/panels/tutorial/open\", \"eq\": true}, {\"state\": \"/panels/tutorial/tour/running\", \"eq\": false}]}}";
    rig.run("{\"action\": \"help.start_lesson\", \"args\": {\"lesson\": \"first-terrain\"}}\n{\"wait\": {\"until\": {\"label\": \"Tutorial\", \"role\": \"popover\"}}, \"timeout\": 10}");
    rig.run("{\"action\": \"graph.insert\", \"args\": {\"type_id\": \"basic.noise\", \"pos\": [0.0, 0.0]}}\n{\"wait\": {\"frames\": 4}}");
    assert!(rig.app().doc.is_dirty());
    let sheet = "{\"action\": \"help.tour\"}\n{\"wait\": {\"until\": {\"label\": \"Discard changes\", \"role\": \"button\"}}, \"timeout\": 5}\n{\"wait\": {\"frames\": 8}}\n";
    rig.run(&format!("{sheet}{{\"assert\": {{\"label\": \"Tutorial\", \"role\": \"popover\"}}}}\n{{\"click\": {{\"label\": \"Cancel\", \"role\": \"button\"}}}}\n{{\"wait\": {{\"frames\": 8}}}}\n{lesson}"));
    assert!(rig.app().ui.lesson_running);
    rig.run(&format!("{sheet}{{\"click\": {{\"label\": \"Discard changes\", \"role\": \"button\"}}}}\n{SHOWN}\n{{\"wait\": {{\"frames\": 4}}}}"));
    assert!(!rig.app().ui.lesson_running);
    assert_eq!(
        rig.shown().0,
        Tour::builtin().nodes().next().expect("a node")
    );
}

/// "Try Tiles" on Output also sets the tile size, and one undo takes both back.
#[test]
fn a_try_is_one_undo_step_and_use_default_gives_the_value_of_the_tour() {
    let mut rig = Rig::new();
    rig.start(Some("basic.output"));
    let old = (
        rig.param("basic.output", "layout"),
        rig.param("basic.output", "tile_size"),
    );
    // F6 goes to the card; the page is before its buttons
    rig.run(&press("F6").repeat(3));
    rig.tab_to("Shift+Tab", "Try Tiles", HitRole::Button);
    rig.run(&press("Enter"));
    let now = |rig: &Rig| {
        (
            rig.param("basic.output", "layout"),
            rig.param("basic.output", "tile_size"),
        )
    };
    let tried = (
        Some(ParamValue::Enum("tiles".into())),
        Some(ParamValue::Int(64)),
    );
    assert_eq!(now(&rig), tried);
    rig.run("{\"action\": \"edit.undo\"}\n{\"wait\": {\"frames\": 4}}");
    assert_eq!(now(&rig), old, "one undo step");
    rig.run(&press("Enter"));
    assert_eq!(now(&rig), tried);
    // Use default comes after the try button and goes away after it: the focus goes back
    rig.tab_to("Tab", "Use default", HitRole::Button);
    rig.run(&press("Enter"));
    assert_eq!(now(&rig), old);
    rig.tab_to("Shift+Tab", "Try Tiles", HitRole::Button);
}

/// The key of Mask Set Split works on its Selected output: the view shows it after a try, and the
/// output of the step after "Use default" and at the next visit.
#[test]
fn a_try_shows_the_output_that_it_changes() {
    let mut rig = Rig::new();
    rig.start(Some("life.mask_split"));
    let snow = rig.shown().1.expect("a view");
    let selected = PortRef::new(snow.node, "selected");
    assert_ne!(snow, selected);
    rig.run(&press("F6").repeat(3));
    let press_button = |rig: &mut Rig, key: &str, label: &str| {
        rig.tab_to(key, label, HitRole::Button);
        rig.run(&press("Enter"));
        rig.run("{\"wait\": {\"frames\": 4}}");
    };
    press_button(&mut rig, "Shift+Tab", "Try snow");
    assert_eq!(rig.shown().1.as_ref(), Some(&selected));
    press_button(&mut rig, "Tab", "Use default");
    assert_eq!(rig.shown().1.as_ref(), Some(&snow));
    press_button(&mut rig, "Shift+Tab", "Try snow");
    assert_eq!(rig.shown().1.as_ref(), Some(&selected));
    rig.run("{\"action\": \"tutorial.next\"}\n{\"wait\": {\"frames\": 4}}\n{\"action\": \"tutorial.back\"}\n{\"wait\": {\"frames\": 4}}");
    assert_eq!(rig.shown(), ("life.mask_split".into(), Some(snow)));
}

/// "Areas to Keep" is only there when the node keeps the largest areas: in another mode its try
/// button would change a value that nobody sees.
#[test]
fn a_try_of_a_hidden_setting_is_not_there() {
    let mut rig = Rig::new();
    rig.start(Some("basic.mask_regions"));
    let has = |rig: &Rig| {
        let reg = HitRegistry::frame(&rig.ctx);
        !reg.all_by_label("Try 3").is_empty()
    };
    assert!(has(&rig));
    let graph = &rig.app().doc.project.graph;
    let (node, _) = tour::node_of(graph, "basic.mask_regions").expect("node");
    let mut change = Transaction::new("Set parameter");
    change.push(Edit::SetParam {
        node,
        param: "mode".into(),
        value: Some(ParamValue::Enum("remove_small".into())),
    });
    rig.core.app_mut().queue(Action::Apply(change));
    rig.run("{\"wait\": {\"frames\": 4}}");
    assert!(!has(&rig));
}

/// The buttons stay on the screen and do not leave the card in each window size.
#[test]
fn the_card_fits_small_windows() {
    for size in [(1024.0, 640.0), (800.0, 600.0), (640.0, 480.0)] {
        let mut rig = Rig::new();
        rig.start(Some("erosion.hydraulic_erosion"));
        rig.run_at("{\"wait\": {\"frames\": 8}}", size);
        let reg = HitRegistry::frame(&rig.ctx);
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
        let rect = |label: &str, role: HitRole| {
            let found = reg.by_role(role);
            let e = found.iter().find(|e| e.label == label);
            e.unwrap_or_else(|| panic!("{label} at {size:?}")).rect
        };
        let card = rect("Tutorial", HitRole::Popover);
        assert!(window.contains_rect(card), "{card:?} in {size:?}");
        for label in ["Close tutorial", "Back", "Skip chapter", "Next"] {
            let b = rect(label, HitRole::Button);
            assert!(
                card.contains_rect(b),
                "{label}: {b:?} in {card:?}, {size:?}"
            );
            assert!(b.width() >= 24.0 && b.height() >= 24.0, "{label}: {b:?}");
        }
    }
}
