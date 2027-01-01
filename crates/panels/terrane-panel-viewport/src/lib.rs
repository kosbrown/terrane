//! Panel `viewport`: viewport panel (draws through the ViewportBackend trait, no wgpu). Module list by E0a; owner A7 (A8: tools, variations).
//!
//! [`ViewportPanel`] is the viewport slot of the main window (plan 2.7, 4). Each frame it
//! takes the host's [`backend::ViewportBackend`] out of the core's extensions, lets it pick up
//! new preview results, handles the forwarded view actions (Frame, Top view, Perspective,
//! camera presets), the Navigate gestures, the number keys and the context menu, renders
//! through the backend and paints the image with the overlays: the viewport toolbar (pinned or
//! viewed node, display mode, Layers, Sun, computing badge; Ortho / Persp, Frame All, Render...),
//! the camera gizmo, the build progress line, the captions and the tool options bar. The Layers
//! item opens the layer switches (M4 viewport layers: Shape,
//! Color, Light, Water, Points and curves, Mask overlay, Contour overlay; Alt+1 ... Alt+7); with
//! the Color layer on, the preview drapes the colour that belongs to the shown height on it. The
//! camera and the view options are saved in the project settings (`viewport.camera`,
//! `viewport.view`); a new project opens in the Isometric view with the default layers. The
//! panel publishes its state for scripts under `/panels/viewport/...`.

pub mod backend;
pub mod camera_ctrl;
pub mod globe_ctrl;
pub mod options_bar;
pub mod overlay;
pub mod picking;
pub mod tools;
pub mod variations;
pub mod view_tab;

use std::path::PathBuf;

use egui::{Color32, Key, Pos2, Rect, Sense, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::{self, Action, Tool, ViewLayer};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::debug::report::ViewData;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::engine_bridge::NodeState;
use terrane_app_core::keymap::Keymap;
use terrane_app_core::menus::menu_pane;
use terrane_app_core::panel::{AppCtx, MouseHelp, Panel, PanelId, Slot};
use terrane_app_core::squares::{self, FrameSquares};
use terrane_app_core::state::{AppState, PANES};
use terrane_app_core::view_pair;
use terrane_core::graph::{NodeId, PortRef};
use terrane_core::spec::Locality;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::context_menu::{MenuUi, context_menu, is_open, menu_chord_pressed};
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::popover::popover;

use crate::backend::{BackendSlot, BackendStatus, FrameRequest, LightMapState, ViewportImage};
use crate::camera_ctrl::{Bounds, CameraCtrl, CameraState, PRESET_ANIM_S, Preset, Projection};
use crate::globe_ctrl::{GlobeCameraState, GlobeCtrl};
use crate::overlay::Chip;
use crate::view_tab::{DisplayMode, LayersInfo, NO_COLOR_NOTE, ViewOptions};

/// Id of the panel (and the target of forwarded view actions).
pub const PANEL_ID: PanelId = PanelId("viewport");
/// Project setting that holds the view options.
pub const VIEW_SETTINGS_KEY: &str = terrane_app_core::menus::VIEWPORT_VIEW_KEY;

/// The viewport's camera and look, shared through `AppCtx::ext` (the inspector's View tab edits
/// `view`; other panels may read the camera).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewState {
    pub camera: CameraState,
    pub view: ViewOptions,
}

/// The viewport panel.
pub struct ViewportPanel {
    ctrl: CameraCtrl,
    /// The camera of the Globe view (the flat camera is kept while the globe is on).
    globe: GlobeCtrl,
    view: ViewOptions,
    /// What this panel last wrote into the shared [`ViewState`].
    shared: Option<ViewState>,
    /// Identity of the document the camera belongs to: path, name.
    doc_key: Option<(Option<PathBuf>, String)>,
    doc_revision: u64,
    /// The view options last saved into the project.
    saved_view: Option<ViewOptions>,
    image: Option<ViewportImage>,
    status: BackendStatus,
    interacting: bool,
    /// The backend worked in the last frame.
    waited: bool,
    /// The bounds the camera was framed with.
    bounds: Option<Bounds>,
    /// What the open context menu offers for the places of the map, and where it was opened.
    menu: Option<(Option<Pos2>, tools::places::Offer)>,
    /// The tools of A8 (Move, Path, Paint, Region, reference overlay, Variations).
    tools: tools::transform::ToolHost,
}

impl Default for ViewportPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportPanel {
    /// A panel with the Isometric view of the default world.
    pub fn new() -> Self {
        Self {
            ctrl: CameraCtrl::default(),
            globe: GlobeCtrl::default(),
            view: ViewOptions::default(),
            shared: None,
            doc_key: None,
            doc_revision: 0,
            saved_view: None,
            image: None,
            status: BackendStatus::default(),
            interacting: false,
            waited: false,
            bounds: None,
            menu: None,
            tools: tools::transform::ToolHost::default(),
        }
    }

    /// The current camera.
    pub fn camera(&self) -> &CameraState {
        &self.ctrl.camera
    }

    /// The current view options.
    pub fn view(&self) -> &ViewOptions {
        &self.view
    }

    /// Set the display mode (unavailable modes are refused; Albedo, Mask overlay and Contour
    /// overlay become Lit with their layer, see [`ViewOptions::clamped`]).
    pub fn set_mode(&mut self, m: DisplayMode) -> bool {
        if m.available() {
            self.view.mode = m;
            self.view = self.view.clamped();
            true
        } else {
            false
        }
    }

    /// Apply a camera preset now (no animation), framing `bounds`.
    pub fn apply_preset(&mut self, p: Preset, bounds: Bounds, aspect: f64) {
        self.ctrl.preset(p, bounds, aspect, 0.0, 0.0);
        self.ctrl.framed = true;
    }

    /// Pick up a new document: its saved camera and view, else the Isometric view framed when
    /// the terrain arrives and the default view (Lit with Shape, Color, Light and Points and
    /// curves: a template opens coloured in 3D).
    fn sync_document(&mut self, app: &AppState) {
        let key = (app.doc.path.clone(), app.doc.name().to_string());
        let rev = app.doc.revision();
        if self.doc_key.as_ref() == Some(&key) && rev >= self.doc_revision {
            self.doc_revision = rev;
            return;
        }
        self.doc_key = Some(key);
        self.doc_revision = rev;
        let s = &app.doc.project.settings;
        self.ctrl = CameraCtrl::default();
        match s
            .get(camera_ctrl::SETTINGS_KEY)
            .and_then(CameraState::from_json)
        {
            Some(c) => {
                self.ctrl.camera = c;
                self.ctrl.framed = true;
            }
            None => {
                self.ctrl.camera = CameraState::isometric(world_bounds(app), 1.6);
                self.ctrl.framed = false;
            }
        }
        self.globe = GlobeCtrl {
            camera: s
                .get(globe_ctrl::SETTINGS_KEY)
                .and_then(GlobeCameraState::from_json)
                .unwrap_or_default(),
            ..GlobeCtrl::default()
        };
        let stored = s
            .get(VIEW_SETTINGS_KEY)
            .and_then(|v| serde_json::from_value::<ViewOptions>(v.clone()).ok());
        self.view = stored.unwrap_or_default().clamped();
        // A stored view that `clamped` changed (an old `albedo`, `mask_overlay` or
        // `contour_overlay` mode) is written back at once, so the View menu's check marks,
        // which read the stored view, match the viewport.
        self.saved_view = match stored {
            Some(v) if v != self.view => None,
            _ => Some(self.view),
        };
        self.bounds = None;
    }

    /// Write the camera and the view into the project settings when they settled (no undo
    /// step; the document does not become dirty for a camera move).
    fn save_to_document(&mut self, app: &mut AppState) {
        let settings = &mut app.doc.project.settings;
        if self.ctrl.unsaved && self.ctrl.anim.is_none() && !self.interacting {
            settings.insert(camera_ctrl::SETTINGS_KEY.into(), self.ctrl.camera.to_json());
            self.ctrl.unsaved = false;
        }
        if self.globe.unsaved && self.globe.anim.is_none() && !self.interacting {
            settings.insert(globe_ctrl::SETTINGS_KEY.into(), self.globe.camera.to_json());
            self.globe.unsaved = false;
        }
        if self.saved_view != Some(self.view) {
            settings.insert(
                VIEW_SETTINGS_KEY.into(),
                serde_json::to_value(self.view).unwrap_or(Value::Null),
            );
            self.saved_view = Some(self.view);
        }
    }

    /// The bounds of the terrain on screen. `None` while it is still that of the document before.
    fn own_bounds(&self, app: &AppState, backend: Option<&BackendSlot>) -> Option<Bounds> {
        let own = (self.status.generation).is_none_or(|g| app.is_document_preview(g));
        backend.filter(|_| own)?.0.scene_bounds()
    }

    /// Handle one view action (forwarded by the dispatcher or from the panel's own controls).
    fn handle_action(
        &mut self,
        a: &Action,
        bounds: Bounds,
        aspect: f64,
        now: f64,
        dur: f64,
        app: &mut AppState,
    ) {
        if let Action::ToggleGlobe = a {
            self.toggle_globe(app);
            return;
        }
        if self.view.globe_shown() && self.globe_action(a, aspect, now, dur) {
            return;
        }
        match a {
            Action::Frame => {
                let mut to = self.ctrl.target();
                to.frame(bounds, aspect);
                self.ctrl.go_to(to, now, dur);
            }
            Action::TopView => self.ctrl.preset(Preset::Top, bounds, aspect, now, dur),
            Action::ToggleProjection => {
                let mut to = self.ctrl.target();
                to.toggle_projection();
                self.ctrl.go_to(to, now, 0.0);
            }
            Action::CameraPreset(n) => match Preset::from_number(*n) {
                Some(p) => self.ctrl.preset(p, bounds, aspect, now, dur),
                None => app.toast(Status::Warning, format!("There is no camera preset {n}.")),
            },
            Action::ToggleLayer(l) => {
                self.toggle_layer(*l, app);
                return;
            }
            other => app.toast(
                Status::Info,
                format!("{}: Not available yet.", other.label()),
            ),
        }
        self.ctrl.framed = true;
    }

    /// Switch the Globe view (the action, Alt+G, the header chip); in Flat 2D a toast says why.
    /// Only Navigate works on the globe, so another tool ends.
    fn toggle_globe(&mut self, app: &mut AppState) {
        if let Some(reason) = self.view.globe_disabled_reason() {
            app.toast(Status::Info, reason);
            return;
        }
        self.view.globe = !self.view.globe;
        if self.view.globe && app.ui.tool != Tool::Navigate {
            app.ui.tool = Tool::Navigate;
        }
    }

    /// The camera actions of the Globe view (Frame, Top view, the projection, presets); false
    /// for an action it does not take.
    fn globe_action(&mut self, a: &Action, aspect: f64, now: f64, dur: f64) -> bool {
        let from = self.globe.target();
        let to = match a {
            Action::Frame => {
                let mut c = from;
                c.frame(aspect);
                Some(c)
            }
            Action::TopView => from.preset(5, aspect),
            Action::ToggleProjection => {
                let mut c = from;
                c.toggle_projection();
                self.globe.go_to(c, now, 0.0);
                return true;
            }
            Action::CameraPreset(n) => from.preset(*n, aspect),
            _ => return false,
        };
        if let Some(to) = to {
            self.globe.go_to(to, now, dur);
        }
        true
    }

    /// The projection of the camera in use (the globe camera while the globe is shown).
    fn projection(&self) -> Projection {
        if self.view.globe_shown() {
            self.globe.camera.projection
        } else {
            self.ctrl.camera.projection
        }
    }

    /// Switch `layer` (the action, Alt+digit); a layer the display mode does not use keeps its
    /// value and says why.
    fn toggle_layer(&mut self, layer: ViewLayer, app: &mut AppState) {
        match self.view.layer_disabled_reason(layer) {
            Some(reason) => app.toast(Status::Info, reason),
            None => self.view.set_layer(layer, !self.view.layer(layer)),
        }
    }

    /// The left items of the viewport toolbar: the pinned or viewed node, the display mode,
    /// Layers, the missing colour warning, Sun and the badges.
    fn strip_items(&self, app: &AppState) -> Vec<Chip> {
        let mut v = Vec::new();
        let target = app.preview_target();
        if let Some(p) = app.pinned.as_ref().filter(|p| app.doc.has_node(p.node)) {
            v.push(Chip {
                accent: true,
                group_end: true,
                ..Chip::button(format!("Pinned: {}", node_label(app, p)))
                    .icon(Icon::Pin)
                    .boxed()
            });
        } else if let Some(t) = &target {
            v.push(Chip {
                group_end: true,
                ..Chip::label(format!("Viewing: {}", node_label(app, t)))
                    .icon(Icon::Eye)
                    .boxed()
            });
        }
        v.push(
            Chip::button(self.view.mode.label())
                .menu()
                .boxed()
                .hover(DISPLAY_MODE),
        );
        let color_missing = color_missing(app, &self.view);
        v.push(Chip {
            value: Some(self.view.layers_text(!color_missing)),
            ..Chip::button(LAYERS_CHIP).icon(Icon::Layers).menu()
        });
        if color_missing {
            v.push(Chip {
                warn: true,
                ..Chip::label(NO_COLOR_NOTE).icon(Icon::Warning)
            });
        }
        v.push(Chip::button(SUN_MENU).icon(Icon::Sun).menu());
        v.push(Chip {
            accent: self.view.globe_shown(),
            value: Some(if self.view.globe_shown() { "On" } else { "Off" }.into()),
            ..Chip::button(GLOBE_CHIP)
        });
        if self.view.globe_shown() && self.status.globe.is_some_and(|g| !g.planet_map) {
            v.push(Chip::label(GLOBE_HINT));
        }
        if let Some(text) = computing_text(app) {
            v.push(Chip {
                warn: true,
                ..Chip::label(text).icon(Icon::Clock)
            });
        }
        if self.status.tiles_total > 0 && self.status.tiles_done < self.status.tiles_total {
            v.push(Chip::label(format!(
                "Tiles {} of {}",
                self.status.tiles_done, self.status.tiles_total
            )));
        }
        v
    }

    fn probes(&self, app: &AppState) -> Value {
        let c = &self.ctrl.camera;
        let s = &self.status;
        json!({
            "camera": {
                "azimuth": c.azimuth_deg,
                "elevation": c.elevation_deg,
                "projection": c.projection.label(),
                "preset": Preset::matching(c).map(|p| p.label()),
                "pivot": c.pivot,
                "distance": c.distance,
                "ortho_height": c.ortho_height,
                "fov": c.fov_y_deg,
                "animating": self.ctrl.anim.is_some(),
            },
            "mode": self.view.mode.label(),
            "view": serde_json::to_value(self.view).unwrap_or(Value::Null),
            "pinned": app.pinned.as_ref().map(|p| node_label(app, p)),
            "target": app.preview_target().map(|p| json!({"node": p.node.0, "port": p.port})),
            "interacting": self.interacting,
            "image": self.image.map(|i| i.size),
            // the caption's "Height a to b m": the terrain's height range on screen
            "height_range": self.bounds.map(|b| [b.min[2], b.max[2]]),
            "backend": serde_json::to_value(s).unwrap_or(Value::Null),
            "pair": pair_probe(app),
            "busy": s.busy() || self.ctrl.anim.is_some() || self.globe.anim.is_some(),
            "globe": self.globe_probe(),
        })
    }

    /// The Globe view for scripts (`/panels/viewport/globe`).
    fn globe_probe(&self) -> Value {
        let c = &self.globe.camera;
        let g = self.status.globe;
        json!({
            "on": self.view.globe_shown(),
            "relief": g.map(|g| g.relief),
            "relief_auto": self.view.globe_relief.is_none(),
            "radius_m": g.map(|g| g.radius_m),
            "planet_map": g.map(|g| g.planet_map),
            "nodes": g.map_or(0, |g| g.nodes),
            "hint": self.view.globe_shown() && g.is_some_and(|g| !g.planet_map),
            "camera": {
                "lon": c.lon_deg,
                "lat": c.lat_deg,
                "distance_r": c.distance_r,
                "ortho_height_r": c.ortho_height_r,
                "projection": c.projection.label(),
                "animating": self.globe.anim.is_some(),
            },
        })
    }
}

/// Label of the toolbar item that switches the Globe view.
pub const GLOBE_CHIP: &str = "Globe";
/// The hint of the Globe view in the toolbar when the terrain is not a 2:1 planet map.
pub const GLOBE_HINT: &str = "Best with a 2:1 planet map";

/// Label of the toolbar item that opens the layer switches.
pub const LAYERS_CHIP: &str = "Layers";
/// Label of the toolbar menu with the sun settings (the View tab section of the same name).
pub const SUN_MENU: &str = "Sun";
/// Name of the display mode menu (the hover text of the display mode item).
pub const DISPLAY_MODE: &str = "Display mode";
/// Width of the Layers pop-over (points).
const LAYERS_POPOVER_WIDTH: f32 = 280.0;

/// The pair of the last preview request for scripts: `{shape, color, water, choices}` with node
/// ids and ports (`null` when absent; all `null` with the Color layer and Water off; only
/// `water` with Water on and Color off).
fn pair_probe(app: &AppState) -> Value {
    let port = |p: &Option<PortRef>| {
        p.as_ref()
            .map_or(Value::Null, |p| json!({"node": p.node.0, "port": p.port}))
    };
    match app.bridge.view_pair() {
        Some(pair) => json!({
            "shape": port(&pair.shape),
            "color": port(&pair.color),
            "water": port(&pair.water),
            "choices": pair
                .color_choices
                .iter()
                .map(|p| json!({"node": p.node.0, "port": p.port}))
                .collect::<Vec<_>>(),
        }),
        None => json!({"shape": null, "color": null, "water": null, "choices": []}),
    }
}

/// Whether the Color layer is on and used but no colour belongs to the shown height (for
/// example Landform in Canyon, an intermediate height): the header says so next to the Layers
/// chip, so the grey terrain is not read as the colour.
fn color_missing(app: &AppState, view: &ViewOptions) -> bool {
    view.layer_shown(ViewLayer::Color)
        && app
            .bridge
            .view_pair()
            .is_some_and(|p| p.shape.is_some() && p.color.is_none())
}

/// The name of colour `color` for the captions and the "Color from" chooser: the node that
/// makes it (Palette Map, Water Tint ...), not the Output that passes it on.
fn colour_name(app: &AppState, color: &PortRef) -> String {
    let maker = view_pair::shown_port(&app.doc.project.graph, app.registry(), color);
    node_label(app, &maker)
}

/// The "Color from" items: each colour's [`colour_name`]; two equal names get the node id
/// ("Palette Map (node 12)"), so every item can be told apart.
fn colour_choices(app: &AppState, colours: &[PortRef]) -> Vec<(u64, String)> {
    let names: Vec<String> = colours.iter().map(|c| colour_name(app, c)).collect();
    colours
        .iter()
        .zip(&names)
        .map(|(c, name)| {
            let shared = names.iter().filter(|n| *n == name).count() > 1;
            let label = if shared {
                let maker = view_pair::shown_port(&app.doc.project.graph, app.registry(), c);
                format!("{name} (node {})", maker.node.0)
            } else {
                name.clone()
            };
            (c.node.0, label)
        })
        .collect()
}

/// The captions and choices of the Layers control from the last preview request (design 1.3).
pub fn layers_info(app: &AppState, view: &ViewOptions) -> LayersInfo {
    let mut info = LayersInfo {
        water_note: app.bridge.water_note(&app.doc),
        ..LayersInfo::default()
    };
    let Some(pair) = app.bridge.view_pair() else {
        return info;
    };
    if pair.color_choices.len() >= 2 {
        info.color_choices = colour_choices(app, &pair.color_choices);
    }
    // A water-only pair (Color off) has neither: no colour caption.
    if view.layer_shown(ViewLayer::Color) && (pair.shape.is_some() || pair.color.is_some()) {
        info.color_note = Some(match &pair.color {
            Some(c) => format!("Color from {}", colour_name(app, c)),
            None => NO_COLOR_NOTE.into(),
        });
    }
    let viewed = app.bridge.last_viewed();
    if let Some(shape) = pair.shape.as_ref().filter(|s| Some(*s) != viewed) {
        info.shape_note = Some(format!("Shape from {}", node_label(app, shape)));
    }
    info
}

/// The world box of the document (before any terrain is shown).
pub fn world_bounds(app: &AppState) -> Bounds {
    let w = &app.doc.project.world;
    let (lo, hi) = w.height_range;
    Bounds::new(
        [w.rect.min.x, w.rect.min.y, f64::from(lo)],
        [w.rect.max.x, w.rect.max.y, f64::from(hi.max(lo + 1.0))],
    )
}

/// The label of a node output: the node's own label, else its type's label (with the port
/// when the node has several outputs).
pub fn node_label(app: &AppState, p: &PortRef) -> String {
    let Some(n) = app.doc.project.graph.nodes.get(&p.node) else {
        return format!("node {}", p.node.0);
    };
    let spec = app.registry().spec(&n.type_id);
    let base = n
        .label
        .clone()
        .or_else(|| spec.map(|s| s.label.to_string()))
        .unwrap_or_else(|| n.type_id.clone());
    match spec {
        Some(s) if s.outputs.len() > 1 => {
            let out = s
                .outputs
                .iter()
                .find(|o| o.id == p.port)
                .map_or(p.port.clone(), |o| o.label.to_string());
            format!("{base} \u{b7} {out}")
        }
        _ => base,
    }
}

/// The computing badge: "Computing <node>" while a Global node upstream of the preview solves,
/// "Computing" while the preview runs otherwise; `None` when idle.
pub fn computing_text(app: &AppState) -> Option<String> {
    if app.bridge.is_idle() {
        return None;
    }
    let g = &app.doc.project.graph;
    let global = app
        .bridge
        .statuses()
        .iter()
        .filter(|(_, s)| s.state == NodeState::Computing)
        .filter_map(|(id, _)| {
            let n = g.nodes.get(id)?;
            let spec = app.registry().spec(&n.type_id)?;
            matches!(spec.locality, Locality::Global { .. })
                .then(|| n.label.clone().unwrap_or_else(|| spec.label.to_string()))
        })
        .next();
    Some(match global {
        Some(l) => format!("Computing {l}\u{2026}"),
        None => "Computing\u{2026}".into(),
    })
}

/// A press of `key` without modifiers, judged by the modifiers of the key event itself: a quick
/// Ctrl+2 can press and release Ctrl within one frame, so the frame's modifier state would read
/// as none and the Stack shortcut would also turn the camera.
fn plain_key_pressed(i: &egui::InputState, key: Key) -> bool {
    i.events.iter().any(|e| {
        matches!(e, egui::Event::Key { key: k, pressed: true, modifiers, .. }
            if *k == key && !modifiers.any())
    })
}

/// Whether the viewport takes single-key input this frame: the pointer is over it or it is the
/// focused pane, and no text field has the keyboard.
fn keys_active(ui: &Ui, hovered: bool, app: &AppState) -> bool {
    let focused = PANES.get(app.ui.pane) == Some(&"viewport");
    (hovered || focused) && !ui.ctx().egui_wants_keyboard_input()
}

/// Whether the context-menu chord should open the viewport's menu: the chord is for the
/// viewport ([`menu_pane`]) and no widget has the keyboard focus.
fn keyboard_menu_wanted(ui: &Ui, app: &AppState) -> bool {
    menu_chord_pressed(ui)
        && ui.memory(|m| m.focused().is_none())
        && menu_pane(ui.ctx(), &app.ui) == Some("viewport")
}

const DIGITS: [(Key, u8); 10] = [
    (Key::Num0, 0),
    (Key::Num1, 1),
    (Key::Num2, 2),
    (Key::Num3, 3),
    (Key::Num4, 4),
    (Key::Num5, 5),
    (Key::Num6, 6),
    (Key::Num7, 7),
    (Key::Num8, 8),
    (Key::Num9, 9),
];

impl Panel for ViewportPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Viewport"
    }
    fn slot(&self) -> Slot {
        Slot::Viewport
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        // the toolbar is a fixed bar at the top; everything else uses the image below it
        let pane = ui.available_rect_before_wrap();
        let rect = overlay::image_rect(pane);
        let ppp = ui.ctx().pixels_per_point();
        let size = picking::pixel_size(rect, ppp);
        let now = cx.app.clock();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Viewport"));
        ui.painter().rect_filled(rect, 0.0, t.canvas);

        let mut slot = cx.ext.remove::<BackendSlot>();
        self.sync_document(cx.app);
        self.sync_view_state(cx, now);
        self.want_color(cx.app);
        self.update_backend(cx.app, slot.as_mut());
        let own_bounds = self.own_bounds(cx.app, slot.as_ref());
        let f = FrameInfo {
            pane,
            rect,
            ppp,
            size,
            aspect: f64::from(size[0]) / f64::from(size[1]),
            now,
            dur: if cx.host.no_animations || ui.style().animation_time <= 0.0 {
                0.0
            } else {
                PRESET_ANIM_S
            },
            bounds: own_bounds.unwrap_or_else(|| world_bounds(cx.app)),
        };
        if own_bounds.is_some() {
            self.frame_first_terrain(&f);
        }
        self.bounds = slot.as_ref().and_then(|b| b.0.scene_bounds());
        self.handle_forwarded(cx.app, &f);
        self.take_close_view(cx.app, &f);
        self.handle_preset_keys(ui, &response, cx.app, &f);
        self.navigate(ui, &response, cx, slot.as_ref(), &f);
        self.render_image(ui, cx, slot.as_mut(), &f);

        // Tools (A8): input and overlays on the image.
        let keys = keys_active(ui, response.hovered(), cx.app);
        let mut view = self.view;
        self.tools.frame(
            ui,
            &response,
            tools::transform::ScreenMap::new(self.ctrl.camera, rect, ppp),
            slot.as_ref().map(|b| &*b.0),
            cx.app,
            &mut view,
            f.bounds,
            keys,
        );
        self.view = view;

        self.strip_ui(ui, cx.app, &f);
        self.gizmo_ui(ui, cx.app, &f);
        let camera_caption = if self.view.globe_shown() {
            self.globe.camera.caption()
        } else {
            overlay::camera_caption(&self.ctrl.camera)
        };
        let pointed = self.pointed_ground(&response, slot.as_ref(), &f);
        let right = pointed.iter().flatten().cloned();
        let right: Vec<String> = right.chain(self.terrain_caption(cx.app)).collect();
        overlay::captions(ui, rect, &camera_caption, &right, pointed.is_some());
        let mut others = self.tools.card_rects(rect);
        others.push(overlay::gizmo_rect(rect));
        progress_ui(ui, cx, &f, &others);
        self.options_bar_ui(ui, cx.app, rect, keys);
        let help = options_bar::navigate_help(cx.app.ui.tool, self.view.globe_shown());
        let pass = ui.ctx().cumulative_pass_nr();
        cx.ext.insert(MouseHelp(help.map(|h| (h, pass))));
        self.tools.reference.file_question(cx, &mut self.view);
        self.offer_places(ui, &response, cx.app, slot.as_ref(), &f);
        self.context_menu_ui(ui, &response, cx.app, &f);
        self.finish_frame(ui, cx, rect, slot);
    }
}

// Words: docs/names.md, "Places on the map" (the three items)
const ADD_PLACE: &str = "Add settlement here";
const EDIT_PLACE: &str = "Edit settlement";
const EDIT_PLACES: &str = "Edit settlements";

/// The action ids the viewport's context menu offers for the selected nodes (HIG checklist
/// row 4), in menu order. Each is also in the menu bar (Terrain, Graph, Edit), so the menu
/// only gathers them where the selection is shown; labels and keys come from the action table
/// and the default keymap.
pub const SELECTION_ITEMS: [&str; 6] = [
    "tool.move",
    "tool.rotate",
    "tool.scale",
    "graph.bypass",
    "graph.pin",
    "edit.delete",
];

/// The selection part of the viewport's context menu; Delete is drawn destructive.
fn selection_items(m: &mut MenuUi<'_>) {
    let keymap = Keymap::new();
    for id in SELECTION_ITEMS {
        let Some(info) = action::info(id) else {
            continue;
        };
        let key = keymap.shortcut_text(id);
        if id == "edit.delete" {
            m.destructive(info.label, key.as_deref());
        } else {
            m.item(info.label, key.as_deref());
        }
    }
}

/// The action id of a selection item of the context menu, by its label.
fn selection_action(label: &str) -> Option<&'static str> {
    SELECTION_ITEMS
        .into_iter()
        .find(|id| action::info(id).is_some_and(|i| i.label == label))
}

/// What one frame of the viewport knows about its image and time.
struct FrameInfo {
    /// The whole viewport pane in points: the toolbar and the image.
    pane: Rect,
    /// The rectangle of the image in points.
    rect: Rect,
    /// Pixels per point.
    ppp: f32,
    /// The image size in physical pixels.
    size: [u32; 2],
    /// Width over height of the image.
    aspect: f64,
    /// The app clock, in seconds.
    now: f64,
    /// Length of a camera animation, in seconds (0 when animations are off).
    dur: f64,
    /// The scene bounds (the world when there is no terrain yet).
    bounds: Bounds,
}

impl ViewportPanel {
    /// Handle one view action with the camera and bounds of this frame.
    fn act(&mut self, a: &Action, f: &FrameInfo, app: &mut AppState) {
        self.handle_action(a, f.bounds, f.aspect, f.now, f.dur, app);
    }

    /// Take over the view and camera when the inspector's View tab changed the shared state.
    fn sync_view_state(&mut self, cx: &AppCtx<'_>, now: f64) {
        if let Some(s) = cx.ext.get::<ViewState>().copied()
            && Some(s) != self.shared
        {
            self.view = s.view.clamped();
            if s.camera != self.ctrl.camera && s.camera.is_valid() {
                self.ctrl.go_to(s.camera, now, 0.0);
            }
        }
    }

    /// Tell the preview whether to bring the paired colour (the Color layer is on and the
    /// display mode uses it) and which one ("Color from"); ask again when that changes what is
    /// shown. The height comes from the cache. A height that the tour shows plain has no color.
    fn want_color(&mut self, app: &mut AppState) {
        let plain = app.viewed.is_some() && app.ui.plain_height == app.viewed;
        let on = self.view.layer_shown(ViewLayer::Color) && !plain;
        let mut again = app.bridge.set_color_wanted(on, &app.doc);
        again |= app
            .bridge
            .set_color_from(self.view.color_from.map(NodeId), &app.doc);
        let output = self.tools.places.wanted_output(app);
        again |= app.bridge.set_output_wanted(output);
        if again {
            app.schedule_preview(false);
        }
    }

    /// Give the backend the document and view of this frame, and take its status.
    fn update_backend(&mut self, app: &mut AppState, slot: Option<&mut BackendSlot>) {
        if let Some(b) = slot {
            b.0.update(app, &self.view);
            self.status = b.0.status();
        } else {
            self.status = BackendStatus {
                error: Some("No graphics device.".into()),
                ..BackendStatus::default()
            };
        }
    }

    /// The first terrain of a document without a saved camera: the Isometric view framing it.
    fn frame_first_terrain(&mut self, f: &FrameInfo) {
        if !self.ctrl.framed {
            let mut c = self.ctrl.camera;
            c.frame(f.bounds, f.aspect);
            self.ctrl.camera = c;
            self.ctrl.framed = true;
            self.ctrl.unsaved = true;
        }
    }

    /// Go to the place near the ground that the tour asks for ("Go closer"), with the direction
    /// of the view as it is. The request waits for the first terrain, which frames the view.
    fn take_close_view(&mut self, app: &mut AppState, f: &FrameInfo) {
        if !self.ctrl.framed || self.view.globe_shown() {
            return;
        }
        if let Some(c) = app.ui.view_close.take() {
            let half = c.height * 0.5;
            let corner = |s: f64| [c.at[0] + s * half, c.at[1] + s * half, c.at[2]];
            let mut to = self.ctrl.target();
            to.frame(Bounds::new(corner(-1.0), corner(1.0)), f.aspect);
            self.ctrl.go_to(to, f.now, f.dur);
        }
    }

    /// Forwarded actions (Frame, Top view, Perspective, presets; tools of A8).
    fn handle_forwarded(&mut self, app: &mut AppState, f: &FrameInfo) {
        for a in app.take_panel_actions(PANEL_ID) {
            let Ok(fw) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            if self.view.globe_shown() && matches!(fw.action, Action::Tool(_) | Action::MoveMode(_))
            {
                app.toast(
                    Status::Info,
                    format!("{}: not in the Globe view.", fw.action.label()),
                );
                continue;
            }
            if !self.tools.handle_action(&fw.action, app) {
                self.act(&fw.action, f, app);
            }
        }
    }

    /// Keys over the viewport: 0-9 presets, O projection.
    fn handle_preset_keys(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        app: &mut AppState,
        f: &FrameInfo,
    ) {
        if !keys_active(ui, response.hovered(), app) {
            return;
        }
        let (digit, o) = ui.input(|i| {
            (
                DIGITS
                    .iter()
                    .find(|(k, _)| plain_key_pressed(i, *k))
                    .map(|(_, n)| *n),
                plain_key_pressed(i, Key::O),
            )
        });
        if let Some(n) = digit {
            self.act(&Action::CameraPreset(n), f, app);
        }
        if o {
            self.act(&Action::ToggleProjection, f, app);
        }
    }

    /// Navigate gestures; an active tool (A8) owns the primary button, then only the middle
    /// button, Alt + drag and the wheel navigate. A double click sets the pivot to the picked
    /// point.
    fn navigate(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        cx: &mut AppCtx<'_>,
        slot: Option<&BackendSlot>,
        f: &FrameInfo,
    ) {
        if self.view.globe_shown() {
            self.navigate_globe(ui, response, slot, f);
            return;
        }
        let mut cam = self.ctrl.camera;
        let nav = if self.tools.places.is_dragging() {
            // also with a key that turns the camera
            tools::navigate::NavOutcome::default()
        } else if self.tools.claims_primary(cx.app, ui) {
            tools::transform::navigate_secondary(ui, response, &mut cam)
        } else {
            tools::navigate::navigate(ui, response, &mut cam)
        };
        if nav.changed {
            self.ctrl.stop();
            self.ctrl.camera = cam;
            self.ctrl.unsaved = true;
            self.ctrl.framed = true;
        }
        self.interacting = nav.interacting;
        if let (Some(p), Some(b)) = (nav.pivot_at, slot)
            && let Some(hit) = picking::pick_at(b.0.as_ref(), &self.ctrl.camera, f.rect, p, f.ppp)
        {
            let mut to = self.ctrl.camera;
            to.set_pivot(hit);
            self.ctrl.go_to(to, f.now, f.dur);
        }
        if self.ctrl.tick(f.now) {
            ui.ctx().request_repaint();
        }
    }

    /// The gestures of the Globe view; a double click turns the picked point to the view
    /// centre and comes closer.
    fn navigate_globe(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        slot: Option<&BackendSlot>,
        f: &FrameInfo,
    ) {
        let mut cam = self.globe.camera;
        let nav = tools::navigate::navigate_globe(ui, response, &mut cam);
        if nav.changed {
            self.globe.anim = None;
            self.globe.camera = cam;
            self.globe.unsaved = true;
        }
        self.interacting = nav.interacting;
        if let (Some(p), Some(b)) = (nav.pivot_at, slot)
            && let Some(px) = picking::to_pixel(f.rect, p, f.ppp)
            && let Some([lon, lat, _]) = b.0.pick_globe(&self.globe.camera, &self.view, f.size, px)
        {
            let mut to = self.globe.camera;
            to.focus(lon, lat);
            self.globe.go_to(to, f.now, f.dur);
        }
        if self.globe.tick(f.now) {
            ui.ctx().request_repaint();
        }
    }

    /// Render the image and paint it; without one, an empty state says why. A backend message
    /// is drawn over it.
    fn render_image(
        &mut self,
        ui: &mut Ui,
        cx: &AppCtx<'_>,
        mut slot: Option<&mut BackendSlot>,
        f: &FrameInfo,
    ) {
        let t = tokens(ui.ctx());
        let rect = f.rect;
        let lost = cx.gpu.device_lost.is_some();
        self.image = slot.as_mut().filter(|_| !lost).and_then(|b| {
            b.0.render(&FrameRequest {
                size: f.size,
                camera: self.ctrl.camera,
                globe: self.view.globe_shown().then_some(self.globe.camera),
                view: self.view,
                interacting: self.interacting,
            })
        });
        if let Some(b) = slot {
            self.status = b.0.status();
        }
        match (self.image, &cx.gpu.device_lost) {
            (Some(img), None) => {
                ui.painter().image(
                    img.texture,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            (_, Some(_)) => empty(
                ui,
                rect,
                Icon::Warning,
                "Viewport stopped",
                terrane_app_core::ctx::DEVICE_LOST_MESSAGE,
            ),
            (None, None) => {
                let msg = self
                    .status
                    .error
                    .clone()
                    .unwrap_or_else(|| "The viewport has no image yet.".into());
                empty(ui, rect, Icon::Monitor, "No viewport image", &msg);
            }
        }
        if let Some(m) = &self.status.message {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                m,
                TextRole::Body.font(),
                t.text_secondary,
            );
        }
    }

    /// The viewport toolbar: the pinned item unpins, the display mode item opens the display
    /// mode menu, Layers the layer switches, Sun the sun settings, Globe switches the Globe view;
    /// Ortho / Persp set the projection, Frame All frames the terrain and Render... opens the
    /// Render sheet.
    fn strip_ui(&mut self, ui: &mut Ui, app: &mut AppState, f: &FrameInfo) {
        let items = self.strip_items(app);
        let out = overlay::strip(ui, f.pane, &items, self.projection());
        for (c, r) in items.iter().zip(out.chips.iter()) {
            let Some(r) = r else { continue };
            if c.text == GLOBE_CHIP {
                let r = r.clone();
                if let Some(reason) = self.view.globe_disabled_reason() {
                    r.on_hover_text(reason);
                } else if r
                    .on_hover_text("Wraps the terrain onto a globe (Alt+G).")
                    .clicked()
                {
                    self.act(&Action::ToggleGlobe, f, app);
                }
            } else if c.accent && r.clicked() {
                app.pinned = None;
                app.schedule_preview(false);
            } else if c.button && c.text == self.view.mode.label() {
                let mut v = self.view;
                if popover(r, DISPLAY_MODE, 200.0, |ui| {
                    view_tab::display_mode_menu(ui, &mut v)
                }) == Some(true)
                {
                    self.view = v;
                    egui::Popup::close_id(ui.ctx(), egui::Popup::default_response_id(r));
                }
            } else if c.text == LAYERS_CHIP {
                let info = layers_info(app, &self.view);
                let _ = popover(r, LAYERS_CHIP, LAYERS_POPOVER_WIDTH, |ui| {
                    terrane_ui_kit::theme::controls::section_header(ui, LAYERS_CHIP);
                    let mut v = self.view;
                    if view_tab::layers_ui(ui, &mut v, &info) {
                        self.view = v;
                    }
                });
            } else if c.button && c.text == SUN_MENU {
                let _ = popover(r, SUN_MENU, LAYERS_POPOVER_WIDTH, |ui| {
                    terrane_ui_kit::theme::controls::section_header(ui, SUN_MENU);
                    let mut v = self.view;
                    if view_tab::sun_ui(ui, &mut v) {
                        self.view = v;
                    }
                });
            }
        }
        if let Some(p) = out.projection
            && p != self.projection()
        {
            self.act(&Action::ToggleProjection, f, app);
        }
        if out.frame_all {
            self.act(&Action::Frame, f, app);
        }
        if out.render {
            app.queue_id("terrain.render");
        }
    }

    /// The camera gizmo: a direction or Top picks that view. On the globe no flat view is current
    /// and north is up.
    fn gizmo_ui(&mut self, ui: &mut Ui, app: &mut AppState, f: &FrameInfo) {
        let picked = if self.view.globe_shown() {
            overlay::gizmo_with(ui, f.rect, None, 0.0)
        } else {
            overlay::gizmo(ui, f.rect, &self.ctrl.camera)
        };
        if let Some(p) = picked {
            self.act(&Action::CameraPreset(p.number()), f, app);
        }
    }

    /// The tool options bar (none for Navigate) and the tool cards. Escape over the
    /// viewport belongs to the tool: it deselects first, then ends the tool; it never clears the
    /// node selection.
    fn options_bar_ui(&mut self, ui: &mut Ui, app: &mut AppState, rect: Rect, keys: bool) {
        let tool = app.ui.tool;
        if tool != Tool::Navigate && keys && ui.input(|i| i.key_pressed(Key::Escape)) {
            tools::transform::strip_queued(app, |a| matches!(a, Action::Escape));
            if self.tools.escape(app) {
                ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            }
        }
        let bar = options_bar::options_bar(ui, rect, self.tools.options(tool));
        self.tools.after_bar(app);
        if bar.done {
            app.queue(Action::Tool(Tool::Navigate));
        }
        self.tools.cards(ui, rect, app, &mut self.view);
    }

    /// What the context menu offers for the places of the map: read at the right click. While the
    /// menu is open, a place under the pointer can still become known.
    fn offer_places(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        app: &mut AppState,
        slot: Option<&BackendSlot>,
        f: &FrameInfo,
    ) {
        let at = response.secondary_clicked().then(|| response.hover_pos());
        let opens = at.or(keyboard_menu_wanted(ui, app).then_some(None));
        let open = is_open(ui, response);
        if opens.is_none() && !open {
            if self.menu.take().is_some() {
                self.tools.places.menu_closed();
            }
            return;
        }
        if self.view.globe_shown() {
            return;
        }
        let map = tools::transform::ScreenMap::new(self.ctrl.camera, f.rect, f.ppp);
        let backend = slot.map(|b| &*b.0);
        let old = self.menu;
        self.menu = (self.tools).with_cx(
            ui,
            response,
            map,
            backend,
            app,
            &self.view,
            f.bounds,
            |places, cx| match (opens, old) {
                (Some(at), _) => places.offer(cx, at).map(|o| (at, o)),
                (None, Some((at, mut o))) => {
                    places.find_place(cx, at, &mut o);
                    Some((at, o))
                }
                (None, None) => None,
            },
        );
    }

    /// The position of the ground under the pointer, as the setting My places has it, and its
    /// height when the shape is on. `None` beside the terrain and on the globe.
    fn pointed_ground(
        &self,
        response: &egui::Response,
        slot: Option<&BackendSlot>,
        f: &FrameInfo,
    ) -> Option<Vec<String>> {
        if self.view.globe_shown() {
            return None;
        }
        let p = (response.hover_pos()).or_else(|| response.interact_pointer_pos())?;
        let backend = slot?.0.as_ref();
        let hit = picking::pick_at(backend, &self.ctrl.camera, f.rect, p, f.ppp)?;
        let metres = |v: f64| format!("{} m", overlay::thousands(v));
        let mut out = vec![format!("X {} \u{b7} Y {}", metres(hit[0]), metres(hit[1]))];
        let k = self.view.shown_exaggeration();
        let flat = self.bounds.is_none_or(|b| b.max[2] <= b.min[2]);
        if k > 0.0 && !flat {
            out.push(format!("Height {}", metres(hit[2] / k)));
        }
        Some(out)
    }

    /// The context menu: the places of the map, then Frame, Top view, Isometric, the other projection, the display modes
    /// and, while nodes are selected, the commands of the selection ([`SELECTION_ITEMS`]).
    fn context_menu_ui(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        app: &mut AppState,
        f: &FrameInfo,
    ) {
        let mut picked = None;
        let modes = DisplayMode::available_modes();
        let has_selection = app.selection.primary().is_some();
        if response.is_pointer_button_down_on() {
            app.ui.used_canvas = Some("viewport");
        }
        if keyboard_menu_wanted(ui, app) {
            // the canvas has no Tab stop: the focused pane takes the chord for it
            response.request_focus();
        }
        let offer = self.menu.map(|m| m.1);
        let clicked = context_menu(ui, response, |m| {
            if let Some(o) = &offer {
                if o.place.is_some() {
                    m.item(EDIT_PLACE, None);
                } else if o.ground.is_some() {
                    m.item(ADD_PLACE, None);
                }
                m.item(EDIT_PLACES, None);
                m.separator();
            }
            m.item("Frame", Some("F"));
            m.item("Top view", Some("5"));
            m.item("Isometric", Some("1"));
            m.item(
                if self.projection() == Projection::Orthographic {
                    "Perspective"
                } else {
                    "Orthographic"
                },
                Some("O"),
            );
            m.separator();
            for md in &modes {
                let mut on = self.view.mode == *md;
                if m.toggle(md.label(), &mut on).clicked() {
                    picked = Some(*md);
                }
            }
            if has_selection {
                m.separator();
                selection_items(m);
            }
        });
        if let Some(md) = picked {
            self.view.mode = md;
        }
        let places = &mut self.tools.places;
        match clicked.as_deref() {
            Some(ADD_PLACE) => offer.iter().for_each(|o| places.start_add(app, o)),
            Some(EDIT_PLACE) => offer.iter().for_each(|o| places.start_edit_place(app, o)),
            Some(EDIT_PLACES) => offer.iter().for_each(|o| places.start_edit(app, o)),
            Some("Frame") => self.act(&Action::Frame, f, app),
            Some("Top view") => self.act(&Action::TopView, f, app),
            Some("Isometric") => self.act(&Action::CameraPreset(1), f, app),
            Some("Perspective") | Some("Orthographic") => {
                self.act(&Action::ToggleProjection, f, app)
            }
            Some(label) => {
                if let Some(id) = selection_action(label) {
                    app.queue_id(id);
                }
            }
            None => {}
        }
    }

    /// The end of a frame: register the image, keep repainting while busy, save the camera and
    /// view, share them with the inspector, publish the probes and give the backend back.
    fn finish_frame(
        &mut self,
        ui: &Ui,
        cx: &mut AppCtx<'_>,
        rect: Rect,
        slot: Option<BackendSlot>,
    ) {
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new("Viewport image", HitRole::Label, rect)
                .with_value(self.view.mode.label())
                .with_pane("viewport"),
        );
        self.keep_frames_coming(ui.ctx());
        self.save_to_document(cx.app);
        let shared = ViewState {
            camera: self.ctrl.camera,
            view: self.view,
        };
        cx.ext.insert(shared);
        let mut info = layers_info(cx.app, &self.view);
        info.globe_relief = self.status.globe.map(|g| g.relief);
        cx.ext.insert(info);
        if slot.is_some() {
            cx.ext.insert(ViewData {
                sent_bytes: self.status.sent_bytes,
                texture_bytes: self.status.texture_bytes,
            });
        }
        self.shared = Some(shared);
        let mut probe = self.probes(cx.app);
        let (tool_probe, variations_probe) = self.tools.probe(cx.app);
        if let Some(o) = probe.as_object_mut() {
            o.insert("tool".into(), tool_probe);
            o.insert("variations".into(), variations_probe);
        }
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set("viewport", probe);
        if let Some(s) = slot {
            cx.ext.insert(s);
        }
    }
}

impl ViewportPanel {
    /// Motion has the rate of the monitor, and so do pages that wait: each frame sends only some.
    /// A wait for a job does not need that rate. The preview itself is the core's to wait for.
    fn keep_frames_coming(&mut self, ctx: &egui::Context) {
        let flies = self.ctrl.anim.is_some() || self.globe.anim.is_some();
        let waits = self.status.busy();
        if flies || self.status.uploads > 0 {
            ctx.request_repaint();
        } else if waits {
            pace::wait_frame(ctx);
        } else if self.waited {
            pace::settle(ctx);
        }
        self.waited = waits;
    }

    /// The parts of the caption at the bottom right, the most important first.
    fn terrain_caption(&self, app: &AppState) -> Vec<String> {
        let w = &app.doc.project.world;
        let size = (w.rect.max.x - w.rect.min.x).max(w.rect.max.y - w.rect.min.y);
        let mut s = vec![format!("World {} m", overlay::thousands(size))];
        if let Some(b) = &self.bounds {
            s.push(format!(
                "Height {} to {} m",
                overlay::thousands(b.min[2]),
                overlay::thousands(b.max[2])
            ));
        }
        if let Some(r) = self.status.res {
            s.push(format!("{r} px"));
        }
        if self.status.pages_total > 0 && self.status.pages_resident < self.status.pages_total {
            s.push(format!(
                "pages {} of {}",
                self.status.pages_resident, self.status.pages_total
            ));
        }
        match self.status.light_maps {
            LightMapState::Computing => s.push("light maps\u{2026}".into()),
            LightMapState::Ready | LightMapState::None => {}
        }
        if self.status.software {
            s.push("software".into());
        }
        s
    }
}

/// The progress line at the bottom edge of the viewport while a build runs: the done part when
/// it is known, else a moving part (a still line when animations are off). While a preview or a
/// build runs: its squares, when the bar that the user chose has no place for them (the graph
/// area is closed, or the bar is narrow). They are above the captions and above the place of the
/// tool's bar, and beside `others` (the gizmo, the cards of the tools).
fn progress_ui(ui: &Ui, cx: &mut AppCtx<'_>, f: &FrameInfo, others: &[Rect]) {
    let bottom = options_bar::bar_rect(f.rect, 0.0).top() - 8.0;
    let frame = cx.ext.get_or_default::<FrameSquares>();
    let now = (f.dur > 0.0).then_some(f.now);
    squares::draw_over_view(ui, frame, f.rect, bottom, others, now);
    if !cx.app.bridge.build_running() {
        return;
    }
    let fraction = cx.app.bridge.build_fraction();
    let phase = (fraction.is_none() && f.dur > 0.0).then(|| (f.now * 0.5).fract() as f32);
    overlay::progress_line(ui, f.rect, fraction, phase);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

fn empty(ui: &mut Ui, rect: Rect, icon: Icon, title: &str, text: &str) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let h = rect.height();
    child.vertical_centered(|ui| {
        ui.add_space((h / 2.0 - 40.0).max(0.0));
        let _ = EmptyState::new(icon, title, text).show(ui);
    });
}

/// One headless egui frame for the unit tests (textures dropped).
#[cfg(test)]
pub(crate) fn test_frame(ctx: &egui::Context, raw: egui::RawInput, f: impl FnMut(&mut Ui)) {
    let mut out = ctx.run_ui(raw, f);
    out.textures_delta.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{GlobeStatus, NullBackend, ViewportBackend, install};
    use egui::{
        Context, Event, Modifiers, MouseWheelUnit, PointerButton, RawInput, TextureId, pos2, vec2,
    };
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;
    use terrane_app_core::core::AppCore;
    use terrane_app_core::ctx::{GpuHandles, HostInfo};
    use terrane_app_core::guide::tour::Closer;
    use terrane_core::graph::NodeDoc;

    /// A backend with a fixed terrain box that records the frames it was asked for.
    struct Mock {
        status: Rc<RefCell<BackendStatus>>,
        bounds: Option<Bounds>,
        frames: Rc<RefCell<Vec<FrameRequest>>>,
    }

    impl ViewportBackend for Mock {
        fn update(&mut self, _a: &mut AppState, _v: &ViewOptions) {}
        fn render(&mut self, r: &FrameRequest) -> Option<ViewportImage> {
            self.frames.borrow_mut().push(*r);
            Some(ViewportImage {
                texture: TextureId::User(7),
                size: r.size,
            })
        }
        fn scene_bounds(&self) -> Option<Bounds> {
            self.bounds
        }
        fn pick(&self, _c: &CameraState, _s: [u32; 2], _px: [f32; 2]) -> Option<[f64; 3]> {
            Some([100.0, 200.0, 300.0])
        }
        fn pick_globe(
            &self,
            _c: &GlobeCameraState,
            _v: &ViewOptions,
            _s: [u32; 2],
            _px: [f32; 2],
        ) -> Option<[f64; 3]> {
            Some([60.0, -30.0, 0.0])
        }
        fn status(&self) -> BackendStatus {
            let globe_frame = self
                .frames
                .borrow()
                .last()
                .is_some_and(|f| f.globe.is_some());
            BackendStatus {
                res: self.bounds.map(|_| 1024),
                // The Globe view: a 2:1 terrain box is a planet map.
                globe: self.bounds.filter(|_| globe_frame).map(|b| GlobeStatus {
                    radius_m: (b.max[0] - b.min[0]) / std::f64::consts::TAU,
                    relief: 1.0,
                    planet_map: ((b.max[0] - b.min[0]) / (b.max[1] - b.min[1]) - 2.0).abs() < 0.02,
                    nodes: 1,
                }),
                ..self.status.borrow().clone()
            }
        }
    }

    type Frames = Rc<RefCell<Vec<FrameRequest>>>;

    fn core_with(bounds: Option<Bounds>) -> (AppCore, Frames) {
        let mut core = AppCore::new(vec![Box::new(ViewportPanel::new())], HostInfo::default());
        let frames = Rc::new(RefCell::new(Vec::new()));
        install(
            core.extensions(),
            Box::new(Mock {
                status: Default::default(),
                bounds,
                frames: frames.clone(),
            }),
        );
        (core, frames)
    }

    fn run(ctx: &Context, core: &mut AppCore, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            events,
            ..RawInput::default()
        };
        let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
    }

    fn probe(core: &mut AppCore) -> Value {
        core.extensions()
            .get::<ScriptProbes>()
            .and_then(|p| p.get("viewport").cloned())
            .expect("viewport probe")
    }

    fn viewport_rect(ctx: &Context) -> Rect {
        HitRegistry::frame(ctx).pane("viewport").expect("pane").rect
    }

    /// A window with a terrain, at rest, and what its backend reports.
    fn window_at_rest() -> (Context, AppCore, Rc<RefCell<BackendStatus>>) {
        let ctx = Context::default();
        let mut core = AppCore::new(vec![Box::new(ViewportPanel::new())], HostInfo::default());
        let status = Rc::new(RefCell::new(BackendStatus::default()));
        let mock = Mock {
            status: status.clone(),
            bounds: Some(Bounds::new([0.0; 3], [1000.0, 1000.0, 100.0])),
            frames: Rc::default(),
        };
        install(core.extensions(), Box::new(mock));
        for _ in 0..10 {
            next_frame(&ctx, &mut core);
        }
        assert_eq!(next_frame(&ctx, &mut core), Duration::MAX, "at rest");
        (ctx, core, status)
    }

    /// Runs a frame, and gives the time until the next one that egui asks for.
    fn next_frame(ctx: &Context, core: &mut AppCore) -> Duration {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            ..RawInput::default()
        };
        let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    /// The place under the pointer is in the caption, and a still pointer costs no frame.
    #[test]
    fn the_caption_starts_with_the_place_under_the_pointer() {
        let (ctx, mut core, _) = window_at_rest();
        let at = viewport_rect(&ctx).center();
        let mut panel = ViewportPanel::new();
        panel.bounds = Some(Bounds::new([0.0; 3], [1000.0, 1000.0, 100.0]));
        panel.view.exaggeration = 2.0;
        let mock: Box<dyn ViewportBackend> = Box::new(Mock {
            status: Rc::default(),
            bounds: panel.bounds,
            frames: Rc::default(),
        });
        let slot = BackendSlot(mock);
        let text = |panel: &ViewportPanel, pos: Option<Pos2>| {
            let events = pos.map(Event::PointerMoved).into_iter().collect();
            let mut got = None;
            let ctx = Context::default();
            for events in [events, vec![]] {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    events,
                    ..RawInput::default()
                };
                test_frame(&ctx, raw, |ui| {
                    let rect = ui.max_rect();
                    let r = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                    let f = FrameInfo {
                        pane: rect,
                        rect,
                        ppp: 1.0,
                        size: [800, 600],
                        aspect: 800.0 / 600.0,
                        now: 0.0,
                        dur: 0.0,
                        bounds: Bounds::default_world(),
                    };
                    got = panel.pointed_ground(&r, Some(&slot), &f);
                });
            }
            got.map(|g| g.join(" \u{b7} "))
        };
        let on = Some(pos2(400.0, 300.0));
        let want = Some("X 100 m \u{b7} Y 200 m \u{b7} Height 150 m".to_owned());
        assert_eq!(text(&panel, on), want);
        assert_eq!(text(&panel, None), None);
        panel.ctrl.camera.projection = camera_ctrl::Projection::Perspective;
        assert_eq!(text(&panel, on), want);
        // without the shape there is no height; on the globe there is no such position
        panel.view.layers.shape = false;
        assert!(!text(&panel, on).unwrap().contains("Height"));
        panel.view.globe = true;
        assert_eq!(text(&panel, on), None);

        run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
        for _ in 0..20 {
            next_frame(&ctx, &mut core);
        }
        assert_eq!(next_frame(&ctx, &mut core), Duration::MAX, "at rest");
    }

    #[test]
    fn a_job_of_the_view_does_not_draw_the_window_at_the_full_rate() {
        let (ctx, mut core, status) = window_at_rest();
        status.borrow_mut().jobs = 1;
        next_frame(&ctx, &mut core);
        for _ in 0..3 {
            assert_eq!(next_frame(&ctx, &mut core), pace::WORK_FRAME);
        }
        // the end: one more pass at once, because the bars show the end one pass later
        status.borrow_mut().jobs = 0;
        assert_eq!(next_frame(&ctx, &mut core), Duration::ZERO);
        let more = (0..4).filter(|_| next_frame(&ctx, &mut core) != Duration::MAX);
        assert!(more.count() <= 1);
        assert_eq!(next_frame(&ctx, &mut core), Duration::MAX, "at rest again");
    }

    #[test]
    fn pages_that_wait_and_a_flight_of_the_camera_have_the_full_rate() {
        let (ctx, mut core, status) = window_at_rest();
        (status.borrow_mut().jobs, status.borrow_mut().uploads) = (2, 1);
        for _ in 0..3 {
            assert_eq!(
                next_frame(&ctx, &mut core),
                Duration::ZERO,
                "each frame sends some"
            );
        }
        status.borrow_mut().uploads = 0;
        // also beside a job that runs
        core.app_mut().queue(Action::CameraPreset(5));
        next_frame(&ctx, &mut core);
        assert_eq!(
            next_frame(&ctx, &mut core),
            Duration::ZERO,
            "the camera flies"
        );
    }

    #[test]
    fn a_new_project_opens_in_the_isometric_view() {
        let ctx = Context::default();
        let (mut core, frames) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let p = probe(&mut core);
        assert_eq!(p["camera"]["preset"], "Isometric SW");
        assert_eq!(p["camera"]["projection"], "Orthographic");
        assert_eq!(p["mode"], "Lit");
        let f = frames.borrow();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].camera.azimuth_deg, 45.0);
        assert!(!f[0].interacting);
        // the image fills the pane below the toolbar
        let image = overlay::image_rect(viewport_rect(&ctx));
        assert_eq!(f[0].size, picking::pixel_size(image, 1.0));
        let reg = HitRegistry::frame(&ctx);
        for l in ["Lit", "Orthographic", "Top", "SW", "Viewport image"] {
            assert!(reg.by_label(l).is_some(), "{l}");
        }
        let _ = NullBackend::default();
    }

    #[test]
    fn the_first_terrain_is_framed_and_the_camera_is_saved_in_the_project() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 10.0], [1000.0, 1000.0, 200.0]);
        let (mut core, _) = core_with(Some(b));
        run(&ctx, &mut core, vec![]);
        let p = probe(&mut core);
        assert_eq!(p["camera"]["preset"], "Isometric SW");
        assert_eq!(p["camera"]["pivot"], json!([500.0, 500.0, 105.0]));
        let saved = core
            .app()
            .doc
            .project
            .settings
            .get(camera_ctrl::SETTINGS_KEY)
            .cloned();
        let saved = saved
            .and_then(|v| CameraState::from_json(&v))
            .expect("saved");
        assert_eq!(saved.pivot, [500.0, 500.0, 105.0]);
        assert!(
            !core.app().doc.is_dirty(),
            "a camera move does not dirty the document"
        );
        // A document with a saved camera opens with it.
        let mut doc = core.app().doc.clone();
        let mut c = saved;
        c.set_angles(200.0, 60.0);
        doc.project
            .settings
            .insert(camera_ctrl::SETTINGS_KEY.into(), c.to_json());
        doc.project.name = "Other".into();
        core.app_mut().replace_document(doc);
        run(&ctx, &mut core, vec![]);
        let p = probe(&mut core);
        assert_eq!(p["camera"]["azimuth"], 200.0);
        assert_eq!(p["camera"]["elevation"], 60.0);
    }

    /// The terrain of the project before stays on screen until the first preview of the next one.
    #[test]
    fn a_new_project_is_framed_with_its_own_terrain() {
        let (ctx, mut core, status) = window_at_rest();
        let issued = core.app().bridge.generation_issued();
        status.borrow_mut().generation = Some(issued);
        let mut doc = core.app().doc.clone();
        doc.project.settings.clear();
        doc.project.name = "Large".into();
        doc.project.world.rect.max = glam::DVec2::new(16_000.0, 16_000.0);
        core.app_mut().replace_document(doc);
        run(&ctx, &mut core, vec![]);
        let saved = |core: &AppCore| {
            let s = &core.app().doc.project.settings;
            s.contains_key(camera_ctrl::SETTINGS_KEY)
        };
        assert!(!saved(&core), "the old terrain does not frame the view");
        assert_eq!(probe(&mut core)["camera"]["pivot"][0], json!(8000.0));
        status.borrow_mut().generation = Some(issued + 1);
        run(&ctx, &mut core, vec![]);
        assert!(saved(&core), "its own terrain does");
    }

    #[test]
    fn forwarded_actions_set_presets_and_the_projection() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 0.0], [1000.0, 1000.0, 100.0]);
        let (mut core, _) = core_with(Some(b));
        run(&ctx, &mut core, vec![]);
        let cases = [
            (Action::CameraPreset(5), "Top"),
            (Action::CameraPreset(6), "North"),
            (Action::CameraPreset(3), "Isometric NE"),
            (Action::TopView, "Top"),
            (Action::CameraPreset(0), "Perspective"),
        ];
        for (a, want) in cases {
            core.app_mut().queue(a);
            // the action runs at the end of this frame; the panel takes it in the next one,
            // and the animation needs 0.2 s of clock
            for _ in 0..3 {
                run(&ctx, &mut core, vec![]);
            }
            core.set_virtual_clock(Some(core.app().clock() + 1.0));
            run(&ctx, &mut core, vec![]);
            core.set_virtual_clock(None);
            assert_eq!(probe(&mut core)["camera"]["preset"], want);
        }
        core.app_mut().queue(Action::ToggleProjection);
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(probe(&mut core)["camera"]["projection"], "Orthographic");
        core.app_mut().queue(Action::CameraPreset(42));
        core.app_mut().queue(Action::Frame);
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(probe(&mut core)["camera"]["projection"], "Orthographic");
    }

    /// Runs the frames an action needs: it is taken at the end of one frame and handled by the
    /// panel in the next.
    fn act(ctx: &Context, core: &mut AppCore, a: Action) {
        core.app_mut().queue(a);
        for _ in 0..3 {
            run(ctx, core, vec![]);
        }
    }

    #[test]
    fn the_globe_action_switches_the_frames_to_the_globe_and_back() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 0.0], [4096.0, 2048.0, 100.0]);
        let (mut core, frames) = core_with(Some(b));
        run(&ctx, &mut core, vec![]);
        assert!(frames.borrow().last().is_some_and(|f| f.globe.is_none()));
        act(&ctx, &mut core, Action::ToggleGlobe);
        assert_eq!(probe(&mut core)["globe"]["on"], true);
        let globe = frames.borrow().last().and_then(|f| f.globe);
        assert_eq!(globe, Some(GlobeCameraState::default()));
        // The globe takes the camera actions: Top View looks down at the north pole.
        act(&ctx, &mut core, Action::TopView);
        core.set_virtual_clock(Some(core.app().clock() + 1.0));
        run(&ctx, &mut core, vec![]);
        core.set_virtual_clock(None);
        assert_eq!(probe(&mut core)["globe"]["camera"]["lat"], 90.0);
        act(&ctx, &mut core, Action::ToggleGlobe);
        assert_eq!(probe(&mut core)["globe"]["on"], false);
        assert!(frames.borrow().last().is_some_and(|f| f.globe.is_none()));
    }

    #[test]
    fn the_globe_camera_is_kept_in_the_project() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 0.0], [4096.0, 2048.0, 100.0]);
        let (mut core, _) = core_with(Some(b));
        run(&ctx, &mut core, vec![]);
        act(&ctx, &mut core, Action::ToggleGlobe);
        act(&ctx, &mut core, Action::CameraPreset(6));
        core.set_virtual_clock(Some(core.app().clock() + 1.0));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        core.set_virtual_clock(None);
        let saved = core
            .app()
            .doc
            .project
            .settings
            .get(globe_ctrl::SETTINGS_KEY)
            .and_then(GlobeCameraState::from_json)
            .expect("saved globe camera");
        assert_eq!((saved.lon_deg, saved.lat_deg), (0.0, 0.0));
    }

    #[test]
    fn the_hint_shows_for_a_terrain_that_is_not_two_to_one() {
        for (h, hint) in [(4096.0, true), (2048.0, false)] {
            let ctx = Context::default();
            let b = Bounds::new([0.0, 0.0, 0.0], [4096.0, h, 100.0]);
            let (mut core, _) = core_with(Some(b));
            run(&ctx, &mut core, vec![]);
            act(&ctx, &mut core, Action::ToggleGlobe);
            run(&ctx, &mut core, vec![]);
            assert_eq!(probe(&mut core)["globe"]["hint"], hint, "height {h}");
            let reg = HitRegistry::frame(&ctx);
            assert_eq!(reg.by_label(GLOBE_HINT).is_some(), hint, "height {h}");
            assert!(reg.by_label(GLOBE_CHIP).is_some(), "the Globe chip");
        }
    }

    #[test]
    fn flat_2d_keeps_the_globe_off_and_says_why() {
        let mut p = ViewportPanel::new();
        let mut app = AppState::default();
        assert!(p.set_mode(DisplayMode::Flat2d));
        p.toggle_globe(&mut app);
        assert!(!p.view().globe);
        assert!(
            app.pending_toasts()
                .iter()
                .any(|(_, t)| t == view_tab::GLOBE_FLAT_2D_REASON)
        );
        // Globe on, then Flat 2D: the flat map shows; the switch is kept for the other modes.
        assert!(p.set_mode(DisplayMode::Lit));
        p.toggle_globe(&mut app);
        assert!(p.view().globe_shown());
        assert!(p.set_mode(DisplayMode::Flat2d));
        assert!(p.view().globe && !p.view().globe_shown());
    }

    #[test]
    fn the_globe_view_ends_other_tools() {
        let mut p = ViewportPanel::new();
        let mut app = AppState::default();
        app.ui.tool = Tool::Paint;
        p.toggle_globe(&mut app);
        assert_eq!(app.ui.tool, Tool::Navigate);
    }

    #[test]
    fn drag_scroll_and_double_click_move_the_globe_camera() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 0.0], [4096.0, 2048.0, 100.0]);
        let (mut core, frames) = core_with(Some(b));
        run(&ctx, &mut core, vec![]);
        act(&ctx, &mut core, Action::ToggleGlobe);
        let start = GlobeCameraState::default();
        let c = viewport_rect(&ctx).center();
        run(&ctx, &mut core, vec![Event::PointerMoved(c)]);
        run(
            &ctx,
            &mut core,
            vec![pointer(c, PointerButton::Primary, true)],
        );
        for i in 1..=6 {
            let at = c + vec2(10.0 * i as f32, 0.0);
            run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
        }
        let end = c + vec2(60.0, 0.0);
        run(
            &ctx,
            &mut core,
            vec![pointer(end, PointerButton::Primary, false)],
        );
        let lon = probe(&mut core)["globe"]["camera"]["lon"]
            .as_f64()
            .expect("lon");
        assert!(
            lon < start.lon_deg,
            "dragging right moves the view west: {lon}"
        );
        assert!(
            frames
                .borrow()
                .iter()
                .any(|f| f.globe.is_some() && f.interacting)
        );
        // The wheel comes closer.
        run(
            &ctx,
            &mut core,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, 120.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }],
        );
        let h = probe(&mut core)["globe"]["camera"]["ortho_height_r"]
            .as_f64()
            .expect("height");
        assert!(h < start.ortho_height_r, "{h}");
        // A double-click turns the picked point (the mock's 60 E, 30 S) to the view centre.
        core.set_virtual_clock(Some(0.0));
        for _ in 0..2 {
            run(
                &ctx,
                &mut core,
                vec![pointer(c, PointerButton::Primary, true)],
            );
            run(
                &ctx,
                &mut core,
                vec![pointer(c, PointerButton::Primary, false)],
            );
        }
        core.set_virtual_clock(Some(5.0));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        let cam = &probe(&mut core)["globe"]["camera"];
        assert_eq!(
            (cam["lon"].as_f64(), cam["lat"].as_f64()),
            (Some(60.0), Some(-30.0))
        );
        // The flat camera did not move.
        assert_eq!(probe(&mut core)["camera"]["preset"], "Isometric SW");
    }

    fn key(k: Key) -> Vec<Event> {
        vec![
            Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Key {
                key: k,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn number_keys_and_o_over_the_viewport() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        run(&ctx, &mut core, vec![Event::PointerMoved(c)]);
        run(&ctx, &mut core, key(Key::Num5));
        core.set_virtual_clock(Some(5.0));
        run(&ctx, &mut core, vec![]);
        assert_eq!(probe(&mut core)["camera"]["preset"], "Top");
        run(&ctx, &mut core, key(Key::O));
        assert_eq!(probe(&mut core)["camera"]["projection"], "Perspective");
    }

    #[test]
    fn a_quick_ctrl_digit_does_not_turn_the_camera() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        run(&ctx, &mut core, vec![Event::PointerMoved(c)]);
        let before = probe(&mut core)["camera"].clone();
        // Ctrl pressed and released within one frame (a quick tap on a slow software frame):
        // the frame's modifier state ends as none, the key event still carries Ctrl.
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        let mut ev = vec![Event::ModifiersChanged(ctrl)];
        ev.extend(key(Key::Num2).into_iter().map(|e| match e {
            Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                ..
            } => Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                modifiers: ctrl,
            },
            e => e,
        }));
        ev.push(Event::ModifiersChanged(Modifiers::NONE));
        run(&ctx, &mut core, ev);
        core.set_virtual_clock(Some(5.0));
        run(&ctx, &mut core, vec![]);
        let after = probe(&mut core)["camera"].clone();
        assert_eq!(after["azimuth"], before["azimuth"]);
        assert_eq!(after["preset"], before["preset"]);
    }

    #[test]
    fn a_drag_orbits_and_renders_at_half_scale_meanwhile() {
        let ctx = Context::default();
        let (mut core, frames) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        let press = |pressed| Event::PointerButton {
            pos: c,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&ctx, &mut core, vec![Event::PointerMoved(c)]);
        run(&ctx, &mut core, vec![press(true)]);
        for i in 1..=6 {
            run(
                &ctx,
                &mut core,
                vec![Event::PointerMoved(
                    c + vec2(10.0 * i as f32, 5.0 * i as f32),
                )],
            );
        }
        assert!(frames.borrow().iter().any(|f| f.interacting));
        run(
            &ctx,
            &mut core,
            vec![Event::PointerButton {
                pos: c + vec2(60.0, 30.0),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        let p = probe(&mut core);
        assert!(p["camera"]["azimuth"].as_f64().unwrap() < 45.0);
        assert!(p["camera"]["elevation"].as_f64().unwrap() > 35.3);
        assert_eq!(p["camera"]["preset"], Value::Null);
        assert_eq!(p["interacting"], false);
    }

    #[test]
    fn the_pinned_chip_shows_and_unpins() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        let id = core
            .app_mut()
            .doc
            .project
            .graph
            .add_node(NodeDoc::new("demo.node"));
        core.app_mut().pinned = Some(PortRef::new(id, "out"));
        run(&ctx, &mut core, vec![]);
        run(&ctx, &mut core, vec![]);
        let chip = HitRegistry::frame(&ctx)
            .by_label("Pinned: demo.node")
            .cloned()
            .expect("chip");
        assert_eq!(probe(&mut core)["pinned"], "demo.node");
        let at = chip.rect.center();
        run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
        run(
            &ctx,
            &mut core,
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run(
            &ctx,
            &mut core,
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(core.app().pinned.is_none());
        run(&ctx, &mut core, vec![]);
        assert!(
            HitRegistry::frame(&ctx)
                .by_label("Pinned: demo.node")
                .is_none()
        );
    }

    #[test]
    fn compass_clicks_choose_presets() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        for (label, want) in [("Top", "Top"), ("NE", "Isometric NE"), ("W", "West")] {
            let at = HitRegistry::frame(&ctx)
                .by_label(label)
                .expect(label)
                .rect
                .center();
            run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
            run(
                &ctx,
                &mut core,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                }],
            );
            run(
                &ctx,
                &mut core,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            let t = core.app().clock() + 1.0;
            core.set_virtual_clock(Some(t));
            run(&ctx, &mut core, vec![]);
            assert_eq!(probe(&mut core)["camera"]["preset"], want);
        }
        let at = HitRegistry::frame(&ctx)
            .by_label("Persp")
            .expect("persp")
            .rect
            .center();
        run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
        run(
            &ctx,
            &mut core,
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run(
            &ctx,
            &mut core,
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(probe(&mut core)["camera"]["projection"], "Perspective");
    }

    #[test]
    fn modes_labels_and_badges() {
        let mut p = ViewportPanel::new();
        assert!(p.set_mode(DisplayMode::Slope));
        assert_eq!(p.view().mode, DisplayMode::Slope);
        assert!(p.set_mode(DisplayMode::Flat2d));
        assert_eq!(p.view().mode, DisplayMode::Flat2d);
        p.apply_preset(Preset::Top, Bounds::default_world(), 1.0);
        assert_eq!(Preset::matching(p.camera()), Some(Preset::Top));
        let app = AppState::default();
        assert_eq!(computing_text(&app), None);
        assert_eq!(
            node_label(&app, &PortRef::new(terrane_core::graph::NodeId(9), "x")),
            "node 9"
        );
        let w = world_bounds(&app);
        assert_eq!(w.max, [16_384.0, 16_384.0, 4_096.0]);
    }

    /// A core with the trial pack, the mock backend and one Noise node, selected or not.
    fn core_with_node(selected: bool) -> (AppCore, terrane_core::graph::NodeId) {
        let mut r = terrane_core::registry::Registry::new();
        terrane_pack_trial::register(&mut r);
        let b = Bounds::new([0.0, 0.0, 0.0], [1000.0, 1000.0, 100.0]);
        let (core, _) = core_with(Some(b));
        let mut core = core.with_state(AppState::new(std::sync::Arc::new(r)));
        install(
            core.extensions(),
            Box::new(Mock {
                status: Default::default(),
                bounds: Some(b),
                frames: Rc::default(),
            }),
        );
        let n = core
            .app_mut()
            .doc
            .project
            .graph
            .add_node(NodeDoc::new("trial.noise"));
        if selected {
            core.app_mut().selection.select(n);
        }
        (core, n)
    }

    fn pointer(at: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Press and release `button` at `at`, then let the menu settle.
    fn press(ctx: &Context, core: &mut AppCore, at: Pos2, button: PointerButton) {
        run(ctx, core, vec![Event::PointerMoved(at)]);
        run(ctx, core, vec![pointer(at, button, true)]);
        run(ctx, core, vec![pointer(at, button, false)]);
        run(ctx, core, vec![]);
    }

    fn menu_items(ctx: &Context) -> Vec<String> {
        HitRegistry::frame(ctx)
            .by_role(HitRole::MenuItem)
            .iter()
            .map(|e| e.label.clone())
            .collect()
    }

    fn selection_labels() -> Vec<&'static str> {
        SELECTION_ITEMS
            .iter()
            .filter_map(|id| action::info(id).map(|i| i.label))
            .collect()
    }

    #[test]
    fn the_selection_items_name_real_actions_with_their_default_keys() {
        let keymap = terrane_app_core::keymap::Keymap::new();
        for id in SELECTION_ITEMS {
            let info = action::info(id).unwrap_or_else(|| panic!("{id} is an action"));
            assert!(!info.args, "{id} runs without arguments");
            assert_ne!(info.menu, action::Menu::Hidden, "{id} is in the menu bar");
            assert!(Action::from_id(id, &Value::Null).is_ok(), "{id}");
            assert!(keymap.shortcut_text(id).is_some(), "{id} has a key");
            assert_eq!(selection_action(info.label), Some(id));
        }
        assert_eq!(selection_action("Frame"), None);
    }

    #[test]
    fn a_right_click_offers_the_selection_commands_and_runs_them() {
        let ctx = Context::default();
        let (mut core, n) = core_with_node(true);
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        press(&ctx, &mut core, c, PointerButton::Secondary);
        let items = menu_items(&ctx);
        for l in ["Frame", "Top view"].into_iter().chain(selection_labels()) {
            assert!(items.iter().any(|i| i == l), "{l} in {items:?}");
        }
        let bypass = HitRegistry::frame(&ctx)
            .by_label("Bypass")
            .expect("Bypass item")
            .rect
            .center();
        press(&ctx, &mut core, bypass, PointerButton::Primary);
        run(&ctx, &mut core, vec![]);
        assert!(core.app().doc.project.graph.nodes[&n].bypass, "bypassed");
        assert!(menu_items(&ctx).is_empty(), "the menu closed");
    }

    #[test]
    fn without_a_selection_the_menu_has_only_the_view_commands() {
        let ctx = Context::default();
        let (mut core, _) = core_with_node(false);
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        press(&ctx, &mut core, c, PointerButton::Secondary);
        let items = menu_items(&ctx);
        assert!(items.iter().any(|i| i == "Frame"), "{items:?}");
        for l in selection_labels() {
            assert!(!items.iter().any(|i| i == l), "{l} in {items:?}");
        }
    }

    #[test]
    fn shift_f10_opens_the_menu_from_the_keyboard_and_enter_runs_an_item() {
        let ctx = Context::default();
        let (mut core, n) = core_with_node(true);
        run(&ctx, &mut core, vec![]);
        // F6 (Next pane) moves the keyboard to the viewport; the pointer is elsewhere
        while core.app().ui.pane_name() != "viewport" {
            core.app_mut().queue(Action::NextPane);
            run(&ctx, &mut core, vec![]);
        }
        let shift_f10 = |pressed| Event::Key {
            key: Key::F10,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        };
        let shift = Event::ModifiersChanged(Modifiers::SHIFT);
        run(
            &ctx,
            &mut core,
            vec![shift, shift_f10(true), shift_f10(false)],
        );
        run(
            &ctx,
            &mut core,
            vec![Event::ModifiersChanged(Modifiers::NONE)],
        );
        let reg = HitRegistry::frame(&ctx);
        let focused = reg.focused().map(|e| e.label.clone());
        assert_eq!(focused.as_deref(), Some("Frame"), "{:?}", menu_items(&ctx));
        assert!(menu_items(&ctx).iter().any(|i| i == "Delete"));
        // the arrows walk down to Delete; Enter runs it
        let focused = |ctx: &Context| HitRegistry::frame(ctx).focused().map(|e| e.label.clone());
        for _ in 0..menu_items(&ctx).len() {
            if focused(&ctx).as_deref() == Some("Delete") {
                break;
            }
            // the menu moves the focus in the next frame
            run(&ctx, &mut core, key(Key::ArrowDown));
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(focused(&ctx).as_deref(), Some("Delete"));
        run(&ctx, &mut core, key(Key::Enter));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert!(
            !core.app().doc.project.graph.nodes.contains_key(&n),
            "deleted from the keyboard"
        );
    }

    fn alt_key(k: Key) -> Vec<Event> {
        let alt = Modifiers {
            alt: true,
            ..Modifiers::NONE
        };
        // as the script runner sends a chord
        vec![
            Event::ModifiersChanged(alt),
            Event::Key {
                key: k,
                physical_key: Some(k),
                pressed: true,
                repeat: false,
                modifiers: alt,
            },
            Event::Key {
                key: k,
                physical_key: Some(k),
                pressed: false,
                repeat: false,
                modifiers: alt,
            },
            Event::ModifiersChanged(Modifiers::NONE),
        ]
    }

    /// The probe value of `layer` (`view/layers/<key>`, Water: `view/water`).
    fn layer_probe(core: &mut AppCore, layer: ViewLayer) -> Value {
        let p = probe(core);
        match layer {
            ViewLayer::Water => p["view"]["water"].clone(),
            l => p["view"]["layers"][l.key()].clone(),
        }
    }

    /// A press and release of the primary button at `at`, one frame each.
    fn click_at(ctx: &Context, core: &mut AppCore, at: Pos2) {
        run(ctx, core, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(
                ctx,
                core,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        run(ctx, core, vec![]);
    }

    fn entry(ctx: &Context, label: &str) -> HitEntry {
        HitRegistry::frame(ctx)
            .by_label(label)
            .cloned()
            .unwrap_or_else(|| panic!("{label}"))
    }

    #[test]
    fn the_toolbar_strip_holds_the_view_items_at_the_top() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let vp = viewport_rect(&ctx);
        let bar = overlay::strip_rect(vp);
        for l in [
            "Lit",
            "Layers",
            "Sun",
            "Ortho",
            "Persp",
            "Frame All",
            "Render...",
        ] {
            let e = entry(&ctx, l);
            assert!(bar.contains_rect(e.rect), "{l} in the strip");
            assert!(e.rect.height() >= terrane_ui_kit::tokens::metrics::MIN_TARGET);
        }
        // left to right: display mode, Layers, Sun; then Ortho, Persp, Frame All, Render...
        let x = |l: &str| entry(&ctx, l).rect.min.x;
        assert!(x("Lit") < x("Layers") && x("Layers") < x("Sun") && x("Sun") < x("Ortho"));
        assert!(x("Ortho") < x("Persp") && x("Persp") < x("Frame All"));
        assert!(x("Frame All") < x("Render..."));
        // the bar is at the left, top and right edges; the image has the rest of the pane
        assert_eq!((bar.min, bar.max.x), (vp.min, vp.max.x));
        let image = entry(&ctx, "Viewport image").rect;
        assert_eq!((image.min.y, image.max), (bar.max.y, vp.max));
        // the gizmo is under the strip at the right; the old chip labels stay as aliases
        let top = entry(&ctx, "Top");
        assert!(top.rect.min.y > bar.max.y && top.rect.min.x > vp.center().x);
        let alias = entry(&ctx, "Orthographic");
        assert_eq!(alias.rect, entry(&ctx, "Persp").rect);
        click_at(&ctx, &mut core, alias.rect.center());
        assert_eq!(probe(&mut core)["camera"]["projection"], "Perspective");
        assert!(HitRegistry::frame(&ctx).by_label("Perspective").is_some());
        click_at(&ctx, &mut core, entry(&ctx, "Ortho").rect.center());
        assert_eq!(probe(&mut core)["camera"]["projection"], "Orthographic");
    }

    #[test]
    fn the_display_mode_item_opens_the_mode_menu() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        click_at(&ctx, &mut core, entry(&ctx, "Lit").rect.center());
        let reg = HitRegistry::frame(&ctx);
        assert_eq!(
            reg.by_label("Display mode").map(|e| e.role),
            Some(HitRole::Popover)
        );
        let items: Vec<&str> = DisplayMode::MENU.iter().map(|m| m.label()).collect();
        for l in &items {
            assert!(
                reg.all_by_label(l)
                    .iter()
                    .any(|e| e.role == HitRole::MenuItem),
                "{l}"
            );
        }
        let lit = reg
            .all_by_label("Lit")
            .into_iter()
            .find(|e| e.role == HitRole::MenuItem)
            .cloned()
            .expect("Lit item");
        assert_eq!(lit.selected, Some(true));
        let slope = reg
            .all_by_label("Slope")
            .into_iter()
            .find(|e| e.role == HitRole::MenuItem)
            .cloned()
            .expect("Slope item");
        click_at(&ctx, &mut core, slope.rect.center());
        assert_eq!(probe(&mut core)["mode"], "Slope");
        run(&ctx, &mut core, vec![]);
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Display mode").is_none(), "the menu closes");
        assert_eq!(
            reg.by_label("Slope").map(|e| e.role),
            Some(HitRole::Button),
            "the item shows the new mode"
        );
    }

    #[test]
    fn sun_frame_all_and_render_act() {
        let ctx = Context::default();
        let (mut core, _) = core_with(Some(Bounds::new([0.0, 0.0, 0.0], [2000.0, 1000.0, 300.0])));
        run(&ctx, &mut core, vec![]);
        click_at(&ctx, &mut core, entry(&ctx, "Sun").rect.center());
        let reg = HitRegistry::frame(&ctx);
        assert!(
            reg.all_by_label("Sun")
                .iter()
                .any(|e| e.role == HitRole::Popover)
        );
        for l in ["Sun azimuth", "Sun elevation", "Softness", "Shadows", "AO"] {
            assert!(reg.by_label(l).is_some(), "{l}");
        }
        run(&ctx, &mut core, vec![key(Key::Escape)[0].clone()]);
        run(&ctx, &mut core, vec![]);
        // Frame All frames the terrain: move the pivot away first, then frame
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        let framed = probe(&mut core)["camera"]["pivot"].clone();
        let mid = viewport_rect(&ctx).center();
        let press = |pressed, at| Event::PointerButton {
            pos: at,
            button: PointerButton::Middle,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&ctx, &mut core, vec![Event::PointerMoved(mid)]);
        run(&ctx, &mut core, vec![press(true, mid)]);
        for i in 1..=6 {
            let at = mid + vec2(20.0 * i as f32, 10.0 * i as f32);
            run(&ctx, &mut core, vec![Event::PointerMoved(at)]);
        }
        run(&ctx, &mut core, vec![press(false, mid + vec2(120.0, 60.0))]);
        assert_ne!(probe(&mut core)["camera"]["pivot"], framed, "panned");
        click_at(&ctx, &mut core, entry(&ctx, "Frame All").rect.center());
        core.set_virtual_clock(Some(5.0));
        run(&ctx, &mut core, vec![]);
        let p = probe(&mut core);
        assert_eq!(p["camera"]["pivot"][0], framed[0], "{p}");
        assert_eq!(p["camera"]["pivot"][1], framed[1], "{p}");
        click_at(&ctx, &mut core, entry(&ctx, "Render...").rect.center());
        let log: Vec<&str> = core.app().action_log.records().map(|r| r.id).collect();
        assert!(log.contains(&"terrain.render"), "{log:?}");
    }

    #[test]
    fn a_click_on_the_gizmo_goes_to_the_nearest_mark() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        // where the square targets of Top and N meet (N is a diagonal of the default view),
        // nearer to the N mark
        let top = entry(&ctx, "Top").rect.center();
        let n = entry(&ctx, "N").rect.center();
        let at = top + (n - top) * 0.545;
        assert!(entry(&ctx, "Top").rect.contains(at) && entry(&ctx, "N").rect.contains(at));
        click_at(&ctx, &mut core, at);
        let t = core.app().clock() + 1.0;
        core.set_virtual_clock(Some(t));
        run(&ctx, &mut core, vec![]);
        assert_eq!(probe(&mut core)["camera"]["preset"], "North");
        // the ring turned: N is now at the bottom of the gizmo
        let n = entry(&ctx, "N").rect.center();
        let top = entry(&ctx, "Top").rect.center();
        assert!((n.x - top.x).abs() < 0.5 && n.y > top.y);
        assert_eq!(entry(&ctx, "N").selected, Some(true));
    }

    #[test]
    fn a_new_view_shows_the_default_layers() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        for l in ViewLayer::ALL {
            assert_eq!(layer_probe(&mut core, l), l.on_by_default(), "{l:?}");
        }
        let p = probe(&mut core);
        assert_eq!(p["view"]["color_from"], Value::Null);
        assert_eq!(p["pair"]["color"], Value::Null);
        assert_eq!(p["backend"]["color_res"], Value::Null);
        // the preview is asked for the colour (Color on in Lit)
        assert!(core.app().bridge.color_wanted());
        let chip = HitRegistry::frame(&ctx)
            .by_label(LAYERS_CHIP)
            .cloned()
            .expect("Layers chip");
        assert_eq!(
            chip.value.as_deref(),
            Some("Shape, Color, Light, Water, Points and curves")
        );
    }

    /// "Go closer" of the tour: the view goes to the place and keeps its direction.
    #[test]
    fn the_view_goes_near_the_ground_when_the_tour_asks() {
        let ctx = Context::default();
        let b = Bounds::new([0.0, 0.0, 0.0], [16384.0, 16384.0, 2000.0]);
        let (mut core, _) = core_with(Some(b));
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        run(&ctx, &mut core, vec![]);
        let far = probe(&mut core)["camera"].clone();
        core.app_mut().ui.view_close = Some(Closer {
            at: [4000.0, 9000.0, 700.0],
            height: 900.0,
        });
        run(&ctx, &mut core, vec![]);
        core.set_virtual_clock(Some(5.0));
        run(&ctx, &mut core, vec![]);
        let near = probe(&mut core)["camera"].clone();
        assert!(core.app().ui.view_close.is_none(), "asked once");
        for (i, v) in [4000.0, 9000.0, 700.0].into_iter().enumerate() {
            let at = near["pivot"][i].as_f64().unwrap();
            assert!((at - v).abs() < 1.0, "{near}");
        }
        assert_eq!(near["azimuth"], far["azimuth"], "{near}");
        assert_eq!(near["elevation"], far["elevation"], "{near}");
    }

    /// The tour shows a height without the color of another node; another output has its color.
    #[test]
    fn a_plain_height_does_not_ask_for_a_color() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        let port = |n: u64| Some(PortRef::new(NodeId(n), "height"));
        core.app_mut().viewed = port(1);
        core.app_mut().ui.plain_height = port(1);
        run(&ctx, &mut core, vec![]);
        assert!(!core.app().bridge.color_wanted());
        assert_eq!(layer_probe(&mut core, ViewLayer::Color), true, "stays on");
        core.app_mut().viewed = port(2);
        run(&ctx, &mut core, vec![]);
        assert!(core.app().bridge.color_wanted());
    }

    #[test]
    fn alt_digits_switch_the_layers_and_plain_digits_still_move_the_camera() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.set_virtual_clock(Some(0.0));
        run(&ctx, &mut core, vec![]);
        let c = viewport_rect(&ctx).center();
        run(&ctx, &mut core, vec![Event::PointerMoved(c)]);
        let keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
        ];
        let preset = probe(&mut core)["camera"]["preset"].clone();
        for (l, k) in ViewLayer::ALL.into_iter().zip(keys) {
            run(&ctx, &mut core, alt_key(k));
            // the action runs at the end of the frame; the panel takes it in the next one
            run(&ctx, &mut core, vec![]);
            run(&ctx, &mut core, vec![]);
            assert_eq!(layer_probe(&mut core, l), !l.on_by_default(), "{l:?}");
            assert_eq!(probe(&mut core)["camera"]["preset"], preset, "{l:?}");
        }
        // every layer flipped once; a plain digit is a camera preset again
        run(&ctx, &mut core, key(Key::Num5));
        core.set_virtual_clock(Some(5.0));
        run(&ctx, &mut core, vec![]);
        assert_eq!(probe(&mut core)["camera"]["preset"], "Top");
        for l in ViewLayer::ALL {
            assert_eq!(layer_probe(&mut core, l), !l.on_by_default(), "{l:?}");
        }
        // Color off: the preview is not asked for the colour
        assert!(!core.app().bridge.color_wanted());
    }

    #[test]
    fn the_layers_chip_opens_the_switches() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let chip = HitRegistry::frame(&ctx)
            .by_label(LAYERS_CHIP)
            .cloned()
            .expect("Layers chip");
        assert!(
            HitRegistry::frame(&ctx)
                .by_label("Points and curves")
                .is_none()
        );
        click_at(&ctx, &mut core, chip.rect.center());
        let reg = HitRegistry::frame(&ctx);
        for l in ViewLayer::ALL {
            let e = reg.by_label(l.label()).unwrap_or_else(|| panic!("{l:?}"));
            assert_eq!(e.role, HitRole::Toggle, "{l:?}");
            assert_eq!(e.selected, Some(l.on_by_default()), "{l:?}");
        }
        assert!(reg.undersized_targets().is_empty(), "HIG rule 2");
        // combine: Light off and Contour overlay on, Shape stays on
        for l in [ViewLayer::Light, ViewLayer::Contours] {
            let at = HitRegistry::frame(&ctx)
                .by_label(l.label())
                .expect("row")
                .rect
                .center();
            click_at(&ctx, &mut core, at);
        }
        assert_eq!(layer_probe(&mut core, ViewLayer::Light), false);
        assert_eq!(layer_probe(&mut core, ViewLayer::Contours), true);
        assert_eq!(layer_probe(&mut core, ViewLayer::Shape), true);
        let chip_value = HitRegistry::frame(&ctx)
            .by_role(HitRole::Button)
            .into_iter()
            .find(|e| e.label == LAYERS_CHIP)
            .and_then(|e| e.value.clone());
        assert_eq!(
            chip_value.as_deref(),
            Some("Shape, Color, Water, Points and curves, Contour overlay")
        );
        // the view is saved in the document without an undo step
        let saved = &core.app().doc.project.settings[VIEW_SETTINGS_KEY];
        assert_eq!(saved["layers"]["contours"], true);
        assert!(!core.app().history.can_undo());
    }

    #[test]
    fn a_layer_the_mode_does_not_use_keeps_its_value() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.app_mut()
            .doc
            .project
            .settings
            .insert(VIEW_SETTINGS_KEY.into(), json!({"mode": "height_ramp"}));
        core.app_mut().doc.path = Some(PathBuf::from("/tmp/ramp.terrane"));
        run(&ctx, &mut core, vec![]);
        assert_eq!(probe(&mut core)["mode"], "Height ramp");
        for l in [ViewLayer::Color, ViewLayer::Light] {
            core.app_mut().queue(Action::ToggleLayer(l));
            for _ in 0..3 {
                run(&ctx, &mut core, vec![]);
            }
            assert_eq!(layer_probe(&mut core, l), true, "{l:?}");
        }
        // the mode does not drape colour: the preview is not asked for it
        assert!(!core.app().bridge.color_wanted());
        core.app_mut().queue(Action::ToggleLayer(ViewLayer::Shape));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(layer_probe(&mut core, ViewLayer::Shape), false);
    }

    #[test]
    fn a_new_document_resets_the_view() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        core.app_mut().queue(Action::ToggleLayer(ViewLayer::Light));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(layer_probe(&mut core, ViewLayer::Light), false);
        // another document without a saved view (a template) opens with the default view
        core.app_mut().doc = terrane_app_core::state::document::Document::default();
        core.app_mut().doc.path = Some(PathBuf::from("/tmp/other.terrane"));
        run(&ctx, &mut core, vec![]);
        assert_eq!(layer_probe(&mut core, ViewLayer::Light), true);
        assert_eq!(probe(&mut core)["mode"], "Lit");
    }

    /// A project keeps the Water switch it was saved with; one without a saved view has it on.
    #[test]
    fn water_is_on_except_where_a_project_saved_it_off() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        for (name, saved, on) in [
            ("off", Some(json!({"mode": "lit", "water": false})), false),
            ("none", None, true),
            ("on", Some(json!({"mode": "lit", "water": true})), true),
        ] {
            let mut doc = terrane_app_core::state::document::Document::default();
            if let Some(view) = saved {
                doc.project.settings.insert(VIEW_SETTINGS_KEY.into(), view);
            }
            doc.path = Some(PathBuf::from(format!("/tmp/{name}.terrane")));
            core.app_mut().doc = doc;
            for _ in 0..2 {
                run(&ctx, &mut core, vec![]);
            }
            assert_eq!(layer_probe(&mut core, ViewLayer::Water), on, "{name}");
            assert!(!core.app().history.can_undo());
        }
    }

    #[test]
    fn alt_digits_still_act_after_a_click_on_a_layer_switch() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let chip = HitRegistry::frame(&ctx)
            .by_label(LAYERS_CHIP)
            .cloned()
            .expect("Layers chip");
        click_at(&ctx, &mut core, chip.rect.center());
        let light = HitRegistry::frame(&ctx)
            .by_label(ViewLayer::Light.label())
            .cloned()
            .expect("Light row");
        click_at(&ctx, &mut core, light.rect.center());
        // the switch keeps the keyboard focus (egui then wants the keyboard)
        ctx.memory_mut(|m| m.request_focus(light.id));
        run(&ctx, &mut core, vec![]);
        assert!(ctx.egui_wants_keyboard_input() && !ctx.text_edit_focused());
        run(&ctx, &mut core, alt_key(Key::Num7));
        for _ in 0..2 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(layer_probe(&mut core, ViewLayer::Light), false);
        assert_eq!(layer_probe(&mut core, ViewLayer::Contours), true);
    }

    #[test]
    fn an_old_albedo_view_is_saved_again_so_the_view_menu_matches() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        core.app_mut()
            .doc
            .project
            .settings
            .insert(VIEW_SETTINGS_KEY.into(), json!({"mode": "albedo"}));
        core.app_mut().doc.path = Some(PathBuf::from("/tmp/albedo.terrane"));
        run(&ctx, &mut core, vec![]);
        assert_eq!(probe(&mut core)["mode"], "Lit");
        assert_eq!(layer_probe(&mut core, ViewLayer::Light), false);
        let saved = &core.app().doc.project.settings[VIEW_SETTINGS_KEY];
        assert_eq!(saved["layers"]["light"], false);
        let light = terrane_app_core::menus::menu_model(core.app(), &Keymap::new())
            .into_iter()
            .flat_map(|(_, items)| items)
            .find_map(|e| match e {
                terrane_app_core::menus::MenuEntry::Item(i) if i.id == "view.layer_light" => {
                    i.checked
                }
                _ => None,
            });
        assert_eq!(light, Some(false));
        assert!(!core.app().history.can_undo());
    }

    #[test]
    fn the_view_menu_checks_the_layers() {
        let ctx = Context::default();
        let (mut core, _) = core_with(None);
        run(&ctx, &mut core, vec![]);
        let checked = |core: &AppCore, id: &str| {
            terrane_app_core::menus::menu_model(core.app(), &Keymap::new())
                .into_iter()
                .flat_map(|(_, items)| items)
                .find_map(|e| match e {
                    terrane_app_core::menus::MenuEntry::Item(i) if i.id == id => i.checked,
                    _ => None,
                })
        };
        assert_eq!(checked(&core, "view.layer_light"), Some(true));
        assert_eq!(checked(&core, "view.layer_mask"), Some(false));
        core.app_mut().queue(Action::ToggleLayer(ViewLayer::Light));
        for _ in 0..3 {
            run(&ctx, &mut core, vec![]);
        }
        assert_eq!(checked(&core, "view.layer_light"), Some(false));
    }
}
