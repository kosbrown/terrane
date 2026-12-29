//! The Render sheet in an app core without a GPU: Terrain > Render... opens it (it was a "Not
//! available yet" stub before), it shows an empty state without a camera, lists the cameras with
//! labelled controls of the minimum size, and its Render button runs the Camera View's render
//! into the saved project's folder, where the picture appears.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use egui::{Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::dispatch::owner_panel;
use terrane_app_core::panel::Panel;
use terrane_app_core::state::AppState;
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_panel_shell::render_sheet::{CAMERA_TYPE, PANE, PANEL_ID};
use terrane_ui_kit::hit::{HitEntry, HitRegistry};

/// Longest wait for the render of the test picture (bake at the action's input size included).
const RENDER_TIMEOUT: Duration = Duration::from_secs(300);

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
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut core =
            AppCore::new(panels(), HostInfo::default()).with_state(AppState::new(Arc::new(reg)));
        core.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            serde_json::Value::Bool(false),
        );
        Self {
            core,
            ctx: Context::default(),
        }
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

    fn click(&mut self, label: &str, role: &str) {
        let reg = self.registry();
        let area = reg.pane(PANE).expect("the sheet is open").rect;
        let at = reg
            .all_by_label(label)
            .into_iter()
            .filter(|e| e.role.name() == role)
            .rfind(|e| area.contains(e.center()))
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
        self.frames(2);
    }

    fn controls(&self) -> Vec<HitEntry> {
        let reg = self.registry();
        let rect = reg.pane(PANE).expect("the sheet is open").rect;
        reg.entries()
            .iter()
            .filter(|e| e.role.is_interactive() && rect.contains(e.center()))
            .cloned()
            .collect()
    }

    fn node_of(&self, type_id: &str) -> NodeId {
        let g = &self.core.app().doc.project.graph;
        g.nodes
            .iter()
            .find(|(_, n)| n.type_id == type_id)
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("a {type_id} node"))
    }

    fn set(&mut self, node: NodeId, param: &str, value: ParamValue) {
        self.act(Action::SetParam {
            node,
            param: param.into(),
            value: Some(value),
            drag: None,
        });
    }

    /// Noise into a Camera View with a tiny picture of one sample per pixel.
    fn add_small_camera(&mut self) -> NodeId {
        self.act(Action::InsertNode {
            type_id: "basic.noise".into(),
            pos: Some([0.0, 0.0]),
        });
        self.act(Action::InsertNode {
            type_id: CAMERA_TYPE.into(),
            pos: Some([300.0, 0.0]),
        });
        let noise = self.node_of("basic.noise");
        let camera = self.node_of(CAMERA_TYPE);
        self.act(Action::Connect(Edge {
            from: PortRef::new(noise, "height"),
            to: PortRef::new(camera, "height"),
            slot: 0,
        }));
        self.set(camera, "width", ParamValue::Int(48));
        self.set(camera, "height", ParamValue::Int(32));
        self.set(camera, "samples", ParamValue::Enum("one".into()));
        camera
    }

    fn wait_idle(&mut self, timeout: Duration) {
        let end = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < end {
            self.frames(1);
            if self
                .core
                .app_mut()
                .run_until_idle(Duration::from_millis(200))
            {
                self.frames(2);
                return;
            }
        }
        panic!("the app did not become idle");
    }
}

#[test]
fn without_a_camera_the_sheet_says_how_to_add_one() {
    let mut h = Harness::new();
    h.frames(2);
    h.act(Action::Render);
    let reg = h.registry();
    assert!(
        reg.pane(PANE).is_some(),
        "Terrain > Render... opens the sheet"
    );
    assert!(reg.by_label("No camera").is_some(), "the empty state");
    assert_eq!(
        owner_panel(&Action::Render),
        Some(PANEL_ID),
        "the sheet, not the viewport's stub, receives the action"
    );
}

#[test]
fn the_render_button_writes_the_picture_into_the_project_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::new();
    h.frames(2);
    let camera = h.add_small_camera();
    h.act(Action::SaveTo(dir.path().join("render-test.terrane")));
    h.wait_idle(Duration::from_secs(30));
    h.act(Action::Render);

    let controls = h.controls();
    for c in &controls {
        assert!(!c.label.trim().is_empty(), "a {:?} without a label", c.role);
        assert!(
            c.rect.width() >= 23.999 && c.rect.height() >= 23.999,
            "{} is {:?}",
            c.label,
            c.rect.size()
        );
    }
    let labels: Vec<&str> = controls.iter().map(|e| e.label.as_str()).collect();
    for want in [
        "Camera",
        "Samples",
        "Passes",
        "Format",
        "Choose folder...",
        "Render",
        "Close",
    ] {
        assert!(labels.contains(&want), "{want} in {labels:?}");
    }

    h.click("Render", "button");
    assert!(h.registry().pane(PANE).is_none(), "the sheet closes");
    h.wait_idle(RENDER_TIMEOUT);
    let picture = dir.path().join("render_beauty.png");
    assert!(picture.is_file(), "{} was written", picture.display());
    assert_eq!(
        h.core.app().last_written.as_deref(),
        Some(picture.as_path()),
        "camera {camera:?}"
    );
}
