//! The tour of all nodes on screen: its project, its place, and what the lesson card shows for a
//! node. The order and the place are `terrane_app_core::guide::tour`, the page is
//! [`crate::guide_page`]. The tutorial host ([`crate::tutorial_card`]) runs the tour in its step
//! engine and draws this body in the lesson card.
//!
//! The tour opens its own project (`assets/tour`) as a new untitled document, as a template
//! does, so the user can change it and save a copy. The place remembers the file of a saved
//! copy, and the tour then opens this file. Each step selects its node, shows it in the 3D view
//! and pans the graph to it. "Before" shows what comes into the node.
//!
//! The page scrolls in the card, so Back, Skip chapter and Next stay on the screen in a small
//! window. Page Up and Page Down scroll it while the card has the focus.

use egui::{Key, Rect, Ui, Vec2};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::guide::pages::{self, NodeDocs};
use terrane_app_core::guide::tour::{self, Tour, TourPlace};
use terrane_app_core::state::AppState;
use terrane_core::graph::{GraphDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::spec::NodeSpec;
use terrane_panel_graph::model::category_color;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, Link};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::guide_page::{NodePage, PageAsk, body, follow_focus};
use crate::templates::TemplateEntry;
use crate::templates_ui::Opener;

/// The first page says why the pictures of the tour are not sharp.
pub const FIRST_PAGE: &str = "This tour uses a small size, so that each step is fast. \
                              Your own terrain can have more detail.";
pub const BEFORE: &str = "Before";
pub const AFTER: &str = "After";
/// Accessible name of the control with [`BEFORE`] and [`AFTER`].
pub const BEFORE_AFTER: &str = "Before and After";
pub const GO_CLOSER: &str = "Go closer";
pub const OPEN_FULL_PAGE: &str = "Open full page";
pub const SKIP_CHAPTER: &str = "Skip chapter";

/// Height of the card without its page, in points: the header, the buttons and the margins.
const CARD_REST: f32 = 176.0;
/// The page is at most this high.
const PAGE_MAX: f32 = 420.0;
/// The page is at least this high, also when the 3D view is lower. The card then goes over the
/// graph.
const PAGE_MIN: f32 = 150.0;
/// Page Up and Page Down leave this much of the page on the screen.
const PAGE_OVERLAP: f32 = 24.0;

/// The height of the page in a 3D view of height `pane`, of which the card can use all but
/// `reserve`, in a window of height `window`.
pub fn page_height(pane: f32, reserve: f32, window: f32) -> f32 {
    let free = pane - reserve - CARD_REST;
    let most = (window - CARD_REST - 2.0 * reserve).max(PAGE_MIN * 0.5);
    free.clamp(PAGE_MIN, PAGE_MAX).min(most)
}

/// The running tour.
#[derive(Debug, Default)]
struct Run {
    /// The project of the tour is being opened.
    opening: bool,
    /// Frames since the opening was asked for: an action runs at the end of a frame.
    waited: u32,
    /// The document and the step that the view and the graph show.
    shown: Option<(u64, usize)>,
    /// The view shows what comes into the node.
    before: bool,
    /// The camera is near the ground.
    close: bool,
}

/// The tour: its order, its place and its run.
#[derive(Default)]
pub struct TourHost {
    tour: Option<Tour>,
    place: Option<TourPlace>,
    run: Option<Run>,
    /// The graph of the tour as it comes with the program: the values of "Use default".
    base: Option<GraphDoc>,
}

/// What the state of the document means for the running tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourState {
    /// The project is not open yet: no card.
    Opening,
    /// The card shows the step.
    Shown,
    /// The user did not open the project, or opened another one: the tour ends.
    Ended,
}

impl TourHost {
    /// Read the order (once) and the place (from the prefs, once).
    pub fn ensure(&mut self, app: &AppState) {
        if self.tour.is_none() {
            self.tour = Some(Tour::builtin().for_registry(app.registry()));
        }
        if self.place.is_none() {
            self.place = Some(TourPlace::from_prefs(&app.prefs.extra));
        }
    }

    pub fn tour(&self) -> Option<&Tour> {
        self.tour.as_ref()
    }

    pub fn place(&self) -> TourPlace {
        self.place.clone().unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// The card of the running tour is on the screen.
    pub fn is_shown(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.opening)
    }

    /// The step to start at: the node of this type, else where the tour stopped.
    pub fn start_index(&self, type_id: Option<&str>) -> usize {
        let Some(tour) = &self.tour else {
            return 0;
        };
        let asked = type_id.and_then(|t| tour.index_of(t));
        asked.unwrap_or_else(|| self.place().resume(tour))
    }

    /// The project of the tour is the open document.
    fn is_open(&self, app: &AppState, opener: &Opener) -> bool {
        let saved = self.place.as_ref().and_then(|p| p.file.as_ref());
        opener.current(app).as_deref() == Some(tour::TITLE)
            || (saved.is_some() && app.doc.path.as_ref() == saved)
    }

    /// Start the tour: open its project if it is not open. False when the project is missing.
    pub fn start(&mut self, app: &mut AppState, opener: &mut Opener) -> bool {
        let file = self.tour.as_ref().map(|t| t.project.clone());
        let path = tour::find_dir().zip(file).map(|(d, f)| d.join(f));
        let Some(path) = path.filter(|p| p.is_file()) else {
            app.toast(
                Status::Warning,
                format!("{}: Not available yet.", tour::TITLE),
            );
            return false;
        };
        if self.base.is_none() {
            self.base = Project::load(&path).ok().map(|l| l.project.graph);
        }
        let mut run = Run::default();
        if !self.is_open(app, opener) {
            run.opening = true;
            match self.place().file.filter(|f| f.is_file()) {
                Some(file) => app.queue(Action::Open(file)),
                None => {
                    if let Some(p) = self.place.as_mut() {
                        // the saved copy is gone
                        p.file = None;
                    }
                    let entry = TemplateEntry {
                        name: tour::TITLE.into(),
                        path: Some(path),
                        thumbnail: None,
                    };
                    opener.request(app, &entry);
                }
            }
        }
        self.run = Some(run);
        true
    }

    /// Follow the document of the running tour.
    pub fn follow(&mut self, app: &mut AppState, opener: &Opener) -> TourState {
        let open = self.is_open(app, opener);
        let Some(run) = self.run.as_mut() else {
            return TourState::Ended;
        };
        if open {
            run.opening = false;
            let saved = self.place.as_ref().and_then(|p| p.file.as_ref());
            if app.doc.path.is_some() && app.doc.path.as_ref() != saved {
                if let Some(p) = self.place.as_mut() {
                    p.file = app.doc.path.clone();
                }
                self.save(app);
            }
            return TourState::Shown;
        }
        run.waited += 1;
        let busy = opener.busy()
            || opener.confirming().is_some()
            || app.ui.confirm.is_some()
            || app.is_opening();
        if run.opening && (busy || run.waited < 4) {
            TourState::Opening
        } else {
            TourState::Ended
        }
    }

    /// The tour stops: the camera leaves the ground.
    pub fn stop(&mut self, app: &mut AppState) {
        if let Some(run) = self.run.take() {
            leave_ground(app, &run);
        }
    }

    /// Show the step `index`: select its node, view it, pan the graph to it and note it as
    /// seen. Once for each step, so the user can look at other nodes too.
    pub fn show_step(&mut self, app: &mut AppState, index: usize) {
        let now = (app.document_generation(), index);
        let type_id = self.tour.as_ref().and_then(|t| t.nodes().nth(index));
        let (Some(run), Some(type_id)) = (self.run.as_mut(), type_id) else {
            return;
        };
        if run.shown == Some(now) {
            return;
        }
        leave_ground(app, run);
        *run = Run {
            shown: Some(now),
            ..Run::default()
        };
        if let Some((id, _)) = tour::node_of(&app.doc.project.graph, type_id) {
            app.queue(Action::Select(vec![id]));
            app.ui.graph_reveal = Some(id);
            let output = tour_output(self.tour.as_ref(), app, id);
            view(app, id, output, false);
        }
        let type_id = type_id.to_string();
        if self.place.as_mut().is_some_and(|p| p.show(&type_id)) {
            self.save(app);
        }
    }

    /// Write the place into the prefs.
    fn save(&self, app: &mut AppState) {
        let mut prefs = app.prefs.clone();
        self.place().write(&mut prefs.extra);
        app.prefs.extra = prefs.extra.clone();
        app.queue(Action::SetPrefs(Box::new(prefs)));
    }

    /// The values of the tour project, for the probe of the scripts.
    pub fn probe(&self) -> Value {
        let place = self.place();
        let run = self.run.as_ref();
        json!({
            "running": run.is_some(),
            "opening": run.is_some_and(|r| r.opening),
            "before": run.is_some_and(|r| r.before),
            "close": run.is_some_and(|r| r.close),
            "seen": self.tour.as_ref().map(|t| place.seen_of(t.nodes())),
            "of": self.tour.as_ref().map(Tour::len),
            "last": place.last,
            "file": place.file,
        })
    }

    /// "Erosion. Node 56 of 103".
    pub fn header(&self, index: usize) -> String {
        let Some(tour) = &self.tour else {
            return String::new();
        };
        let chapter = tour.chapters.get(tour.chapter_of(index));
        let title = chapter.map_or("", |c| c.title.as_str());
        format!("{title}. Node {} of {}", index + 1, tour.len())
    }

    /// Draw the step `index` in the card: the controls of the view and the page, which scrolls.
    /// Returns the actions to run; `focus` is set when a control has the keyboard focus.
    pub fn step_ui(
        &mut self,
        ui: &mut Ui,
        app: &mut AppState,
        index: usize,
        page_height: f32,
        card_focus: bool,
        focus: &mut bool,
    ) {
        let type_id = self.tour.as_ref().and_then(|t| t.nodes().nth(index));
        let spec = type_id.and_then(|t| app.registry().spec(t));
        let Some(spec) = spec else {
            return;
        };
        title(ui, spec);
        let node = tour::node_of(&app.doc.project.graph, spec.type_id).map(|(id, _)| id);
        if let Some(id) = node {
            self.view_controls(ui, app, id, spec.type_id, focus);
        }
        let page = pages::page(spec, app.registry(), Chains::builtin(), NodeDocs::builtin());
        let base = self
            .base
            .as_ref()
            .and_then(|g| tour::node_of(g, spec.type_id));
        let scroll = page_keys(ui, card_focus, page_height);
        let mut open = None;
        let r = egui::ScrollArea::vertical()
            .id_salt(("terrane-tour-page", spec.type_id))
            .max_height(page_height)
            .min_scrolled_height(page_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if scroll != 0.0 {
                    ui.scroll_with_delta(Vec2::new(0.0, scroll));
                }
                if index == 0 {
                    body(ui, FIRST_PAGE);
                }
                let doc = node.and_then(|id| app.doc.project.graph.nodes.get(&id));
                let ask = NodePage {
                    page: &page,
                    node: node.zip(doc.map(|d| &d.params)),
                    base: base.map(|(_, n)| &n.params),
                    note: doc.and_then(|d| d.note.as_deref()),
                }
                .show(ui);
                let link = ui.add(Link::new(OPEN_FULL_PAGE));
                follow_focus(&link);
                if link.clicked() {
                    open = Some(Action::NodeReference(Some(spec.type_id.to_string())));
                }
                match ask {
                    Some(PageAsk::Do(action)) => open = Some(*action),
                    // the page of another node: its step
                    Some(PageAsk::Open(other)) => open = Some(Action::Tour(Some(other))),
                    None => {}
                }
            });
        *focus |= focus_in(ui, r.inner_rect, r.id);
        if let Some(a) = open {
            app.queue(a);
        }
    }

    /// Before and After, and Go closer.
    fn view_controls(
        &mut self,
        ui: &mut Ui,
        app: &mut AppState,
        id: NodeId,
        type_id: &str,
        focus: &mut bool,
    ) {
        let reg = app.registry().clone();
        let output = tour_output(self.tour.as_ref(), app, id);
        let before = tour::before(&app.doc.project.graph, &reg, id).filter(|_| output.is_some());
        let closer = self.tour.as_ref().and_then(|t| t.closer.get(type_id));
        let (Some(run), true) = (self.run.as_mut(), before.is_some() || closer.is_some()) else {
            return;
        };
        let row = ui.horizontal(|ui| {
            if before.is_some() {
                let mut at = usize::from(!run.before);
                let r = ui.add(Segmented::new(BEFORE_AFTER, &mut at, &[BEFORE, AFTER]));
                if r.changed() {
                    run.before = at == 0;
                    view(app, id, output, run.before);
                }
            }
            if let Some(c) = closer
                && ui.add(Button::new(GO_CLOSER).dense(true)).clicked()
            {
                run.close = true;
                app.ui.view_close = Some(*c);
            }
        });
        *focus |= focus_in(ui, row.response.rect, row.response.id);
    }
}

/// The camera shows the whole terrain again after Go closer.
fn leave_ground(app: &mut AppState, run: &Run) {
    if run.close {
        app.ui.view_close = None;
        app.queue(Action::Frame);
    }
}

fn tour_output(tour: Option<&Tour>, app: &AppState, id: NodeId) -> Option<PortRef> {
    tour?.output_of(&app.doc.project.graph, app.registry(), id)
}

/// Show the `output` of the node `id` in the 3D view, or what comes into the node. A node
/// without an output shows what comes in.
fn view(app: &mut AppState, id: NodeId, output: Option<PortRef>, before: bool) {
    let input = tour::before(&app.doc.project.graph, app.registry(), id);
    let port = if before {
        input.or(output)
    } else {
        output.or(input)
    };
    if port.is_some() {
        // a pinned view would hide the step
        app.pinned = None;
        app.viewed = port;
        app.schedule_preview(false);
    }
}

/// The name of the node with the colour of its category.
fn title(ui: &mut Ui, spec: &NodeSpec) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
        let color = category_color(&t, spec.category);
        ui.painter().rect_filled(rect, 2.0, color);
        let r = ui.label(TextRole::Title.rich(spec.label).color(t.text));
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(spec.label, HitRole::Label, &r)
                .with_pane(crate::tutorial_card::PANE),
        );
    });
}

/// How far Page Up (positive) and Page Down (negative) scroll the page.
fn page_keys(ui: &Ui, card_focus: bool, height: f32) -> f32 {
    if !card_focus {
        return 0.0;
    }
    let (up, down) = ui.input_mut(|i| {
        let mut take = |k| i.consume_key(egui::Modifiers::NONE, k);
        (take(Key::PageUp), take(Key::PageDown))
    });
    let page = (height - PAGE_OVERLAP).max(PAGE_OVERLAP);
    f32::from(i8::from(up) - i8::from(down)) * page
}

/// The focused control is in `area`: the page has many controls, and it does not give their
/// responses back.
fn focus_in(ui: &Ui, area: Rect, _id: egui::Id) -> bool {
    let focused = ui.memory(|m| m.focused());
    let rect = focused.and_then(|id| ui.ctx().read_response(id));
    rect.is_some_and(|r| r.layer_id == ui.layer_id() && area.intersects(r.rect))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_fits_a_small_view_and_a_small_window() {
        assert_eq!(page_height(900.0, 86.0, 1200.0), PAGE_MAX);
        assert_eq!(page_height(600.0, 86.0, 1000.0), 338.0);
        // a low 3D view: the card goes over the graph, but the buttons stay in the window
        assert_eq!(page_height(200.0, 86.0, 700.0), PAGE_MIN);
        let h = page_height(200.0, 86.0, 480.0);
        assert!(h + CARD_REST < 480.0, "{h}");
    }

    #[test]
    fn the_header_names_the_chapter_and_the_number() {
        let mut host = TourHost::default();
        host.tour = Some(Tour::builtin().clone());
        assert_eq!(host.header(0), "Make the first shape. Node 1 of 103");
        assert_eq!(host.header(102), "Maps, light and files. Node 103 of 103");
    }
}
