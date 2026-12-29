//! The tour of all nodes in the Tutorials window: how many nodes the user saw, the button that
//! starts or resumes it, a search field, and the chapters with their nodes. A chapter opens with
//! its header; its first button starts the chapter, and a click on a node starts the tour there.
//! The node rows are controls of the Tab order, as in the Node guide.

use egui::{Id, Ui};
use terrane_app_core::guide::tour::{SUMMARY, TITLE, Tour, TourPlace, seen_text};
use terrane_core::registry::Registry;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{Button, focus_ring};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::guide_page::{follow_focus, register_visible};
use crate::tutorials_window::{DONE, RESUME, START, START_AGAIN};

/// Hint of the search field, and its label.
pub const FIND: &str = "Find a node";
/// What the list shows when no node matches.
pub const NO_MATCH: &str = "No matching nodes";
/// Left edge of the name in a node row, in points: under the name of the chapter.
const NAME_X: f32 = 24.0;

/// The button of the tour, or of a chapter, for the nodes seen.
pub fn button_label(seen: usize, of: usize) -> &'static str {
    match seen {
        0 => START,
        n if n >= of => START_AGAIN,
        _ => RESUME,
    }
}

/// The part of the window for the tour.
pub struct TourList<'a> {
    pub tour: &'a Tour,
    pub place: &'a TourPlace,
    pub registry: &'a Registry,
}

/// What the part of the window did.
pub struct TourListResponse {
    /// Start the tour: at this node type, or (`None` inside) where it stopped.
    pub start: Option<Option<String>>,
    /// The button of the tour (the arrow keys of the window go to it).
    pub button: Id,
    pub button_focus: bool,
    /// The search field, under the button.
    pub field: Id,
}

impl TourList<'_> {
    pub fn show(&self, ui: &mut Ui, query: &mut String) -> TourListResponse {
        let t = tokens(ui.ctx());
        let (seen, of) = (self.place.seen_of(self.tour.nodes()), self.tour.len());
        ui.horizontal(|ui| {
            ui.label(TextRole::Label.rich(TITLE).color(t.text))
                .hit(ui, TITLE, HitRole::Label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = seen_text(seen, of);
                ui.label(TextRole::Caption.rich(&text).color(t.text_secondary))
                    .hit(ui, &text, HitRole::Label);
            });
        });
        let row = egui::Vec2::new(ui.available_width(), metrics::MIN_TARGET);
        let rtl = egui::Layout::right_to_left(egui::Align::Center);
        let button = ui.allocate_ui_with_layout(row, rtl, |ui| {
            let r = start_button(ui, button_label(seen, of), TITLE);
            let ltr = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(ltr, |ui| {
                let text = SUMMARY.join(" ");
                let text = TextRole::Caption.rich(&text).color(t.text_secondary);
                ui.add(egui::Label::new(text).wrap());
            });
            r
        });
        let button = button.inner;
        let mut start = button.clicked().then_some(None);
        let field = SearchField::new(query, FIND).label(FIND);
        let field = ui.add(field.width(ui.available_width()));
        follow_focus(&field);
        if let Some(type_id) = self.chapters(ui, query) {
            start = Some(Some(type_id));
        }
        TourListResponse {
            start,
            button: button.id,
            button_focus: button.has_focus(),
            field: field.id,
        }
    }

    /// The chapters; with a search, only the nodes that match, under their chapters. Returns
    /// the node type to start at.
    fn chapters(&self, ui: &mut Ui, query: &str) -> Option<String> {
        let searching = !query.trim().is_empty();
        let mut start = None;
        let mut found_any = false;
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, chapter) in self.tour.chapters.iter().enumerate() {
            let found = self.tour.find(chapter, self.registry, query);
            if found.is_empty() {
                continue;
            }
            found_any = true;
            let of = chapter.nodes.len();
            let seen = self.place.seen_of(chapter.nodes.iter().map(|n| n.as_str()));
            // the chapters of a search are open, and do not change what is open without one
            let r = Disclosure::new(&chapter.title)
                .id_salt(("terrane-tour-chapter", i, searching))
                .default_open(searching)
                .trailing(format!("{seen}/{of}"))
                .show(ui, |ui| {
                    if !searching {
                        ui.horizontal(|ui| {
                            ui.add_space(NAME_X);
                            let label = button_label(seen, of);
                            if start_button(ui, label, &chapter.title).clicked() {
                                let at = self.place.start_of(self.tour, i);
                                start = self.tour.nodes().nth(at).map(str::to_string);
                            }
                        });
                    }
                    for type_id in &found {
                        let label = self.registry.spec(type_id).map_or(*type_id, |s| s.label);
                        if node_row(ui, label, self.place.has_seen(type_id)).clicked() {
                            start = Some((*type_id).to_string());
                        }
                    }
                });
            follow_focus(&r.header);
        }
        if !found_any {
            ui.label(
                TextRole::Body
                    .rich(NO_MATCH)
                    .color(tokens(ui.ctx()).text_secondary),
            );
        }
        start
    }
}

/// A start button. A screen reader also says what it starts: the window has many of them.
pub(crate) fn start_button(ui: &mut Ui, label: &str, what: &str) -> egui::Response {
    let r = ui.add(Button::new(label).dense(true));
    let name = format!("{what}: {label}");
    ui.ctx().accesskit_node_builder(r.id, |b| b.set_label(name));
    follow_focus(&r);
    r
}

/// The row of a node: its name, and a check mark when the user saw it.
fn node_row(ui: &mut Ui, label: &str, seen: bool) -> egui::Response {
    let t = tokens(ui.ctx());
    let size = egui::vec2(ui.available_width(), metrics::MIN_TARGET);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = if seen {
        format!("{label}, {DONE}")
    } else {
        label.to_string()
    };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if r.hovered() {
        let radius = egui::CornerRadius::same(metrics::RADIUS_CONTROL);
        ui.painter().rect_filled(rect, radius, t.row_hover);
    }
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), TextRole::Body.font(), t.text);
    let at = egui::pos2(rect.left() + NAME_X, rect.center().y - g.size().y * 0.5);
    ui.painter().galley(at, g, t.text);
    if seen {
        let icon = egui::Rect::from_center_size(
            egui::pos2(rect.right() - metrics::ICON, rect.center().y),
            egui::Vec2::splat(metrics::ICON),
        );
        icons::paint(ui, icon, Icon::Success, metrics::ICON, t.ok);
    }
    focus_ring(ui, rect, &r);
    follow_focus(&r);
    register_visible(ui, HitEntry::from_response(label, HitRole::Row, &r), &r);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_follows_the_nodes_seen() {
        assert_eq!(button_label(0, 8), "Start");
        assert_eq!(button_label(3, 8), "Resume");
        assert_eq!(button_label(8, 8), "Start again");
    }
}
