//! The shell's windows in an app core without a GPU: Edit > Settings opens the Settings window,
//! every control of each page has a label and the minimum target size, a change of Threads and
//! Compute reaches the preferences, the Help actions open their windows, and the Issues button of
//! the status bar opens the popover.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use egui::{Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::{Panel, PanelId, PlaceholderPanel, Slot};
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::gpu::types::ComputePolicy;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};

/// The app's shell panels with the sidebar's (status bar, Welcome) and this crate's.
fn panels() -> Vec<Box<dyn Panel>> {
    let mut v = terrane_panel_sidebar::with_shell(shell_panels());
    v.extend(terrane_panel_shell::panels());
    v
}

struct Harness {
    core: AppCore,
    ctx: Context,
}

impl Harness {
    fn new() -> Self {
        Self::with(panels())
    }

    fn with(panels: Vec<Box<dyn Panel>>) -> Self {
        let mut h = Self::first_start(panels);
        h.core.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            serde_json::Value::Bool(false),
        );
        h
    }

    /// A first start without a document: nothing in the preferences.
    fn first_start(panels: Vec<Box<dyn Panel>>) -> Self {
        Self {
            core: AppCore::new(panels, HostInfo::default()),
            ctx: Context::default(),
        }
    }

    fn escape(&mut self) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }
        self.frames(3);
    }

    /// Whether the tutorial offer shows.
    fn offer(&self) -> bool {
        self.registry().by_label("New to Terrane?").is_some()
    }

    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            events,
            ..RawInput::default()
        };
        let core = &mut self.core;
        let mut out = self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    fn act(&mut self, a: Action) {
        self.core.app_mut().queue(a);
        self.frames(3);
    }

    fn registry(&self) -> HitRegistry {
        HitRegistry::frame(&self.ctx)
    }

    /// Click the entry `label` (with `role`) inside the pane `pane`.
    fn click(&mut self, label: &str, role: &str, pane: Option<&str>) {
        let reg = self.registry();
        let area = pane.map(|p| reg.pane(p).unwrap_or_else(|| panic!("pane {p}")).rect);
        let at = reg
            .all_by_label(label)
            .into_iter()
            .filter(|e| e.role.name() == role)
            .rfind(|e| area.is_none_or(|r| r.contains(e.center())))
            .unwrap_or_else(|| panic!("{label} ({role})"))
            .center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frames(3);
    }

    /// The interactive entries inside the pane `pane`.
    fn controls_in(&self, pane: &str) -> Vec<HitEntry> {
        let reg = self.registry();
        let rect = reg.pane(pane).unwrap_or_else(|| panic!("pane {pane}")).rect;
        reg.entries()
            .iter()
            .filter(|e| e.role.is_interactive() && rect.contains(e.center()))
            .cloned()
            .collect()
    }
}

fn assert_labelled_and_large_enough(controls: &[HitEntry], page: &str) {
    assert!(!controls.is_empty(), "{page}: no controls");
    for c in controls {
        assert!(
            !c.label.trim().is_empty(),
            "{page}: a {:?} without a label",
            c.role
        );
        assert!(
            c.rect.width() >= 23.999 && c.rect.height() >= 23.999,
            "{page}: {} is {:?}",
            c.label,
            c.rect.size()
        );
    }
}

#[test]
fn every_settings_control_has_a_label_and_the_minimum_target() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::Settings);
    assert!(
        h.registry().pane("settings").is_some(),
        "the window is open"
    );
    for page in ["Appearance", "Performance", "Shortcuts"] {
        h.click(page, "segment", Some("settings"));
        let controls = h.controls_in("settings");
        assert_labelled_and_large_enough(&controls, page);
    }
    let labels: Vec<String> = {
        h.click("Performance", "segment", Some("settings"));
        h.controls_in("settings")
            .into_iter()
            .map(|e| e.label)
            .collect()
    };
    for want in [
        "Threads",
        "Low-priority builds",
        "CPU only",
        "GPU adapter",
        "GPU memory budget",
        "Run self-test",
        "Run benchmark",
        "Close",
    ] {
        assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
    }
}

#[test]
fn threads_and_compute_reach_the_preferences() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::Settings);
    h.click("Performance", "segment", Some("settings"));
    h.click("CPU only", "segment", Some("settings"));
    assert_eq!(h.core.app().prefs.perf.compute, ComputePolicy::CpuOnly);
    h.click("Threads", "menu_button", Some("settings"));
    h.click("1", "menu_item", None);
    assert_eq!(h.core.app().prefs.perf.threads, ThreadSetting::Count(1));
    assert_eq!(h.core.app().bridge.effective_threads(), 1);
}

#[test]
fn the_theme_switch_changes_the_whole_window() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::Settings);
    h.click("Light", "segment", Some("settings"));
    assert_eq!(h.core.app().prefs.ui.theme, "light");
    h.frames(2);
    assert!(!terrane_ui_kit::theme::tokens(&h.ctx).dark, "light tokens");
    h.click("Green", "segment", Some("settings"));
    assert_eq!(h.core.app().prefs.ui.accent.as_deref(), Some("Green"));
}

#[test]
fn escape_and_close_shut_the_window() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::Settings);
    h.click("Close", "button", Some("settings"));
    assert!(h.registry().pane("settings").is_none());
    h.act(Action::Settings);
    let esc = Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    h.frame(vec![esc]);
    h.frames(2);
    assert!(h.registry().pane("settings").is_none());
}

#[test]
fn help_actions_open_their_windows_and_shortcuts_opens_settings() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::NodeReference(None));
    assert!(h.registry().pane("node_reference").is_some());
    assert!(h.registry().by_label("Find in the node guide").is_some());
    h.act(Action::About);
    assert!(h.registry().pane("about").is_some());
    h.act(Action::Shortcuts);
    h.frames(2);
    assert!(h.registry().pane("settings").is_some());
    let controls = h.controls_in("settings");
    assert_labelled_and_large_enough(&controls, "Shortcuts");
}

#[test]
fn check_for_updates_in_the_about_window_asks_the_update_panel() {
    let mut all = panels();
    // stands in for the update panel of terrane-app
    all.push(Box::new(PlaceholderPanel::new(
        "update",
        "Update",
        Slot::StatusBar,
    )));
    let mut h = Harness::with(all);
    h.frames(2);
    h.act(Action::About);
    h.frames(2);
    let controls = h.controls_in("about");
    assert_labelled_and_large_enough(&controls, "About");
    h.click("Check for updates", "button", Some("about"));
    h.frames(2);
    let asked = h.core.app_mut().take_panel_actions(PanelId("update"));
    assert_eq!(asked.len(), 1);
    let asked = asked.into_iter().next().unwrap().into_any();
    let asked = asked.downcast::<Forwarded>().expect("a forwarded action");
    assert!(matches!(asked.action, Action::CheckUpdates));
    assert!(h.registry().pane("about").is_some(), "About stays open");
}

/// Escape and the Close button close the About window of the start; the tutorial offer follows,
/// and Help > About Terrane opens the window at its usual place.
#[test]
fn about_shows_in_the_middle_at_start_and_the_offer_follows() {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0));
    for by_key in [true, false] {
        let mut h = Harness::first_start(panels());
        h.frames(6);
        let about = h.registry().pane("about").expect("About at start").rect;
        assert!(
            (about.center() - screen.center()).length() < 2.0,
            "{about:?}"
        );
        assert!(h.registry().by_label("Welcome to Terrane").is_none());
        assert!(!h.offer(), "the offer waits");
        if by_key {
            h.escape();
        } else {
            h.click("Close", "button", Some("about"));
        }
        assert!(h.registry().pane("about").is_none(), "closed");
        assert!(h.offer(), "the offer follows");
        h.act(Action::About);
        h.frames(3);
        let menu = h.registry().pane("about").expect("About").rect;
        assert_eq!(menu.min, pos2(260.0, 90.0), "from the menu as before");
        h.escape();
        assert!(h.registry().pane("about").is_none());
    }
}

#[test]
fn about_at_start_gives_way_to_a_document_and_to_welcome() {
    use terrane_app_core::state::document::Document;
    let mut h = Harness::first_start(panels());
    h.frames(4);
    assert!(h.registry().pane("about").is_some());
    h.core.app_mut().replace_document(Document::new("Untitled"));
    h.frames(3);
    assert!(h.registry().pane("about").is_none(), "a document opened");
    assert!(h.offer(), "the offer follows the start of the work too");
    // opened from the menu, About stays when a document opens
    h.act(Action::About);
    h.core.app_mut().replace_document(Document::new("Untitled"));
    h.frames(3);
    assert!(h.registry().pane("about").is_some());

    let mut h = Harness::first_start(panels());
    h.frames(4);
    h.act(Action::Welcome);
    h.frames(3);
    assert!(h.registry().pane("about").is_none());
    assert!(h.registry().by_label("Welcome to Terrane").is_some());
    assert!(!h.offer());
    h.escape();
    assert!(h.registry().by_label("Welcome to Terrane").is_none());
    assert!(h.offer(), "the offer follows the Welcome sheet too");
}

/// Escape belongs to the sheet over the window: one press closes one thing.
#[test]
fn escape_on_a_sheet_leaves_the_about_window() {
    let mut h = Harness::first_start(panels());
    h.frames(4);
    h.act(Action::Generate);
    h.frames(20);
    assert!(h.registry().by_role(HitRole::Sheet).len() == 1);
    h.escape();
    h.frames(20);
    assert!(h.registry().by_role(HitRole::Sheet).is_empty());
    assert!(h.registry().pane("about").is_some(), "About stays");
    h.escape();
    assert!(h.registry().pane("about").is_none());
}

/// The first node in the empty document closes About; the tutorial offer comes beside the work,
/// and does not take the keyboard from it.
#[test]
fn the_offer_comes_when_the_user_starts_to_work_beside_about() {
    let mut h = Harness::first_start(panels());
    h.frames(4);
    let node = terrane_core::graph::NodeDoc::new("x");
    h.core.app_mut().doc.project.graph.add_node(node);
    h.frames(3);
    assert!(h.registry().pane("about").is_none());
    assert!(h.offer());
    assert_eq!(h.ctx.memory(|m| m.focused()), None);
}

/// Of the windows beside each other one press of Escape closes the one on top.
#[test]
fn escape_closes_one_window_at_a_time() {
    for (action, pane) in [
        (Action::Settings, "settings"),
        (Action::NodeReference(None), "node_reference"),
        (Action::Tutorials, "tutorials"),
    ] {
        let mut h = Harness::first_start(panels());
        h.frames(4);
        h.act(action);
        assert!(h.registry().pane(pane).is_some(), "{pane} is open");
        h.escape();
        assert!(h.registry().pane(pane).is_none(), "{pane} closed");
        assert!(h.registry().pane("about").is_some(), "{pane}: About stays");
        h.escape();
        assert!(h.registry().pane("about").is_none(), "{pane}: then About");
    }
    let mut h = Harness::first_start(panels());
    h.frames(4);
    h.click("Issues", "button", Some("statusbar"));
    assert!(h.registry().by_label("No issues").is_some());
    h.escape();
    assert!(h.registry().by_label("No issues").is_none());
    assert!(h.registry().pane("about").is_some());
}

/// Escape in a text field is for the field: it clears the search and leaves the window.
#[test]
fn escape_in_a_search_field_leaves_the_about_window() {
    let mut h = Harness::first_start(panels());
    h.frames(4);
    h.click("Find a node", "search", Some("sidebar"));
    h.frame(vec![Event::Text("noi".into())]);
    h.frames(2);
    let typed = |h: &Harness| h.registry().by_label("Find a node").unwrap().value.clone();
    assert_eq!(typed(&h).as_deref(), Some("noi"));
    h.escape();
    assert_eq!(typed(&h).as_deref(), Some(""), "the search is clear");
    assert!(h.registry().pane("about").is_some(), "About stays");
    assert!(!h.offer());
    // a window that opens over the field in use goes first
    h.act(Action::Settings);
    h.escape();
    assert!(h.registry().pane("settings").is_none());
    assert!(h.registry().pane("about").is_some());
    h.click("Find a node", "search", Some("sidebar"));
    h.escape(); // the empty field gives up the focus
    assert!(h.registry().pane("about").is_some());
    h.escape();
    assert!(h.registry().pane("about").is_none());
}

#[test]
fn the_issues_button_opens_the_popover_with_an_empty_state() {
    let mut h = Harness::new();
    h.frames(2);
    h.click("Issues", "button", Some("statusbar"));
    let reg = h.registry();
    assert!(
        reg.all_by_label("Issues")
            .iter()
            .any(|e| e.role.name() == "popover"),
        "the popover is open"
    );
    assert!(reg.by_label("No issues").is_some(), "the empty state");
}
