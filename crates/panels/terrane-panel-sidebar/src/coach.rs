//! The first-run offer of the guided tutorial (design C.1, C.6). It replaces the three coach
//! marks of M1 ("Find a node", "Your graph", "Build"), whose ideas are now steps of the lesson
//! "First terrain".
//!
//! When the user closes the Welcome sheet for the first time, one small card in the bottom-right
//! corner of the 3D view offers the tutorial: "Start tutorial" starts the first lesson that is
//! not done, "Not now" and Escape close it. Any answer is remembered (`offer_seen` in the
//! tutorial progress; the old `coach_marks_done` counts as seen), and Help > Tutorials stays
//! available. The card never blocks input. Scripts see it as `/panels/welcome/coach` (0 while it
//! shows, null after), the probe of the coach marks.

use egui::{Context, CornerRadius, Frame, Margin, Pos2, Rect, Stroke, Vec2};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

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
}

impl Offer {
    /// 0 while the card shows (the probe of the old coach marks), else `None`.
    pub fn step(&self) -> Option<usize> {
        self.shown.then_some(0)
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Show the card, unless the offer was answered before.
    pub fn start(&mut self, seen: bool) {
        if !seen {
            self.shown = true;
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
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.shown = false;
            return Some(OfferChoice::NotNow);
        }
        let size = Vec2::new(WIDTH, self.height.unwrap_or(FIRST_HEIGHT));
        let t = tokens(ctx);
        let mut choice = None;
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
                        for line in [
                            "A short tutorial shows the main steps.".to_string(),
                            format!("It takes about {minutes} minutes."),
                        ] {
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
                            if start.clicked() {
                                choice = Some(OfferChoice::Start);
                            }
                            let later =
                                ui.add(Button::new(NOT_NOW).dense(true).kind(ButtonKind::Plain));
                            if later.clicked() {
                                choice = Some(OfferChoice::NotNow);
                            }
                        });
                    });
            });
        let rect = shown.response.rect;
        self.height = Some(rect.height());
        HitRegistry::register(ctx, HitEntry::new(TITLE, HitRole::Popover, rect));
        if choice.is_some() {
            self.shown = false;
        }
        choice
    }
}

/// The top-left corner of a card of `size` in the bottom-right corner of `area`.
pub fn corner(area: Rect, size: Vec2) -> Pos2 {
    Pos2::new(
        (area.right() - MARGIN - size.x).max(area.left()),
        (area.bottom() - MARGIN - size.y).max(area.top()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offer_shows_once_until_answered() {
        let mut o = Offer::default();
        assert_eq!(o.step(), None);
        o.start(true);
        assert_eq!(o.step(), None, "answered before: not shown");
        o.start(false);
        assert_eq!(o.step(), Some(0));
        o.hide();
        assert!(!o.is_shown());
    }

    #[test]
    fn the_card_sits_in_the_bottom_right_corner() {
        let area = Rect::from_min_size(Pos2::new(240.0, 76.0), Vec2::new(1060.0, 518.0));
        let p = corner(area, Vec2::new(300.0, 110.0));
        assert_eq!(p, Pos2::new(988.0, 472.0));
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        assert_eq!(corner(tiny, Vec2::new(300.0, 110.0)), Pos2::ZERO);
    }

    #[test]
    fn the_offer_draws_its_buttons_and_closes_on_an_answer() {
        let ctx = Context::default();
        let mut o = Offer::default();
        o.start(false);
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
        let mut answer = None;
        let mut out = ctx.run_ui(esc, |ui| answer = o.ui(ui.ctx(), area, 7));
        out.textures_delta.clear();
        assert_eq!(answer, Some(OfferChoice::NotNow));
        assert!(!o.is_shown());
    }
}
