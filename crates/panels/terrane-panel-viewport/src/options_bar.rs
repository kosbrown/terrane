//! Tool options bar (plan 4 "Viewport tools"; the Paint tool screen of the mockup shows it as a
//! floating bar at the bottom centre of the viewport). Owner: A7 (the frame); the tools of A8 put
//! their controls into it through [`ToolOptions`].
//!
//! The bar is a card with the tool's name on the left, the tool's controls, and a "Done" button
//! when the tool can be left (Escape does the same). Navigate has no options: its bar shows the
//! gesture hints only while the pointer is over the viewport.

use egui::{CornerRadius, Margin, Pos2, Rect, Stroke, Ui, UiBuilder, vec2};
use terrane_app_core::action::Tool;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

/// The controls of one tool in the options bar (implemented by the tools of A8).
pub trait ToolOptions {
    /// The tool's name on the bar ("Paint", "Path" ...).
    fn title(&self) -> &str;
    /// The tool's controls, laid out left to right.
    fn ui(&mut self, ui: &mut Ui);
    /// Whether the bar shows a "Done" button.
    fn has_done(&self) -> bool {
        true
    }
}

/// What the bar asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarOutcome {
    /// "Done" or Escape: back to Navigate.
    pub done: bool,
}

/// Height of the bar.
pub const BAR_HEIGHT: f32 = 40.0;

/// The bar's rectangle for content `width` in the viewport `rect` (bottom centre, above the
/// caption line).
pub fn bar_rect(rect: Rect, width: f32) -> Rect {
    let w = width.min(rect.width() - 24.0).max(120.0);
    Rect::from_min_size(
        Pos2::new(rect.center().x - w * 0.5, rect.max.y - 34.0 - BAR_HEIGHT),
        vec2(w, BAR_HEIGHT),
    )
}

/// The gesture hints of Navigate.
pub const NAVIGATE_HINTS: &str =
    "Drag to orbit \u{b7} Shift-drag to pan \u{b7} Scroll to zoom \u{b7} Double-click for a pivot";
/// The gesture hints of Navigate in the Globe view.
pub const GLOBE_HINTS: &str =
    "Drag to turn the globe \u{b7} Scroll to zoom \u{b7} Double-click to go to a point";

/// Draw the bar for `tool` with `options` (none for Navigate). `hints` are Navigate's gesture
/// hints, shown while the pointer is over the viewport ([`NAVIGATE_HINTS`] or [`GLOBE_HINTS`]).
pub fn options_bar(
    ui: &mut Ui,
    rect: Rect,
    tool: Tool,
    options: Option<&mut dyn ToolOptions>,
    hints: Option<&str>,
) -> BarOutcome {
    let t = tokens(ui.ctx());
    let mut out = BarOutcome::default();
    match options {
        None => {
            if let (Tool::Navigate, Some(hints)) = (tool, hints) {
                let g = ui.painter().layout_no_wrap(
                    hints.into(),
                    TextRole::Caption.font(),
                    t.text_secondary,
                );
                let r = bar_rect(rect, g.size().x + 24.0).shrink2(vec2(0.0, 6.0));
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(metrics::RADIUS_SURFACE),
                    t.card.gamma_multiply(0.9),
                );
                ui.painter()
                    .galley(r.center() - g.size() * 0.5, g, t.text_secondary);
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::new("Navigate", HitRole::Label, r).with_pane("viewport"),
                );
            }
        }
        Some(opts) => {
            let r = bar_rect(rect, rect.width().min(720.0));
            ui.painter().rect(
                r,
                CornerRadius::same(metrics::RADIUS_SURFACE),
                t.card,
                Stroke::new(metrics::BORDER, t.control_border),
                egui::StrokeKind::Inside,
            );
            HitRegistry::register(
                ui.ctx(),
                HitEntry::new(format!("{} options", opts.title()), HitRole::Toolbar, r)
                    .with_pane("viewport"),
            );
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(r.shrink2(vec2(8.0, 6.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            egui::Frame::new()
                .inner_margin(Margin::ZERO)
                .show(&mut child, |ui| {
                    ui.label(
                        egui::RichText::new(opts.title())
                            .font(TextRole::Label.font())
                            .color(t.text),
                    );
                    ui.add_space(8.0);
                    opts.ui(ui);
                    if opts.has_done() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(Button::new("Done").dense(true).shortcut("Esc"))
                                .clicked()
                            {
                                out.done = true;
                            }
                        });
                    }
                });
            if ui.input(|i| i.key_pressed(egui::Key::Escape))
                && !ui.ctx().egui_wants_keyboard_input()
            {
                out.done = true;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Key, Modifiers, RawInput, pos2};

    struct Demo(u32);
    impl ToolOptions for Demo {
        fn title(&self) -> &str {
            "Demo"
        }
        fn ui(&mut self, ui: &mut Ui) {
            self.0 += 1;
            ui.label("size");
        }
    }

    #[test]
    fn bar_sits_at_the_bottom_centre() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
        let b = bar_rect(r, 300.0);
        assert!((b.center().x - 400.0).abs() < 1e-3);
        assert!(b.max.y < r.max.y);
        assert!(bar_rect(r, 5000.0).width() <= 776.0);
    }

    #[test]
    fn tool_options_draw_and_escape_ends_the_tool() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
        let mut demo = Demo(0);
        let mut out = BarOutcome::default();
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            out = options_bar(ui, rect, Tool::Paint, Some(&mut demo), None);
        });
        assert_eq!(demo.0, 1);
        assert!(!out.done);
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Demo options").is_some());
        assert!(reg.by_label("Done").is_some());
        let raw = RawInput {
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
        };
        crate::test_frame(&ctx, raw, |ui| {
            out = options_bar(ui, rect, Tool::Paint, Some(&mut demo), None);
        });
        assert!(out.done);
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            out = options_bar(ui, rect, Tool::Navigate, None, Some(NAVIGATE_HINTS));
        });
        assert!(HitRegistry::frame(&ctx).by_label("Navigate").is_some());
    }
}
