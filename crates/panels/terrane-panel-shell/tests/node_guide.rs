//! The Node guide (Guide 2, design `docs/dev/guide2/design.md` part D) in an app core without a
//! GPU, with every product node registered: Help > Node guide opens on a given node, the page
//! shows its ports, settings, chain and tips, a chain link opens the other node's page, Open
//! example opens the example project, every control has a label and the minimum target size,
//! and the window draws in the dark and the light tokens (K1's CPU renderer).
//!
//! Set `TERRANE_GUIDE_SHOTS=<folder>` to keep the pictures (`node-guide-dark.png`,
//! `node-guide-light.png`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::sync::Arc;

use egui::{Color32, Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
use egui_kittest::TestRenderer;
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::guide::maps::Maps;
use terrane_app_core::panel::Panel;
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;
use terrane_panel_shell::help::{OPEN_EXAMPLE, REFERENCE_TITLE, SEARCH_LABEL};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::{Tokens, metrics};

const PANE: &str = "node_reference";
const W: f32 = 1600.0;
const H: f32 = 1000.0;

fn panels() -> Vec<Box<dyn Panel>> {
    let mut v = terrane_panel_sidebar::with_shell(shell_panels());
    v.extend(terrane_panel_shell::panels());
    v
}

struct Harness {
    core: AppCore,
    ctx: Context,
    time: f64,
}

impl Harness {
    fn new(dir: &std::path::Path) -> Self {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let state = AppState::new(Arc::new(reg))
            .with_config_dir(Some(dir.join("config")))
            .with_autosave_dir(dir.join("autosave"));
        let mut core = AppCore::new(panels(), HostInfo::default()).with_state(state);
        core.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            serde_json::Value::Bool(false),
        );
        Self {
            core,
            ctx: Context::default(),
            time: 0.0,
        }
    }

    fn input(&mut self, events: Vec<Event>) -> RawInput {
        // time moves on (never back) so that fades finish
        self.time += 0.25;
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
            events,
            time: Some(self.time),
            ..RawInput::default()
        }
    }

    /// One frame; the caller handles the texture changes of the output.
    fn frame_out(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let raw = self.input(events);
        let core = &mut self.core;
        self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()))
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut out = self.frame_out(events);
        out.textures_delta.clear();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    /// Scroll the page down until the entry `label` is fully on the screen (at most 40 steps).
    /// The guide registers only the visible part of a row, and nothing for a hidden one.
    fn scroll_to(&mut self, label: &str) {
        for _ in 0..40 {
            let reg = self.registry();
            let pane = reg.pane(PANE).expect("the guide is open").rect;
            let whole = reg
                .all_by_label(label)
                .into_iter()
                .any(|e| e.rect.height() >= metrics::MIN_TARGET - 0.5);
            if whole {
                return;
            }
            // over the page column, right of the list
            let at = pos2(pane.right() - 80.0, pane.center().y);
            let dy = -120.0;
            self.frame(vec![
                Event::PointerMoved(at),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                },
            ]);
            self.frames(1);
        }
        panic!("`{label}` did not scroll into view");
    }

    /// Queue an action and run frames until the window has settled (its first frame only
    /// measures its size, the list scrolls to the shown node in the next ones).
    fn act(&mut self, a: Action) {
        self.core.app_mut().queue(a);
        self.frames(6);
    }

    fn registry(&self) -> HitRegistry {
        HitRegistry::frame(&self.ctx)
    }

    /// The interactive entries inside the Node guide window.
    fn controls(&self) -> Vec<HitEntry> {
        let reg = self.registry();
        let rect = reg.pane(PANE).expect("the guide is open").rect;
        reg.entries()
            .iter()
            .filter(|e| e.role.is_interactive() && rect.contains(e.center()))
            .cloned()
            .collect()
    }

    fn entry(&self, label: &str, role: HitRole) -> HitEntry {
        self.controls()
            .into_iter()
            .find(|e| e.label == label && e.role == role)
            .unwrap_or_else(|| {
                let all: Vec<String> = self.controls().into_iter().map(|e| e.label).collect();
                panic!("no {role:?} `{label}` in {all:?}")
            })
    }

    fn click(&mut self, label: &str, role: HitRole) {
        let at = self.entry(label, role).center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frames(4);
    }

    /// The node row that is selected in the list.
    fn shown(&self) -> String {
        self.controls()
            .into_iter()
            .find(|e| e.role == HitRole::Row && e.selected == Some(true))
            .map(|e| e.label)
            .expect("a selected row in view")
    }

    /// A picture of the whole window.
    fn shoot(&mut self, r: &mut soft_render::SoftRenderer, name: &str) -> image::RgbaImage {
        let mut last = None;
        for _ in 0..6 {
            let mut out = self.frame_out(Vec::new());
            r.handle_delta(&mut out.textures_delta.clone());
            out.textures_delta.clear();
            last = Some(out);
        }
        let img = r
            .render(&self.ctx, &last.expect("a frame"))
            .expect("renders");
        if let Ok(dir) = std::env::var("TERRANE_GUIDE_SHOTS") {
            img.save(std::path::Path::new(&dir).join(name))
                .expect("png written");
        }
        img
    }
}

fn near(a: Color32, b: Color32) -> bool {
    let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b()) <= 8
}

#[test]
fn the_guide_opens_on_a_node_and_shows_its_page() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some(
        "erosion.hydraulic_erosion".into(),
    )));
    let reg = h.registry();
    assert!(reg.pane(PANE).is_some(), "the window is open");
    assert!(reg.by_label(SEARCH_LABEL).is_some(), "the search field");
    assert_eq!(h.shown(), "Hydraulic Erosion");
    assert!(reg.by_label(OPEN_EXAMPLE).is_some(), "Open example");
    // top to bottom: the chain links, then the settings after the ports
    for want in [
        "Field Math: Height to Height",
        "Thermal Erosion: Height to Height",
        "Palette Map: Flow to Flow",
        "All settings",
    ] {
        h.scroll_to(want);
    }
    assert_eq!(REFERENCE_TITLE, "Node guide");
}

/// The block "In map types" says what each map does with the node.
#[test]
fn the_page_of_a_node_shows_its_part_in_the_map_types() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some("carto.map_sheet".into())));
    let about = Maps::builtin().about("carto.map_sheet");
    // the weather map has two of them, with a different part
    assert_eq!(about.len(), 5, "every map says something about Map Sheet");
    let reg = h.registry();
    for (map, says) in about {
        let line = format!("{}: {}", map.label, says.word());
        assert!(reg.by_label(&line).is_some(), "{line}");
    }
}

#[test]
fn a_chain_link_opens_the_page_of_the_other_node() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some(
        "erosion.hydraulic_erosion".into(),
    )));
    h.scroll_to("Palette Map: Flow to Flow");
    h.click("Palette Map: Flow to Flow", HitRole::Button);
    assert_eq!(h.shown(), "Palette Map");
    // and back again from the other side of the same link
    h.scroll_to("Hydraulic Erosion: Flow to Flow");
    h.click("Hydraulic Erosion: Flow to Flow", HitRole::Button);
    assert_eq!(h.shown(), "Hydraulic Erosion");
}

#[test]
fn open_example_opens_the_example_project_of_the_node() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some("basic.noise".into())));
    h.click(OPEN_EXAMPLE, HitRole::Button);
    h.frames(4);
    let doc = &h.core.app().doc;
    let path = doc.path.as_ref().expect("a document from a file");
    assert!(path.ends_with("basic.noise.terrane"), "{}", path.display());
    assert!(
        doc.project
            .graph
            .nodes
            .values()
            .any(|n| n.type_id == "basic.noise")
    );
}

#[test]
fn every_control_of_the_guide_has_a_label_and_the_minimum_size() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some("water.water_bodies".into())));
    let controls = h.controls();
    let rows = controls.iter().filter(|c| c.role == HitRole::Row).count();
    assert!(
        rows > 5 && controls.len() > rows,
        "the list and the page: {rows} rows, {} controls",
        controls.len()
    );
    for c in &controls {
        assert!(!c.label.trim().is_empty(), "a {:?} without a label", c.role);
        assert!(
            c.rect.width() >= metrics::MIN_TARGET - 0.001
                && c.rect.height() >= metrics::MIN_TARGET - 0.001,
            "{} is {:?}",
            c.label,
            c.rect.size()
        );
    }
}

#[test]
fn the_guide_draws_in_the_dark_and_the_light_tokens() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.frames(2);
    h.act(Action::NodeReference(Some("color.palette_map".into())));
    let mut r = soft_render::SoftRenderer::new();
    for (theme, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        if h.core.app().prefs.ui.theme != theme {
            h.act(Action::ToggleTheme);
        }
        let img = h.shoot(&mut r, &format!("node-guide-{theme}.png"));
        let reg = h.registry();
        let pane = reg.pane(PANE).expect("the guide is open").rect;
        // the window fill, just inside its bottom edge
        let at = pos2(pane.center().x, pane.bottom() - 6.0);
        let p = img.get_pixel(at.x.round() as u32, at.y.round() as u32).0;
        let fill = Color32::from_rgb(p[0], p[1], p[2]);
        assert!(
            near(fill, tokens.panel) || near(fill, tokens.card) || near(fill, tokens.window),
            "{theme}: window fill {fill:?}"
        );
        assert_eq!(h.shown(), "Palette Map", "{theme}");
    }
}
