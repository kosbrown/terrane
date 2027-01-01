//! The Action enum (plan 2.8, section 4). Owner: A1.
//!
//! One enum for menus, toolbar, shortcuts, the command palette and scripts. Every action has a
//! stable id (`"edit.undo"`, `"graph.set_param"`) and an entry in [`ACTIONS`] with its label and
//! menu. [`Action::from_id`] builds an action from an id and JSON arguments (the `action` step of
//! scripts). The enum is complete from the start; the dispatcher (`dispatch.rs`) answers
//! "not available" for actions whose feature has not landed. Panels add behaviour with
//! [`Action::Panel`] and a type that implements [`PanelAction`].

use std::any::Any;
use std::fmt;
use std::path::PathBuf;

use serde_json::Value;
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::params::{ParamKind, ParamValue};

use crate::dispatch::Outcome;
use crate::edits::Transaction;
use crate::generate::GenKind;
use crate::import::ImportInto;
use crate::map_style::MapStyleKind;
use crate::map_style::export::{ExportSettings, ImageFormat};
use crate::panel::PanelId;
use crate::state::AppState;
use crate::state::prefs::Prefs;
use crate::wiring::Choice;

/// Menus of the in-window menu bar (plan 4), plus `Hidden` for actions that have no menu item
/// (they take arguments, or are gestures).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Menu {
    File,
    Edit,
    View,
    Graph,
    Terrain,
    Build,
    Window,
    Help,
    Hidden,
}

impl Menu {
    /// The menus in menu-bar order.
    pub const BAR: [Menu; 8] = [
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Graph,
        Menu::Terrain,
        Menu::Build,
        Menu::Window,
        Menu::Help,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::View => "View",
            Menu::Graph => "Graph",
            Menu::Terrain => "Terrain",
            Menu::Build => "Build",
            Menu::Window => "Window",
            Menu::Help => "Help",
            Menu::Hidden => "",
        }
    }
}

/// Static facts of one action id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionInfo {
    pub id: &'static str,
    /// Menu and palette label (sentence case; "..." when it opens a dialog or sheet).
    pub label: &'static str,
    pub menu: Menu,
    /// One line for the command palette and tooltips.
    pub help: &'static str,
    /// Needs arguments: not in menus or the palette, only from code and scripts.
    pub args: bool,
}

const fn a(id: &'static str, label: &'static str, menu: Menu, help: &'static str) -> ActionInfo {
    ActionInfo {
        id,
        label,
        menu,
        help,
        args: false,
    }
}

const fn x(id: &'static str, label: &'static str, help: &'static str) -> ActionInfo {
    ActionInfo {
        id,
        label,
        menu: Menu::Hidden,
        help,
        args: true,
    }
}

use Menu::{
    Build as B, Edit as E, File as F, Graph as G, Help as H, Terrain as T, View as V, Window as W,
};

/// Every action id, in menu order.
pub const ACTIONS: &[ActionInfo] = &[
    a("file.new", "New", F, "Start a new document."),
    a(
        "file.new_window",
        "New window",
        F,
        "Open another window (a new process).",
    ),
    a("file.open", "Open...", F, "Open a .terrane document."),
    x(
        "file.open_path",
        "Open file",
        "Open the document at a path.",
    ),
    x(
        "file.open_recent",
        "Open recent",
        "Open a recent document by its place in the list.",
    ),
    a("file.save", "Save", F, "Save the document."),
    a(
        "file.save_as",
        "Save as...",
        F,
        "Save the document under a new name.",
    ),
    x("file.save_to", "Save to", "Save the document to a path."),
    a("file.revert", "Revert", F, "Throw away unsaved changes."),
    a(
        "file.import",
        "Import heightmap...",
        F,
        "Make a terrain from a height image or a mesh.",
    ),
    x(
        "file.import_path",
        "Import file",
        "Import the file at a path: `into` is new, add or ask.",
    ),
    a(
        "file.generate",
        "Generate heightmap...",
        F,
        "Make a terrain without a height image: hills, mountains, dunes or an island.",
    ),
    x(
        "file.generate_heightmap",
        "Generate heightmap",
        "Generate at once: `kind`, optional `seed`, `width`, `depth`, `height` and `node` (an Import node to replace).",
    ),
    x(
        "file.save_heightmap",
        "Save as heightmap...",
        "Save the generated height as a 16-bit PNG.",
    ),
    x(
        "file.save_heightmap_to",
        "Save heightmap to",
        "Save the generated height as a 16-bit PNG at a path.",
    ),
    a("file.export", "Export...", F, "Export the viewed output."),
    a(
        "file.export_color_image",
        "Export color image...",
        F,
        "Save the color output as one image file.",
    ),
    x(
        "file.export_color_image_to",
        "Export color image",
        "Export the color image at once: `path`, optional `size`, `format`, `relief` and `waves`.",
    ),
    a(
        "file.live_link",
        "Live link to Blender...",
        F,
        "Send the viewed height and colour to Blender on each update.",
    ),
    x("file.recover", "Recover", "Open an autosave."),
    a("file.close", "Close", F, "Close the document."),
    a("file.quit", "Quit", F, "Quit Terrane."),
    a("edit.undo", "Undo", E, "Undo the last change."),
    a("edit.redo", "Redo", E, "Redo the last undone change."),
    a("edit.cut", "Cut", E, "Cut the selected nodes."),
    a("edit.copy", "Copy", E, "Copy the selected nodes."),
    a("edit.paste", "Paste", E, "Paste nodes."),
    a(
        "edit.duplicate",
        "Duplicate",
        E,
        "Duplicate the selected nodes.",
    ),
    a("edit.delete", "Delete", E, "Delete the selected nodes."),
    a("edit.select_all", "Select all", E, "Select every node."),
    a(
        "edit.escape",
        "Deselect",
        E,
        "Clear the selection or close a pop-up.",
    ),
    a("edit.settings", "Settings...", E, "Open the settings."),
    x("edit.set_prefs", "Change settings", "Replace the settings."),
    x("edit.apply", "Apply edits", "Apply a transaction (panels)."),
    a("view.sidebar", "Sidebar", V, "Show or hide the sidebar."),
    a(
        "view.inspector",
        "Inspector",
        V,
        "Show or hide the inspector.",
    ),
    a(
        "view.graph_panel",
        "Show graph panel",
        V,
        "Show or hide the node graph below the 3D view.",
    ),
    a(
        "view.maximize_viewport",
        "Maximize viewport",
        V,
        "Let the 3D view fill the centre, or restore the sizes.",
    ),
    a(
        "view.maximize_graph",
        "Maximize graph",
        V,
        "Let the node graph fill the centre, or restore the sizes.",
    ),
    a(
        "view.minimap",
        "Mini map",
        V,
        "Show or hide the mini map of the node graph.",
    ),
    a(
        "view.reset_layout",
        "Reset layout",
        V,
        "Default panel sizes, with every panel shown.",
    ),
    a("view.graph", "Graph", V, "Show the graph editor."),
    a("view.stack", "Stack", V, "Show the stack editor."),
    a("view.zoom_in", "Zoom in", V, "Make the interface larger."),
    a(
        "view.zoom_out",
        "Zoom out",
        V,
        "Make the interface smaller.",
    ),
    a(
        "view.zoom_reset",
        "Actual size",
        V,
        "Interface scale 100 %.",
    ),
    a(
        "view.theme",
        "Switch theme",
        V,
        "Switch between dark and light.",
    ),
    a(
        "view.frame",
        "Frame",
        V,
        "Frame the selection in the focused pane.",
    ),
    a("view.top", "Top view", V, "Look straight down."),
    a(
        "view.projection",
        "Perspective",
        V,
        "Switch between isometric and perspective.",
    ),
    a("view.globe", "Globe", V, "Wrap the terrain onto a globe."),
    x(
        "view.camera_preset",
        "Camera preset",
        "Set a camera preset by number.",
    ),
    a(
        "view.layer_shape",
        "Shape layer",
        V,
        "Show the heights as 3D relief, or flat.",
    ),
    a(
        "view.layer_color",
        "Color layer",
        V,
        "Drape the output's colour on the terrain.",
    ),
    a(
        "view.layer_light",
        "Light layer",
        V,
        "Light the terrain with the sun, the sky, AO and shadows.",
    ),
    a(
        "view.layer_water",
        "Water layer",
        V,
        "Show the water surface on the terrain.",
    ),
    a(
        "view.layer_points",
        "Points and curves layer",
        V,
        "Show viewed points as discs and paths as lines.",
    ),
    a(
        "view.layer_mask",
        "Mask overlay",
        V,
        "Draw a viewed mask over the terrain.",
    ),
    a(
        "view.layer_contours",
        "Contour overlay",
        V,
        "Draw contour lines on the terrain.",
    ),
    a(
        "view.next_pane",
        "Next pane",
        V,
        "Move focus to the next pane.",
    ),
    a(
        "view.prev_pane",
        "Previous pane",
        V,
        "Move focus to the previous pane.",
    ),
    a("graph.add_node", "Add node...", G, "Open the node library."),
    x("graph.insert", "Insert node", "Insert a node of a type."),
    a("graph.quick_add", "Quick add", G, "Add a node by name."),
    a("graph.tidy", "Tidy layout", G, "Arrange the nodes."),
    a(
        "graph.add_frame",
        "Add frame",
        G,
        "Put a frame around the selection.",
    ),
    a(
        "graph.add_missing",
        "Add missing nodes",
        G,
        "Adds and connects the nodes that the selected node needs.",
    ),
    a(
        "graph.auto_connect",
        crate::wiring::AUTO_CONNECT,
        G,
        "Connects open inputs and repairs wrong wires: of the selected nodes, or of all nodes.",
    ),
    a(
        "graph.failure",
        crate::failure::TITLE,
        G,
        "Explain why the selected node has no result.",
    ),
    a(
        "graph.bypass",
        "Bypass",
        G,
        "Pass the primary input through.",
    ),
    a(
        "graph.pin",
        "Pin preview",
        G,
        "Lock the preview to the selected node.",
    ),
    x(
        "graph.view_node",
        "View node",
        "Show a node's output in the viewport.",
    ),
    a(
        "graph.reset",
        "Reset parameters",
        G,
        "Set every parameter to its default.",
    ),
    a(
        "graph.help",
        "Node help",
        G,
        "Show the help page of the selected node.",
    ),
    x("graph.select", "Select", "Select nodes."),
    x("graph.set_param", "Set parameter", "Change one parameter."),
    x(
        "graph.end_gesture",
        "End gesture",
        "End a drag (one undo step).",
    ),
    x("graph.connect", "Connect", "Connect an output to an input."),
    x(
        "graph.combine",
        "Combine",
        "Connect an output to an input and keep the source that is there.",
    ),
    x("graph.disconnect", "Disconnect", "Remove a wire."),
    x(
        "graph.connect_types",
        "Connect node types",
        "Connect the first nodes of two types (the tutorial's Do it for me).",
    ),
    x("graph.move", "Move nodes", "Move nodes on the canvas."),
    x("graph.delete_nodes", "Delete nodes", "Delete nodes by id."),
    x(
        "graph.set_resolution",
        "Set resolution",
        "Per-node resolution override.",
    ),
    x("graph.run_action", "Run node action", "Run a node action."),
    a(
        "tool.navigate",
        "Navigate",
        T,
        "Orbit, pan and zoom the viewport.",
    ),
    a(
        "tool.move",
        "Move",
        T,
        "Move the selected node's transform.",
    ),
    a("tool.rotate", "Rotate", T, "Rotate with the Move tool."),
    a("tool.scale", "Scale", T, "Scale with the Move tool."),
    a("tool.path", "Path", T, "Edit path knots."),
    a("tool.paint", "Paint", T, "Paint strokes on the terrain."),
    a("tool.region", "Region", T, "Draw a region."),
    a(
        "tool.places",
        "Places",
        T,
        "Add, move and delete villages, towns and cities.",
    ),
    a(
        "terrain.reference",
        "Reference overlay...",
        T,
        "Show a reference image.",
    ),
    a(
        "terrain.variations",
        "Variations...",
        T,
        "Try eight variations.",
    ),
    a("terrain.render", "Render...", T, "Render an image."),
    a(
        "terrain.map_style_natural",
        "Natural map style",
        T,
        "Color the map with green land, relief shade, a dark sea and bright lakes.",
    ),
    a(
        "terrain.map_style_old_map",
        "Old map style",
        T,
        "Color the map with sepia land on old paper and ink lines.",
    ),
    a(
        "terrain.map_style_inverse_grey",
        "Inverse grey map style",
        T,
        "Color the map with dark grey land and light grey water.",
    ),
    x(
        "terrain.preview_res",
        "Preview resolution",
        "Cap of the preview ladder.",
    ),
    a(
        "build.build",
        "Build",
        B,
        "Build with the selected profile.",
    ),
    a("build.cancel", "Cancel build", B, "Stop the running build."),
    a("build.plan", "Plan", B, "Estimate time, memory and disk."),
    a(
        "build.open_folder",
        "Open output folder",
        B,
        "Show the build output.",
    ),
    a(
        "window.command_palette",
        "Command palette",
        W,
        "Run any command by name.",
    ),
    a(
        "window.library_search",
        "Search library",
        W,
        "Search the node library.",
    ),
    a("window.nodes", "Nodes", W, "Sidebar: node library."),
    x("library.filter", "Filter", "Filter the node list."),
    a("window.templates", "Templates", W, "Sidebar: templates."),
    a("window.colors", "Colors", W, "Sidebar: colour library."),
    a("window.outline", "Outline", W, "Sidebar: node list."),
    a("window.node_tab", "Node", W, "Inspector: node."),
    a("window.build_tab", "Build", W, "Inspector: build."),
    a("window.view_tab", "View", W, "Inspector: view."),
    a(
        "help.node_reference",
        "Node guide",
        H,
        "What each node does and how to connect it.",
    ),
    a("help.shortcuts", "Keyboard shortcuts", H, "Every key."),
    a(
        "help.graph_hints",
        "Graph hints",
        H,
        "Show tips and suggestions on the graph.",
    ),
    a(
        "help.debug_mode",
        "Debug mode",
        H,
        "Show times, memory and errors, and write a log file.",
    ),
    a(
        "help.tutorials",
        "Tutorials...",
        H,
        "Short lessons that show the main steps.",
    ),
    x(
        "help.start_lesson",
        "Start lesson",
        "Start a tutorial lesson: `lesson` (its id), optional `from_start`.",
    ),
    x(
        "help.tour",
        "Tour of all nodes",
        "Start the tour of all nodes where it stopped, or at the node `type_id` (optional).",
    ),
    x(
        "tutorial.next",
        "Next step",
        "Go to the next step of the lesson.",
    ),
    x(
        "tutorial.back",
        "Previous step",
        "Go back one step of the lesson.",
    ),
    x("tutorial.skip", "Skip step", "Pass the step of the lesson."),
    x(
        "tutorial.close",
        "Close tutorial",
        "Close the lesson; it can resume later.",
    ),
    a("help.welcome", "Welcome", H, "Show the Welcome sheet."),
    a(
        "help.check_updates",
        "Check for updates",
        H,
        "Asks GitHub for the newest version. Nothing about your projects is sent.",
    ),
    a("help.about", "About Terrane", H, "Version and licences."),
    x("panel", "Panel action", "An action of a panel."),
];

/// The info of an id.
pub fn info(id: &str) -> Option<&'static ActionInfo> {
    ACTIONS.iter().find(|i| i.id == id)
}

fn de<T: serde::de::DeserializeOwned>(id: &str, v: Value, what: &str) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("action `{id}`: bad `{what}`: {e}"))
}

/// A port of a node type, `{"type": "basic.noise", "port": "height"}` (`graph.connect_types`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypePort {
    #[serde(rename = "type")]
    pub type_id: String,
    pub port: String,
}

/// Viewport tools (plan 4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Navigate,
    Move,
    Path,
    Paint,
    Region,
    /// Villages, towns and cities by hand (Settlements).
    Places,
}

/// Whether the tool Places can edit a setting of this kind: a table with these columns.
pub fn is_places_table(k: &ParamKind) -> bool {
    let ParamKind::Table { columns, .. } = k else {
        return false;
    };
    let has = |id: &str| columns.iter().any(|c| c.id == id);
    ["x", "y", "kind", "people"].into_iter().all(has)
}

impl Tool {
    pub const fn label(self) -> &'static str {
        match self {
            Tool::Navigate => "Navigate",
            Tool::Move => "Move",
            Tool::Path => "Path",
            Tool::Paint => "Paint",
            Tool::Region => "Region",
            // Words: docs/dev/v127/approve.md
            Tool::Places => "Places",
        }
    }
}

/// Sub-mode of the Move tool (W, E, R).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MoveMode {
    #[default]
    Translate,
    Rotate,
    Scale,
}

/// The layers of the viewport (M4 viewport layers): each one is switched on and off on its own,
/// and they combine. The viewport keeps their state in its view options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewLayer {
    /// The heights as 3D relief (off: flat).
    Shape,
    /// The paired colour draped on the terrain.
    Color,
    /// Sun, sky, AO and shadow maps (off: even light).
    Light,
    /// The water surface.
    Water,
    /// Viewed points as discs and paths as draped lines.
    Points,
    /// A viewed mask drawn over the terrain.
    Mask,
    /// Contour lines on the terrain.
    Contours,
}

impl ViewLayer {
    /// Every layer in pop-over order (Alt+1 ... Alt+7).
    pub const ALL: [ViewLayer; 7] = [
        ViewLayer::Shape,
        ViewLayer::Color,
        ViewLayer::Light,
        ViewLayer::Water,
        ViewLayer::Points,
        ViewLayer::Mask,
        ViewLayer::Contours,
    ];

    /// The label of the layer's switch.
    pub const fn label(self) -> &'static str {
        match self {
            ViewLayer::Shape => "Shape",
            ViewLayer::Color => "Color",
            ViewLayer::Light => "Light",
            ViewLayer::Water => "Water",
            ViewLayer::Points => "Points and curves",
            ViewLayer::Mask => "Mask overlay",
            ViewLayer::Contours => "Contour overlay",
        }
    }

    /// The id of the action that switches the layer.
    pub const fn action_id(self) -> &'static str {
        match self {
            ViewLayer::Shape => "view.layer_shape",
            ViewLayer::Color => "view.layer_color",
            ViewLayer::Light => "view.layer_light",
            ViewLayer::Water => "view.layer_water",
            ViewLayer::Points => "view.layer_points",
            ViewLayer::Mask => "view.layer_mask",
            ViewLayer::Contours => "view.layer_contours",
        }
    }

    /// The key of the layer in the saved view options (`viewport.view`): `layers.<key>`, except
    /// Water, which is the older field `water`.
    pub const fn key(self) -> &'static str {
        match self {
            ViewLayer::Shape => "shape",
            ViewLayer::Color => "color",
            ViewLayer::Light => "light",
            ViewLayer::Water => "water",
            ViewLayer::Points => "points",
            ViewLayer::Mask => "mask",
            ViewLayer::Contours => "contours",
        }
    }

    /// Whether the layer is on in a new view: all but the two overlays.
    pub const fn on_by_default(self) -> bool {
        !matches!(self, ViewLayer::Mask | ViewLayer::Contours)
    }

    /// The layer whose action has this id.
    pub fn from_action_id(id: &str) -> Option<ViewLayer> {
        Self::ALL.into_iter().find(|l| l.action_id() == id)
    }
}

/// A button of the tutorial card as an action (scripts and keyboard users).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TutorialStep {
    Next,
    Back,
    Skip,
    Close,
}

/// Behaviour a panel adds without touching the enum (plan 2.8:
/// `Action::Panel(PanelId, Box<dyn PanelAction>)`).
///
/// The dispatcher first calls [`PanelAction::apply`] with the app state. If it returns `None`
/// the action is put into the panel's inbox; the panel takes it in its next frame with
/// `AppState::take_panel_actions` and downcasts it with [`PanelAction::into_any`].
pub trait PanelAction: fmt::Debug + Send {
    /// Label for messages ("Tidy layout").
    fn label(&self) -> String;
    /// Act on the app state directly; `None` = deliver to the panel.
    fn apply(&self, _state: &mut AppState) -> Option<Outcome> {
        None
    }
    /// For the panel's downcast.
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

/// The arguments of `file.generate_heightmap`: the kind, and the values that differ from the
/// sheet's defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct GenerateArgs {
    pub kind: GenKind,
    pub seed: Option<u64>,
    /// World width and depth in metres.
    pub size_m: Option<[f64; 2]>,
    /// The highest point in metres.
    pub high_m: Option<f64>,
    /// An Import node to replace; `None` makes a new document.
    pub node: Option<NodeId>,
}

impl GenerateArgs {
    /// Parse `{kind, seed?, width?, depth?, height?, node?}` (width and depth both or neither).
    pub fn from_json(args: &Value) -> Result<Self, String> {
        const ID: &str = "file.generate_heightmap";
        let kind_id = args
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("action `{ID}` needs the argument `kind`"))?;
        let kind = GenKind::parse(kind_id).ok_or_else(|| {
            let ids: Vec<&str> = GenKind::ALL.iter().map(|k| k.id()).collect();
            format!("action `{ID}`: `kind` must be one of {}", ids.join(", "))
        })?;
        let number = |k: &str| -> Result<Option<f64>, String> {
            match args.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_f64()
                    .map(Some)
                    .ok_or_else(|| format!("action `{ID}`: `{k}` must be a number")),
            }
        };
        let whole = |k: &str| -> Result<Option<u64>, String> {
            match args.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_u64()
                    .map(Some)
                    .ok_or_else(|| format!("action `{ID}`: `{k}` must be a whole number")),
            }
        };
        let size_m = match (number("width")?, number("depth")?) {
            (Some(w), Some(d)) => Some([w, d]),
            (Some(w), None) => Some([w, w]),
            (None, Some(d)) => Some([d, d]),
            (None, None) => None,
        };
        Ok(Self {
            kind,
            seed: whole("seed")?,
            size_m,
            high_m: number("height")?,
            node: whole("node")?.map(NodeId),
        })
    }
}

/// The arguments of `file.export_color_image_to`: the file and the values that differ from the
/// sheet's defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportArgs {
    pub path: PathBuf,
    pub settings: ExportSettings,
}

impl ExportArgs {
    /// Parse `{path, size?, format?, relief?, waves?}`; without `format` the path's extension
    /// names it (else PNG).
    pub fn from_json(args: &Value) -> Result<Self, String> {
        const ID: &str = "file.export_color_image_to";
        let path: PathBuf = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("action `{ID}` needs the argument `path`"))?
            .into();
        let mut settings = ExportSettings::default();
        match args.get("size") {
            None | Some(Value::Null) => {}
            Some(v) => {
                let size = v
                    .as_u64()
                    .and_then(|s| u32::try_from(s).ok())
                    .ok_or_else(|| format!("action `{ID}`: `size` must be a whole number"))?;
                settings.size_px = size;
            }
        }
        settings.format = match args.get("format").and_then(Value::as_str) {
            Some(f) => ImageFormat::parse(f).ok_or_else(|| {
                let ids: Vec<&str> = ImageFormat::ALL.iter().map(|f| f.id()).collect();
                format!("action `{ID}`: `format` must be one of {}", ids.join(", "))
            })?,
            None => ImageFormat::of_path(&path).unwrap_or_default(),
        };
        match args.get("relief") {
            None | Some(Value::Null) => {}
            Some(v) => {
                settings.relief = v
                    .as_bool()
                    .ok_or_else(|| format!("action `{ID}`: `relief` must be true or false"))?;
            }
        }
        match args.get("waves") {
            None | Some(Value::Null) => {}
            Some(v) => {
                settings.waves = v
                    .as_bool()
                    .ok_or_else(|| format!("action `{ID}`: `waves` must be true or false"))?;
            }
        }
        Ok(Self {
            path,
            settings: settings.clamped(),
        })
    }
}

/// Every command of the app.
#[derive(Debug)]
pub enum Action {
    // File
    New,
    NewWindow,
    OpenDialog,
    Open(PathBuf),
    OpenRecent(usize),
    Save,
    SaveAsDialog,
    SaveTo(PathBuf),
    Revert,
    Import,
    /// Import the file at `path` (the step after the Import heightmap dialog).
    ImportPath {
        path: PathBuf,
        into: ImportInto,
    },
    /// Open the Generate heightmap sheet for a new document.
    Generate,
    /// Generate at once (scripts): a new document, or in the place of an Import node.
    GenerateHeightmap(GenerateArgs),
    /// Open the browser of Save as heightmap.
    SaveHeightmap,
    /// Save the generated height as a 16-bit PNG at a path.
    SaveHeightmapTo(PathBuf),
    Export,
    /// Open the Export color image sheet.
    ExportColorImage,
    /// Export the color image at once (scripts, and the sheet's last step).
    ExportColorImageTo(ExportArgs),
    /// Open the Live link to Blender window (HL31).
    LiveLink,
    Recover(PathBuf),
    Close,
    Quit,
    // Edit
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    SelectAll,
    Escape,
    Settings,
    SetPrefs(Box<Prefs>),
    /// Apply a transaction (panels' document edits).
    Apply(Transaction),
    // View
    ToggleSidebar,
    ToggleInspector,
    /// Show or hide the graph panel (Ctrl+Alt+G).
    ToggleGraphPanel,
    /// Maximize the viewport, or restore (Ctrl+Alt+V).
    MaximizeViewport,
    /// Maximize the graph, or restore (Ctrl+Alt+E).
    MaximizeGraph,
    /// Show or hide the graph mini map (Ctrl+Alt+M).
    ToggleMinimap,
    /// Default sizes and every panel shown (Ctrl+Alt+0).
    ResetLayout,
    ShowGraph,
    ShowStack,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleTheme,
    Frame,
    TopView,
    ToggleProjection,
    /// Switch the viewport's Globe view on or off.
    ToggleGlobe,
    CameraPreset(u8),
    /// Switch a viewport layer on or off.
    ToggleLayer(ViewLayer),
    NextPane,
    PrevPane,
    // Graph
    AddNodeDialog,
    /// Insert a node of `type_id` at `pos` (canvas coordinates; `None` = next to the selection).
    InsertNode {
        type_id: String,
        pos: Option<[f32; 2]>,
    },
    /// `graph.insert` with `"add_missing": true`: the nodes that the new node needs come with it,
    /// in one undo step.
    InsertComplete {
        type_id: String,
        pos: Option<[f32; 2]>,
    },
    QuickAdd,
    /// Add and connect the nodes that the selected node needs, in one undo step
    /// ([`crate::wiring::Wiring::missing_plan`]).
    AddMissing,
    /// Connect the open inputs of the selected nodes (of all nodes without a selection) and
    /// repair their wrong wires, in one undo step ([`crate::wiring::Wiring::auto_connect`]).
    AutoConnect,
    Tidy,
    AddFrame,
    /// Open "Why it failed" at the card of the selected node.
    WhyFailed,
    ToggleBypass,
    PinPreview,
    ViewNode(NodeId),
    ResetParams,
    NodeHelp,
    Select(Vec<NodeId>),
    /// Change one parameter. With `drag` set, consecutive changes with the same key are one undo
    /// step and the preview runs in drag mode until [`Action::EndGesture`].
    SetParam {
        node: NodeId,
        param: String,
        value: Option<ParamValue>,
        drag: Option<String>,
    },
    EndGesture,
    Connect(Edge),
    /// Wire `from` to `to` as a drop on the graph does: a second source on an input that takes one
    /// wire combines with the first one ([`crate::wiring::combine_plan`]).
    Combine {
        from: PortRef,
        to: PortRef,
        /// The wire whose end the user moved here; it goes in the same undo step.
        moved: Option<Edge>,
        choice: Choice,
    },
    /// Wire `from` to `to` on the first (lowest id) node of each type, in one undo step. With
    /// `add_to` and no node of the `to` type, add one right of the `from` node first.
    ConnectTypes {
        from: TypePort,
        to: TypePort,
        add_to: bool,
    },
    Disconnect(Edge),
    MoveNodes {
        moves: Vec<(NodeId, [f32; 2])>,
        drag: Option<String>,
    },
    DeleteNodes(Vec<NodeId>),
    SetResolution {
        node: NodeId,
        res: Option<u32>,
    },
    /// Run a node action (`NodeSpec.actions`) on a worker; the result is applied as one undo step.
    RunNodeAction {
        node: NodeId,
        action: String,
        out_dir: Option<PathBuf>,
    },
    // Terrain
    Tool(Tool),
    MoveMode(MoveMode),
    ReferenceOverlay,
    Variations,
    Render,
    /// Give the colour Output a finished map look (one undo step).
    ApplyMapStyle(MapStyleKind),
    PreviewRes(u32),
    // Build
    Build,
    CancelBuild,
    BuildPlan,
    OpenBuildFolder,
    // Window
    CommandPalette,
    LibrarySearch,
    /// Set the filters of the node list from search words such as `map:3d in:mask` (argument
    /// `words`); no words take all filters away.
    LibraryFilter(String),
    SidebarTab(&'static str),
    InspectorTab(&'static str),
    // Help
    /// Open the Node guide, on the page of this node type when given (argument `type_id`).
    NodeReference(Option<String>),
    Shortcuts,
    /// Turn the graph hints on or off (pref `ui.graph_hints`).
    GraphHints,
    /// Turn debug mode on or off (pref `ui.debug_mode`).
    DebugMode,
    Welcome,
    /// Open the Tutorials window.
    Tutorials,
    /// Start the lesson with this id, where it stopped or (`from_start`) from step 1.
    StartLesson {
        lesson: String,
        from_start: bool,
    },
    /// Start the tour of all nodes: at the node of this type, or where it stopped.
    Tour(Option<String>),
    /// A button of the tutorial card.
    TutorialStep(TutorialStep),
    /// Ask GitHub for the newest version and show the answer.
    CheckUpdates,
    About,
    /// A panel's own action.
    Panel(PanelId, Box<dyn PanelAction>),
}

impl Action {
    /// The stable id of this action.
    pub fn id(&self) -> &'static str {
        use Action::*;
        match self {
            New => "file.new",
            NewWindow => "file.new_window",
            OpenDialog => "file.open",
            Open(_) => "file.open_path",
            OpenRecent(_) => "file.open_recent",
            Save => "file.save",
            SaveAsDialog => "file.save_as",
            SaveTo(_) => "file.save_to",
            Revert => "file.revert",
            Import => "file.import",
            ImportPath { .. } => "file.import_path",
            Generate => "file.generate",
            GenerateHeightmap(_) => "file.generate_heightmap",
            SaveHeightmap => "file.save_heightmap",
            SaveHeightmapTo(_) => "file.save_heightmap_to",
            Export => "file.export",
            ExportColorImage => "file.export_color_image",
            ExportColorImageTo(_) => "file.export_color_image_to",
            LiveLink => "file.live_link",
            Recover(_) => "file.recover",
            Close => "file.close",
            Quit => "file.quit",
            Undo => "edit.undo",
            Redo => "edit.redo",
            Cut => "edit.cut",
            Copy => "edit.copy",
            Paste => "edit.paste",
            Duplicate => "edit.duplicate",
            Delete => "edit.delete",
            SelectAll => "edit.select_all",
            Escape => "edit.escape",
            Settings => "edit.settings",
            SetPrefs(_) => "edit.set_prefs",
            Apply(_) => "edit.apply",
            ToggleSidebar => "view.sidebar",
            ToggleInspector => "view.inspector",
            ToggleGraphPanel => "view.graph_panel",
            MaximizeViewport => "view.maximize_viewport",
            MaximizeGraph => "view.maximize_graph",
            ToggleMinimap => "view.minimap",
            ResetLayout => "view.reset_layout",
            ShowGraph => "view.graph",
            ShowStack => "view.stack",
            ZoomIn => "view.zoom_in",
            ZoomOut => "view.zoom_out",
            ZoomReset => "view.zoom_reset",
            ToggleTheme => "view.theme",
            Frame => "view.frame",
            TopView => "view.top",
            ToggleProjection => "view.projection",
            ToggleGlobe => "view.globe",
            CameraPreset(_) => "view.camera_preset",
            ToggleLayer(l) => l.action_id(),
            NextPane => "view.next_pane",
            PrevPane => "view.prev_pane",
            AddNodeDialog => "graph.add_node",
            InsertNode { .. } | InsertComplete { .. } => "graph.insert",
            QuickAdd => "graph.quick_add",
            AddMissing => "graph.add_missing",
            AutoConnect => "graph.auto_connect",
            Tidy => "graph.tidy",
            AddFrame => "graph.add_frame",
            WhyFailed => "graph.failure",
            ToggleBypass => "graph.bypass",
            PinPreview => "graph.pin",
            ViewNode(_) => "graph.view_node",
            ResetParams => "graph.reset",
            NodeHelp => "graph.help",
            Select(_) => "graph.select",
            SetParam { .. } => "graph.set_param",
            EndGesture => "graph.end_gesture",
            Connect(_) => "graph.connect",
            Combine { .. } => "graph.combine",
            ConnectTypes { .. } => "graph.connect_types",
            Disconnect(_) => "graph.disconnect",
            MoveNodes { .. } => "graph.move",
            DeleteNodes(_) => "graph.delete_nodes",
            SetResolution { .. } => "graph.set_resolution",
            RunNodeAction { .. } => "graph.run_action",
            Tool(t) => match t {
                self::Tool::Navigate => "tool.navigate",
                self::Tool::Move => "tool.move",
                self::Tool::Path => "tool.path",
                self::Tool::Paint => "tool.paint",
                self::Tool::Region => "tool.region",
                self::Tool::Places => "tool.places",
            },
            MoveMode(m) => match m {
                self::MoveMode::Translate => "tool.move",
                self::MoveMode::Rotate => "tool.rotate",
                self::MoveMode::Scale => "tool.scale",
            },
            ReferenceOverlay => "terrain.reference",
            Variations => "terrain.variations",
            Render => "terrain.render",
            ApplyMapStyle(k) => k.action_id(),
            PreviewRes(_) => "terrain.preview_res",
            Build => "build.build",
            CancelBuild => "build.cancel",
            BuildPlan => "build.plan",
            OpenBuildFolder => "build.open_folder",
            CommandPalette => "window.command_palette",
            LibrarySearch => "window.library_search",
            LibraryFilter(_) => "library.filter",
            SidebarTab(t) => match *t {
                "templates" => "window.templates",
                "colors" => "window.colors",
                "outline" => "window.outline",
                _ => "window.nodes",
            },
            InspectorTab(t) => match *t {
                "build" => "window.build_tab",
                "view" => "window.view_tab",
                _ => "window.node_tab",
            },
            NodeReference(_) => "help.node_reference",
            Shortcuts => "help.shortcuts",
            GraphHints => "help.graph_hints",
            DebugMode => "help.debug_mode",
            Welcome => "help.welcome",
            Tutorials => "help.tutorials",
            StartLesson { .. } => "help.start_lesson",
            Tour(_) => "help.tour",
            TutorialStep(s) => match s {
                self::TutorialStep::Next => "tutorial.next",
                self::TutorialStep::Back => "tutorial.back",
                self::TutorialStep::Skip => "tutorial.skip",
                self::TutorialStep::Close => "tutorial.close",
            },
            CheckUpdates => "help.check_updates",
            About => "help.about",
            Panel(..) => "panel",
        }
    }

    /// The label for messages ("Undo", "Set parameter").
    pub fn label(&self) -> String {
        match self {
            Action::Panel(_, p) => p.label(),
            Action::Apply(t) => t.label.clone(),
            a => info(a.id())
                .map(|i| i.label)
                .unwrap_or("Action")
                .to_string(),
        }
    }

    /// Build an action from its id and JSON arguments (`null` or `{}` for none): the `action`
    /// step of scripts and the menus, palette and keymap (no arguments).
    pub fn from_id(id: &str, args: &Value) -> Result<Action, String> {
        use Action::*;
        let need = |k: &str| -> Result<&Value, String> {
            args.get(k)
                .ok_or_else(|| format!("action `{id}` needs the argument `{k}`"))
        };
        let node = |k: &str| -> Result<NodeId, String> {
            need(k)?
                .as_u64()
                .map(NodeId)
                .ok_or_else(|| format!("action `{id}`: `{k}` must be a node id"))
        };
        let string = |k: &str| -> Result<String, String> {
            need(k)?
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("action `{id}`: `{k}` must be text"))
        };
        let opt_string = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
        let parse = |k: &str| -> Result<Value, String> { need(k).cloned() };
        Ok(match id {
            "file.new" => New,
            "file.new_window" => NewWindow,
            "file.open" => OpenDialog,
            "file.open_path" => Open(string("path")?.into()),
            "file.open_recent" => OpenRecent(
                need("index")?
                    .as_u64()
                    .ok_or("action `file.open_recent`: `index` must be a number")?
                    as usize,
            ),
            "file.save" => Save,
            "file.save_as" => SaveAsDialog,
            "file.save_to" => SaveTo(string("path")?.into()),
            "file.revert" => Revert,
            "file.import" => Import,
            "file.import_path" => ImportPath {
                path: string("path")?.into(),
                into: match opt_string("into") {
                    None => ImportInto::Ask,
                    Some(i) => ImportInto::parse(&i)
                        .ok_or("action `file.import_path`: `into` must be new, add or ask")?,
                },
            },
            "file.generate" => Generate,
            "file.generate_heightmap" => GenerateHeightmap(GenerateArgs::from_json(args)?),
            "file.save_heightmap" => SaveHeightmap,
            "file.save_heightmap_to" => SaveHeightmapTo(string("path")?.into()),
            "file.export" => Export,
            "file.export_color_image" => ExportColorImage,
            "file.export_color_image_to" => ExportColorImageTo(ExportArgs::from_json(args)?),
            "file.live_link" => LiveLink,
            "file.recover" => Recover(string("path")?.into()),
            "file.close" => Close,
            "file.quit" => Quit,
            "edit.undo" => Undo,
            "edit.redo" => Redo,
            "edit.cut" => Cut,
            "edit.copy" => Copy,
            "edit.paste" => Paste,
            "edit.duplicate" => Duplicate,
            "edit.delete" => Delete,
            "edit.select_all" => SelectAll,
            "edit.escape" => Escape,
            "edit.settings" => Settings,
            "edit.set_prefs" => SetPrefs(Box::new(de(id, parse("prefs")?, "prefs")?)),
            "view.sidebar" => ToggleSidebar,
            "view.inspector" => ToggleInspector,
            "view.graph_panel" => ToggleGraphPanel,
            "view.maximize_viewport" => MaximizeViewport,
            "view.maximize_graph" => MaximizeGraph,
            "view.minimap" => ToggleMinimap,
            "view.reset_layout" => ResetLayout,
            "view.graph" => ShowGraph,
            "view.stack" => ShowStack,
            "view.zoom_in" => ZoomIn,
            "view.zoom_out" => ZoomOut,
            "view.zoom_reset" => ZoomReset,
            "view.theme" => ToggleTheme,
            "view.frame" => Frame,
            "view.top" => TopView,
            "view.projection" => ToggleProjection,
            "view.globe" => ToggleGlobe,
            "view.camera_preset" => CameraPreset(
                need("preset")?
                    .as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or("action `view.camera_preset`: `preset` must be 0 ... 9")?,
            ),
            "view.layer_shape" => ToggleLayer(ViewLayer::Shape),
            "view.layer_color" => ToggleLayer(ViewLayer::Color),
            "view.layer_light" => ToggleLayer(ViewLayer::Light),
            "view.layer_water" => ToggleLayer(ViewLayer::Water),
            "view.layer_points" => ToggleLayer(ViewLayer::Points),
            "view.layer_mask" => ToggleLayer(ViewLayer::Mask),
            "view.layer_contours" => ToggleLayer(ViewLayer::Contours),
            "view.next_pane" => NextPane,
            "view.prev_pane" => PrevPane,
            "graph.add_node" => AddNodeDialog,
            "graph.insert" => {
                let type_id = string("type_id")?;
                let pos = match args.get("pos") {
                    Some(v) if !v.is_null() => Some(de(id, v.clone(), "pos")?),
                    _ => None,
                };
                match args.get("add_missing") {
                    Some(v) if de::<bool>(id, v.clone(), "add_missing")? => {
                        InsertComplete { type_id, pos }
                    }
                    _ => InsertNode { type_id, pos },
                }
            }
            "graph.quick_add" => QuickAdd,
            "graph.add_missing" => AddMissing,
            "graph.auto_connect" => AutoConnect,
            "graph.tidy" => Tidy,
            "graph.add_frame" => AddFrame,
            "graph.failure" => WhyFailed,
            "graph.bypass" => ToggleBypass,
            "graph.pin" => PinPreview,
            "graph.view_node" => ViewNode(node("node")?),
            "graph.reset" => ResetParams,
            "graph.help" => NodeHelp,
            "graph.select" => Select(de(id, parse("nodes")?, "nodes")?),
            "graph.set_param" => SetParam {
                node: node("node")?,
                param: string("param")?,
                value: match args.get("value") {
                    Some(v) if !v.is_null() => Some(de(id, v.clone(), "value")?),
                    _ => None,
                },
                drag: opt_string("drag"),
            },
            "graph.end_gesture" => EndGesture,
            "graph.connect" => Connect(de(id, parse("edge")?, "edge")?),
            "graph.combine" => Combine {
                from: de(id, parse("from")?, "from")?,
                to: de(id, parse("to")?, "to")?,
                moved: match args.get("moved") {
                    Some(v) if !v.is_null() => Some(de(id, v.clone(), "moved")?),
                    _ => None,
                },
                choice: match args.get("choice").and_then(Value::as_str) {
                    None | Some("auto") => Choice::Auto,
                    Some("combine") => Choice::Combine,
                    Some("replace") => Choice::Replace,
                    Some(_) => {
                        return Err(format!(
                            "action `{id}`: `choice` must be auto, combine or replace"
                        ));
                    }
                },
            },
            "graph.connect_types" => ConnectTypes {
                from: de(id, parse("from")?, "from")?,
                to: de(id, parse("to")?, "to")?,
                add_to: args.get("add_to").and_then(Value::as_bool).unwrap_or(false),
            },
            "graph.disconnect" => Disconnect(de(id, parse("edge")?, "edge")?),
            "graph.move" => MoveNodes {
                moves: de(id, parse("moves")?, "moves")?,
                drag: opt_string("drag"),
            },
            "graph.delete_nodes" => DeleteNodes(de(id, parse("nodes")?, "nodes")?),
            "graph.set_resolution" => SetResolution {
                node: node("node")?,
                res: match args.get("res") {
                    Some(v) if !v.is_null() => Some(de(id, v.clone(), "res")?),
                    _ => None,
                },
            },
            "graph.run_action" => RunNodeAction {
                node: node("node")?,
                action: string("action")?,
                out_dir: opt_string("out_dir").map(PathBuf::from),
            },
            "tool.navigate" => Tool(self::Tool::Navigate),
            "tool.move" => Tool(self::Tool::Move),
            "tool.rotate" => MoveMode(self::MoveMode::Rotate),
            "tool.scale" => MoveMode(self::MoveMode::Scale),
            "tool.path" => Tool(self::Tool::Path),
            "tool.paint" => Tool(self::Tool::Paint),
            "tool.region" => Tool(self::Tool::Region),
            "tool.places" => Tool(self::Tool::Places),
            "terrain.reference" => ReferenceOverlay,
            "terrain.variations" => Variations,
            "terrain.render" => Render,
            "terrain.preview_res" => PreviewRes(de(id, parse("res")?, "res")?),
            "build.build" => Build,
            "build.cancel" => CancelBuild,
            "build.plan" => BuildPlan,
            "build.open_folder" => OpenBuildFolder,
            "window.command_palette" => CommandPalette,
            "window.library_search" => LibrarySearch,
            "library.filter" => LibraryFilter(opt_string("words").unwrap_or_default()),
            "window.nodes" => SidebarTab("nodes"),
            "window.templates" => SidebarTab("templates"),
            "window.colors" => SidebarTab("colors"),
            "window.outline" => SidebarTab("outline"),
            "window.node_tab" => InspectorTab("node"),
            "window.build_tab" => InspectorTab("build"),
            "window.view_tab" => InspectorTab("view"),
            "help.node_reference" => NodeReference(opt_string("type_id")),
            "help.shortcuts" => Shortcuts,
            "help.graph_hints" => GraphHints,
            "help.debug_mode" => DebugMode,
            "help.welcome" => Welcome,
            "help.tutorials" => Tutorials,
            "help.start_lesson" => StartLesson {
                lesson: string("lesson")?,
                from_start: args
                    .get("from_start")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
            "help.tour" => Tour(opt_string("type_id")),
            "tutorial.next" => TutorialStep(self::TutorialStep::Next),
            "tutorial.back" => TutorialStep(self::TutorialStep::Back),
            "tutorial.skip" => TutorialStep(self::TutorialStep::Skip),
            "tutorial.close" => TutorialStep(self::TutorialStep::Close),
            "help.check_updates" => CheckUpdates,
            "help.about" => About,
            "edit.apply" | "panel" => {
                return Err(format!("action `{id}` cannot be built from arguments"));
            }
            other => match MapStyleKind::of_action(other) {
                Some(kind) => ApplyMapStyle(kind),
                None => return Err(format!("unknown action `{other}`")),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_listed_id_is_unique_and_round_trips() {
        let mut seen = std::collections::BTreeSet::new();
        for i in ACTIONS {
            assert!(seen.insert(i.id), "duplicate id {}", i.id);
            assert!(!i.label.is_empty() && !i.help.is_empty());
            assert_eq!(i.args, i.menu == Menu::Hidden, "{}", i.id);
            if !i.args {
                let act = Action::from_id(i.id, &Value::Null).expect(i.id);
                assert_eq!(act.id(), i.id);
                assert_eq!(act.label(), i.label);
            }
        }
        assert!(info("edit.undo").is_some() && info("nope").is_none());
    }

    #[test]
    fn every_view_layer_has_its_action() {
        for l in ViewLayer::ALL {
            let a = Action::from_id(l.action_id(), &Value::Null).unwrap_or_else(|e| panic!("{e}"));
            assert!(matches!(a, Action::ToggleLayer(x) if x == l));
            assert_eq!(ViewLayer::from_action_id(l.action_id()), Some(l));
            assert_eq!(info(l.action_id()).map(|i| i.menu), Some(Menu::View));
        }
        let on: Vec<_> = ViewLayer::ALL
            .into_iter()
            .filter(|l| l.on_by_default())
            .collect();
        assert_eq!(
            on,
            [
                ViewLayer::Shape,
                ViewLayer::Color,
                ViewLayer::Light,
                ViewLayer::Water,
                ViewLayer::Points
            ]
        );
    }

    #[test]
    fn actions_with_arguments_parse() {
        let cases = [
            ("file.open_path", json!({"path": "/a.terrane"})),
            ("file.import_path", json!({"path": "/h.png", "into": "new"})),
            (
                "file.generate_heightmap",
                json!({"kind": "dunes", "seed": 3, "node": 4}),
            ),
            ("file.save_heightmap_to", json!({"path": "/h.png"})),
            (
                "file.export_color_image_to",
                json!({"path": "/m.png", "size": 1024, "format": "webp"}),
            ),
            ("file.open_recent", json!({"index": 0})),
            ("file.save_to", json!({"path": "/a.terrane"})),
            ("file.recover", json!({"path": "/a.terrane"})),
            ("view.camera_preset", json!({"preset": 3})),
            (
                "graph.insert",
                json!({"type_id": "trial.noise", "pos": [1.0, 2.0]}),
            ),
            ("graph.view_node", json!({"node": 1})),
            ("graph.select", json!({"nodes": [1, 2]})),
            (
                "graph.set_param",
                json!({"node": 1, "param": "scale", "value": {"t": "Float", "v": 2.0}, "drag": "d"}),
            ),
            (
                "graph.connect",
                json!({"edge": {"from": {"node": 1, "port": "o"}, "to": {"node": 2, "port": "i"}}}),
            ),
            (
                "graph.combine",
                json!({"from": {"node": 1, "port": "o"}, "to": {"node": 2, "port": "i"}, "choice": "replace"}),
            ),
            (
                "graph.disconnect",
                json!({"edge": {"from": {"node": 1, "port": "o"}, "to": {"node": 2, "port": "i"}, "slot": 0}}),
            ),
            ("graph.move", json!({"moves": [[1, [3.0, 4.0]]]})),
            ("graph.delete_nodes", json!({"nodes": [1]})),
            ("graph.set_resolution", json!({"node": 1, "res": 512})),
            ("graph.run_action", json!({"node": 1, "action": "measure"})),
            ("terrain.preview_res", json!({"res": 512})),
            ("help.start_lesson", json!({"lesson": "first-terrain"})),
            ("help.tour", json!({"type_id": "basic.noise"})),
            ("help.node_reference", json!({"type_id": "basic.noise"})),
            ("library.filter", json!({"words": "map:3d in:mask"})),
            ("tutorial.next", Value::Null),
            ("tutorial.close", Value::Null),
            (
                "edit.set_prefs",
                json!({"prefs": {"perf": {"threads": "2"}}}),
            ),
        ];
        for (id, args) in cases {
            let a = Action::from_id(id, &args).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(a.id(), id);
        }
        let a =
            Action::from_id("graph.set_param", &json!({"node": 1, "param": "p"})).expect("none");
        assert!(matches!(
            a,
            Action::SetParam {
                value: None,
                drag: None,
                ..
            }
        ));
        for (id, args) in [
            ("graph.set_param", json!({"param": "p"})),
            ("graph.view_node", json!({"node": "x"})),
            (
                "graph.set_param",
                json!({"node": 1, "param": "p", "value": {"Nope": 1}}),
            ),
            ("view.camera_preset", json!({"preset": 300})),
            (
                "file.import_path",
                json!({"path": "/h.png", "into": "maybe"}),
            ),
            ("file.generate_heightmap", json!({"kind": "volcano"})),
            (
                "file.generate_heightmap",
                json!({"kind": "hills", "width": "wide"}),
            ),
            ("edit.apply", Value::Null),
            ("panel", Value::Null),
            ("x.y", Value::Null),
        ] {
            assert!(Action::from_id(id, &args).is_err(), "{id}");
        }
        assert_eq!(Menu::BAR.len(), 8);
        assert_eq!(Menu::Terrain.title(), "Terrain");
        assert_eq!(Tool::Paint.label(), "Paint");
        assert_eq!(Action::MoveMode(MoveMode::Translate).id(), "tool.move");
    }

    #[derive(Debug)]
    struct Hello;
    impl PanelAction for Hello {
        fn label(&self) -> String {
            "Hello".into()
        }
        fn into_any(self: Box<Self>) -> Box<dyn Any> {
            self
        }
    }

    #[test]
    fn export_arguments_take_the_format_from_the_path_when_not_given() {
        let a = ExportArgs::from_json(&json!({"path": "/m.exr"})).expect("exr");
        assert_eq!(a.settings.format, ImageFormat::Exr);
        assert_eq!(a.settings.size_px, ExportSettings::default().size_px);
        let a = ExportArgs::from_json(&json!({"path": "/m", "size": 99999})).expect("clamped");
        assert_eq!(a.settings.format, ImageFormat::Png);
        assert_eq!(a.settings.size_px, 8192);
        assert!(a.settings.relief);
        let a = ExportArgs::from_json(&json!({"path": "/m", "relief": false})).expect("flat");
        assert!(!a.settings.relief);
        let a = ExportArgs::from_json(&json!({"path": "/m", "relief": null})).expect("null");
        assert!(a.settings.relief);
        assert!(a.settings.waves);
        let a = ExportArgs::from_json(&json!({"path": "/m", "waves": false})).expect("no waves");
        assert!(!a.settings.waves);
        let a = ExportArgs::from_json(&json!({"path": "/m", "waves": null})).expect("null");
        assert!(a.settings.waves);
        for bad in [
            json!({}),
            json!({"path": "/m.png", "format": "gif"}),
            json!({"path": "/m.png", "size": "big"}),
            json!({"path": "/m.png", "relief": "yes"}),
            json!({"path": "/m.png", "waves": "yes"}),
        ] {
            assert!(ExportArgs::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_map_style_has_its_terrain_action() {
        for k in MapStyleKind::ALL {
            let a = Action::from_id(k.action_id(), &Value::Null).expect("map style");
            assert!(matches!(a, Action::ApplyMapStyle(x) if x == k));
            assert_eq!(info(k.action_id()).map(|i| i.menu), Some(Menu::Terrain));
        }
    }

    #[test]
    fn panel_and_apply_labels() {
        let p = Action::Panel(PanelId("graph"), Box::new(Hello));
        assert_eq!((p.id(), p.label().as_str()), ("panel", "Hello"));
        let t = Action::Apply(Transaction::new("Move knot"));
        assert_eq!(t.label(), "Move knot");
        let mut st = AppState::default();
        if let Action::Panel(_, b) = p {
            assert!(b.apply(&mut st).is_none());
            assert!(b.into_any().downcast::<Hello>().is_ok());
        }
    }
}
