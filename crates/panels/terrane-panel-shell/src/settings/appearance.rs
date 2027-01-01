//! Settings > Appearance (plan 4 "Theme"): Theme (Dark, Light, Match system), Accent (the six
//! presets of the kit), UI scale (80-200 %), Reduce motion and Increase contrast. The values
//! live in `Prefs.ui`; the app core turns them into the kit's `ThemeSettings` every frame. The
//! place of the calculation progress is in the same section. Below them, Graph colors (Standard, Neon) and
//! Add missing nodes (Ask, Always, Never) in the section Graph, and Check for updates at
//! start (`Prefs.update`).

use egui::Ui;
use terrane_app_core::state::prefs::{
    MissingNodes, ProgressPlace, UI_SCALE_RANGE, UiPrefs, UpdatePrefs,
};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{checkbox, section_header};
use terrane_ui_kit::theme::{ThemeMode, tokens};
use terrane_ui_kit::tokens::{AccentPreset, GraphColors, metrics};
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::slider_field::SliderField;

/// Width of the label column in points (the inspector's label column).
pub const LABEL_WIDTH: f32 = 140.0;

/// Steps of the UI scale slider, in percent.
const SCALE_STEP_PERCENT: f64 = 10.0;

/// Draw the page into `ui`, editing `prefs`.
pub fn ui(ui: &mut Ui, prefs: &mut UiPrefs) {
    section_header(ui, "Appearance");
    theme_row(ui, prefs);
    accent_row(ui, prefs);
    scale_row(ui, prefs);
    progress_row(ui, prefs);
    ui.add_space(4.0);
    section_header(ui, "Accessibility");
    checkbox(ui, &mut prefs.reduce_motion, "Reduce motion");
    note(ui, "Turns animations off; the progress bar stands still.");
    checkbox(ui, &mut prefs.increase_contrast, "Increase contrast");
    note(ui, "Stronger borders and secondary text in both themes.");
    ui.add_space(4.0);
    section_header(ui, "Graph");
    colors_row(ui, prefs);
    missing_row(ui, prefs);
}

/// The colors of the graph and of the progress squares.
fn colors_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let looks = GraphColors::ALL;
    let current = looks.iter().position(|c| *c == prefs.graph_colors);
    let mut index = current.unwrap_or(0);
    let labels = looks.map(GraphColors::label);
    row(ui, GraphColors::TITLE, |ui| {
        ui.add(Segmented::new(GraphColors::TITLE, &mut index, &labels));
    });
    note(ui, GraphColors::NOTE);
    prefs.graph_colors = looks.get(index).copied().unwrap_or_default();
}

/// Where the squares of a running preview are.
fn progress_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let places = ProgressPlace::ALL;
    let current = places.iter().position(|p| *p == prefs.progress_place);
    let mut index = current.unwrap_or(0);
    let labels = places.map(ProgressPlace::label);
    row(ui, ProgressPlace::TITLE, |ui| {
        ui.add(Segmented::new(ProgressPlace::TITLE, &mut index, &labels));
    });
    note(ui, ProgressPlace::NOTE);
    prefs.progress_place = places.get(index).copied().unwrap_or_default();
}

/// What happens when a new node needs other nodes.
fn missing_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let modes = MissingNodes::ALL;
    let current = modes.iter().position(|m| *m == prefs.add_missing);
    let mut index = current.unwrap_or(0);
    let labels: Vec<&str> = modes.iter().map(|m| m.label()).collect();
    row(ui, "Add missing nodes", |ui| {
        ui.add(Segmented::new("Add missing nodes", &mut index, &labels));
    });
    note(
        ui,
        "A new node can need other nodes. Ask shows a button under its card.",
    );
    prefs.add_missing = modes.get(index).copied().unwrap_or_default();
}

/// The switch of the update check at start, with what it sends.
pub fn update_row(ui: &mut Ui, prefs: &mut UpdatePrefs) {
    ui.add_space(4.0);
    ui.separator();
    checkbox(ui, &mut prefs.at_start, "Check for updates at start");
    note(
        ui,
        "Asks GitHub for the newest version. Nothing about your projects is sent.",
    );
}

fn theme_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let modes = ThemeMode::ALL;
    let mut index = modes
        .iter()
        .position(|m| *m == prefs.theme_mode())
        .unwrap_or(0);
    let labels: Vec<&str> = modes.iter().map(|m| m.label()).collect();
    row(ui, "Theme", |ui| {
        ui.add(Segmented::new("Theme", &mut index, &labels));
    });
    if let Some(m) = modes.get(index)
        && *m != prefs.theme_mode()
    {
        prefs.set_theme_mode(*m);
    }
}

fn accent_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let labels: Vec<&str> = AccentPreset::ALL.iter().map(|a| a.label()).collect();
    let current = prefs.accent_preset().unwrap_or_default();
    let mut index = AccentPreset::ALL
        .iter()
        .position(|a| *a == current)
        .unwrap_or(0);
    row(ui, "Accent", |ui| {
        ui.add(Segmented::new("Accent", &mut index, &labels));
    });
    let chosen = AccentPreset::ALL.get(index).copied().unwrap_or_default();
    if chosen != current {
        prefs.accent = Some(chosen.label().to_string());
    }
}

fn scale_row(ui: &mut Ui, prefs: &mut UiPrefs) {
    let range = f64::from(UI_SCALE_RANGE.0) * 100.0..=f64::from(UI_SCALE_RANGE.1) * 100.0;
    let mut percent = (f64::from(prefs.scale) * 100.0).round();
    row(ui, "UI scale", |ui| {
        ui.add(
            SliderField::new("UI scale", &mut percent, range)
                .step(SCALE_STEP_PERCENT)
                .decimals(0)
                .suffix(" %")
                .show_label(false),
        );
    });
    let scale = (percent / 100.0) as f32;
    if (scale - prefs.scale).abs() > 1e-4 {
        prefs.scale = scale;
    }
}

/// A row with a fixed-width, left-aligned label before the control (the inspector's label
/// column).
pub fn row(ui: &mut Ui, label: &str, control: impl FnOnce(&mut Ui)) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(LABEL_WIDTH, metrics::MIN_TARGET),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.label(TextRole::Label.rich(label).color(t.text_secondary));
            },
        );
        control(ui);
    });
}

/// A secondary line under a control.
pub fn note(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_switch_names_every_mode() {
        let labels: Vec<&str> = ThemeMode::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(labels, ["Dark", "Light", "Match system"]);
        let mut p = UiPrefs::default();
        for m in ThemeMode::ALL {
            p.set_theme_mode(m);
            assert_eq!(p.theme_mode(), m);
        }
    }
}
