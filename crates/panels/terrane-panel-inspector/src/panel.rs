//! The inspector panel (plan 4 "Inspector tabs"): the Node tab (one node, several nodes, or the
//! document's properties when nothing is selected), and the Build and View tabs, which other
//! packages fill through [`InspectorTabs`]. Owner: A5.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{ScrollArea, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_core::data::ResourceId;
use terrane_core::graph::NodeId;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::input_histogram::InputHistograms;
use crate::param_ui::{PaintInfo, PaletteChoice, Request};
use crate::presets_menu::PresetsMenu;
use crate::sea_view::SeaView;
use crate::thumbs::{OutputColors, ThumbCache};

/// The panel id (the core's inspector slot).
pub const PANEL_ID: PanelId = PanelId("inspector");

/// Tags of the in-app file browser this panel opens.
pub const FILE_TAG: &str = "inspector:file";
pub const ACTION_TAG: &str = "inspector:action";

/// The tabs of the inspector and their action ids (`window.node_tab` ...).
pub const TABS: [(&str, &str); 3] = [("node", "Node"), ("build", "Build"), ("view", "View")];

/// The body of a tab another package draws.
pub type TabUi = Box<dyn FnMut(&mut Ui, &mut AppCtx<'_>)>;

/// The Build and View tabs: the build package and the viewport put their tab bodies here
/// (`cx.ext.get_or_default::<InspectorTabs>().view = Some(Box::new(..))`). Until then the tab
/// shows an empty state.
#[derive(Default)]
pub struct InspectorTabs {
    pub build: Option<TabUi>,
    pub view: Option<TabUi>,
}

/// The inspector panel.
pub struct InspectorPanel {
    /// The value clipboard (Copy value / Paste value).
    pub(crate) clipboard: Option<String>,
    /// Row state by key (selected layer, selected path).
    pub(crate) memory: HashMap<String, usize>,
    pub(crate) thumbs: ThumbCache,
    /// The default display of output ports, for the thumbnails (set by the app).
    pub(crate) output_colors: Option<OutputColors>,
    /// A drag gesture is open (EndGesture when the pointer is released).
    pub(crate) gesture: bool,
    /// The file browser was opened for this node parameter.
    pub(crate) pending_file: Option<(NodeId, String)>,
    /// The folder browser was opened for this node action.
    pub(crate) pending_action: Option<(NodeId, String)>,
    /// The last folder chosen for a node action.
    pub(crate) last_folder: Option<PathBuf>,
    /// Paint layers read for the Paint widget, by resource and document revision.
    pub(crate) paint_cache: HashMap<ResourceId, (u64, Option<PaintInfo>)>,
    /// Built-in palettes (read once).
    pub(crate) builtin_palettes: Option<Vec<PaletteChoice>>,
    /// The input histogram of the selected range node (HL12).
    pub(crate) histograms: InputHistograms,
    /// The side view under the Sea level field.
    pub(crate) sea_view: SeaView,
    /// The preset menu and its sheets (HL2).
    pub(crate) presets: PresetsMenu,
    /// What the last frame showed, for scripts.
    pub(crate) probe: Value,
}

impl Default for InspectorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorPanel {
    pub fn new() -> Self {
        Self {
            clipboard: None,
            memory: HashMap::new(),
            thumbs: ThumbCache::new(),
            output_colors: None,
            gesture: false,
            pending_file: None,
            pending_action: None,
            last_folder: None,
            paint_cache: HashMap::new(),
            builtin_palettes: None,
            histograms: InputHistograms::default(),
            sea_view: SeaView::default(),
            presets: PresetsMenu::new(),
            probe: Value::Null,
        }
    }

    /// Draw the output thumbnails with the ports' default display (the viewport's colours).
    pub fn with_output_colors(mut self, colors: OutputColors) -> Self {
        self.output_colors = Some(colors);
        self
    }

    /// The value clipboard.
    pub fn clipboard(&self) -> Option<&str> {
        self.clipboard.as_deref()
    }

    /// What the last frame showed (the same JSON scripts read under `/panels/inspector`).
    pub fn probe(&self) -> &Value {
        &self.probe
    }

    /// Handle what rows asked for.
    pub(crate) fn handle_requests(
        &mut self,
        ui: &Ui,
        cx: &mut AppCtx<'_>,
        node: Option<NodeId>,
        reqs: Vec<Request>,
    ) {
        for r in reqs {
            match r {
                Request::Copy(text) => {
                    ui.ctx().copy_text(text.clone());
                    self.clipboard = Some(text);
                }
                Request::Tool(t) => {
                    if let Some(n) = node {
                        cx.app.queue(Action::Select(vec![n]));
                    }
                    cx.app.queue(Action::Tool(t));
                }
                Request::SelectNode(n) => cx.app.queue(Action::Select(vec![n])),
                Request::ChooseFile {
                    param,
                    filters,
                    current,
                } => {
                    let Some(n) = node else { continue };
                    let start = PathBuf::from(&current)
                        .parent()
                        .filter(|p| p.is_dir())
                        .map(PathBuf::from)
                        .or_else(|| self.doc_dir(cx))
                        .or_else(home_dir)
                        .unwrap_or_else(|| PathBuf::from("/"));
                    let exts: Vec<String> = filters
                        .iter()
                        .map(|f| {
                            f.trim_start_matches("*.")
                                .trim_start_matches('.')
                                .to_string()
                        })
                        .filter(|f| !f.is_empty())
                        .collect();
                    let mut b = FileBrowser::open_file(start).with_title("Choose file");
                    if !exts.is_empty() {
                        let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
                        b = b.with_filter(FileFilter::new("Supported files", &refs));
                    }
                    cx.open_file_browser(FILE_TAG, b);
                    self.pending_file = Some((n, param));
                }
            }
        }
    }

    /// The document's folder.
    pub(crate) fn doc_dir(&self, cx: &AppCtx<'_>) -> Option<PathBuf> {
        cx.app
            .doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|p| p.is_dir())
            .map(PathBuf::from)
    }

    /// Answers of the file browser.
    fn poll_files(&mut self, cx: &mut AppCtx<'_>) {
        if let Some(choice) = cx.take_file_choice(FILE_TAG)
            && let Some((node, param)) = self.pending_file.take()
            && let Some(c) = choice
        {
            cx.app.queue(Action::SetParam {
                node,
                param,
                value: Some(terrane_core::params::ParamValue::FilePath(
                    c.path.display().to_string(),
                )),
                drag: None,
            });
        }
        if let Some(choice) = cx.take_file_choice(ACTION_TAG)
            && let Some((node, action)) = self.pending_action.take()
            && let Some(c) = choice
        {
            self.last_folder = Some(c.path.clone());
            cx.app.queue(Action::RunNodeAction {
                node,
                action,
                out_dir: Some(c.path),
            });
        }
    }

    fn tab_strip(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let labels: Vec<&str> = TABS.iter().map(|t| t.1).collect();
        let cur = TABS
            .iter()
            .position(|t| t.0 == cx.app.ui.inspector_tab)
            .unwrap_or(0);
        let mut idx = cur;
        ui.add(Segmented::new("Inspector", &mut idx, &labels));
        if idx != cur {
            cx.app.ui.inspector_tab = TABS[idx].0;
        }
    }

    fn hooked_tab(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, build: bool) {
        let mut hook = {
            let tabs = cx.ext.get_or_default::<InspectorTabs>();
            if build {
                tabs.build.take()
            } else {
                tabs.view.take()
            }
        };
        match hook.as_mut() {
            Some(f) => f(ui, cx),
            None => {
                let (title, msg) = if build {
                    ("Build", "Builds are not available yet.")
                } else {
                    ("View", "View options are not available yet.")
                };
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    let _ = EmptyState::new(Icon::Sliders, title, msg).show(ui);
                });
            }
        }
        if let Some(h) = hook {
            let tabs = cx.ext.get_or_default::<InspectorTabs>();
            let slot = if build {
                &mut tabs.build
            } else {
                &mut tabs.view
            };
            if slot.is_none() {
                *slot = Some(h);
            }
        }
    }
}

impl Panel for InspectorPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Inspector"
    }
    fn slot(&self) -> Slot {
        Slot::Inspector
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        self.poll_files(cx);
        self.tab_strip(ui, cx);
        ui.add_space(8.0);
        let tab = cx.app.ui.inspector_tab;
        let mut probe = json!({ "tab": tab });
        match tab {
            "build" => self.hooked_tab(ui, cx, true),
            "view" => self.hooked_tab(ui, cx, false),
            _ => {
                ScrollArea::vertical()
                    .id_salt("inspector-node-tab")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let p = self.node_tab(ui, cx);
                        if let (Some(o), Value::Object(m)) = (probe.as_object_mut(), p) {
                            o.extend(m);
                        }
                    });
            }
        }
        self.preset_sheets(ui.ctx(), cx);
        // a drag ends when the pointer is released
        if self.gesture && !ui.input(|i| i.pointer.any_down()) {
            self.gesture = false;
            cx.app.queue(Action::EndGesture);
        }
        if let Some(o) = probe.as_object_mut() {
            o.insert("clipboard".into(), json!(self.clipboard.is_some()));
            o.insert("gesture".into(), json!(self.gesture));
        }
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set("inspector", probe.clone());
        self.probe = probe;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_panel_is_empty_and_in_the_inspector_slot() {
        let p = InspectorPanel::new();
        assert!(p.clipboard().is_none());
        assert!(p.probe().is_null());
        assert_eq!(p.id(), PANEL_ID);
        assert_eq!(p.slot(), Slot::Inspector);
        assert_eq!(TABS.map(|t| t.0), ["node", "build", "view"]);
        let tabs = InspectorTabs::default();
        assert!(tabs.build.is_none() && tabs.view.is_none());
    }
}
