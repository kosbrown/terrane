//! View tab (plan 4 "Inspector tabs": View = display mode, sun, softness, AO, fog, exaggeration,
//! water, grid, reference overlay). Owner: A7.
//!
//! [`ViewOptions`] is the viewport's look; the panel keeps it in [`crate::ViewState`] (shared
//! through `AppCtx::ext`, so the inspector's View tab and the viewport's own View popover edit
//! the same value). [`view_tab_ui`] draws the controls. Water, grid, the tiling preview and the
//! map look of Flat 2D and the reference overlay switch the renderer features of V2 (the render
//! bridge of terrane-app maps them onto `terrane-view`).

use egui::Ui;
use serde::{Deserialize, Serialize};
use terrane_app_core::panel::Extensions;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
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

    /// The modes that can be picked now.
    pub fn available_modes() -> Vec<DisplayMode> {
        Self::ALL.into_iter().filter(|m| m.available()).collect()
    }

    /// The mode with this label.
    pub fn from_label(s: &str) -> Option<DisplayMode> {
        Self::ALL
            .into_iter()
            .find(|m| m.label().eq_ignore_ascii_case(s))
    }
}

/// The look of the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewOptions {
    pub mode: DisplayMode,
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
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Lit,
            sun_azimuth_deg: 315.0,
            sun_elevation_deg: 35.0,
            softness_deg: 0.267,
            ao: true,
            shadows: true,
            fog: 0.0,
            exaggeration: 1.0,
            water: false,
            grid: false,
            reference: false,
            tiling: false,
            map_look: false,
        }
    }
}

/// Range of the exaggeration slider.
pub const EXAGGERATION_RANGE: (f64, f64) = (0.25, 4.0);
/// Range of the softness slider (degrees).
pub const SOFTNESS_RANGE: (f64, f64) = (0.1, 5.0);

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
        if !self.mode.available() {
            self.mode = DisplayMode::Lit;
        }
        self
    }

    /// Whether `other` needs new light maps (sun, softness or exaggeration changed).
    pub fn light_maps_differ(&self, other: &ViewOptions) -> bool {
        self.sun_azimuth_deg != other.sun_azimuth_deg
            || self.sun_elevation_deg != other.sun_elevation_deg
            || self.softness_deg != other.softness_deg
            || self.exaggeration != other.exaggeration
    }
}

/// Draw the View tab; returns true when a value changed.
pub fn view_tab_ui(ui: &mut Ui, v: &mut ViewOptions) -> bool {
    view_tab_ui_with(ui, v, None)
}

/// [`view_tab_ui`] with the source of the water on screen (HA1): `water_from` is the note
/// "Water from <node>" shown under the Water switch while it is on.
pub fn view_tab_ui_with(ui: &mut Ui, v: &mut ViewOptions, water_from: Option<&str>) -> bool {
    let before = *v;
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
    controls::checkbox(ui, &mut v.ao, "AO");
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
    controls::checkbox(ui, &mut v.water, "Water").on_hover_text(
        "Shows water on the terrain: a viewed water depth, or the water depth of the node whose \
         height is viewed.",
    );
    if before.water
        && let Some(note) = water_from
    {
        water_note(ui, note);
    }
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
    *v = v.clamped();
    *v != before
}

/// The secondary caption under the Water switch.
fn water_note(ui: &mut Ui, note: &str) {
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
    shared_view_tab_ui_with(ui, ext, None)
}

/// [`shared_view_tab_ui`] with the source of the water on screen (see [`view_tab_ui_with`]).
pub fn shared_view_tab_ui_with(
    ui: &mut Ui,
    ext: &mut Extensions,
    water_from: Option<&str>,
) -> bool {
    let Some(mut s) = ext.get::<crate::ViewState>().copied() else {
        controls::label(ui, "The viewport is not open.");
        return false;
    };
    let mut v = s.view;
    if !view_tab_ui_with(ui, &mut v, water_from) {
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
        assert_eq!(DisplayMode::available_modes().len(), 12);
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
        assert!(!d.water && !d.grid && !d.reference && !d.tiling && !d.map_look);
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
            assert!(!view_tab_ui_with(ui, &mut v, note));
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
    fn water_grid_and_reference_can_be_switched_on() {
        for (label, get) in [
            (
                "Water",
                (|v: &ViewOptions| v.water) as fn(&ViewOptions) -> bool,
            ),
            ("Grid", |v: &ViewOptions| v.grid),
            ("Reference overlay", |v: &ViewOptions| v.reference),
        ] {
            let mut v = ViewOptions::default();
            assert!(click_in_view_tab(&mut v, label), "{label}");
            assert!(get(&v), "{label}");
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
}
