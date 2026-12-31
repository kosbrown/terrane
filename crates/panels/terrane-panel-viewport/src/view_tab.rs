//! View tab (plan 4 "Inspector tabs": View = display mode, sun, softness, AO, fog, exaggeration,
//! water, grid, reference overlay). Owner: A7.
//!
//! [`ViewOptions`] is the viewport's look: the display mode ("how to shade"), the [`ViewLayers`]
//! (what to show: shape, colour, light, water, points and curves, overlays; M4 viewport layers,
//! `docs/dev/m4/viewport-layers-design.md`) and the sun and scene settings. The panel keeps it in
//! [`crate::ViewState`] (shared
//! through `AppCtx::ext`, so the inspector's View tab and the viewport's own View popover edit
//! the same value). [`view_tab_ui`] draws the controls. Water, grid, the tiling preview and the
//! map look of Flat 2D and the reference overlay switch the renderer features of V2 (the render
//! bridge of terrane-app maps them onto `terrane-view`).

use egui::Ui;
use serde::{Deserialize, Serialize};
use terrane_app_core::action::ViewLayer;
use terrane_app_core::keymap::Keymap;
use terrane_app_core::panel::Extensions;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::reveal::scroll_into_view;
use terrane_ui_kit::widgets::slider_field::SliderField;

/// How the viewport shades the terrain (plan 2.7 "Display modes").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    /// Sun, sky, AO and shadow maps, the output's colour.
    #[default]
    Lit,
    /// The colour without the light maps.
    Albedo,
    /// Height as a colour ramp.
    HeightRamp,
    /// A topographic map on the terrain: height tints, brown contours, soft relief, the sea in
    /// pale blue (V2).
    Topographic,
    /// Slope as a colour ramp.
    Slope,
    /// Sky visibility only.
    Ao,
    /// Sun shadows only.
    Shadow,
    /// Surface normal as a colour.
    Normal,
    /// CDLOD levels tinted.
    LodLevels,
    /// The viewed mask over the terrain (V2).
    MaskOverlay,
    /// Contour lines (V2).
    ContourOverlay,
    /// Flat 2D map with tiling preview (V2).
    Flat2d,
}

impl DisplayMode {
    /// Every mode in menu order.
    pub const ALL: [DisplayMode; 12] = [
        DisplayMode::Lit,
        DisplayMode::Albedo,
        DisplayMode::HeightRamp,
        DisplayMode::Topographic,
        DisplayMode::Slope,
        DisplayMode::Ao,
        DisplayMode::Shadow,
        DisplayMode::Normal,
        DisplayMode::LodLevels,
        DisplayMode::MaskOverlay,
        DisplayMode::ContourOverlay,
        DisplayMode::Flat2d,
    ];

    /// The label in menus.
    pub const fn label(self) -> &'static str {
        match self {
            DisplayMode::Lit => "Lit",
            DisplayMode::Albedo => "Albedo",
            DisplayMode::HeightRamp => "Height ramp",
            DisplayMode::Topographic => "Topographic",
            DisplayMode::Slope => "Slope",
            DisplayMode::Ao => "AO",
            DisplayMode::Shadow => "Shadow",
            DisplayMode::Normal => "Normal",
            DisplayMode::LodLevels => "LOD levels",
            DisplayMode::MaskOverlay => "Mask overlay",
            DisplayMode::ContourOverlay => "Contour overlay",
            DisplayMode::Flat2d => "Flat 2D",
        }
    }

    /// Whether this build draws the mode (every mode since V2).
    pub const fn available(self) -> bool {
        true
    }

    /// The modes of the menus. Albedo, Mask overlay and Contour overlay are layer combinations
    /// now (Lit with Light off, with Mask overlay on, with Contour overlay on): they stay valid
    /// file values and labels for scripts, but leave the menus.
    pub const MENU: [DisplayMode; 9] = [
        DisplayMode::Lit,
        DisplayMode::HeightRamp,
        DisplayMode::Topographic,
        DisplayMode::Slope,
        DisplayMode::Ao,
        DisplayMode::Shadow,
        DisplayMode::Normal,
        DisplayMode::LodLevels,
        DisplayMode::Flat2d,
    ];

    /// The modes that can be picked now (the menu).
    pub fn available_modes() -> Vec<DisplayMode> {
        Self::MENU.into_iter().filter(|m| m.available()).collect()
    }

    /// The mode with this label.
    pub fn from_label(s: &str) -> Option<DisplayMode> {
        Self::ALL
            .into_iter()
            .find(|m| m.label().eq_ignore_ascii_case(s))
    }
}

/// The layers of the viewport (M4): what is shown, each switched on its own. Water is the older
/// field [`ViewOptions::water`] (kept for old files).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewLayers {
    /// The heights as 3D relief (off: flat).
    pub shape: bool,
    /// The paired colour draped on the terrain (off: the neutral albedo).
    pub color: bool,
    /// Sun, sky, AO and shadow maps (off: even light).
    pub light: bool,
    /// Viewed points as discs and paths as draped lines.
    pub points: bool,
    /// A viewed mask drawn over the terrain.
    pub mask: bool,
    /// Contour lines on the terrain.
    pub contours: bool,
}

impl Default for ViewLayers {
    fn default() -> Self {
        Self {
            shape: ViewLayer::Shape.on_by_default(),
            color: ViewLayer::Color.on_by_default(),
            light: ViewLayer::Light.on_by_default(),
            points: ViewLayer::Points.on_by_default(),
            mask: ViewLayer::Mask.on_by_default(),
            contours: ViewLayer::Contours.on_by_default(),
        }
    }
}

/// The look of the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewOptions {
    pub mode: DisplayMode,
    /// What is shown (M4 viewport layers).
    pub layers: ViewLayers,
    /// "Color from": the node whose colour is draped when several belong to the shown height
    /// (`None`: Automatic, the first).
    pub color_from: Option<u64>,
    /// Bearing towards the sun, degrees (0 north, 90 east).
    pub sun_azimuth_deg: f64,
    /// Sun elevation above the horizon, degrees (1 ... 90).
    pub sun_elevation_deg: f64,
    /// Angular radius of the sun disc (shadow softness), degrees.
    pub softness_deg: f64,
    /// Use the AO (sky visibility) map.
    pub ao: bool,
    /// Use the sun shadow map.
    pub shadows: bool,
    /// Height fog strength 0 ... 1.
    pub fog: f64,
    /// Vertical exaggeration of the displayed heights.
    pub exaggeration: f64,
    /// Water surface (V2): a viewed water depth is drawn as water on the terrain.
    pub water: bool,
    /// Grid lines on the terrain (V2).
    pub grid: bool,
    /// Reference overlay (A8).
    pub reference: bool,
    /// Flat 2D repeats the terrain and marks the tile borders (tiling preview, V2).
    pub tiling: bool,
    /// Flat 2D draws the Topographic look instead of the lit terrain (a map, V2).
    pub map_look: bool,
    /// The Globe view: the terrain wrapped onto a sphere (not in Flat 2D).
    pub globe: bool,
    /// Relief of the Globe view, `None`: Auto (the height range takes 3 % of the radius).
    pub globe_relief: Option<f64>,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Lit,
            layers: ViewLayers::default(),
            color_from: None,
            sun_azimuth_deg: 315.0,
            sun_elevation_deg: 35.0,
            softness_deg: 0.267,
            ao: true,
            shadows: true,
            fog: 0.0,
            exaggeration: 1.0,
            water: ViewLayer::Water.on_by_default(),
            grid: false,
            reference: false,
            tiling: false,
            map_look: false,
            globe: false,
            globe_relief: None,
        }
    }
}

/// Range of the exaggeration slider.
pub const EXAGGERATION_RANGE: (f64, f64) = (0.25, 4.0);
/// Range of the softness slider (degrees).
pub const SOFTNESS_RANGE: (f64, f64) = (0.1, 5.0);
/// Range of the globe Relief slider (logarithmic; the renderer's `RELIEF_RANGE`).
pub const GLOBE_RELIEF_RANGE: (f64, f64) = (0.01, 1000.0);
/// Disabled text of the Globe controls in the Flat 2D display mode.
pub const GLOBE_FLAT_2D_REASON: &str = "Globe: not in the Flat 2D display mode.";
/// Caption under Shadows while the Globe view is on (the shadow map is baked for the flat map).
pub const SHADOWS_GLOBE_NOTE: &str = "Not in the Globe view.";

impl ViewOptions {
    /// Values clamped to their ranges (non-finite values take the default).
    pub fn clamped(mut self) -> Self {
        let d = ViewOptions::default();
        let fix = |v: f64, lo: f64, hi: f64, def: f64| {
            if v.is_finite() { v.clamp(lo, hi) } else { def }
        };
        self.sun_azimuth_deg =
            crate::camera_ctrl::wrap_deg(fix(self.sun_azimuth_deg, -1e6, 1e6, d.sun_azimuth_deg));
        self.sun_elevation_deg = fix(self.sun_elevation_deg, 1.0, 90.0, d.sun_elevation_deg);
        self.softness_deg = fix(
            self.softness_deg,
            SOFTNESS_RANGE.0,
            SOFTNESS_RANGE.1,
            d.softness_deg,
        );
        self.fog = fix(self.fog, 0.0, 1.0, d.fog);
        self.exaggeration = fix(
            self.exaggeration,
            EXAGGERATION_RANGE.0,
            EXAGGERATION_RANGE.1,
            d.exaggeration,
        );
        self.globe_relief = self
            .globe_relief
            .filter(|k| k.is_finite())
            .map(|k| k.clamp(GLOBE_RELIEF_RANGE.0, GLOBE_RELIEF_RANGE.1));
        // the three modes that became layer combinations (design 2.2)
        match self.mode {
            DisplayMode::Albedo => self.layers.light = false,
            DisplayMode::MaskOverlay => self.layers.mask = true,
            DisplayMode::ContourOverlay => self.layers.contours = true,
            _ => {}
        }
        if !DisplayMode::MENU.contains(&self.mode) || !self.mode.available() {
            self.mode = DisplayMode::Lit;
        }
        self
    }

    /// Whether `other` needs new light maps (sun, softness or the shown heights changed).
    pub fn light_maps_differ(&self, other: &ViewOptions) -> bool {
        self.sun_azimuth_deg != other.sun_azimuth_deg
            || self.sun_elevation_deg != other.sun_elevation_deg
            || self.softness_deg != other.softness_deg
            || self.shown_exaggeration() != other.shown_exaggeration()
    }

    /// Whether the Globe view is shown: switched on, and not in Flat 2D.
    pub fn globe_shown(&self) -> bool {
        self.globe && self.mode != DisplayMode::Flat2d
    }

    /// Why the Globe switch does nothing now (its disabled text), `None` when it works.
    pub fn globe_disabled_reason(&self) -> Option<&'static str> {
        (self.mode == DisplayMode::Flat2d).then_some(GLOBE_FLAT_2D_REASON)
    }

    /// The switch value of `layer` (whether or not the display mode uses it).
    pub fn layer(&self, layer: ViewLayer) -> bool {
        let l = &self.layers;
        match layer {
            ViewLayer::Shape => l.shape,
            ViewLayer::Color => l.color,
            ViewLayer::Light => l.light,
            ViewLayer::Water => self.water,
            ViewLayer::Points => l.points,
            ViewLayer::Mask => l.mask,
            ViewLayer::Contours => l.contours,
        }
    }

    /// Set the switch of `layer`.
    pub fn set_layer(&mut self, layer: ViewLayer, on: bool) {
        let l = &mut self.layers;
        match layer {
            ViewLayer::Shape => l.shape = on,
            ViewLayer::Color => l.color = on,
            ViewLayer::Light => l.light = on,
            ViewLayer::Water => self.water = on,
            ViewLayer::Points => l.points = on,
            ViewLayer::Mask => l.mask = on,
            ViewLayer::Contours => l.contours = on,
        }
    }

    /// Why `layer` does nothing in this display mode (design 2.3; the disabled hover text), or
    /// `None` when the mode uses it.
    pub fn layer_disabled_reason(&self, layer: ViewLayer) -> Option<&'static str> {
        let flat = self.mode == DisplayMode::Flat2d;
        let lit = matches!(
            self.mode,
            DisplayMode::Lit
                | DisplayMode::Albedo
                | DisplayMode::MaskOverlay
                | DisplayMode::ContourOverlay
        );
        match layer {
            ViewLayer::Shape if flat => Some("Shape: not in the Flat 2D display mode."),
            ViewLayer::Color if flat && self.map_look => Some("Color: not with Map look."),
            ViewLayer::Light if flat && self.map_look => Some("Light: not with Map look."),
            ViewLayer::Color if !(lit || flat) => {
                Some("Color: only in the Lit and Flat 2D display modes.")
            }
            ViewLayer::Light if !(lit || flat) => {
                Some("Light: only in the Lit and Flat 2D display modes.")
            }
            _ => None,
        }
    }

    /// Whether `layer` is on and the display mode uses it: what the renderer shows.
    pub fn layer_shown(&self, layer: ViewLayer) -> bool {
        self.layer(layer) && self.layer_disabled_reason(layer).is_none()
    }

    /// The vertical exaggeration of the heights on screen: 0 (flat) with the Shape layer off.
    pub fn shown_exaggeration(&self) -> f64 {
        if self.layer_disabled_reason(ViewLayer::Shape).is_none() && !self.layers.shape {
            0.0
        } else {
            self.exaggeration
        }
    }

    /// The layers that are on and used, in pop-over order, as one text ("Shape, Color, Light");
    /// the value of the Layers chip. `has_color` is false when the Color layer is on but no
    /// colour belongs to the shown height: Color is then left out and the text ends with
    /// [`NO_COLOR_NOTE`], so it says what the terrain shows.
    pub fn layers_text(&self, has_color: bool) -> String {
        let on: Vec<&str> = ViewLayer::ALL
            .into_iter()
            .filter(|l| self.layer_shown(*l) && (has_color || *l != ViewLayer::Color))
            .map(ViewLayer::label)
            .collect();
        let text = if on.is_empty() {
            "None".to_string()
        } else {
            on.join(", ")
        };
        if !has_color && self.layer_shown(ViewLayer::Color) {
            format!("{text}. {NO_COLOR_NOTE}")
        } else {
            text
        }
    }
}

/// What the Layers control shows next to the switches, from the document and the preview (the
/// viewport puts it into `AppCtx::ext` each frame for the inspector's View tab).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayersInfo {
    /// The colours that belong to the shown height, (node id, label), when there are 2 or more:
    /// the "Color from" chooser.
    pub color_choices: Vec<(u64, String)>,
    /// The caption under Color: "Color from <node>" or "No color for this height".
    pub color_note: Option<String>,
    /// The caption under Shape when a viewed colour is draped: "Shape from <node>".
    pub shape_note: Option<String>,
    /// The caption under Water: "Water from <node>".
    pub water_note: Option<String>,
    /// The relief the Globe view draws with now (the Auto value while Auto is on). The Relief
    /// slider shows it, and starts from it when Auto is switched off.
    pub globe_relief: Option<f64>,
}

/// The caption (and header chip) when the Color layer is on but no colour belongs to the shown
/// height (design 1.3).
pub const NO_COLOR_NOTE: &str = "No color for this height";

/// Height of one layer row (HIG targets are at least 24 x 24).
const LAYER_ROW_HEIGHT: f32 = 28.0;
/// Width of the "Color from" chooser.
const COLOR_FROM_WIDTH: f32 = 150.0;

/// The Layers control (design 2.4): one row per layer with its switch and its shortcut, the
/// "Color from" chooser (2 or more colours) and the captions. A layer the display mode does not
/// use is disabled with its value kept. Used by the Layers pop-over and the View tab. Returns
/// true when a value changed.
pub fn layers_ui(ui: &mut Ui, v: &mut ViewOptions, info: &LayersInfo) -> bool {
    let before = *v;
    let keymap = Keymap::new();
    for layer in ViewLayer::ALL {
        let reason = v.layer_disabled_reason(layer);
        let mut on = v.layer(layer);
        ui.horizontal(|ui| {
            ui.set_min_height(LAYER_ROW_HEIGHT);
            ui.add_enabled_ui(reason.is_none(), |ui| {
                let r = controls::checkbox(ui, &mut on, layer.label());
                if let Some(text) = reason {
                    r.on_disabled_hover_text(text);
                }
            });
            if let Some(keys) = keymap.shortcut_text(layer.action_id()) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    controls::key_cap(ui, &keys);
                });
            }
        });
        if reason.is_none() {
            v.set_layer(layer, on);
        }
        let note = match layer {
            ViewLayer::Shape => info.shape_note.as_deref(),
            ViewLayer::Color => {
                if v.layer_shown(layer) {
                    color_from_ui(ui, v, &info.color_choices);
                }
                info.color_note.as_deref()
            }
            ViewLayer::Water => info.water_note.as_deref(),
            _ => None,
        };
        if let Some(note) = note.filter(|_| v.layer_shown(layer)) {
            caption(ui, note);
        }
    }
    *v != before
}

/// The "Color from" chooser: Automatic, then each colour that belongs to the shown height.
fn color_from_ui(ui: &mut Ui, v: &mut ViewOptions, choices: &[(u64, String)]) {
    if choices.len() < 2 {
        return;
    }
    let mut labels = vec!["Automatic"];
    labels.extend(choices.iter().map(|(_, l)| l.as_str()));
    let mut idx = v
        .color_from
        .and_then(|id| choices.iter().position(|(n, _)| *n == id))
        .map_or(0, |i| i + 1);
    ui.horizontal(|ui| {
        ui.add_space(22.0);
        controls::label(ui, "Color from");
        ui.add(PopupMenu::new("Color from", &mut idx, &labels).width(COLOR_FROM_WIDTH));
    });
    v.color_from = idx
        .checked_sub(1)
        .and_then(|i| choices.get(i))
        .map(|(n, _)| *n);
}

/// Draw the View tab; returns true when a value changed.
pub fn view_tab_ui(ui: &mut Ui, v: &mut ViewOptions) -> bool {
    view_tab_ui_with(ui, v, &LayersInfo::default())
}

/// [`view_tab_ui`] with the captions and choices of the Layers section (`info.water_note`, HA1:
/// "Water from <node>" under the Water switch while it is on).
pub fn view_tab_ui_with(ui: &mut Ui, v: &mut ViewOptions, info: &LayersInfo) -> bool {
    let before = *v;
    controls::section_header(ui, "Layers");
    layers_ui(ui, v, info);
    ui.add_space(8.0);
    controls::section_header(ui, "Display");
    let modes = DisplayMode::available_modes();
    let labels: Vec<&str> = modes.iter().map(|m| m.label()).collect();
    let mut idx = modes.iter().position(|m| *m == v.mode).unwrap_or(0);
    ui.horizontal(|ui| {
        controls::label(ui, "Display mode");
        ui.add(PopupMenu::new("Display mode", &mut idx, &labels).width(150.0));
    });
    if let Some(m) = modes.get(idx) {
        v.mode = *m;
    }
    ui.add_space(8.0);
    controls::section_header(ui, "Sun");
    sun_ui(ui, v);
    ui.add_space(8.0);
    controls::section_header(ui, "Scene");
    ui.add(SliderField::new("Fog", &mut v.fog, 0.0..=1.0).decimals(2));
    ui.add(
        SliderField::new(
            "Exaggeration",
            &mut v.exaggeration,
            EXAGGERATION_RANGE.0..=EXAGGERATION_RANGE.1,
        )
        .decimals(2)
        .suffix("\u{d7}"),
    );
    controls::checkbox(ui, &mut v.grid, "Grid").on_hover_text("Draws grid lines on the terrain.");
    controls::checkbox(ui, &mut v.reference, "Reference overlay")
        .on_hover_text("Shows the reference image (Terrain > Reference overlay).");
    let flat = v.mode == DisplayMode::Flat2d;
    ui.add_enabled_ui(flat, |ui| {
        controls::checkbox(ui, &mut v.tiling, "Tiling preview")
            .on_hover_text("Repeats the terrain to check that its edges meet.")
            .on_disabled_hover_text("Tiling preview: only in the Flat 2D display mode.");
        controls::checkbox(ui, &mut v.map_look, "Map look")
            .on_hover_text("Draws the map as in the Topographic display mode.")
            .on_disabled_hover_text("Map look: only in the Flat 2D display mode.");
    });
    ui.add_space(8.0);
    globe_ui(ui, v, info.globe_relief);
    *v = v.clamped();
    *v != before
}

/// Width of the Relief slider (points).
const RELIEF_SLIDER_WIDTH: f32 = 150.0;

/// The Globe section of the View tab: the Globe switch, Auto and the Relief slider
/// (logarithmic; disabled with Auto on, and then it shows the relief in use, `shown_relief`).
fn globe_ui(ui: &mut Ui, v: &mut ViewOptions, shown_relief: Option<f64>) {
    controls::section_header(ui, "Globe");
    let reason = v.globe_disabled_reason();
    ui.add_enabled_ui(reason.is_none(), |ui| {
        let r = controls::checkbox(ui, &mut v.globe, "Globe")
            .on_hover_text("Wraps the terrain onto a globe.");
        if let Some(text) = reason {
            r.on_disabled_hover_text(text);
        }
    });
    let mut auto = v.globe_relief.is_none();
    controls::checkbox(ui, &mut auto, "Auto")
        .on_hover_text("Sets the relief so the heights take 3 % of the globe radius.");
    // Switching Auto off keeps the relief on screen, so the globe does not jump.
    let mut relief = v
        .globe_relief
        .or(shown_relief)
        .unwrap_or(1.0)
        .clamp(GLOBE_RELIEF_RANGE.0, GLOBE_RELIEF_RANGE.1);
    ui.add_enabled_ui(!auto, |ui| {
        ui.horizontal(|ui| {
            let label = controls::label(ui, "Relief");
            let r = ui
                .add_sized(
                    [RELIEF_SLIDER_WIDTH, metrics::CONTROL_HEIGHT_DENSE],
                    egui::Slider::new(&mut relief, GLOBE_RELIEF_RANGE.0..=GLOBE_RELIEF_RANGE.1)
                        .logarithmic(true)
                        .max_decimals(2)
                        .prefix("\u{d7}"),
                )
                .labelled_by(label.id)
                .hit(ui, "Relief", HitRole::Slider);
            r.on_disabled_hover_text("Relief: set by Auto.");
        });
    });
    v.globe_relief = (!auto).then_some(relief);
}

/// The Sun section (the View tab and the Sun menu of the viewport toolbar): sun azimuth and
/// elevation, softness, shadows and AO. Returns true when a value changed.
pub fn sun_ui(ui: &mut Ui, v: &mut ViewOptions) -> bool {
    let before = *v;
    ui.add(
        SliderField::new("Sun azimuth", &mut v.sun_azimuth_deg, 0.0..=360.0)
            .decimals(0)
            .suffix("\u{b0}"),
    );
    ui.add(
        SliderField::new("Sun elevation", &mut v.sun_elevation_deg, 1.0..=90.0)
            .decimals(0)
            .suffix("\u{b0}"),
    );
    ui.add(
        SliderField::new(
            "Softness",
            &mut v.softness_deg,
            SOFTNESS_RANGE.0..=SOFTNESS_RANGE.1,
        )
        .decimals(2)
        .suffix("\u{b0}"),
    );
    controls::checkbox(ui, &mut v.shadows, "Shadows");
    if v.globe_shown() {
        caption(ui, SHADOWS_GLOBE_NOTE);
    }
    controls::checkbox(ui, &mut v.ao, "AO");
    *v = v.clamped();
    *v != before
}

/// The display mode menu of the viewport toolbar: one item for each mode of
/// [`DisplayMode::MENU`], the current mode checked. Returns true when the mode changed.
pub fn display_mode_menu(ui: &mut Ui, v: &mut ViewOptions) -> bool {
    let mut changed = false;
    for m in DisplayMode::available_modes() {
        let item =
            terrane_ui_kit::widgets::popup_menu::MenuItem::new(m.label()).checked(v.mode == m);
        if ui.add(item).clicked() && v.mode != m {
            v.mode = m;
            changed = true;
        }
    }
    changed
}

/// A secondary caption under a layer switch.
fn caption(ui: &mut Ui, note: &str) {
    let t = terrane_ui_kit::theme::tokens(ui.ctx());
    ui.add(
        egui::Label::new(
            egui::RichText::new(note)
                .font(terrane_ui_kit::fonts::TextRole::Caption.font())
                .color(t.text_secondary),
        )
        .selectable(false),
    );
}

/// The inspector's View tab (plan 4 "Inspector tabs"): [`view_tab_ui`] on the viewport's shared
/// [`crate::ViewState`] in `ext`. A change is written back, and the viewport takes it on its next
/// frame (it compares the shared value with what it last wrote). Before the viewport has drawn
/// once there is nothing to edit, and the tab says so. Returns true when a value changed.
///
/// The app installs this as `InspectorTabs::view` (terrane-app `panels::install_tabs`).
pub fn shared_view_tab_ui(ui: &mut Ui, ext: &mut Extensions) -> bool {
    shared_view_tab_ui_with(ui, ext, None, None)
}

/// [`shared_view_tab_ui`] with the source of the water on screen (see [`view_tab_ui_with`]).
/// The other captions and choices of the Layers section come from the [`LayersInfo`] the
/// viewport put into `ext`. `reveal` is a rectangle to scroll to (`UiState::inspector_reveal`).
pub fn shared_view_tab_ui_with(
    ui: &mut Ui,
    ext: &mut Extensions,
    water_from: Option<&str>,
    reveal: Option<egui::Rect>,
) -> bool {
    let Some(mut s) = ext.get::<crate::ViewState>().copied() else {
        controls::label(ui, "The viewport is not open.");
        return false;
    };
    let mut info = ext.get::<LayersInfo>().cloned().unwrap_or_default();
    if let Some(w) = water_from {
        info.water_note = Some(w.to_string());
    }
    let mut v = s.view;
    // The tab is taller than a short window (the Globe section is last), so it scrolls like the
    // Node tab of the inspector.
    let changed = egui::ScrollArea::vertical()
        .id_salt("inspector-view-tab")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(rect) = reveal {
                scroll_into_view(ui, rect);
            }
            view_tab_ui_with(ui, &mut v, &info)
        })
        .inner;
    if !changed {
        return false;
    }
    s.view = v;
    ext.insert(s);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_have_labels_and_availability() {
        assert_eq!(DisplayMode::default(), DisplayMode::Lit);
        assert_eq!(DisplayMode::ALL.len(), 12);
        assert_eq!(DisplayMode::available_modes().len(), 9);
        assert_eq!(DisplayMode::available_modes(), DisplayMode::MENU);
        for m in DisplayMode::ALL {
            assert_eq!(DisplayMode::from_label(m.label()), Some(m));
        }
        assert_eq!(
            DisplayMode::from_label("height RAMP"),
            Some(DisplayMode::HeightRamp)
        );
        assert_eq!(DisplayMode::from_label("x"), None);
        assert!(DisplayMode::Flat2d.available());
        assert!(DisplayMode::MaskOverlay.available());
        assert!(DisplayMode::ContourOverlay.available());
        assert_eq!(DisplayMode::Topographic.label(), "Topographic");
        assert_eq!(
            DisplayMode::from_label("topographic"),
            Some(DisplayMode::Topographic)
        );
    }

    #[test]
    fn topographic_follows_the_height_ramp_in_the_menu() {
        let labels: Vec<&str> = DisplayMode::available_modes()
            .iter()
            .map(|m| m.label())
            .collect();
        let ramp = labels.iter().position(|l| *l == "Height ramp");
        assert_eq!(ramp.map(|i| labels[i + 1]), Some("Topographic"));
        let j = serde_json::to_value(DisplayMode::Topographic).unwrap();
        assert_eq!(j, "topographic");
    }

    #[test]
    fn options_clamp_and_compare() {
        let v = ViewOptions {
            sun_azimuth_deg: -45.0,
            sun_elevation_deg: 0.0,
            softness_deg: f64::NAN,
            fog: 3.0,
            exaggeration: 100.0,
            mode: DisplayMode::Flat2d,
            ..ViewOptions::default()
        }
        .clamped();
        assert_eq!(v.sun_azimuth_deg, 315.0);
        assert_eq!(v.sun_elevation_deg, 1.0);
        assert_eq!(v.softness_deg, 0.267);
        assert_eq!(v.fog, 1.0);
        assert_eq!(v.exaggeration, 4.0);
        assert_eq!(v.mode, DisplayMode::Flat2d);
        let d = ViewOptions::default();
        assert!(d.water && !d.grid && !d.reference && !d.tiling && !d.map_look);
        assert!(!d.light_maps_differ(&ViewOptions { fog: 0.5, ..d }));
        assert!(d.light_maps_differ(&ViewOptions {
            sun_elevation_deg: 10.0,
            ..d
        }));
        let j = serde_json::to_value(d).unwrap();
        assert_eq!(j["mode"], "lit");
        let back: ViewOptions =
            serde_json::from_value(serde_json::json!({"mode": "slope"})).unwrap();
        assert_eq!(back.mode, DisplayMode::Slope);
        assert_eq!(back.exaggeration, 1.0);
    }

    #[test]
    fn view_tab_draws_and_reports_no_change_without_input() {
        let ctx = egui::Context::default();
        let mut v = ViewOptions::default();
        let mut changed = true;
        crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
            changed = view_tab_ui(ui, &mut v);
        });
        assert!(!changed);
        let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
        assert!(reg.by_label("Display mode").is_some());
        assert!(reg.by_label("Sun azimuth").is_some());
    }

    /// Height of the View tab drawn with `water` and the note `note`.
    fn tab_height(water: bool, note: Option<&str>) -> f32 {
        let ctx = egui::Context::default();
        let mut v = ViewOptions {
            water,
            ..ViewOptions::default()
        };
        let mut h = 0.0;
        crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
            let info = LayersInfo {
                water_note: note.map(str::to_string),
                ..LayersInfo::default()
            };
            assert!(!view_tab_ui_with(ui, &mut v, &info));
            h = ui.min_rect().height();
        });
        let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
        assert!(reg.undersized_targets().is_empty(), "HIG rule 2");
        h
    }

    #[test]
    fn the_water_note_shows_only_with_water_on() {
        let bare = tab_height(true, None);
        assert_eq!(bare, tab_height(false, None));
        assert!(tab_height(true, Some("Water from Water Bodies")) > bare);
        // Water off: no note, whatever the source
        assert_eq!(tab_height(false, Some("Water from Water Bodies")), bare);
    }

    /// Clicks the control labelled `label` in [`view_tab_ui`]; returns whether a value changed.
    fn click_in_view_tab(v: &mut ViewOptions, label: &str) -> bool {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            view_tab_ui(ui, v);
        });
        let at = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
            .by_label(label)
            .unwrap_or_else(|| panic!("{label}"))
            .rect
            .center();
        let click = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut any = false;
        for events in [
            vec![Event::PointerMoved(at)],
            vec![click(true)],
            vec![click(false)],
            vec![],
        ] {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                any |= view_tab_ui(ui, v);
            });
        }
        any
    }

    #[test]
    fn water_grid_and_reference_can_be_switched() {
        for (label, get) in [
            (
                "Water",
                (|v: &ViewOptions| v.water) as fn(&ViewOptions) -> bool,
            ),
            ("Grid", |v: &ViewOptions| v.grid),
            ("Reference overlay", |v: &ViewOptions| v.reference),
        ] {
            let mut v = ViewOptions::default();
            let before = get(&v);
            assert!(click_in_view_tab(&mut v, label), "{label}");
            assert_eq!(get(&v), !before, "{label}");
        }
    }

    #[test]
    fn the_map_look_works_only_in_flat_2d() {
        let mut v = ViewOptions::default();
        assert!(!click_in_view_tab(&mut v, "Map look"));
        assert!(!v.map_look);
        let mut v = ViewOptions {
            mode: DisplayMode::Flat2d,
            ..ViewOptions::default()
        };
        assert!(click_in_view_tab(&mut v, "Map look"));
        assert!(v.map_look);
    }

    #[test]
    fn the_tiling_preview_works_only_in_flat_2d() {
        let mut v = ViewOptions::default();
        assert!(!click_in_view_tab(&mut v, "Tiling preview"));
        assert!(!v.tiling);
        let mut v = ViewOptions {
            mode: DisplayMode::Flat2d,
            ..ViewOptions::default()
        };
        assert!(click_in_view_tab(&mut v, "Tiling preview"));
        assert!(v.tiling);
    }

    #[test]
    fn the_shared_view_tab_edits_the_viewport_state() {
        use egui::{Event, PointerButton, Pos2, RawInput};
        let ctx = egui::Context::default();
        let mut ext = Extensions::new();
        // nothing to edit before the viewport drew once
        let mut changed = true;
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            changed = shared_view_tab_ui(ui, &mut ext);
        });
        assert!(!changed);
        assert!(ext.get::<crate::ViewState>().is_none());
        let before = crate::ViewState::default();
        ext.insert(before);
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            changed = shared_view_tab_ui(ui, &mut ext);
        });
        assert!(!changed);
        assert_eq!(ext.get::<crate::ViewState>().copied(), Some(before));
        // click the Shadows checkbox
        let at: Pos2 = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
            .by_label("Shadows")
            .expect("Shadows")
            .rect
            .center();
        let click = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut any = false;
        for events in [
            vec![Event::PointerMoved(at)],
            vec![click(true)],
            vec![click(false)],
            vec![],
        ] {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                any |= shared_view_tab_ui(ui, &mut ext);
            });
        }
        assert!(any);
        let after = ext.get::<crate::ViewState>().copied().expect("state");
        assert_eq!(after.view.shadows, !before.view.shadows);
        assert_eq!(after.camera, before.camera);
    }

    #[test]
    fn old_modes_load_as_lit_with_their_layer() {
        let load =
            |j: serde_json::Value| serde_json::from_value::<ViewOptions>(j).unwrap().clamped();
        let v = load(serde_json::json!({"mode": "albedo"}));
        assert_eq!(v.mode, DisplayMode::Lit);
        assert!(!v.layers.light && v.layers.shape && v.layers.color);
        let v = load(serde_json::json!({"mode": "mask_overlay"}));
        assert_eq!(v.mode, DisplayMode::Lit);
        assert!(v.layers.mask && v.layers.light);
        let v = load(serde_json::json!({"mode": "contour_overlay"}));
        assert_eq!(v.mode, DisplayMode::Lit);
        assert!(v.layers.contours && !v.layers.mask);
        // a file of HA1 keeps its water, and gets the default layers
        for water in [true, false] {
            let v = load(serde_json::json!({"mode": "slope", "water": water}));
            assert_eq!((v.mode, v.water), (DisplayMode::Slope, water));
        }
        let v = load(serde_json::json!({"mode": "slope"}));
        assert!(v.water, "a file from before the Water layer");
        assert_eq!(v.layers, ViewLayers::default());
        assert_eq!(v.color_from, None);
    }

    #[test]
    fn the_default_view_is_coloured_3d() {
        let v = ViewOptions::default();
        assert_eq!(v.mode, DisplayMode::Lit);
        let on: Vec<ViewLayer> = ViewLayer::ALL
            .into_iter()
            .filter(|l| v.layer_shown(*l))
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
        assert_eq!(
            v.layers_text(true),
            "Shape, Color, Light, Water, Points and curves"
        );
        assert_eq!(
            v.layers_text(false),
            "Shape, Light, Water, Points and curves. No color for this height"
        );
        assert_eq!(v.shown_exaggeration(), 1.0);
        // clamped keeps the layers
        let mut w = v;
        w.layers.contours = true;
        w.color_from = Some(7);
        assert_eq!(w.clamped(), w);
        let j = serde_json::to_value(w).unwrap();
        assert_eq!(j["layers"]["contours"], true);
        assert_eq!(j["color_from"], 7);
    }

    #[test]
    fn layers_follow_the_display_mode() {
        let mut v = ViewOptions::default();
        for mode in [
            DisplayMode::HeightRamp,
            DisplayMode::Slope,
            DisplayMode::Normal,
            DisplayMode::Topographic,
            DisplayMode::Ao,
            DisplayMode::Shadow,
            DisplayMode::LodLevels,
        ] {
            v.mode = mode;
            assert!(v.layer_shown(ViewLayer::Shape), "{mode:?}");
            for l in [ViewLayer::Color, ViewLayer::Light] {
                assert!(v.layer(l) && !v.layer_shown(l), "{mode:?} {l:?}");
                assert!(v.layer_disabled_reason(l).is_some());
            }
        }
        v.mode = DisplayMode::Flat2d;
        assert!(!v.layer_shown(ViewLayer::Shape));
        assert!(v.layer_shown(ViewLayer::Color) && v.layer_shown(ViewLayer::Light));
        v.map_look = true;
        assert!(!v.layer_shown(ViewLayer::Color) && !v.layer_shown(ViewLayer::Light));
        // Shape off flattens only where Shape applies
        v.layers.shape = false;
        assert_eq!(v.shown_exaggeration(), 1.0);
        v.mode = DisplayMode::Lit;
        assert_eq!(v.shown_exaggeration(), 0.0);
        assert!(v.light_maps_differ(&ViewOptions::default()));
        // water, points and the overlays apply in every mode
        for mode in DisplayMode::MENU {
            v.mode = mode;
            for l in [
                ViewLayer::Water,
                ViewLayer::Points,
                ViewLayer::Mask,
                ViewLayer::Contours,
            ] {
                assert!(v.layer_disabled_reason(l).is_none(), "{mode:?} {l:?}");
            }
        }
    }

    #[test]
    fn every_layer_switches_on_its_own() {
        for l in ViewLayer::ALL {
            let mut v = ViewOptions::default();
            let before = v;
            v.set_layer(l, !v.layer(l));
            assert_eq!(v.layer(l), !before.layer(l), "{l:?}");
            for other in ViewLayer::ALL.into_iter().filter(|o| *o != l) {
                assert_eq!(v.layer(other), before.layer(other), "{l:?} {other:?}");
            }
        }
    }

    /// The layer switches of [`layers_ui`] in mode `mode` after clicking `label`.
    fn click_in_layers(mode: DisplayMode, label: &str, info: &LayersInfo) -> ViewOptions {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let mut v = ViewOptions {
            mode,
            ..ViewOptions::default()
        };
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            layers_ui(ui, &mut v, info);
        });
        let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
        assert!(reg.undersized_targets().is_empty(), "HIG rule 2");
        let at = reg
            .by_label(label)
            .unwrap_or_else(|| panic!("{label}"))
            .rect
            .center();
        let click = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![Event::PointerMoved(at)],
            vec![click(true)],
            vec![click(false)],
            vec![],
        ] {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                layers_ui(ui, &mut v, info);
            });
        }
        v
    }

    #[test]
    fn each_layer_row_flips_its_switch() {
        let none = LayersInfo::default();
        for l in ViewLayer::ALL {
            let v = click_in_layers(DisplayMode::Lit, l.label(), &none);
            assert_eq!(v.layer(l), !l.on_by_default(), "{l:?}");
        }
    }

    #[test]
    fn disabled_rows_keep_their_value() {
        let none = LayersInfo::default();
        for l in [ViewLayer::Color, ViewLayer::Light] {
            let v = click_in_layers(DisplayMode::HeightRamp, l.label(), &none);
            assert!(v.layer(l), "{l:?}");
        }
        let v = click_in_layers(DisplayMode::Flat2d, "Shape", &none);
        assert!(v.layers.shape);
    }

    #[test]
    fn the_colour_chooser_shows_only_with_two_choices() {
        let ctx = egui::Context::default();
        let draw = |info: &LayersInfo| {
            let mut v = ViewOptions::default();
            crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
                assert!(!layers_ui(ui, &mut v, info));
            });
            terrane_ui_kit::hit::HitRegistry::frame(&ctx)
                .by_label("Color from")
                .is_some()
        };
        let one = LayersInfo {
            color_choices: vec![(3, "Output".into())],
            ..LayersInfo::default()
        };
        assert!(!draw(&one));
        let two = LayersInfo {
            color_choices: vec![(3, "Output".into()), (4, "Output 2".into())],
            ..LayersInfo::default()
        };
        assert!(draw(&two));
    }

    #[test]
    fn the_view_tab_scrolls_to_the_globe_section_in_a_short_window() {
        use egui::{Event, Modifiers, MouseWheelUnit, RawInput, Rect, pos2, vec2};
        let ctx = egui::Context::default();
        let mut ext = Extensions::new();
        ext.insert(crate::ViewState::default());
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 400.0));
        let auto_top = |events: Vec<Event>, ext: &mut Extensions| {
            let raw = RawInput {
                screen_rect: Some(screen),
                events,
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                shared_view_tab_ui(ui, ext);
            });
            terrane_ui_kit::hit::HitRegistry::frame(&ctx)
                .by_label("Auto")
                .expect("Auto")
                .rect
                .top()
        };
        let before = auto_top(vec![], &mut ext);
        assert!(
            before > screen.bottom(),
            "the Globe section starts below the window"
        );
        let wheel = vec![
            Event::PointerMoved(screen.center()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, -3000.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ];
        auto_top(wheel, &mut ext);
        let mut after = before;
        for _ in 0..30 {
            after = auto_top(vec![], &mut ext);
        }
        assert!(
            after < screen.bottom(),
            "Auto is in the window after a scroll: {after}"
        );
    }

    #[test]
    fn auto_off_keeps_the_relief_on_screen() {
        use egui::{Event, PointerButton, RawInput};
        const AUTO_RELIEF: f64 = 0.05;
        let ctx = egui::Context::default();
        let mut v = ViewOptions {
            globe: true,
            ..ViewOptions::default()
        };
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            globe_ui(ui, &mut v, Some(AUTO_RELIEF));
        });
        let at = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
            .by_label("Auto")
            .expect("Auto")
            .rect
            .center();
        let click = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![Event::PointerMoved(at)],
            vec![click(true)],
            vec![click(false)],
        ] {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                globe_ui(ui, &mut v, Some(AUTO_RELIEF));
            });
        }
        assert_eq!(v.globe_relief, Some(AUTO_RELIEF));
    }

    #[test]
    fn the_globe_section_draws_in_both_themes() {
        for theme in [
            terrane_ui_kit::theme::Theme::dark(),
            terrane_ui_kit::theme::Theme::light(),
        ] {
            let ctx = egui::Context::default();
            theme.apply(&ctx);
            let mut v = ViewOptions {
                globe: true,
                globe_relief: Some(4.0),
                ..ViewOptions::default()
            };
            crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
                globe_ui(ui, &mut v, Some(0.05));
            });
            let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
            assert_eq!(reg.by_label("Globe").and_then(|e| e.selected), Some(true));
            assert_eq!(reg.by_label("Auto").and_then(|e| e.selected), Some(false));
            let relief = reg
                .by_label("Relief")
                .expect("the Relief slider is registered");
            assert!(relief.enabled, "Relief is enabled with Auto off");
            assert!(reg.undersized_targets().is_empty());
            assert_eq!(v.globe_relief, Some(4.0));
        }
    }

    #[test]
    fn the_layers_draw_in_both_themes() {
        for dark in [true, false] {
            let ctx = egui::Context::default();
            let theme = if dark {
                terrane_ui_kit::theme::Theme::dark()
            } else {
                terrane_ui_kit::theme::Theme::light()
            };
            theme.apply(&ctx);
            let mut v = ViewOptions::default();
            let info = LayersInfo {
                color_note: Some("Color from Palette Map".into()),
                ..LayersInfo::default()
            };
            crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
                layers_ui(ui, &mut v, &info);
            });
            let reg = terrane_ui_kit::hit::HitRegistry::frame(&ctx);
            for l in ViewLayer::ALL {
                let e = reg.by_label(l.label()).unwrap_or_else(|| panic!("{l:?}"));
                assert_eq!(e.selected, Some(l.on_by_default()), "{l:?}");
            }
            assert!(reg.undersized_targets().is_empty());
        }
    }
}
