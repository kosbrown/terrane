//! The Render sheet (plan 4 "Viewport tools": Render sheet; Terrain > Render...): renders a
//! picture of the terrain through one of the document's **Camera View** nodes (plan 3.20).
//!
//! The sheet lists the document's cameras, shows the picture size of the chosen one, lets the
//! user change its Samples, Passes and Format (the node's own params, one undo step each) and
//! the folder that receives the files, and runs the node's action **Render** with that folder
//! (`Action::RunNodeAction`). The render itself is the Camera View node's: it runs on a worker,
//! and a toast names the first file when it is written. The folder starts as the project's
//! folder (shown before anything is written) and can be changed with "Choose folder...".
//!
//! Without a camera the sheet shows an empty state with the button **Add Camera View** (M4
//! guide): it adds a Camera View wired to the shown height and its colour, with Camera From set
//! to 3D View, as one undo step. Like the other shell windows it floats over the main window and
//! never blocks it (HIG checklist item 11).

use std::path::{Path, PathBuf};

use egui::{Context, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::file_browser::{FileBrowser, home_dir};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::view_pair::pair_for;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamKind, ParamValue, Params};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;

use crate::frame::DialogWindow;
use crate::settings::appearance::{note, row};

/// Panel id that receives Terrain > Render... (`dispatch::owner_panel`).
pub const PANEL_ID: PanelId = PanelId("render");
/// Window title (the approved sheet name, docs/names.md "Sheets and overlays").
pub const TITLE: &str = "Render";
/// Pane name of the window in the `HitRegistry` and name of its script probe.
pub const PANE: &str = "render";
/// Type id of the node that renders (pack render, N20).
pub const CAMERA_TYPE: &str = "render.camera_view";
/// Id of the Camera View node's action that renders and writes the files.
pub const RENDER_ACTION: &str = "render";
/// File browser tag of the folder choice.
pub const FOLDER_TAG: &str = "render-sheet-folder";
/// HitRegistry label of the camera pop-up.
pub const CAMERA_LABEL: &str = "Camera";
/// HitRegistry label of the folder button.
pub const CHOOSE_FOLDER_LABEL: &str = "Choose folder...";
/// HitRegistry label of the button that starts the render (the node action's label).
pub const RENDER_LABEL: &str = "Render";
/// Label of the empty state's button (and the undo step) that adds a camera.
pub const ADD_CAMERA_LABEL: &str = "Add Camera View";
/// Horizontal space between the rightmost node and the added camera (canvas units).
const CAMERA_GAP_X: f32 = 260.0;

/// The Camera View params the sheet edits: choices of the picture, in the node's order.
const CHOICE_PARAMS: [&str; 3] = ["samples", "passes", "format"];
/// Params of the picture size in pixels.
const SIZE_PARAMS: [&str; 2] = ["width", "height"];
/// Label of the folder row.
const FOLDER_ROW: &str = "Folder";
/// Content width of the window in points (a folder path of about 50 characters on one line).
const WINDOW_WIDTH: f32 = 460.0;
/// Largest content height of the window in points.
const WINDOW_MAX_HEIGHT: f32 = 420.0;
/// Width of the pop-ups in points.
const POPUP_WIDTH: f32 = 220.0;

/// A camera of the document as the sheet lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraEntry {
    pub node: NodeId,
    /// The node's own label, else the type's; a label two cameras share gets the node number.
    pub label: String,
}

/// Every Camera View node of `graph`, in node order.
pub fn cameras(graph: &GraphDoc, registry: &Registry) -> Vec<CameraEntry> {
    let type_label = registry.spec(CAMERA_TYPE).map_or(CAMERA_TYPE, |s| s.label);
    let found: Vec<(NodeId, String)> = graph
        .nodes
        .iter()
        .filter(|(_, n)| n.type_id == CAMERA_TYPE)
        .map(|(id, n)| (*id, n.label.clone().unwrap_or_else(|| type_label.into())))
        .collect();
    found
        .iter()
        .map(|(node, label)| {
            let shared = found.iter().filter(|(_, l)| l == label).count() > 1;
            let label = if shared {
                format!("{label} (node {})", node.0)
            } else {
                label.clone()
            };
            CameraEntry { node: *node, label }
        })
        .collect()
}

/// The camera to show: the current one while it exists, else the selected node when it is a
/// camera, else the first camera.
pub fn pick_camera(
    cams: &[CameraEntry],
    current: Option<NodeId>,
    selected: Option<NodeId>,
) -> Option<NodeId> {
    let exists = |id: &NodeId| cams.iter().any(|c| c.node == *id);
    current
        .filter(exists)
        .or_else(|| selected.filter(exists))
        .or_else(|| cams.first().map(|c| c.node))
}

/// The folder the files go to before the user chose one: the project's folder, if it is saved.
pub fn default_folder(project: Option<&Path>) -> Option<PathBuf> {
    project
        .and_then(Path::parent)
        .filter(|p| p.is_dir())
        .map(Path::to_path_buf)
}

/// The action that renders through `camera` into `folder`.
pub fn render_request(camera: NodeId, folder: &Path) -> Action {
    Action::RunNodeAction {
        node: camera,
        action: RENDER_ACTION.into(),
        out_dir: Some(folder.to_path_buf()),
    }
}

/// One undo step "Add Camera View": a Camera View node that looks from the 3D view
/// (`camera_from` = `view`), right of the rightmost node, its Height wired to the shown height
/// `shown` (the pair's shape) and its Color to that height's colour when there is one. `None`
/// when nothing is shown or the shown output has no height.
pub fn add_camera(graph: &GraphDoc, registry: &Registry, shown: &PortRef) -> Option<Transaction> {
    let pair = pair_for(graph, registry, shown, None);
    let height = pair.shape?;
    let id = NodeId(graph.next_id);
    let right = graph
        .nodes
        .values()
        .map(|n| n.pos[0])
        .fold(f32::MIN, f32::max);
    let y = graph.nodes.get(&height.node).map_or(0.0, |n| n.pos[1]);
    let mut node = NodeDoc::new(CAMERA_TYPE);
    node.params = Params::new().with("camera_from", ParamValue::Enum("view".into()));
    node.pos = [right.max(0.0) + CAMERA_GAP_X, y];
    let mut tx = Transaction::new(ADD_CAMERA_LABEL).with(Edit::AddNode { id, node });
    let wire = |from: PortRef, port: &str| {
        Edit::Connect(Edge {
            from,
            to: PortRef::new(id, port),
            slot: 0,
        })
    };
    tx.push(wire(height, "height"));
    if let Some(color) = pair.color {
        tx.push(wire(color, "color"));
    }
    Some(tx)
}

/// The node's params with defaults for the ones it does not store.
fn effective_params(spec: &NodeSpec, stored: &Params) -> Params {
    Params::normalize(spec.params, stored).unwrap_or_else(|_| stored.clone())
}

/// "960 x 540 pixels" from the size params; `None` when the node has no size.
pub fn size_text(spec: &NodeSpec, stored: &Params) -> Option<String> {
    let p = effective_params(spec, stored);
    let px = |id: &str| match p.get(id) {
        Some(ParamValue::Int(v)) => Some(*v),
        _ => None,
    };
    let [w, h] = SIZE_PARAMS;
    Some(format!("{} x {} pixels", px(w)?, px(h)?))
}

/// One choice param of the camera: its label, option labels and ids, and the chosen index.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub param: &'static str,
    pub label: &'static str,
    pub ids: Vec<&'static str>,
    pub labels: Vec<&'static str>,
    pub index: usize,
}

/// The choices of [`CHOICE_PARAMS`] the node's spec has, with their current values.
pub fn choices(spec: &NodeSpec, stored: &Params) -> Vec<Choice> {
    let p = effective_params(spec, stored);
    CHOICE_PARAMS
        .iter()
        .filter_map(|id| spec.param(id))
        .filter_map(|ps| match ps.kind {
            ParamKind::Enum { options, .. } => {
                let current = match p.get(ps.id) {
                    Some(ParamValue::Enum(v)) => v.as_str(),
                    _ => "",
                };
                Some(Choice {
                    param: ps.id,
                    label: ps.label,
                    ids: options.iter().map(|o| o.0).collect(),
                    labels: options.iter().map(|o| o.1).collect(),
                    index: options.iter().position(|o| o.0 == current).unwrap_or(0),
                })
            }
            _ => None,
        })
        .collect()
}

/// The Render sheet.
#[derive(Default)]
pub struct RenderSheet {
    open: bool,
    camera: Option<NodeId>,
    /// The folder the user chose; `None` uses [`default_folder`].
    chosen_folder: Option<PathBuf>,
}

impl RenderSheet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the sheet is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open the sheet for every Terrain > Render... in the inbox.
    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            if let Ok(f) = a.into_any().downcast::<Forwarded>()
                && matches!(f.action, Action::Render)
            {
                self.open = true;
            }
        }
    }

    /// Take the folder the file browser returned.
    fn take_folder_choice(&mut self, cx: &mut AppCtx<'_>) {
        if let Some(path) = cx.take_file_path(FOLDER_TAG) {
            self.chosen_folder = Some(path);
        }
    }

    /// The folder the files go to.
    fn folder(&self, cx: &AppCtx<'_>) -> Option<PathBuf> {
        self.chosen_folder
            .clone()
            .or_else(|| default_folder(cx.app.doc.path.as_deref()))
    }

    /// The window's body; returns true when the render started (the sheet then closes).
    fn body(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) -> bool {
        let cams = cameras(&cx.app.doc.project.graph, cx.app.registry());
        self.camera = pick_camera(&cams, self.camera, cx.app.selection.primary());
        let Some(camera) = self.camera else {
            EmptyState::new(
                Icon::Image,
                "No camera",
                "Add a Camera View node (category Render) to the graph to render a picture of the terrain.",
            )
            .show(ui);
            self.add_camera_button(ui, cx);
            return false;
        };
        self.camera_row(ui, &cams, camera);
        self.picture_rows(ui, cx, camera);
        self.folder_row(ui, cx);
        self.render_row(ui, cx, camera)
    }

    /// The empty state's Add Camera View: one undo step, then the new camera is the sheet's.
    fn add_camera_button(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let shown = cx.app.preview_target();
        let tx = shown
            .as_ref()
            .and_then(|s| add_camera(&cx.app.doc.project.graph, cx.app.registry(), s));
        ui.vertical_centered(|ui| {
            let r = ui.add_enabled(tx.is_some(), Button::primary(ADD_CAMERA_LABEL));
            let r = r.on_disabled_hover_text("Open a terrain with a height output first.");
            if r.clicked()
                && let Some(tx) = tx
            {
                cx.app.queue(Action::Apply(tx));
                // keep the 3D view on the terrain it showed: the new camera is a sink of the
                // graph and would become the default view, a height without its colour
                if let Some(s) = &shown {
                    cx.app.queue(Action::ViewNode(s.node));
                }
            }
        });
    }

    fn camera_row(&mut self, ui: &mut Ui, cams: &[CameraEntry], camera: NodeId) {
        let labels: Vec<&str> = cams.iter().map(|c| c.label.as_str()).collect();
        let mut index = cams.iter().position(|c| c.node == camera).unwrap_or(0);
        row(ui, CAMERA_LABEL, |ui| {
            ui.add(PopupMenu::new(CAMERA_LABEL, &mut index, &labels).width(POPUP_WIDTH));
        });
        self.camera = cams.get(index).map(|c| c.node).or(self.camera);
    }

    /// The picture size and the choice params of the camera; a changed choice is queued as a
    /// param edit of the node.
    fn picture_rows(&self, ui: &mut Ui, cx: &mut AppCtx<'_>, camera: NodeId) {
        let Some(node) = cx.app.doc.project.graph.nodes.get(&camera) else {
            return;
        };
        let Some(spec) = cx.app.registry().spec(&node.type_id) else {
            return;
        };
        if let Some(size) = size_text(spec, &node.params) {
            note(ui, &format!("{size}; change the size in the inspector."));
        }
        for c in choices(spec, &node.params) {
            let mut index = c.index;
            row(ui, c.label, |ui| {
                ui.add(PopupMenu::new(c.label, &mut index, &c.labels).width(POPUP_WIDTH));
            });
            if let Some(id) = c.ids.get(index).filter(|_| index != c.index) {
                cx.app.queue(Action::SetParam {
                    node: camera,
                    param: c.param.into(),
                    value: Some(ParamValue::Enum((*id).into())),
                    drag: None,
                });
            }
        }
    }

    fn folder_row(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        let folder = self.folder(cx);
        let text = folder
            .as_ref()
            .map_or("No folder chosen".to_string(), |p| p.display().to_string());
        row(ui, FOLDER_ROW, |ui| {
            ui.add(egui::Label::new(TextRole::Label.rich(&text).color(t.text)).truncate());
        });
        if ui.add(Button::new(CHOOSE_FOLDER_LABEL)).clicked() {
            let start = folder
                .filter(|p| p.is_dir())
                .or_else(home_dir)
                .unwrap_or_else(|| PathBuf::from("/"));
            cx.open_file_browser(
                FOLDER_TAG,
                FileBrowser::choose_folder(start).with_title("Render: choose a folder"),
            );
        }
    }

    /// The Render button (enabled once there is a folder) and the last written file.
    fn render_row(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, camera: NodeId) -> bool {
        let folder = self.folder(cx);
        let mut started = false;
        ui.add_space(4.0);
        let r = ui.add_enabled(
            folder.is_some(),
            Button::primary(RENDER_LABEL).min_width(96.0),
        );
        if r.clicked()
            && let Some(dir) = &folder
        {
            cx.app.queue(render_request(camera, dir));
            started = true;
        }
        if let Some(p) = &cx.app.last_written {
            note(ui, &format!("Last file: {}", p.display()));
        }
        started
    }

    /// The chosen camera's choices as `{param: option id}`, for the probe.
    fn choice_ids(&self, cx: &AppCtx<'_>) -> serde_json::Value {
        let app = &cx.app;
        let node = self
            .camera
            .and_then(|c| app.doc.project.graph.nodes.get(&c));
        let Some((node, spec)) = node.and_then(|n| Some((n, app.registry().spec(&n.type_id)?)))
        else {
            return serde_json::Value::Null;
        };
        choices(spec, &node.params)
            .into_iter()
            .map(|c| (c.param.to_string(), json!(c.ids.get(c.index))))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    fn probe(&self, cx: &mut AppCtx<'_>) {
        let cams = cameras(&cx.app.doc.project.graph, cx.app.registry());
        let folder = self.folder(cx).map(|p| p.display().to_string());
        let value = json!({
            "open": self.open,
            "cameras": cams.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            "camera": self.camera.map(|n| n.0),
            "choices": self.choice_ids(cx),
            "folder": folder,
            "last_file": cx.app.last_written.as_ref().map(|p| p.display().to_string()),
        });
        cx.ext.get_or_default::<ScriptProbes>().set(PANE, value);
    }

    fn window(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let window = DialogWindow {
            title: TITLE,
            pane: PANE,
            width: WINDOW_WIDTH,
            max_height: WINDOW_MAX_HEIGHT,
            close_on_escape: true,
            centred: false,
        };
        let mut started = false;
        let r = window.show(ctx, |ui| started = self.body(ui, cx));
        if r.closed || started {
            self.open = false;
        }
    }
}

impl Panel for RenderSheet {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the window floats over every slot.
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.take_actions(cx);
        self.take_folder_choice(cx);
        if self.open {
            self.window(ctx, cx);
        }
        self.probe(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeDoc;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn graph_with(types: &[(&str, Option<&str>)]) -> GraphDoc {
        let mut g = GraphDoc::default();
        for (i, (t, label)) in types.iter().enumerate() {
            let mut n = NodeDoc::new(t);
            n.label = label.map(str::to_string);
            g.nodes.insert(NodeId(i as u64), n);
        }
        g
    }

    #[test]
    fn add_camera_view_wires_the_shown_height_and_its_colour_in_one_step() {
        use terrane_app_core::state::document::Document;
        let reg = registry();
        let mut doc = Document::default();
        let g = &mut doc.project.graph;
        for (i, t) in ["basic.noise", "color.palette_map"].iter().enumerate() {
            let mut n = NodeDoc::new(t);
            n.pos = [i as f32 * 200.0, 40.0];
            g.nodes.insert(NodeId(i as u64), n);
        }
        g.next_id = 2;
        g.edges.push(Edge {
            from: PortRef::new(NodeId(0), "height"),
            to: PortRef::new(NodeId(1), "value"),
            slot: 0,
        });
        let shown = PortRef::new(NodeId(0), "height");
        let tx = add_camera(&doc.project.graph, &reg, &shown).expect("a height is shown");
        assert_eq!(tx.label, ADD_CAMERA_LABEL);
        tx.apply(&mut doc).expect("applies");
        let g = &doc.project.graph;
        let cam = g.nodes.get(&NodeId(2)).expect("the camera");
        assert_eq!(cam.type_id, CAMERA_TYPE);
        assert_eq!(cam.pos, [200.0 + CAMERA_GAP_X, 40.0]);
        assert_eq!(
            cam.params.get("camera_from"),
            Some(&ParamValue::Enum("view".into()))
        );
        let into = |port: &str| {
            g.edges
                .iter()
                .find(|e| e.to == PortRef::new(NodeId(2), port))
                .map(|e| e.from.clone())
        };
        assert_eq!(into("height"), Some(shown));
        assert_eq!(into("color"), Some(PortRef::new(NodeId(1), "color")));
        // nothing shown: no camera
        let empty = GraphDoc::default();
        assert!(add_camera(&empty, &reg, &PortRef::new(NodeId(0), "height")).is_none());
    }

    #[test]
    fn lists_only_cameras_and_tells_equal_labels_apart() {
        let g = graph_with(&[
            ("basic.noise", None),
            (CAMERA_TYPE, None),
            (CAMERA_TYPE, Some("Fog View")),
            (CAMERA_TYPE, None),
        ]);
        let cams = cameras(&g, &registry());
        let labels: Vec<&str> = cams.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Camera View (node 1)", "Fog View", "Camera View (node 3)"]
        );
    }

    #[test]
    fn keeps_the_current_camera_then_the_selection_then_the_first() {
        let cams = [1, 4].map(|n| CameraEntry {
            node: NodeId(n),
            label: String::new(),
        });
        assert_eq!(
            pick_camera(&cams, Some(NodeId(4)), Some(NodeId(1))),
            Some(NodeId(4))
        );
        assert_eq!(
            pick_camera(&cams, Some(NodeId(9)), Some(NodeId(4))),
            Some(NodeId(4))
        );
        assert_eq!(pick_camera(&cams, None, Some(NodeId(2))), Some(NodeId(1)));
        assert_eq!(pick_camera(&[], None, Some(NodeId(1))), None);
    }

    #[test]
    fn the_default_folder_is_the_saved_project_folder() {
        let dir = std::env::temp_dir();
        assert_eq!(
            default_folder(Some(&dir.join("a.terrane"))),
            Some(dir.clone())
        );
        assert_eq!(default_folder(None), None);
        assert_eq!(
            default_folder(Some(Path::new("/no/such/folder/a.terrane"))),
            None
        );
    }

    #[test]
    fn the_request_runs_the_camera_render_into_the_folder() {
        let a = render_request(NodeId(7), Path::new("/out"));
        assert!(matches!(
            a,
            Action::RunNodeAction { node: NodeId(7), ref action, out_dir: Some(ref d) }
                if action == RENDER_ACTION && d == Path::new("/out")
        ));
    }

    #[test]
    fn size_and_choices_follow_the_node_params() {
        let r = registry();
        let spec = r.spec(CAMERA_TYPE).expect("the render pack is registered");
        assert!(spec.action(RENDER_ACTION).is_some(), "the action exists");
        let stored = Params::new()
            .with("width", ParamValue::Int(960))
            .with("passes", ParamValue::Enum("all".into()));
        let size = size_text(spec, &stored).expect("a size");
        assert!(size.starts_with("960 x "), "{size}");
        let c = choices(spec, &stored);
        let params: Vec<&str> = c.iter().map(|c| c.param).collect();
        assert_eq!(params, CHOICE_PARAMS);
        let passes = &c[1];
        assert_eq!(passes.ids[passes.index], "all");
        assert_eq!(passes.labels[passes.index], "All Passes");
    }
}
