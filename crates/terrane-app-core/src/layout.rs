//! The work layout (layout spec sections 2.1, 2.3 and 9): sizes, collapse and maximize states
//! of the panels, the narrow-window rules and the saved layout `ui.layout` in `prefs.json`.
//!
//! The regions stay at fixed places: the node library left, the properties panel (inspector)
//! right, the 3D viewport above the node graph in the centre. The user can resize the library,
//! the properties panel and the graph, collapse the library to a 48 pt rail, hide the
//! properties panel and the graph, and maximize the viewport or the graph.
//!
//! [`PanelLayout`] is the live state in `UiState`; [`LayoutPrefs`] is its saved form.
//! [`PanelLayout::plan`] turns the state and the window into the sizes of one frame
//! ([`Plan`]); `AppCore::ui` draws that plan.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Height of the menu bar.
pub const MENU_BAR_H: f32 = 28.0;
/// Height of the main toolbar.
pub const TOOLBAR_H: f32 = 44.0;
/// Height of the status bar.
pub const STATUS_BAR_H: f32 = 24.0;
/// The fixed bars together: the centre height is the window height less this.
pub const CHROME_H: f32 = MENU_BAR_H + TOOLBAR_H + STATUS_BAR_H;

/// Default library width (window 1440 pt wide or more).
pub const LIBRARY_W: f32 = 256.0;
/// Default library width in a smaller window (four tabs stay visible).
pub const LIBRARY_W_COMPACT: f32 = 240.0;
/// Range of the library width.
pub const LIBRARY_RANGE: (f32, f32) = (200.0, 360.0);
/// Width of the collapsed library (one 44 pt button for each tab).
pub const RAIL_W: f32 = 48.0;
/// Default properties width (window 1440 pt wide or more).
pub const PROPERTIES_W: f32 = 320.0;
/// Default properties width in a smaller window.
pub const PROPERTIES_W_COMPACT: f32 = 280.0;
/// Range of the properties width.
pub const PROPERTIES_RANGE: (f32, f32) = (280.0, 440.0);
/// Windows narrower than this get the compact default widths.
pub const COMPACT_BELOW: f32 = 1440.0;
/// Smallest viewport width before the narrow-window rules collapse panels.
pub const VIEWPORT_MIN_W: f32 = 480.0;
/// Smallest viewport height (unless the graph is maximized).
pub const VIEWPORT_MIN_H: f32 = 240.0;
/// Smallest graph height.
pub const GRAPH_MIN_H: f32 = 160.0;
/// Default graph height as a share of the centre height (rounded down to 8 pt).
pub const GRAPH_FRAC: f32 = 0.4;
/// Width of the hit band of a panel edge and of the splitter.
pub const EDGE_BAND: f32 = 12.0;
/// Size of the handle in the middle of the splitter.
pub const SPLITTER_HANDLE: (f32, f32) = (36.0, 5.0);
/// Version of the saved layout.
pub const LAYOUT_VERSION: u32 = 1;

/// The state of the node library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryState {
    #[default]
    Open,
    /// Collapsed to the 48 pt rail.
    Rail,
    Hidden,
}

/// The region that fills the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Maximized {
    Viewport,
    Graph,
}

/// The live layout state (in `UiState`, next to `sidebar_visible` and `inspector_visible`,
/// which say whether the library and the properties panel are open). Sizes are `None` until
/// the user drags an edge: then the default of the window applies.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelLayout {
    /// A closed library shows the rail (`true`) or nothing.
    pub library_rail: bool,
    pub library_width: Option<f32>,
    pub properties_width: Option<f32>,
    pub graph_visible: bool,
    /// Graph height as a share of the centre height.
    pub graph_frac: Option<f32>,
    pub maximized: Option<Maximized>,
    /// The graph mini map (drawn by the graph panel).
    pub minimap: bool,
    /// The library is open as a sheet over the viewport (the narrow-window rules collapsed
    /// it and the user opened it again). Not saved.
    pub library_sheet: bool,
    /// The plan of the last frame (not saved).
    pub fit: Plan,
    /// Extra width the properties panel takes because its content does not fit (a row of
    /// wide segments), up to the largest width; it ends when the content changes. Not saved.
    pub properties_grow: f32,
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self {
            library_rail: true,
            library_width: None,
            properties_width: None,
            graph_visible: true,
            graph_frac: None,
            maximized: None,
            minimap: false,
            library_sheet: false,
            fit: Plan::default(),
            properties_grow: 0.0,
        }
    }
}

/// How the library shows in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LibraryShown {
    Open(f32),
    #[default]
    Rail,
    Hidden,
}

impl LibraryShown {
    /// The width it takes at the left of the window.
    pub fn width(self) -> f32 {
        match self {
            LibraryShown::Open(w) => w,
            LibraryShown::Rail => RAIL_W,
            LibraryShown::Hidden => 0.0,
        }
    }
}

/// The sizes of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    pub library: LibraryShown,
    /// Width of the library sheet over the viewport, when it shows.
    pub sheet: Option<f32>,
    /// Width of the properties panel, when it shows.
    pub properties: Option<f32>,
    /// Height of the graph (editor) pane, when it shows; the centre height when maximized.
    pub graph: Option<f32>,
    /// The viewport shows.
    pub viewport: bool,
    /// The narrow-window rules collapsed the library that the user has open (or on the rail).
    pub library_forced: bool,
}

/// Round down to the 8 pt grid.
fn floor8(v: f32) -> f32 {
    (v / 8.0).floor() * 8.0
}

/// The default library and properties widths of a window `w` points wide.
pub fn default_widths(w: f32) -> (f32, f32) {
    if w < COMPACT_BELOW {
        (LIBRARY_W_COMPACT, PROPERTIES_W_COMPACT)
    } else {
        (LIBRARY_W, PROPERTIES_W)
    }
}

/// The default graph height of a centre `centre_h` points high (40 %, rounded down to 8 pt).
pub fn default_graph_h(centre_h: f32) -> f32 {
    floor8(centre_h * GRAPH_FRAC)
}

/// The graph height range of a centre `centre_h` points high.
pub fn graph_range(centre_h: f32) -> (f32, f32) {
    let min = GRAPH_MIN_H.min(centre_h.max(0.0));
    (min, (centre_h - VIEWPORT_MIN_H).max(min))
}

impl PanelLayout {
    /// The library state for a library that is open (`open`) or closed.
    pub fn library_state(&self, open: bool) -> LibraryState {
        match (open, self.library_rail) {
            (true, _) => LibraryState::Open,
            (false, true) => LibraryState::Rail,
            (false, false) => LibraryState::Hidden,
        }
    }

    /// The library width the user chose (or the default of a window `w` wide), in range.
    pub fn library_w(&self, w: f32) -> f32 {
        let (min, max) = LIBRARY_RANGE;
        self.library_width
            .filter(|v| v.is_finite())
            .unwrap_or(default_widths(w).0)
            .clamp(min, max)
    }

    /// The properties width the user chose (or the default of a window `w` wide), in range.
    pub fn properties_w(&self, w: f32) -> f32 {
        let (min, max) = PROPERTIES_RANGE;
        self.properties_width
            .filter(|v| v.is_finite())
            .unwrap_or(default_widths(w).1)
            .clamp(min, max)
    }

    /// The graph height the user chose (or the default), in range, for a centre `centre_h`.
    pub fn graph_h(&self, centre_h: f32) -> f32 {
        let (min, max) = graph_range(centre_h);
        self.graph_frac
            .filter(|f| f.is_finite())
            .map(|f| (f * centre_h).round())
            .unwrap_or_else(|| default_graph_h(centre_h))
            .clamp(min, max)
    }

    /// Store a graph height of `h` points in a centre `centre_h` high (clamped).
    pub fn set_graph_h(&mut self, h: f32, centre_h: f32) {
        if centre_h > 0.0 {
            let (min, max) = graph_range(centre_h);
            self.graph_frac = Some(h.clamp(min, max).round() / centre_h);
        }
    }

    /// Store a library width (clamped, whole points).
    pub fn set_library_w(&mut self, w: f32) {
        self.library_width = Some(w.clamp(LIBRARY_RANGE.0, LIBRARY_RANGE.1).round());
    }

    /// Store a properties width (clamped, whole points).
    pub fn set_properties_w(&mut self, w: f32) {
        self.properties_width = Some(w.clamp(PROPERTIES_RANGE.0, PROPERTIES_RANGE.1).round());
    }

    /// The sizes of a frame: a window `w` points wide whose centre (window less the menu bar,
    /// toolbar and status bar) is `centre_h` high, with the library open (`library_open`) or
    /// closed and the properties panel shown (`properties_visible`) or hidden.
    ///
    /// Narrow-window rules (spec 2.1 rule 3): when the window is narrower than library +
    /// properties + 480, saved widths above the window's defaults come down to them; then the
    /// library collapses to the rail; then the properties panel becomes 280; then the rail
    /// hides. A library the rules collapsed shows as a sheet over the viewport while
    /// `library_sheet` is set.
    pub fn plan(
        &self,
        library_open: bool,
        properties_visible: bool,
        w: f32,
        centre_h: f32,
    ) -> Plan {
        let (def_lib, def_props) = default_widths(w);
        let mut lib_w = self.library_w(w);
        let mut props_w = (self.properties_w(w) + self.properties_grow.max(0.0))
            .min(PROPERTIES_RANGE.1)
            .round();
        let wanted = self.library_state(library_open);
        let mut state = wanted;
        let left = |s: LibraryState, lw: f32| match s {
            LibraryState::Open => lw,
            LibraryState::Rail => RAIL_W,
            LibraryState::Hidden => 0.0,
        };
        let right = |pw: f32| if properties_visible { pw } else { 0.0 };
        let fits =
            |s: LibraryState, lw: f32, pw: f32| left(s, lw) + right(pw) + VIEWPORT_MIN_W <= w;
        if !fits(state, lib_w, props_w) {
            lib_w = lib_w.min(def_lib);
            props_w = props_w.min(def_props);
        }
        if !fits(state, lib_w, props_w) && state == LibraryState::Open {
            state = LibraryState::Rail;
        }
        if !fits(state, lib_w, props_w) {
            props_w = PROPERTIES_RANGE.0.min(props_w);
        }
        if !fits(state, lib_w, props_w) && state == LibraryState::Rail {
            state = LibraryState::Hidden;
        }
        let library_forced = state != wanted;
        let library = match state {
            LibraryState::Open => LibraryShown::Open(lib_w),
            LibraryState::Rail => LibraryShown::Rail,
            LibraryState::Hidden => LibraryShown::Hidden,
        };
        let (graph, viewport) = match (self.maximized, self.graph_visible) {
            (Some(Maximized::Graph), _) => (Some(centre_h.max(0.0)), false),
            (Some(Maximized::Viewport), _) | (None, false) => (None, true),
            (None, true) => (Some(self.graph_h(centre_h)), true),
        };
        Plan {
            library,
            sheet: (library_forced && self.library_sheet).then_some(lib_w),
            properties: properties_visible.then_some(props_w),
            graph,
            viewport,
            library_forced,
        }
    }

    /// Let the properties panel grow by `overflow` points because its content did not fit in
    /// the `shown` width of the last frame (window `w` wide). It grows only while a wider
    /// panel can show: not past the largest width, and not when the narrow-window rules
    /// already kept the panel below the width it asked for. Returns whether it grew (then
    /// the caller asks for one more frame); so content that never fits does not repaint
    /// without end.
    pub fn grow_properties(&mut self, overflow: f32, shown: f32, w: f32) -> bool {
        let max = PROPERTIES_RANGE.1;
        let asked = (self.properties_w(w) + self.properties_grow.max(0.0))
            .min(max)
            .round();
        if overflow.is_nan() || overflow <= 0.5 || shown + 0.5 < asked || asked >= max - 0.5 {
            return false;
        }
        self.properties_grow = (self.properties_grow.max(0.0) + overflow.ceil()).min(max);
        true
    }

    /// Show or hide the graph (Ctrl+Alt+G). Ends a maximized state.
    pub fn toggle_graph(&mut self) {
        match self.maximized.take() {
            Some(Maximized::Viewport) => self.graph_visible = true,
            Some(Maximized::Graph) => self.graph_visible = false,
            None => self.graph_visible = !self.graph_visible,
        }
    }

    /// Maximize `what`, or restore the sizes from before when it is maximized already.
    pub fn toggle_maximized(&mut self, what: Maximized) {
        if self.maximized == Some(what) {
            self.maximized = None;
        } else {
            self.maximized = Some(what);
            if what == Maximized::Graph {
                self.graph_visible = true;
            }
        }
    }

    /// The default sizes (Reset layout); the caller shows every panel.
    pub fn reset(&mut self) {
        *self = Self {
            minimap: self.minimap,
            fit: self.fit,
            ..Self::default()
        };
    }
}

/// The saved layout, key `ui.layout` of `prefs.json` (spec section 9). A width of `null`
/// means the default of the window. A file with another `version` loads the defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutPrefs {
    pub version: u32,
    pub library: LibraryPrefs,
    pub properties: PropertiesPrefs,
    pub graph: GraphPrefs,
    pub maximized: Option<Maximized>,
    pub minimap: bool,
}

/// `ui.layout.library`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryPrefs {
    pub width: Option<f32>,
    pub state: LibraryState,
}

/// `ui.layout.properties`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropertiesPrefs {
    pub width: Option<f32>,
    pub visible: bool,
}

impl Default for PropertiesPrefs {
    fn default() -> Self {
        Self {
            width: None,
            visible: true,
        }
    }
}

/// `ui.layout.graph`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphPrefs {
    pub height_frac: Option<f32>,
    pub visible: bool,
}

impl Default for GraphPrefs {
    fn default() -> Self {
        Self {
            height_frac: None,
            visible: true,
        }
    }
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        Self {
            version: LAYOUT_VERSION,
            library: LibraryPrefs::default(),
            properties: PropertiesPrefs::default(),
            graph: GraphPrefs::default(),
            maximized: None,
            minimap: false,
        }
    }
}

impl LayoutPrefs {
    /// The saved form of the live state.
    pub fn from_live(layout: &PanelLayout, library_open: bool, properties_visible: bool) -> Self {
        Self {
            version: LAYOUT_VERSION,
            library: LibraryPrefs {
                width: layout.library_width,
                state: layout.library_state(library_open),
            },
            properties: PropertiesPrefs {
                width: layout.properties_width,
                visible: properties_visible,
            },
            graph: GraphPrefs {
                height_frac: layout.graph_frac,
                visible: layout.graph_visible,
            },
            maximized: layout.maximized,
            minimap: layout.minimap,
        }
    }

    /// The live state of these prefs: (layout, library open, properties visible). The values
    /// are clamped first.
    pub fn to_live(&self) -> (PanelLayout, bool, bool) {
        let mut p = self.clone();
        p.clamp();
        let layout = PanelLayout {
            library_rail: p.library.state != LibraryState::Hidden,
            library_width: p.library.width,
            properties_width: p.properties.width,
            graph_visible: p.graph.visible,
            graph_frac: p.graph.height_frac,
            maximized: p.maximized,
            minimap: p.minimap,
            ..PanelLayout::default()
        };
        (
            layout,
            p.library.state == LibraryState::Open,
            p.properties.visible,
        )
    }

    /// Bring the saved sizes into their ranges (the window-dependent limits apply when a frame
    /// is planned). A size that is not a number reads as the default.
    pub fn clamp(&mut self) {
        let range = |v: Option<f32>, (min, max): (f32, f32)| {
            v.filter(|v| v.is_finite()).map(|v| v.clamp(min, max))
        };
        self.library.width = range(self.library.width, LIBRARY_RANGE);
        self.properties.width = range(self.properties.width, PROPERTIES_RANGE);
        self.graph.height_frac = range(self.graph.height_frac, (0.05, 0.95));
    }
}

/// Read `ui.layout`: a missing, damaged or unknown-version value gives the defaults (with a
/// log line for the last two), so a newer layout format never stops the app.
pub fn deserialize_layout<'de, D: Deserializer<'de>>(d: D) -> Result<LayoutPrefs, D::Error> {
    let v = Value::deserialize(d)?;
    if v.is_null() {
        return Ok(LayoutPrefs::default());
    }
    let version = v.get("version").and_then(Value::as_u64);
    if version != Some(u64::from(LAYOUT_VERSION)) {
        eprintln!(
            "terrane: prefs: ui.layout version {} is not known; using the default layout",
            version.map_or_else(|| "(none)".to_string(), |n| n.to_string())
        );
        return Ok(LayoutPrefs::default());
    }
    match serde_json::from_value::<LayoutPrefs>(v) {
        Ok(mut p) => {
            p.clamp();
            Ok(p)
        }
        Err(e) => {
            eprintln!("terrane: prefs: ui.layout cannot be read ({e}); using the default layout");
            Ok(LayoutPrefs::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The centre height of a window `h` high.
    fn centre(h: f32) -> f32 {
        h - CHROME_H
    }

    #[test]
    fn default_sizes_follow_the_spec_table() {
        let l = PanelLayout::default();
        // (window, library, properties, graph, viewport height, viewport width)
        for (w, h, lib, props, graph, view_h, view_w) in [
            (1920.0, 1080.0, 256.0, 320.0, 392.0, 592.0, 1344.0),
            (1600.0, 1000.0, 256.0, 320.0, 360.0, 544.0, 1024.0),
            (1280.0, 800.0, 240.0, 280.0, 280.0, 424.0, 760.0),
        ] {
            let p = l.plan(true, true, w, centre(h));
            assert_eq!(p.library, LibraryShown::Open(lib), "{w}");
            assert_eq!(p.properties, Some(props), "{w}");
            assert_eq!(p.graph, Some(graph), "{w}");
            assert!(p.viewport && p.sheet.is_none() && !p.library_forced);
            assert_eq!(centre(h) - graph, view_h);
            assert_eq!(w - lib - props, view_w);
        }
    }

    #[test]
    fn sizes_are_clamped_to_their_ranges_and_the_window() {
        let mut l = PanelLayout::default();
        l.set_library_w(900.0);
        l.set_properties_w(10.0);
        assert_eq!(l.library_width, Some(360.0));
        assert_eq!(l.properties_width, Some(280.0));
        // the graph keeps 160 pt and the viewport 240 pt
        l.set_graph_h(10.0, 904.0);
        assert_eq!(l.graph_h(904.0), 160.0);
        l.set_graph_h(5000.0, 904.0);
        assert_eq!(l.graph_h(904.0), 904.0 - 240.0);
        // a share saved on a large screen stays in range on a small one
        assert_eq!(l.graph_h(604.0), 604.0 - 240.0);
        // a low window: the graph gets 160 pt and the viewport the rest
        assert_eq!(l.graph_h(380.0), 160.0);
        // large saved widths come down to the window's defaults first
        let mut big = PanelLayout::default();
        big.set_library_w(360.0);
        big.set_properties_w(440.0);
        let p = big.plan(true, true, 1100.0, 604.0);
        assert_eq!(p.library, LibraryShown::Open(240.0));
        assert_eq!(p.properties, Some(280.0));
        assert!(!p.library_forced);
        let p = big.plan(true, true, 1920.0, 984.0);
        assert_eq!(p.library, LibraryShown::Open(360.0));
        assert_eq!(p.properties, Some(440.0));
    }

    #[test]
    fn narrow_windows_collapse_the_library_then_shrink_then_hide_the_rail() {
        let mut l = PanelLayout::default();
        // 240 + 280 + 480 = 1000 fits
        assert_eq!(
            l.plan(true, true, 1000.0, 600.0).library,
            LibraryShown::Open(240.0)
        );
        // the rail: 48 + 280 + 480 = 808
        let p = l.plan(true, true, 900.0, 600.0);
        assert_eq!(p.library, LibraryShown::Rail);
        assert_eq!(p.properties, Some(280.0));
        assert!(p.library_forced && p.sheet.is_none());
        let p = l.plan(true, true, 700.0, 600.0);
        assert_eq!(p.library, LibraryShown::Hidden);
        assert!(p.library_forced);
        // a user who opens it again gets a sheet over the viewport
        l.library_sheet = true;
        assert_eq!(l.plan(true, true, 700.0, 600.0).sheet, Some(240.0));
        // a wide window ends the sheet: the library is a panel again
        let p = l.plan(true, true, 1600.0, 904.0);
        assert_eq!((p.sheet, p.library_forced), (None, false));
        // the viewport keeps at least 480 pt while the rail rule can keep it
        for w in [808.0, 1000.0, 1100.0, 1280.0] {
            let p = PanelLayout::default().plan(true, true, w, 600.0);
            let left = p.library.width();
            assert!(w - left - p.properties.unwrap() >= VIEWPORT_MIN_W, "{w}");
        }
    }

    /// Content wider than the panel makes it grow, up to 440 pt; content that never fits
    /// stops the growth (no repaint without end), also when the window is too narrow.
    #[test]
    fn the_properties_panel_grows_to_its_limit_and_then_stops() {
        let mut l = PanelLayout::default();
        let (w, h) = (1600.0, 904.0);
        let shown = |l: &PanelLayout| l.plan(true, true, w, h).properties.unwrap();
        assert!(l.grow_properties(40.0, shown(&l), w));
        assert_eq!(shown(&l), 360.0);
        // content that needs 600 pt: it grows to 440 and then stops
        let mut frames = 0;
        while l.grow_properties(600.0 - shown(&l), shown(&l), w) {
            frames += 1;
            assert!(frames < 10, "it must stop");
        }
        assert_eq!(shown(&l), PROPERTIES_RANGE.1);
        assert!(!l.grow_properties(160.0, shown(&l), w));
        assert!(l.properties_grow <= PROPERTIES_RANGE.1);
        // no overflow (or a NaN): no growth
        let mut l = PanelLayout::default();
        assert!(!l.grow_properties(0.2, 320.0, w));
        assert!(!l.grow_properties(f32::NAN, 320.0, w));
        assert_eq!(l.properties_grow, 0.0);
        // a narrow window keeps the panel at 280: one try, then it stops
        let narrow = 900.0;
        let shown = l.plan(true, true, narrow, h).properties.unwrap();
        assert_eq!(shown, 280.0);
        let mut frames = 0;
        while l.grow_properties(
            100.0,
            l.plan(true, true, narrow, h).properties.unwrap(),
            narrow,
        ) {
            frames += 1;
            assert!(frames < 3, "it must stop in a narrow window");
        }
    }

    #[test]
    fn collapse_hide_and_maximize() {
        let mut l = PanelLayout::default();
        assert_eq!(
            l.plan(false, true, 1600.0, 904.0).library,
            LibraryShown::Rail
        );
        l.library_rail = false;
        assert_eq!(
            l.plan(false, false, 1600.0, 904.0).library,
            LibraryShown::Hidden
        );
        assert_eq!(l.plan(false, false, 1600.0, 904.0).properties, None);
        l.set_graph_h(300.0, 904.0);
        l.toggle_maximized(Maximized::Viewport);
        let p = l.plan(true, true, 1600.0, 904.0);
        assert_eq!((p.graph, p.viewport), (None, true));
        l.toggle_maximized(Maximized::Graph);
        let p = l.plan(true, true, 1600.0, 904.0);
        assert_eq!((p.graph, p.viewport), (Some(904.0), false));
        // a second press restores the sizes from before
        l.toggle_maximized(Maximized::Graph);
        assert_eq!(l.plan(true, true, 1600.0, 904.0).graph, Some(300.0));
        l.toggle_graph();
        assert_eq!(l.plan(true, true, 1600.0, 904.0).graph, None);
        l.toggle_maximized(Maximized::Graph);
        assert!(l.graph_visible);
        l.toggle_graph();
        assert_eq!((l.maximized, l.graph_visible), (None, false));
        l.toggle_maximized(Maximized::Viewport);
        l.toggle_graph();
        assert_eq!((l.maximized, l.graph_visible), (None, true));
        l.minimap = true;
        l.reset();
        assert_eq!(
            PanelLayout {
                minimap: false,
                ..l.clone()
            },
            PanelLayout::default()
        );
        assert!(l.minimap);
    }

    #[test]
    fn prefs_round_trip_and_clamp() {
        let mut live = PanelLayout::default();
        live.set_library_w(300.0);
        live.set_properties_w(400.0);
        live.set_graph_h(452.0, 904.0);
        live.maximized = Some(Maximized::Graph);
        live.minimap = true;
        let saved = LayoutPrefs::from_live(&live, false, false);
        let text = serde_json::to_string(&saved).expect("json");
        let v: Value = serde_json::from_str(&text).expect("value");
        assert_eq!(v["version"], 1);
        assert_eq!(v["library"]["state"], "rail");
        assert_eq!(v["library"]["width"], 300.0);
        assert_eq!(v["properties"]["visible"], false);
        assert_eq!(v["graph"]["height_frac"], 0.5);
        assert_eq!(v["maximized"], "graph");
        assert_eq!(v["minimap"], true);
        let back: LayoutPrefs = deserialize_layout(v).expect("read");
        assert_eq!(back, saved);
        let (l, open, props) = back.to_live();
        assert_eq!((open, props), (false, false));
        assert_eq!(
            l,
            PanelLayout {
                fit: Plan::default(),
                ..live
            }
        );
        // the format of the spec, with numbers out of range
        let v = serde_json::json!({"version": 1,
            "library": {"width": 999, "state": "hidden"},
            "properties": {"width": 12, "visible": true},
            "graph": {"height_frac": 3.0, "visible": true},
            "maximized": null, "minimap": false});
        let p = deserialize_layout(v).expect("read");
        assert_eq!(p.library.width, Some(360.0));
        assert_eq!(p.library.state, LibraryState::Hidden);
        assert_eq!(p.properties.width, Some(280.0));
        assert_eq!(p.graph.height_frac, Some(0.95));
        let (l, open, _) = p.to_live();
        assert!(!open && !l.library_rail);
        // unknown versions, damaged values and null read as the defaults
        for v in [
            serde_json::json!({"version": 2, "minimap": true}),
            serde_json::json!({"minimap": true}),
            serde_json::json!({"version": 1, "library": {"state": "sideways"}}),
            Value::Null,
        ] {
            assert_eq!(deserialize_layout(v).expect("read"), LayoutPrefs::default());
        }
    }
}
