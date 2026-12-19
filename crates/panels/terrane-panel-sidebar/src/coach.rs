//! Coach marks (plan 4 "Onboarding: three coach marks"): after the user closes the Welcome sheet
//! for the first time, three small cards point at the node library, the graph and the Build
//! button. They never block input; Next/Done steps through them, "Skip tips" and Escape end
//! them. Once ended they are recorded in the prefs (`coach_marks_done`) and do not return.

use egui::{Context, CornerRadius, Frame, Margin, Pos2, Rect, Stroke};
use terrane_app_core::action::Action;
use terrane_app_core::state::AppState;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

/// Prefs key (`prefs.extra`) set once the coach marks were seen.
pub const PREF_DONE: &str = "coach_marks_done";

/// Where a coach mark points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// A HitRegistry entry with this label and role.
    Label(&'static str, HitRole),
    /// A pane.
    Pane(&'static str),
}

/// One coach mark.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub anchor: Anchor,
    pub title: &'static str,
    pub text: &'static str,
}

/// The three coach marks.
pub const MARKS: [Mark; 3] = [
    Mark {
        anchor: Anchor::Label("Nodes", HitRole::Tab),
        title: "Find a node",
        text: "Type in the search field and press Enter: the node is added after the selected one and wired to it.",
    },
    Mark {
        anchor: Anchor::Pane("editor"),
        title: "Your graph",
        text: "Nodes and wires live here. Ctrl 1 and Ctrl 2 switch between Graph and Stack.",
    },
    Mark {
        anchor: Anchor::Label("Build", HitRole::Button),
        title: "Build",
        text: "The preview is fast and coarse. Build writes the full-resolution files of a profile.",
    },
];

/// True if the coach marks were already seen.
pub fn done(app: &AppState) -> bool {
    app.prefs.extra.get(PREF_DONE).and_then(|v| v.as_bool()) == Some(true)
}

/// The rect of an anchor in the last frame's registry.
pub fn anchor_rect(reg: &HitRegistry, a: Anchor) -> Option<Rect> {
    match a {
        Anchor::Label(l, role) => reg
            .all_by_label(l)
            .into_iter()
            .find(|e| e.role == role || (role == HitRole::Button && e.role == HitRole::Toggle))
            .map(|e| e.rect),
        Anchor::Pane(p) => reg.pane(p).map(|e| e.rect),
    }
}

/// Where the card goes for an anchor rect inside `screen`: below the anchor when there is room,
/// else above it; kept on screen.
pub fn card_pos(anchor: Rect, size: egui::Vec2, screen: Rect) -> Pos2 {
    let below = anchor.bottom() + 8.0;
    let y = if below + size.y <= screen.bottom() - 8.0 {
        below
    } else {
        (anchor.top() - 8.0 - size.y).max(screen.top() + 8.0)
    };
    let x = anchor.left().clamp(
        screen.left() + 8.0,
        (screen.right() - size.x - 8.0).max(screen.left()),
    );
    Pos2::new(x, y)
}

/// The coach marks' state.
#[derive(Debug, Default)]
pub struct Coach {
    step: Option<usize>,
}

impl Coach {
    /// The mark shown (0..3), if any.
    pub fn step(&self) -> Option<usize> {
        self.step
    }

    /// Start at the first mark unless they were seen.
    pub fn start(&mut self, app: &AppState) {
        if !done(app) {
            self.step = Some(0);
        }
    }

    /// End and remember.
    pub fn finish(&mut self, app: &mut AppState) {
        self.step = None;
        let mut p = app.prefs.clone();
        p.extra
            .insert(PREF_DONE.into(), serde_json::Value::Bool(true));
        app.prefs.extra = p.extra.clone();
        app.queue(Action::SetPrefs(Box::new(p)));
    }

    /// Next mark (or the end).
    pub fn next(&mut self, app: &mut AppState) {
        match self.step {
            Some(i) if i + 1 < MARKS.len() => self.step = Some(i + 1),
            Some(_) => self.finish(app),
            None => {}
        }
    }

    /// Draw the current mark.
    pub fn ui(&mut self, ctx: &Context, app: &mut AppState) {
        let Some(i) = self.step else {
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.finish(app);
            return;
        }
        let mark = MARKS[i];
        let reg = HitRegistry::frame(ctx);
        let screen = ctx.content_rect();
        let anchor = anchor_rect(&reg, mark.anchor)
            .unwrap_or_else(|| Rect::from_center_size(screen.center(), egui::Vec2::ZERO));
        let size = egui::vec2(280.0, 120.0);
        let pos = card_pos(anchor, size, screen);
        let t = tokens(ctx);
        let mut next = false;
        let mut skip = false;
        let area = egui::Area::new(egui::Id::unique("terrane-coach-mark"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(metrics::BORDER, t.accent))
                    .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
                    .inner_margin(Margin::same(12))
                    .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.set_width(size.x - 24.0);
                        ui.label(
                            TextRole::Caption
                                .rich(&format!("Tip {} of {}", i + 1, MARKS.len()))
                                .color(t.text_secondary),
                        );
                        ui.label(TextRole::Label.rich(mark.title).color(t.text));
                        ui.add(
                            egui::Label::new(TextRole::Caption.rich(mark.text).color(t.text))
                                .wrap(),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let last = i + 1 == MARKS.len();
                            if ui
                                .add(Button::new(if last { "Done" } else { "Next" }).dense(true))
                                .clicked()
                            {
                                next = true;
                            }
                            if !last
                                && ui
                                    .add(
                                        Button::new("Skip tips")
                                            .dense(true)
                                            .kind(ButtonKind::Plain),
                                    )
                                    .clicked()
                            {
                                skip = true;
                            }
                        });
                    });
            });
        HitRegistry::register(
            ctx,
            HitEntry::new(mark.title, HitRole::Popover, area.response.rect)
                .with_value(format!("tip {}", i + 1)),
        );
        if skip {
            self.finish(app);
        } else if next {
            self.next(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_step_and_are_remembered() {
        let mut app = AppState::default();
        assert!(!done(&app));
        let mut c = Coach::default();
        c.start(&app);
        assert_eq!(c.step(), Some(0));
        c.next(&mut app);
        c.next(&mut app);
        assert_eq!(c.step(), Some(2));
        c.next(&mut app);
        assert_eq!(c.step(), None);
        assert!(done(&app));
        assert_eq!(app.queued(), 1, "the prefs are saved");
        c.next(&mut app);
        c.start(&app);
        assert_eq!(c.step(), None, "seen marks do not return");
    }

    #[test]
    fn cards_stay_on_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 700.0));
        let size = egui::vec2(280.0, 120.0);
        let a = Rect::from_min_size(Pos2::new(10.0, 80.0), egui::vec2(60.0, 24.0));
        assert_eq!(card_pos(a, size, screen), Pos2::new(10.0, 112.0));
        let low = Rect::from_min_size(Pos2::new(1000.0, 650.0), egui::vec2(60.0, 24.0));
        let p = card_pos(low, size, screen);
        assert_eq!(p, Pos2::new(812.0, 522.0));
        let reg = HitRegistry::from_entries(vec![
            HitEntry::new("Build", HitRole::Toggle, a),
            HitEntry::new("editor", HitRole::Pane, low).with_pane("editor"),
        ]);
        assert_eq!(anchor_rect(&reg, MARKS[2].anchor), Some(a));
        assert_eq!(anchor_rect(&reg, MARKS[1].anchor), Some(low));
        assert_eq!(anchor_rect(&reg, MARKS[0].anchor), None);
    }
}
