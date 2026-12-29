//! Help > Tutorials... (design C.6): a floating window that lists the lessons with their length
//! and status ("Not started", "Step n of m", "Done" with a check icon) and a button per lesson
//! (Start, Resume, Start again). It never blocks the main window. Up and Down move the focus
//! between the lesson buttons; Enter presses the focused one; Escape and Close close it. The
//! lessons that make a map are a group of their own. Under the lessons is the tour of all nodes
//! with its chapters ([`crate::tour_list`]). The list scrolls when the window of the program is
//! low.

use std::sync::Arc;

use egui::{Context, CornerRadius, Frame, Id, Key, Margin, Stroke, Ui};
use terrane_app_core::guide::tour::{Tour, TourPlace};
use terrane_app_core::tutorial::{Lesson, Progress, Status};
use terrane_core::registry::Registry;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{IconButton, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::tour_list::{TourList, start_button};

/// Window title (its HitRegistry label).
pub const TITLE: &str = "Tutorials";
/// Heading of the lessons that make a map.
pub const MAPS: &str = "Maps";
/// Pane name of the window in the HitRegistry.
pub const PANE: &str = "tutorials";
/// Button of a lesson that was never started.
pub const START: &str = "Start";
/// Button of a lesson in progress.
pub const RESUME: &str = "Resume";
/// Button of a finished lesson.
pub const START_AGAIN: &str = "Start again";
/// Status of a lesson that was never started.
pub const NOT_STARTED: &str = "Not started";
/// Status of a finished lesson.
pub const DONE: &str = "Done";
/// Content width in points.
const WIDTH: f32 = 440.0;
/// Where the window first opens (below the menu bar and toolbar).
const FIRST_POSITION: egui::Pos2 = egui::pos2(260.0, 96.0);
/// Height of the program window that the list leaves free, in points: the title row, the
/// margins, the space above the window and the status bar.
const FREE_HEIGHT: f32 = 208.0;
/// The list is at least this high.
const MIN_HEIGHT: f32 = 160.0;

/// What the user chose in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Lesson {
        lesson: String,
        /// Start at step 1 (Start, Start again) instead of resuming.
        from_start: bool,
    },
    /// Start the tour of all nodes: at this node type, or where it stopped.
    Tour(Option<String>),
}

/// What the window shows.
pub struct LessonsView {
    pub lessons: Vec<Arc<Lesson>>,
    pub progress: Progress,
    /// How many lessons could not be loaded.
    pub errors: usize,
    pub tour: Option<Tour>,
    pub place: TourPlace,
    pub registry: Arc<Registry>,
}

/// "About 7 min".
pub fn minutes_text(minutes: u32) -> String {
    format!("About {minutes} min")
}

/// The status text of a lesson: "Not started", "Step n of m" or "Done".
pub fn status_text(status: &Status, steps: usize) -> String {
    match status {
        Status::NotStarted => NOT_STARTED.into(),
        Status::AtStep(i) => format!("Step {} of {steps}", i + 1),
        Status::Done => DONE.into(),
    }
}

/// The button of a lesson for its status.
pub fn button_label(status: &Status) -> &'static str {
    match status {
        Status::NotStarted => START,
        Status::AtStep(_) => RESUME,
        Status::Done => START_AGAIN,
    }
}

/// The Tutorials window's state.
#[derive(Debug, Default)]
pub struct TutorialsWindow {
    open: bool,
    /// The lesson whose button has the focus (Up and Down move it).
    focus_row: Option<usize>,
    /// The window just opened: the first lesson takes the keyboard focus.
    take_focus: bool,
    /// The search in the nodes of the tour.
    query: String,
}

impl TutorialsWindow {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.focus_row = None;
        self.take_focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Draw the window (when open); returns the user's choice.
    pub fn ui(&mut self, ctx: &Context, view: &LessonsView) -> Option<Choice> {
        if !self.open {
            return None;
        }
        let t = tokens(ctx);
        let frame = Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_DIALOG))
            .inner_margin(Margin::same(16))
            .shadow(ctx.style_of(ctx.theme()).visuals.window_shadow);
        let mut choice = None;
        let mut close = false;
        let shown = egui::Window::new(TITLE)
            .id(Id::unique("terrane-tutorials-window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .auto_sized()
            .default_pos(FIRST_POSITION)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 8.0;
                close = title_row(ui);
                let height = (ctx.content_rect().height() - FREE_HEIGHT).max(MIN_HEIGHT);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        choice = self.rows(ui, view);
                        if view.errors > 0 {
                            let text = "Some lessons are not available. See the log for details.";
                            ui.label(TextRole::Caption.rich(text).color(t.warn));
                        }
                    });
            });
        if let Some(r) = shown {
            close |= terrane_ui_kit::escape::closes_on_top(ctx, r.response.layer_id);
            let rect = r.response.rect;
            HitRegistry::register(ctx, HitEntry::new(TITLE, HitRole::Popover, rect));
            HitRegistry::register(
                ctx,
                HitEntry::new(PANE, HitRole::Pane, rect).with_pane(PANE),
            );
        }
        if close || choice.is_some() {
            self.open = false;
        }
        choice
    }

    fn rows(&mut self, ui: &mut Ui, view: &LessonsView) -> Option<Choice> {
        let (lessons, progress) = (&view.lessons, &view.progress);
        let t = tokens(ui.ctx());
        let mut choice = None;
        let mut ids = Vec::with_capacity(lessons.len());
        let mut below = None;
        for (i, lesson) in lessons.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            if lesson.is_map() && (i == 0 || !lessons[i - 1].is_map()) {
                section_header(ui, MAPS);
            }
            let status = progress.status(lesson);
            ui.horizontal(|ui| {
                ui.label(TextRole::Label.rich(&lesson.title).color(t.text))
                    .hit(ui, &lesson.title, HitRole::Label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let text = status_text(&status, lesson.steps.len());
                    ui.label(TextRole::Caption.rich(&text).color(t.text_secondary))
                        .hit(ui, &format!("{} status", lesson.title), HitRole::Label);
                    if status == Status::Done {
                        let (r, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(metrics::ICON),
                            egui::Sense::hover(),
                        );
                        icons::paint(ui, r, Icon::Success, metrics::ICON, t.ok);
                    }
                    ui.label(
                        TextRole::Caption
                            .rich(&minutes_text(lesson.minutes))
                            .color(t.text_secondary),
                    );
                });
            });
            // the button first (right), then the summary wraps in the width that is left
            let row = egui::Vec2::new(ui.available_width(), metrics::MIN_TARGET);
            let rtl = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(row, rtl, |ui| {
                {
                    let label = button_label(&status);
                    let r = start_button(ui, label, &lesson.title);
                    if r.has_focus() {
                        self.focus_row = Some(i);
                        keep_arrows(ui, r.id);
                    }
                    ids.push(r.id);
                    if r.clicked() {
                        choice = Some(Choice::Lesson {
                            lesson: lesson.id.clone(),
                            from_start: !matches!(status, Status::AtStep(_)),
                        });
                    }
                }
                let ltr = egui::Layout::left_to_right(egui::Align::Center);
                ui.with_layout(ltr, |ui| {
                    ui.add(
                        egui::Label::new(
                            TextRole::Caption
                                .rich(&lesson.summary.join(" "))
                                .color(t.text_secondary),
                        )
                        .wrap(),
                    );
                });
            });
        }
        if let Some(first) = ids.first()
            && std::mem::take(&mut self.take_focus)
        {
            ui.memory_mut(|m| m.request_focus(*first));
        }
        if let Some(tour) = view.tour.as_ref().filter(|t| !t.is_empty()) {
            ui.separator();
            let list = TourList {
                tour,
                place: &view.place,
                registry: &view.registry,
            };
            let r = list.show(ui, &mut self.query);
            if r.button_focus {
                self.focus_row = Some(ids.len());
                keep_arrows(ui, r.button);
            }
            below = Some(r.field);
            ids.push(r.button);
            if let Some(type_id) = r.start {
                choice = Some(Choice::Tour(type_id));
            }
        }
        self.arrow_keys(ui, &ids, below);
        choice
    }

    /// Up and Down move the focus between the start buttons, and Down from the last one goes to
    /// the control `below`.
    fn arrow_keys(&mut self, ui: &Ui, ids: &[Id], below: Option<Id>) {
        // only from a lesson button: in the list under it, the keys have no other place to go
        let on_button = ui.memory(|m| m.focused().is_some_and(|id| ids.contains(&id)));
        let Some(row) = self.focus_row.filter(|_| on_button) else {
            return;
        };
        let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
        let next = if down && row + 1 < ids.len() {
            row + 1
        } else if down && let Some(below) = below {
            ui.memory_mut(|m| m.request_focus(below));
            return;
        } else if up && row > 0 {
            row - 1
        } else {
            return;
        };
        self.focus_row = Some(next);
        ui.memory_mut(|m| m.request_focus(ids[next]));
    }
}

/// Up and Down are for `arrow_keys` while this button has the focus: egui must not move the focus
/// too.
fn keep_arrows(ui: &Ui, id: Id) {
    let arrows = egui::EventFilter {
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
}

/// The title and the Close button; true when the button was pressed.
fn title_row(ui: &mut Ui) -> bool {
    let t = tokens(ui.ctx());
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(TextRole::Title.rich(TITLE).color(t.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui.add(IconButton::new(Icon::Close, "Close")).clicked();
        });
    });
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_button_follow_the_progress() {
        assert_eq!(status_text(&Status::NotStarted, 11), "Not started");
        assert_eq!(status_text(&Status::AtStep(2), 12), "Step 3 of 12");
        assert_eq!(status_text(&Status::Done, 10), "Done");
        assert_eq!(button_label(&Status::NotStarted), "Start");
        assert_eq!(button_label(&Status::AtStep(4)), "Resume");
        assert_eq!(button_label(&Status::Done), "Start again");
        assert_eq!(minutes_text(7), "About 7 min");
    }
}
