//! The Palette Editor sheet: name, tags, gradient (K2's gradient editor), swatches (colour
//! wells) and a hex list that becomes the gradient. Save is one undo step. A built-in palette is
//! saved as a new palette of the user's, so the library itself never changes.

use egui::{Context, Ui};
use terrane_color::{Palette, PaletteSource, Rgba, Swatch};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{Button, text_field};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::widgets::color_well::ColorWell;
use terrane_ui_kit::widgets::gradient_editor::GradientEditor;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::hex::{gradient_of, parse_hex_list};

/// Title of the sheet (also its HitRegistry label).
pub const TITLE: &str = "Palette Editor";
/// Most swatches a palette keeps.
pub const MAX_SWATCHES: usize = 16;

/// What the sheet did this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorOutcome {
    Open,
    Save(Box<Palette>),
    Cancel,
}

/// The sheet's state: a working copy of the palette.
#[derive(Clone, Debug)]
pub struct PaletteEditor {
    pub working: Palette,
    /// True when Save makes a new palette (a built-in palette or a new one).
    pub is_new: bool,
    pub name: String,
    pub tags: String,
    pub hex: String,
    /// A line under the hex field (an error or what happened).
    pub message: Option<String>,
}

impl PaletteEditor {
    /// Edit `p`. `user` palettes keep their id; others are saved under `new_id`.
    pub fn open(p: &Palette, user: bool, new_id: String) -> Self {
        let mut working = p.clone();
        if !user {
            working.id = new_id;
            working.source = PaletteSource::User;
            working.tags.retain(|t| t != "curated" && t != "generated");
        }
        Self {
            name: working.name.clone(),
            tags: working.tags.join(", "),
            hex: String::new(),
            message: None,
            working,
            is_new: !user,
        }
    }

    /// Replace the gradient and the swatches with the colours of the hex field. Returns false
    /// (and sets the message) when the text is not a list of at least two colours.
    pub fn make_gradient(&mut self) -> bool {
        match parse_hex_list(&self.hex, 2).and_then(|c| gradient_of(&c).map(|g| (c, g))) {
            Some((colors, g)) => {
                self.working.gradient = g;
                self.working.swatches = colors.into_iter().map(Swatch::new).collect();
                self.message = Some(format!(
                    "{} colours make the gradient.",
                    self.working.swatches.len()
                ));
                true
            }
            None => {
                self.message =
                    Some("Type at least two hex colours, like #2f4a2a #8a7f6a #f2f4f7.".into());
                false
            }
        }
    }

    /// The palette to save, or a sentence saying what is missing.
    pub fn finish(&self) -> Result<Palette, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give the palette a name.".into());
        }
        let mut p = self.working.clone();
        p.name = name.to_string();
        p.tags = self
            .tags
            .split(',')
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        p.normalize().map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// Draw the sheet.
    pub fn show(&mut self, ctx: &Context) -> EditorOutcome {
        let title = if self.is_new {
            "Palette Editor: new palette"
        } else {
            TITLE
        };
        let mut make = false;
        let r = Sheet::new("terrane-colors-editor", title)
            .width(460.0)
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Save", SheetButtonRole::Default)
            .show(ctx, |ui| make = self.body(ui));
        if make {
            self.make_gradient();
        }
        if r.cancelled {
            return EditorOutcome::Cancel;
        }
        if r.pressed == Some(1) {
            return match self.finish() {
                Ok(p) => EditorOutcome::Save(Box::new(p)),
                Err(e) => {
                    self.message = Some(e);
                    EditorOutcome::Open
                }
            };
        }
        EditorOutcome::Open
    }

    fn body(&mut self, ui: &mut Ui) -> bool {
        let t = tokens(ui.ctx());
        let cap = |ui: &mut Ui, s: &str| {
            ui.label(TextRole::Caption.rich(s).color(t.text_secondary));
        };
        cap(ui, "Name");
        ui.scope(|ui| {
            ui.set_width(ui.available_width());
            text_field(ui, &mut self.name, "Palette name", "Name");
        });
        cap(ui, "Tags");
        text_field(ui, &mut self.tags, "Palette tags", "alpine, cold, rock");
        cap(ui, "Gradient");
        ui.add(GradientEditor::new(
            "Palette gradient",
            &mut self.working.gradient,
        ));
        cap(ui, "Swatches");
        ui.horizontal_wrapped(|ui| {
            for (i, s) in self.working.swatches.iter_mut().enumerate() {
                ui.add(ColorWell::new(format!("Swatch {}", i + 1), &mut s.color).show_hex(false));
            }
        });
        ui.horizontal(|ui| {
            let n = self.working.swatches.len();
            if ui
                .add_enabled(n < MAX_SWATCHES, Button::new("Add swatch").dense(true))
                .clicked()
            {
                let c = self.working.gradient.sample(if n == 0 { 0.5 } else { 1.0 });
                self.working.swatches.push(Swatch::new(c));
            }
            if ui
                .add_enabled(n > 0, Button::new("Remove swatch").dense(true))
                .clicked()
            {
                self.working.swatches.pop();
            }
            if ui
                .add_enabled(n >= 1, Button::new("Gradient from swatches").dense(true))
                .clicked()
            {
                let c: Vec<Rgba> = self.working.swatches.iter().map(|s| s.color).collect();
                if let Some(g) = gradient_of(&c) {
                    self.working.gradient = g;
                }
            }
        });
        cap(ui, "Hex colours");
        let mut make = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 130.0).max(120.0);
            ui.scope(|ui| {
                ui.set_width(w);
                let r = text_field(ui, &mut self.hex, "Hex colors", "#2f4a2a #8a7f6a #f2f4f7");
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    make = true;
                }
            });
            if ui.add(Button::new("Make gradient")).clicked() {
                make = true;
            }
        });
        if let Some(m) = &self.message {
            ui.add(egui::Label::new(TextRole::Caption.rich(m).color(t.text_secondary)).wrap());
        }
        make
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_color::Gradient;

    fn builtin_like() -> Palette {
        let mut p = Palette::new(
            "cur.x",
            "Alpine dawn",
            Gradient::two(Rgba::BLACK, Rgba::WHITE),
        );
        p.source = PaletteSource::Curated;
        p.tags = vec!["curated".into(), "alpine".into()];
        p
    }

    #[test]
    fn a_builtin_palette_is_saved_as_a_new_user_palette() {
        let e = PaletteEditor::open(&builtin_like(), false, "user.alpine-dawn".into());
        assert!(e.is_new);
        assert_eq!(e.tags, "alpine");
        let p = e.finish().unwrap();
        assert_eq!(p.id, "user.alpine-dawn");
        assert_eq!(p.source, PaletteSource::User);
        let mut u = p.clone();
        u.name = "Mine".into();
        let e = PaletteEditor::open(&u, true, "unused".into());
        assert!(!e.is_new);
        assert_eq!(e.finish().unwrap().id, "user.alpine-dawn");
    }

    #[test]
    fn the_hex_field_makes_the_gradient_and_swatches() {
        let mut e = PaletteEditor::open(&builtin_like(), false, "user.a".into());
        e.hex = "#203040, #6a8f4e, #f2f0e8".into();
        assert!(e.make_gradient());
        assert_eq!(e.working.gradient.len(), 3);
        assert_eq!(e.working.swatches.len(), 3);
        assert_eq!(e.working.swatches[1].color.to_hex(), "#6a8f4e");
        e.hex = "alpine".into();
        assert!(!e.make_gradient());
        assert!(e.message.as_deref().unwrap_or("").contains("two hex"));
        assert_eq!(e.working.gradient.len(), 3, "unchanged");
    }

    #[test]
    fn names_and_tags_are_checked() {
        let mut e = PaletteEditor::open(&builtin_like(), false, "user.a".into());
        e.name = "   ".into();
        assert!(e.finish().is_err());
        e.name = " Snow line ".into();
        e.tags = "Cold, , snow ,cold".into();
        let p = e.finish().unwrap();
        assert_eq!(p.name, "Snow line");
        assert_eq!(p.tags, vec!["cold".to_string(), "snow".to_string()]);
    }
}
