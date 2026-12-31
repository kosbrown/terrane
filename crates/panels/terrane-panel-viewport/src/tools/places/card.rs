//! The card beside the selected place: its kind, its people, and Delete.

use egui::{Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, vec2};
use terrane_app_core::state::AppState;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use super::rows::{Kind, What};
use super::{Mark, Next, PlacesTool};

const SIZE: Vec2 = vec2(362.0, 184.0);
const SIZE_DELETED: Vec2 = vec2(292.0, 104.0);
const PAD: f32 = 12.0;
/// From the middle of the mark to the card.
const GAP: f32 = 26.0;
/// The largest number that the field People takes.
const MOST_PEOPLE: f64 = 1_000_000.0;

/// The card right of the mark at `anchor`; left, above or below when there is no room.
pub fn rect_beside(anchor: Pos2, view: Rect, deleted: bool) -> Rect {
    let size = if deleted { SIZE_DELETED } else { SIZE };
    // the bar of the tool lies at the bottom
    let room = Rect::from_min_max(
        view.min + Vec2::splat(PAD),
        view.max - vec2(PAD, PAD + 80.0),
    );
    let place = |v: f32, min: f32, max: f32| v.min(max).max(min);
    let x = place(anchor.x - size.x * 0.5, room.min.x, room.max.x - size.x);
    let y = place(anchor.y - size.y * 0.5, room.min.y, room.max.y - size.y);
    let beside = [
        Pos2::new(anchor.x + GAP, y),
        Pos2::new(anchor.x - GAP - size.x, y),
        Pos2::new(x, anchor.y - GAP - size.y),
        Pos2::new(x, anchor.y + GAP),
    ];
    let fits = beside
        .into_iter()
        .map(|min| Rect::from_min_size(min, size))
        .find(|r| room.contains_rect(*r));
    fits.unwrap_or(Rect::from_min_size(Pos2::new(x, y), size))
}

/// A number with a comma between the thousands.
fn thousands(n: f64) -> String {
    let digits = format!("{:.0}", n.max(0.0));
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What the text of the field People means: `Some(None)` for an empty field, `None` for a text
/// that is not a number.
fn people_of(text: &str) -> Option<Option<f64>> {
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',')
        .collect();
    if digits.is_empty() {
        return Some(None);
    }
    let n: f64 = digits.parse().ok()?;
    n.is_finite()
        .then(|| (n >= 1.0).then(|| n.round().min(MOST_PEOPLE)))
}

impl PlacesTool {
    /// Draw the card of the selected place and take its edits.
    pub fn card(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState) {
        let (Some(r), Some(m)) = (self.card_rect(rect), self.selected_mark()) else {
            return;
        };
        // the card, not the map, takes a click between its controls
        ui.interact(r, ui.scope_id().with("place-card"), Sense::click_and_drag());
        let t = tokens(ui.ctx());
        ui.painter().rect(
            r,
            metrics::RADIUS_SURFACE as f32,
            t.card,
            Stroke::new(metrics::BORDER, t.control_border),
            StrokeKind::Inside,
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new("Place card", HitRole::Label, r)
                .with_value(m.kind.label())
                .with_pane("viewport"),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(r.shrink(PAD)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        if m.deleted() {
            self.deleted_ui(ui, app);
        } else {
            self.place_ui(ui, app, &m);
        }
    }

    fn deleted_ui(&mut self, ui: &mut Ui, app: &mut AppState) {
        let t = tokens(ui.ctx());
        controls::label(ui, TextRole::Label.rich("Deleted place").color(t.text));
        let text = "No place starts here by itself.";
        controls::label(ui, TextRole::Caption.rich(text).color(t.text_secondary));
        if ui.add(Button::new("Allow places here")).clicked() {
            self.delete(app);
        }
    }

    fn place_ui(&mut self, ui: &mut Ui, app: &mut AppState, m: &Mark) {
        let t = tokens(ui.ctx());
        let origin = match m.what.fixed_people() {
            _ if m.in_water => "In water: nobody lives here",
            Some(_) => "Always this many people",
            None => "Grows and shrinks by itself",
        };
        ui.horizontal(|ui| {
            controls::label(ui, TextRole::Label.rich(m.kind.label()).color(t.text));
            controls::label(ui, TextRole::Caption.rich(origin).color(t.text_secondary));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let fixed = m.what.fixed_people().is_some();
            let mut choice = |label: &str, on: bool, what: What| {
                if ui
                    .add(Button::new(label).selected(on).min_width(60.0))
                    .clicked()
                {
                    self.next = Next(what);
                    self.typed = None;
                    self.change(app, "Change place", what);
                }
            };
            choice("By itself", !fixed, What::ByItself);
            for k in Kind::ALL {
                choice(k.label(), fixed && k == m.kind, What::Kind(k));
            }
        });
        self.people_ui(ui, app, m);
        let feeds = match m.can_feed {
            Some(n) => format!("People that land and trade can feed: {}", thousands(n)),
            None => "People that land and trade can feed: not known yet".to_string(),
        };
        controls::label(ui, TextRole::Caption.rich(&feeds).color(t.text_secondary));
        let delete = Button::new("Delete")
            .kind(ButtonKind::Destructive)
            .icon(Icon::Trash);
        if ui.add(delete).clicked() {
            self.delete(app);
        }
    }

    fn people_ui(&mut self, ui: &mut Ui, app: &mut AppState, m: &Mark) {
        let t = tokens(ui.ctx());
        let number = match m.what {
            What::People(n) => Some(n),
            _ => None,
        };
        // an empty field shows the people that live here now
        let now = m.people.map(thousands).unwrap_or_default();
        ui.horizontal(|ui| {
            controls::label(ui, TextRole::Body.rich("People").color(t.text));
            let mut text = match &self.typed {
                Some(s) => s.clone(),
                None => number.map(thousands).unwrap_or_default(),
            };
            let field = egui::TextEdit::singleline(&mut text)
                .hint_text(now)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, metrics::CONTROL_HEIGHT))
                .desired_width(88.0);
            let r = ui.add(field);
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response("People", HitRole::NumberField, &r)
                    .with_value(text.clone())
                    .with_pane("viewport"),
            );
            if r.changed() {
                self.typed = Some(text.clone());
            }
            if r.lost_focus() {
                let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
                let typed = self.typed.take().filter(|_| !cancelled);
                match typed.as_deref().and_then(people_of) {
                    Some(Some(n)) => self.change(app, "Set people", What::People(n)),
                    Some(None) if number.is_some() => {
                        self.change(app, "Set people", What::Kind(m.kind));
                    }
                    _ => {}
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stays_in_the_view_and_beside_the_mark() {
        let view = Rect::from_min_size(Pos2::new(230.0, 60.0), vec2(720.0, 560.0));
        for (x, y) in [(240.0, 70.0), (940.0, 610.0), (600.0, 300.0), (590.0, 90.0)] {
            let anchor = Pos2::new(x, y);
            for deleted in [false, true] {
                let r = rect_beside(anchor, view, deleted);
                assert!(view.contains_rect(r), "{anchor} {r}");
                assert!(!r.contains(anchor), "{anchor} {r}");
            }
        }
    }

    #[test]
    fn the_text_of_people() {
        assert_eq!(people_of(""), Some(None));
        assert_eq!(people_of("0"), Some(None));
        assert_eq!(people_of("2,500"), Some(Some(2500.0)));
        assert_eq!(people_of("many"), None);
        assert_eq!(people_of("9e99"), Some(Some(MOST_PEOPLE)));
        assert_eq!(thousands(1234567.0), "1,234,567");
        assert_eq!(thousands(40.0), "40");
    }
}
