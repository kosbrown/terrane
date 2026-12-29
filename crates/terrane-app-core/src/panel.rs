//! Panel trait and AppCtx (plan 2.8). Owner: A0.
//!
//! Every panel crate implements [`Panel`]; the app lists its panels once (the registration list
//! in `terrane-app/src/panels.rs`) and hands them to [`crate::core::AppCore::new`]. The core lays
//! the panels out by [`Slot`] and calls [`Panel::ui`] with an [`AppCtx`] each frame. Several
//! panels in one slot share it through tabs (Graph and Stack in the centre, Ctrl+1 / Ctrl+2).

use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;

use egui::Ui;
use terrane_ui_kit::widgets::toast::{ToastEvent, Toasts};

use crate::ctx::{GpuHandles, HostInfo, HostRequests};
use crate::file_browser::{FileBrowser, FileChoice};
use crate::native_dialog::DialogStage;

/// Stable id of a panel (`"graph"`, `"stack"`, `"inspector"` ...). Also used by
/// `Action::Panel(PanelId, ..)` (A1) and as the pane name in the `HitRegistry`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PanelId(pub &'static str);

impl PanelId {
    /// The id text.
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for PanelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Where a panel lives in the main window (the Main screen of the mockup).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// In-window menu bar (File, Edit, View ...), top.
    MenuBar,
    /// Toolbar under the menu bar (44 px).
    Toolbar,
    /// Left side panel (240, 200-360).
    Sidebar,
    /// Upper part of the centre: the 3D viewport.
    Viewport,
    /// Lower part of the centre: Graph / Stack editors (tabs).
    Editor,
    /// Right side panel (300, 260-420).
    Inspector,
    /// Status bar at the bottom.
    StatusBar,
}

impl Slot {
    /// Every slot, in layout order.
    pub const ALL: [Slot; 7] = [
        Slot::MenuBar,
        Slot::Toolbar,
        Slot::Sidebar,
        Slot::Viewport,
        Slot::Editor,
        Slot::Inspector,
        Slot::StatusBar,
    ];

    /// Pane name used in the `HitRegistry` (`pane` targets of scripts).
    pub const fn pane(self) -> &'static str {
        match self {
            Slot::MenuBar => "menubar",
            Slot::Toolbar => "toolbar",
            Slot::Sidebar => "sidebar",
            Slot::Viewport => "viewport",
            Slot::Editor => "editor",
            Slot::Inspector => "inspector",
            Slot::StatusBar => "statusbar",
        }
    }
}

/// A panel of the main window.
pub trait Panel {
    /// Stable id.
    fn id(&self) -> PanelId;
    /// Title shown on its tab (sentence case), e.g. "Graph".
    fn title(&self) -> &str;
    /// The slot the panel lives in.
    fn slot(&self) -> Slot;
    /// Shortcut shown on the tab, e.g. "Ctrl 1" (only for slots with tabs).
    fn shortcut(&self) -> Option<&str> {
        None
    }
    /// Draw the panel into `ui` (the slot's area, frame and margins already applied).
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>);
    /// Items at the right end of the slot's tab strip while this panel is the selected tab
    /// (the graph header: legend, count, icon buttons). `ui` is a right-to-left row of the
    /// header's height; it is drawn before [`Panel::ui`] in the same frame. Default: nothing.
    fn header_ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
    /// Work the panel does every frame whether it is drawn or not (its inbox, a child process
    /// it watches). Called for every panel before the slots are drawn. Default: nothing.
    fn tick(&mut self, _ctx: &egui::Context, _cx: &mut AppCtx<'_>) {}
}

/// A type map for state that panels share without a field in [`AppCtx`] (one value per type).
#[derive(Default)]
pub struct Extensions {
    map: HashMap<TypeId, Box<dyn Any>>,
}

impl Extensions {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a value, returning the previous one of the same type.
    pub fn insert<T: Any>(&mut self, value: T) -> Option<T> {
        self.map
            .insert(TypeId::of::<T>(), Box::new(value))
            .and_then(|b| b.downcast::<T>().ok().map(|b| *b))
    }

    /// The value of type `T`, if any.
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.map.get(&TypeId::of::<T>())?.downcast_ref::<T>()
    }

    /// The value of type `T`, mutable.
    pub fn get_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.map.get_mut(&TypeId::of::<T>())?.downcast_mut::<T>()
    }

    /// The value of type `T`, inserted with `Default` when missing.
    pub fn get_or_default<T: Any + Default>(&mut self) -> &mut T {
        let b = self
            .map
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()));
        match b.downcast_mut::<T>() {
            Some(v) => v,
            // The key is the TypeId of T, so the box always holds a T.
            None => unreachable!("Extensions: entry of another type"),
        }
    }

    /// Remove and return the value of type `T`.
    pub fn remove<T: Any>(&mut self) -> Option<T> {
        self.map
            .remove(&TypeId::of::<T>())
            .and_then(|b| b.downcast::<T>().ok().map(|b| *b))
    }

    /// Number of values.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// No values.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl fmt::Debug for Extensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Extensions")
            .field("len", &self.map.len())
            .finish()
    }
}

/// What the user did with toasts in the last pass, kept in [`Extensions`] for the panel that
/// pushed the toast with actions. Each pass replaces it.
#[derive(Clone, Debug, Default)]
pub struct ToastEvents(pub Vec<ToastEvent>);

/// Messages that panels post for the status bar (kept in [`Extensions`]), one per posting
/// panel. A panel posts (or clears) its message each pass it draws; the status bar shows a
/// message only while it was posted in this or the previous pass, so the message of a panel
/// that is no longer drawn (another tab selected) goes away by itself. The status bar is drawn
/// before the centre panels, so it reads the previous pass (M2.5 HA2).
#[derive(Clone, Debug, Default)]
pub struct StatusNotices {
    /// Message and the pass it was posted in, by panel.
    by_panel: HashMap<PanelId, (String, u64)>,
}

impl StatusNotices {
    /// Post `msg` for `panel` in pass `pass` (`None` clears it). Returns whether the shown text
    /// changed, so the caller can ask for a repaint.
    pub fn post(&mut self, panel: PanelId, msg: Option<&str>, pass: u64) -> bool {
        match msg {
            Some(m) => {
                let old = self.by_panel.insert(panel, (m.to_string(), pass));
                old.map(|(o, _)| o != m).unwrap_or(true)
            }
            None => self.by_panel.remove(&panel).is_some(),
        }
    }

    /// The live messages in pass `pass`, ordered by panel id.
    pub fn live(&self, pass: u64) -> Vec<(PanelId, &str)> {
        let mut v: Vec<(PanelId, &str)> = self
            .by_panel
            .iter()
            .filter(|(_, (_, p))| p.saturating_add(1) >= pass)
            .map(|(id, (m, _))| (*id, m.as_str()))
            .collect();
        v.sort_by_key(|(id, _)| *id);
        v
    }
}

/// How the mouse moves the camera, posted by the viewport each pass it draws while the tool is
/// Navigate, with that pass (kept in [`Extensions`]). The status bar shows it beside the tool.
#[derive(Clone, Copy, Debug, Default)]
pub struct MouseHelp(pub Option<(&'static str, u64)>);

impl MouseHelp {
    /// The help, if it was posted in pass `pass` or the one before.
    pub fn live(&self, pass: u64) -> Option<&'static str> {
        let (text, posted) = self.0?;
        (posted.saturating_add(1) >= pass).then_some(text)
    }
}

/// File-browser requests and results of panels (one browser open at a time).
#[derive(Debug, Default)]
pub struct FileDialogs {
    /// The browser the core shows, with the tag of the panel that asked.
    pub(crate) open: Option<(String, FileBrowser)>,
    /// Finished choices by tag, taken by the panel that asked.
    pub(crate) results: HashMap<String, Option<FileChoice>>,
    /// Tags whose browser closed with its extra button ([`FileBrowser::with_alternative`]);
    /// their result is "no file" as well.
    pub(crate) alternatives: HashSet<String>,
    /// How the open browser is shown: by the app or by the desktop.
    pub(crate) stage: DialogStage,
    /// The number of the last request to the desktop's dialog.
    pub(crate) last_request: u64,
    /// The desktop has no file dialog: the browser of the app is used from now on.
    pub(crate) native_failed: bool,
}

impl FileDialogs {
    /// Open `browser` for `tag` in place of the one that is open.
    pub(crate) fn show(&mut self, tag: String, browser: FileBrowser) {
        self.open = Some((tag, browser));
        self.stage = DialogStage::New;
    }

    /// Whether a browser is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Tag of the open browser.
    pub fn open_tag(&self) -> Option<&str> {
        self.open.as_ref().map(|(t, _)| t.as_str())
    }
}

/// What a panel gets each frame (plan 2.8). `app` is the app state of A1 (document, undo,
/// selection, prefs, engine bridge, action queue); panels share other things through
/// [`Extensions`].
pub struct AppCtx<'a> {
    /// The GPU side of this frame (viewport image, compute runtime, device state).
    pub gpu: &'a GpuHandles,
    /// The host and its command-line facts.
    pub host: &'a HostInfo,
    /// Requests to the host (viewport size, screenshot, close, repaint).
    pub requests: &'a mut HostRequests,
    /// Toasts for background events.
    pub toasts: &'a mut Toasts,
    /// Shared state of panels.
    pub ext: &'a mut Extensions,
    /// The file browser that is open and the finished choices.
    pub files: &'a mut FileDialogs,
    /// The app state (A1): read the document and statuses, change things with
    /// `app.queue(Action::..)`.
    pub app: &'a mut crate::state::AppState,
}

impl AppCtx<'_> {
    /// Ask for a file or folder for `tag` (replaces a browser that is open): with the file
    /// dialog of the desktop, else with the browser of the app. The choice is returned later by
    /// [`AppCtx::take_file_choice`] with the same tag.
    pub fn open_file_browser(&mut self, tag: impl Into<String>, browser: FileBrowser) {
        self.files.show(tag.into(), browser);
    }

    /// The result for `tag` once the browser closed: `Some(Some(choice))` when a file was
    /// chosen, `Some(None)` when it was cancelled, `None` while nothing is there.
    pub fn take_file_choice(&mut self, tag: &str) -> Option<Option<FileChoice>> {
        self.files.results.remove(tag)
    }

    /// True once when the browser of `tag` closed with its extra button
    /// ([`FileBrowser::with_alternative`]).
    pub fn take_alternative(&mut self, tag: &str) -> bool {
        self.files.alternatives.remove(tag)
    }

    /// The chosen path for `tag`, if the browser closed with a choice.
    pub fn take_file_path(&mut self, tag: &str) -> Option<PathBuf> {
        self.take_file_choice(tag).flatten().map(|c| c.path)
    }
}

/// A panel that only reserves its slot: a title and an empty state. Used for slots whose
/// real panel has not landed yet (the app shell of A0).
pub struct PlaceholderPanel {
    id: PanelId,
    title: String,
    slot: Slot,
    shortcut: Option<String>,
}

impl PlaceholderPanel {
    /// A placeholder for `id` in `slot`.
    pub fn new(id: &'static str, title: impl Into<String>, slot: Slot) -> Self {
        Self {
            id: PanelId(id),
            title: title.into(),
            slot,
            shortcut: None,
        }
    }

    /// With a tab shortcut ("Ctrl 1").
    pub fn with_shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
}

impl Panel for PlaceholderPanel {
    fn id(&self) -> PanelId {
        self.id
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn slot(&self) -> Slot {
        self.slot
    }

    fn shortcut(&self) -> Option<&str> {
        self.shortcut.as_deref()
    }

    fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
        crate::core::placeholder_body(ui, &self.title);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_id_shows_its_text() {
        let id = PanelId("graph");
        assert_eq!(id.as_str(), "graph");
        assert_eq!(id.to_string(), "graph");
    }

    #[test]
    fn slots_have_unique_pane_names() {
        let mut names: Vec<_> = Slot::ALL.iter().map(|s| s.pane()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Slot::ALL.len());
        assert_eq!(Slot::Viewport.pane(), "viewport");
    }

    #[test]
    fn extensions_store_one_value_per_type() {
        let mut e = Extensions::new();
        assert!(e.is_empty());
        assert_eq!(e.insert(3u32), None);
        assert_eq!(e.insert(4u32), Some(3));
        e.insert(String::from("a"));
        assert_eq!(e.len(), 2);
        assert_eq!(e.get::<u32>(), Some(&4));
        *e.get_mut::<u32>().unwrap() += 1;
        assert_eq!(e.get::<u32>(), Some(&5));
        e.get_or_default::<Vec<u8>>().push(1);
        assert_eq!(e.get::<Vec<u8>>(), Some(&vec![1]));
        assert_eq!(e.remove::<String>(), Some("a".into()));
        assert_eq!(e.get::<String>(), None);
        assert!(format!("{e:?}").contains("len"));
    }

    #[test]
    fn placeholder_reports_its_identity() {
        let p = PlaceholderPanel::new("graph", "Graph", Slot::Editor).with_shortcut("Ctrl 1");
        assert_eq!(p.id(), PanelId("graph"));
        assert_eq!(p.title(), "Graph");
        assert_eq!(p.slot(), Slot::Editor);
        assert_eq!(p.shortcut(), Some("Ctrl 1"));
    }

    #[test]
    fn file_choices_are_taken_once_by_tag() {
        let gpu = GpuHandles::none();
        let host = HostInfo::default();
        let mut req = HostRequests::default();
        let mut toasts = Toasts::new();
        let mut ext = Extensions::new();
        let mut files = FileDialogs::default();
        let mut app = crate::state::AppState::default();
        let mut cx = AppCtx {
            gpu: &gpu,
            host: &host,
            requests: &mut req,
            toasts: &mut toasts,
            ext: &mut ext,
            files: &mut files,
            app: &mut app,
        };
        cx.open_file_browser("open", FileBrowser::open_file("/"));
        assert!(cx.files.is_open());
        assert_eq!(cx.files.open_tag(), Some("open"));
        cx.files.results.insert(
            "open".into(),
            Some(FileChoice {
                path: "/a.terrane".into(),
            }),
        );
        assert_eq!(cx.take_file_path("open"), Some(PathBuf::from("/a.terrane")));
        assert_eq!(cx.take_file_choice("open"), None);
        cx.files.results.insert("save".into(), None);
        assert_eq!(cx.take_file_choice("save"), Some(None));
    }

    /// HA2: a posted message lives for its pass and the next; clearing and reposting the same
    /// text report whether the shown text changed.
    #[test]
    fn status_notices_live_one_pass_after_posting() {
        let mut n = StatusNotices::default();
        assert!(n.live(0).is_empty());
        assert!(n.post(PanelId("graph"), Some("larger"), 5));
        assert!(!n.post(PanelId("graph"), Some("larger"), 6));
        assert!(n.post(PanelId("b"), Some("other"), 6));
        assert_eq!(
            n.live(7),
            vec![(PanelId("b"), "other"), (PanelId("graph"), "larger")]
        );
        assert!(n.live(8).is_empty(), "not reposted: gone");
        assert!(n.post(PanelId("graph"), None, 9));
        assert!(!n.post(PanelId("graph"), None, 9));
        assert!(n.live(9).is_empty());
    }
}
