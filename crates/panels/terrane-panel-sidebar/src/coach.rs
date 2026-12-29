//! The first-run offer of the guided tutorial (design C.1, C.6). It replaces the three coach
//! marks of M1 ("Find a node", "Your graph", "Build"), whose ideas are now steps of the lesson
//! "First terrain".
//!
//! When the About window of the start (or the Welcome sheet) closes for the first time, also
//! because the user opened a document or added a node beside it, one small card in the bottom-right corner of the 3D view offers the tutorial: "Start tutorial"
//! starts the first lesson that is not done, "Not now" closes it. Any answer is remembered
//! (`offer_seen` in the tutorial progress; the old `coach_marks_done` counts as seen), and
//! Help > Tutorials stays available.
//! The card never blocks input. Scripts see it as `/panels/welcome/coach` (0 while it shows,
//! null after), the probe of the coach marks.
//!
//! Keyboard and screen readers: when the card shows, "Start tutorial" gets the keyboard focus
//! unless the user already works on a document (Enter starts, Tab reaches "Not now"), so Tab does not reach the graph's quick add. Escape
//! means "Not now" only while a button of the card has the focus; an Escape that closes a menu
//! or a pop-up elsewhere leaves the offer. The card is an AccessKit group "New to Terrane?"
//! and its text is read in a polite live region when it shows.

use egui::{Context, CornerRadius, Frame, Id, Margin, Pos2, Rect, Stroke, Vec2};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::tutorial_card::BOTTOM_RESERVE;

/// The card's title (its HitRegistry label, role popover).
pub const TITLE: &str = "New to Terrane?";
/// The button that starts the tutorial (the default button).
pub const START: &str = "Start tutorial";
/// The button that closes the offer.
pub const NOT_NOW: &str = "Not now";
/// Width of the card in points.
const WIDTH: f32 = 300.0;
/// Space between the card and the edge of the 3D view.
const MARGIN: f32 = 12.0;
/// Height of the card used for its first placement (it measures itself after one frame).
const FIRST_HEIGHT: f32 = 110.0;
/// The sentences of the card (`{minutes}` is the length of the first lesson).
fn lines(minutes: u32) -> [String; 2] {
    [
        "A short tutorial shows the main steps.".to_string(),
        format!("It takes about {minutes} minutes."),
    ]
}

/// The user's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferChoice {
    Start,
    NotNow,
}

/// The offer card's state.
#[derive(Debug, Default)]
pub struct Offer {
    shown: bool,
    height: Option<f32>,
    /// Give "Start tutorial" the focus in the next frame (the card just appeared).
    focus_start: bool,
    /// A button of the card had the keyboard focus in the last frame.
    had_focus: bool,
}

impl Offer {
    /// 0 while the card shows (the probe of the old coach marks), else `None`.
    pub fn step(&self) -> Option<usize> {
        self.shown.then_some(0)
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Show the card, unless the offer was answered before. `focus`: its default button
    /// takes the keyboard focus.
    pub fn start(&mut self, seen: bool, focus: bool) {
        if !seen {
            self.shown = true;
            self.focus_start = focus;
        }
    }

    /// Hide the card without an answer (the tutorial started from somewhere else).
    pub fn hide(&mut self) {
        self.shown = false;
    }

    /// Draw the card in the bottom-right corner of `area` (the 3D view); returns the answer.
    pub fn ui(&mut self, ctx: &Context, area: Rect, minutes: u32) -> Option<OfferChoice> {
        if !self.shown {
            return None;
        }
        // egui drops the focus on Escape before widgets run: the last frame's focus counts
        if self.had_focus && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.shown = false;
            self.had_focus = false;
            return Some(OfferChoice::NotNow);
        }
        let size = Vec2::new(WIDTH, self.height.unwrap_or(FIRST_HEIGHT));
        let t = tokens(ctx);
        let mut choice = None;
        let mut focus = false;
        let focus_start = std::mem::take(&mut self.focus_start);
        let shown = egui::Area::new(egui::Id::unique("terrane-tutorial-offer"))
            .order(egui::Order::Middle)
            .fixed_pos(corner(area, size))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(metrics::BORDER, t.accent))
                    .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
                    .inner_margin(Margin::same(12))
                    .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.set_width(WIDTH - 24.0);
                        ui.label(TextRole::Label.rich(TITLE).color(t.text));
                        for line in lines(minutes) {
                            ui.add(
                                egui::Label::new(TextRole::Caption.rich(&line).color(t.text))
                                    .wrap(),
                            );
                        }
                        ui.add_space(4.0);
                        let row = Vec2::new(ui.available_width(), metrics::MIN_TARGET);
                        let rtl = egui::Layout::right_to_left(egui::Align::Center);
                        ui.allocate_ui_with_layout(row, rtl, |ui| {
                            let start = ui.add(Button::primary(START).dense(true));
                            if focus_start {
                                start.request_focus();
                            }
                            if start.clicked() {
                                choice = Some(OfferChoice::Start);
                            }
                            let later =
                                ui.add(Button::new(NOT_NOW).dense(true).kind(ButtonKind::Plain));
                            if later.clicked() {
                                choice = Some(OfferChoice::NotNow);
                            }
                            focus = start.has_focus() || later.has_focus();
                        });
                    });
            });
        let rect = shown.response.rect;
        self.height = Some(rect.height());
        self.had_focus = focus;
        ctx.accesskit_node_builder(shown.response.id, |b| {
            b.set_role(egui::accesskit::Role::Group);
            b.set_label(TITLE);
        });
        let [a, b] = lines(minutes);
        ctx.accesskit_node_builder(Id::unique("terrane-tutorial-offer-live"), |n| {
            n.set_role(egui::accesskit::Role::Label);
            n.set_live(egui::accesskit::Live::Polite);
            n.set_label(format!("{TITLE} {a} {b}"));
        });
        HitRegistry::register(ctx, HitEntry::new(TITLE, HitRole::Popover, rect));
        if choice.is_some() {
            self.shown = false;
            self.had_focus = false;
        }
        choice
    }
}

/// The top-left corner of a card of `size` in the bottom-right corner of `area`, above the
/// tool bar and caption line of the 3D view.
pub fn corner(area: Rect, size: Vec2) -> Pos2 {
    Pos2::new(
        (area.right() - MARGIN - size.x).max(area.left()),
        (area.bottom() - BOTTOM_RESERVE - size.y).max(area.top()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offer_shows_once_until_answered() {
        let mut o = Offer::default();
        assert_eq!(o.step(), None);
        o.start(true, true);
        assert_eq!(o.step(), None, "answered before: not shown");
        o.start(false, true);
        assert_eq!(o.step(), Some(0));
        o.hide();
        assert!(!o.is_shown());
    }

    #[test]
    fn the_card_sits_in_the_bottom_right_corner() {
        let area = Rect::from_min_size(Pos2::new(240.0, 76.0), Vec2::new(1060.0, 518.0));
        let p = corner(area, Vec2::new(300.0, 110.0));
        assert_eq!(p, Pos2::new(988.0, 410.0));
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        assert_eq!(corner(tiny, Vec2::new(300.0, 110.0)), Pos2::ZERO);
    }

    #[test]
    fn the_offer_draws_its_buttons_and_closes_on_an_answer() {
        let ctx = Context::default();
        let mut o = Offer::default();
        o.start(false, true);
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(o.ui(ui.ctx(), area, 7), None);
        });
        out.textures_delta.clear();
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label(TITLE).is_some());
        let start = reg.by_label(START).expect("start button");
        assert!(start.rect.height() >= metrics::MIN_TARGET);
        assert!(reg.by_label(NOT_NOW).is_some());
        let esc = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        // the card took the focus when it appeared: Escape is "Not now"
        assert!(o.had_focus, "Start tutorial has the focus");
        let mut answer = None;
        let mut out = ctx.run_ui(esc.clone(), |ui| answer = o.ui(ui.ctx(), area, 7));
        out.textures_delta.clear();
        assert_eq!(answer, Some(OfferChoice::NotNow));
        assert!(!o.is_shown());
    }

    #[test]
    fn escape_meant_for_something_else_leaves_the_offer() {
        let ctx = Context::default();
        let mut o = Offer::default();
        o.start(false, true);
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            o.ui(ui.ctx(), area, 7);
        });
        out.textures_delta.clear();
        // the focus moved to another control (a menu, the quick add)
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("elsewhere")));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            o.ui(ui.ctx(), area, 7);
        });
        out.textures_delta.clear();
        let esc = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut answer = None;
        let mut out = ctx.run_ui(esc, |ui| answer = o.ui(ui.ctx(), area, 7));
        out.textures_delta.clear();
        assert_eq!(answer, None);
        assert!(o.is_shown());
    }
}
