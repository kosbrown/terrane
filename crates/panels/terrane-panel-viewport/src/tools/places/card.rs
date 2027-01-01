//! The card beside the selected place: its kind, its people, and Delete.

use egui::{Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, vec2};
use terrane_app_core::state::AppState;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use super::handles::whole_turn;
use super::rows::{Kind, Row, What};
use super::{Edit, MAX_LOOK, Mark, Next, PlacesTool};

const SIZE: Vec2 = vec2(372.0, 184.0);
const SIZE_DELETED: Vec2 = vec2(292.0, 104.0);
const PAD: f32 = 12.0;
/// From the middle of the mark to the card, when there is no room for the ring.
const GAP: f32 = 26.0;
/// The largest number that the field People takes.
pub(super) const MOST_PEOPLE: f64 = 1_000_000.0;

/// The card right of the mark at `anchor`; left, above or below when there is no room. It leaves
/// `reach` points free for the ring, or less in a small view.
pub fn rect_beside(anchor: Pos2, view: Rect, reach: f32, deleted: bool) -> Rect {
    let size = if deleted { SIZE_DELETED } else { SIZE };
    // the bar of the tool lies at the bottom
    let room = Rect::from_min_max(
        view.min + Vec2::splat(PAD),
        view.max - vec2(PAD, PAD + 80.0),
    );
    let place = |v: f32, min: f32, max: f32| v.min(max).max(min);
    let x = place(anchor.x - size.x * 0.5, room.min.x, room.max.x - size.x);
    let y = place(anchor.y - size.y * 0.5, room.min.y, room.max.y - size.y);
    let beside = |gap: f32| {
        [
            Pos2::new(anchor.x + gap, y),
            Pos2::new(anchor.x - gap - size.x, y),
            Pos2::new(x, anchor.y - gap - size.y),
            Pos2::new(x, anchor.y + gap),
        ]
    };
    let full = reach.max(GAP);
    let fits = [full, 0.5 * (full + GAP), GAP]
        .into_iter()
        .flat_map(beside)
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
        controls::label(ui, TextRole::Label.rich("Deleted settlement").color(t.text));
        let text = "No settlement starts here by itself.";
        controls::label(ui, TextRole::Caption.rich(text).color(t.text_secondary));
        if ui.add(Button::new("Allow settlements here")).clicked() {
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
        // A click on a button also ends the typing in a field: both edits come in one frame.
        let mut clicked: Vec<Edit> = Vec::new();
        let mut typed: Vec<Edit> = Vec::new();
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
                    if what != m.what {
                        clicked.push(("Change settlement", Box::new(move |r| r.what = what)));
                    }
                }
            };
            choice("By itself", !fixed, What::ByItself);
            for k in Kind::ALL {
                choice(k.label(), fixed && k == m.kind, What::Kind(k));
            }
        });
        ui.horizontal(|ui| {
            typed.extend(self.people_ui(ui, m));
            ui.add_space(4.0);
            self.turn_ui(ui, m, &mut typed, &mut clicked);
        });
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
        } else {
            typed.extend(clicked);
            self.change(app, m, typed);
        }
    }

    fn people_ui(&mut self, ui: &mut Ui, m: &Mark) -> Option<Edit> {
        let t = tokens(ui.ctx());
        let number = match m.what {
            What::People(n) => Some(n),
            _ => None,
        };
        // an empty field shows the people that live here now
        let now = m.people.map(thousands).unwrap_or_default();
        controls::label(ui, TextRole::Body.rich("People").color(t.text));
        let text = number.map(thousands).unwrap_or_default();
        let typed = typed_in(ui, "People", &mut self.typed, text, &now, 88.0);
        let what = match typed.as_deref().and_then(people_of)? {
            Some(n) => What::People(n),
            None if number.is_some() => What::Kind(m.kind),
            None => return None,
        };
        (what != m.what).then(|| -> Edit { ("Set people", Box::new(move |r| r.what = what)) })
    }

    /// The field Turn and the button New look. They do nothing for dots.
    fn turn_ui(&mut self, ui: &mut Ui, m: &Mark, typed: &mut Vec<Edit>, clicked: &mut Vec<Edit>) {
        let t = tokens(ui.ctx());
        ui.add_enabled_ui(self.turns(), |ui| {
            controls::label(ui, TextRole::Body.rich("Turn").color(t.text));
            let text = format!("{:.0}\u{b0}", m.turn);
            let now = typed_in(ui, "Turn", &mut self.typed_turn, text, "0\u{b0}", 52.0);
            if let Some(deg) = now.as_deref().and_then(degrees_of)
                && deg != m.turn
            {
                typed.push(("Turn settlement", Box::new(move |r| r.set_turn(deg))));
            }
            ui.add_space(4.0);
            if ui.add(Button::new("New look").icon(Icon::Dice)).clicked() {
                let next = |r: &mut Row| r.set_look(r.look() % MAX_LOOK + 1);
                clicked.push(("New look", Box::new(next)));
            }
        });
    }
}

/// What the text of the field Turn means, from 0 to 360 degrees.
fn degrees_of(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('\u{b0}').trim();
    let deg: f64 = if text.is_empty() {
        0.0
    } else {
        text.parse().ok()?
    };
    deg.is_finite().then(|| whole_turn(deg))
}

/// A field for a number. `typed` keeps the text while the user types. The result is the text when
/// the user leaves the field, but not with Escape.
fn typed_in(
    ui: &mut Ui,
    name: &str,
    typed: &mut Option<String>,
    text: String,
    hint: &str,
    width: f32,
) -> Option<String> {
    let mut text = typed.clone().unwrap_or(text);
    let field = egui::TextEdit::singleline(&mut text)
        .hint_text(hint)
        .align(egui::Align2::LEFT_CENTER)
        .min_size(vec2(0.0, metrics::CONTROL_HEIGHT))
        .desired_width(width);
    let r = ui.add(field);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(name, HitRole::NumberField, &r)
            .with_value(text.clone())
            .with_pane("viewport"),
    );
    if r.changed() {
        *typed = Some(text);
    }
    if !r.lost_focus() {
        return None;
    }
    let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
    typed.take().filter(|_| !cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stays_in_the_view_and_beside_the_mark() {
        let view = Rect::from_min_size(Pos2::new(230.0, 60.0), vec2(720.0, 560.0));
        for (x, y) in [(240.0, 70.0), (940.0, 610.0), (600.0, 300.0), (590.0, 90.0)] {
            let anchor = Pos2::new(x, y);
            for (deleted, reach) in [(false, 84.0), (false, 159.0), (true, 14.0)] {
                let r = rect_beside(anchor, view, reach, deleted);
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
        assert_eq!(degrees_of("-90\u{b0}"), Some(270.0));
        assert_eq!(degrees_of(" 45 "), Some(45.0));
        assert_eq!(degrees_of(""), Some(0.0));
        assert_eq!(degrees_of("north"), None);
    }
}
