//! The Welcome sheet (plan 4 "Onboarding"; the Welcome screen of the mockup): recent files,
//! the "Take the tutorial" card, the templates of `docs/names.md`, Open file, Import heightmap
//! and New terrain (Enter).
//!
//! It opens at start when the app has no document (no file argument, nothing loaded) and from
//! Help > Welcome. It closes by itself as soon as another document becomes the open one (a file
//! argument, a script, a drop), so it never stands in front of a document.

use std::path::PathBuf;

use egui::{Context, CornerRadius, Frame, Margin, Stroke, Ui, Vec2};
use terrane_app_core::action::Action;
use terrane_app_core::generate::{GenTarget, GenerateRequest};
use terrane_app_core::import::ImportInto;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::generate_flow::{GENERATE_ID, TITLE as GENERATE_TITLE};
use crate::import_flow::{IMPORT_ID, ImportRequest};
use crate::templates::{self, Catalog, TemplateEntry};
use crate::templates_ui::{Opener, grid};
use crate::util::{RowSpec, caption, note, row};

/// The sheet's title (its HitRegistry label).
pub const TITLE: &str = "Welcome to Terrane";
/// Prefs key (`prefs.extra`) that turns the sheet at start off.
pub const PREF_AT_START: &str = "welcome_at_start";
/// Size of a template card in the sheet.
pub const CARD: Vec2 = Vec2::new(112.0, 100.0);
/// Title of the tutorial card (its HitRegistry label).
pub const TUTORIAL_CARD: &str = "Take the tutorial";
/// The tutorial card's button.
pub const TUTORIAL_START: &str = "Start";

/// What identifies the open document, to notice that another one replaced it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DocKey {
    path: Option<PathBuf>,
    name: String,
    nodes: usize,
    dirty: bool,
}

fn doc_key(app: &AppState) -> DocKey {
    DocKey {
        path: app.doc.path.clone(),
        name: app.doc.project.name.clone(),
        nodes: app.doc.project.graph.nodes.len(),
        dirty: app.doc.is_dirty(),
    }
}

/// True when the app starts without a document: no path, no nodes, no changes, and the user has
/// not turned the sheet off.
pub fn show_at_start(app: &AppState) -> bool {
    let off = app.prefs.extra.get(PREF_AT_START).and_then(|v| v.as_bool()) == Some(false);
    !off && app.doc.path.is_none() && app.doc.project.graph.nodes.is_empty() && !app.doc.is_dirty()
}

/// How the sheet closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The user chose something or pressed Escape.
    ByUser,
    /// Another document became the open one.
    Replaced,
}

/// The Welcome sheet's state.
#[derive(Debug, Default)]
pub struct Welcome {
    open: bool,
    started: bool,
    key: Option<DocKey>,
    template: usize,
    recent: Option<usize>,
    /// Minutes of all lessons, for the tutorial card (`None`: no card).
    pub tutorial_minutes: Option<u32>,
    /// The tutorial card's Start was pressed.
    tutorial_requested: bool,
}

impl Welcome {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The selected template (index into the catalogue).
    pub fn template(&self) -> usize {
        self.template
    }

    /// True once after the tutorial card's Start was pressed (the sheet closed).
    pub fn take_tutorial_request(&mut self) -> bool {
        std::mem::take(&mut self.tutorial_requested)
    }

    /// Open the sheet (Help > Welcome).
    pub fn open(&mut self, app: &AppState) {
        self.open = true;
        self.started = true;
        self.key = Some(doc_key(app));
    }

    /// First frame: open when the app has no document.
    pub fn start(&mut self, app: &AppState) {
        if !self.started {
            self.started = true;
            if show_at_start(app) {
                self.open(app);
            }
        }
    }

    /// Count the start as handled without opening the sheet (the command line chose a
    /// document, e.g. `--template`; see [`crate::splash::Splash::welcome`]).
    pub fn skip_start(&mut self) {
        self.started = true;
    }

    /// Close because another document became the open one; returns true if it closed.
    pub fn follow_document(&mut self, app: &AppState) -> bool {
        if self.open && self.key.as_ref() != Some(&doc_key(app)) {
            self.open = false;
            return true;
        }
        false
    }

    /// Show the sheet; returns how it closed this frame.
    pub fn ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) -> Option<Closed> {
        self.start(cx.app);
        if self.follow_document(cx.app) {
            return Some(Closed::Replaced);
        }
        if !self.open {
            return None;
        }
        let entries: Vec<TemplateEntry> = cx.ext.get_or_default::<Catalog>().ensure().to_vec();
        if self.template >= entries.len() {
            self.template = 0;
        }
        let recents = cx.app.prefs.recents.clone();
        let mut open_recent = None;
        let mut open_template = false;
        let mut start_tutorial = false;
        let r = Sheet::new("terrane-welcome", TITLE)
            .width(780.0)
            .button("Open file", SheetButtonRole::Other)
            .button("Import heightmap", SheetButtonRole::Other)
            .button(GENERATE_TITLE, SheetButtonRole::Other)
            .button("New terrain", SheetButtonRole::Default)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        recents_ui(ui, &recents, &mut self.recent, &mut open_recent);
                        if let Some(minutes) = self.tutorial_minutes.filter(|m| *m > 0) {
                            ui.add_space(12.0);
                            start_tutorial |= tutorial_card(ui, minutes);
                        }
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_width(500.0);
                        ui.horizontal(|ui| {
                            caption(ui, "Templates");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let t = tokens(ui.ctx());
                                    ui.label(
                                        TextRole::Caption
                                            .rich(&templates::summary(&entries))
                                            .color(t.text_secondary),
                                    );
                                },
                            );
                        });
                        if let Some((i, double)) = grid(ui, &entries, Some(self.template), CARD)
                            && entries.get(i).is_some_and(|e| e.available())
                        {
                            self.template = i;
                            open_template |= double;
                        }
                        if let Some(e) = entries.get(self.template) {
                            note(ui, &format!("Selected: {}", e.name));
                        }
                    });
                });
                note(
                    ui,
                    "You can also drop a .terrane file, an image or a palette file on the window.",
                );
            });
        if let Some(i) = open_recent {
            cx.app.queue(Action::OpenRecent(i));
            self.open = false;
            return Some(Closed::ByUser);
        }
        if start_tutorial {
            self.tutorial_requested = true;
            self.open = false;
            return Some(Closed::ByUser);
        }
        if r.cancelled {
            self.open = false;
            return Some(Closed::ByUser);
        }
        match r.pressed {
            Some(0) => {
                cx.app.queue(Action::OpenDialog);
                self.open = false;
                Some(Closed::ByUser)
            }
            Some(1) => {
                // from the Welcome sheet an import always makes a new document
                cx.app.queue(Action::Panel(
                    IMPORT_ID,
                    Box::new(ImportRequest {
                        into: ImportInto::New,
                    }),
                ));
                self.open = false;
                Some(Closed::ByUser)
            }
            Some(2) => {
                // no height image: generate one into a new document
                cx.app.queue(Action::Panel(
                    GENERATE_ID,
                    Box::new(GenerateRequest {
                        target: GenTarget::NewDocument,
                    }),
                ));
                self.open = false;
                Some(Closed::ByUser)
            }
            Some(3) => open_template_now(self, cx, &entries),
            _ if open_template => open_template_now(self, cx, &entries),
            _ => None,
        }
    }
}

fn open_template_now(
    w: &mut Welcome,
    cx: &mut AppCtx<'_>,
    entries: &[TemplateEntry],
) -> Option<Closed> {
    let e = entries.get(w.template)?.clone();
    w.open = false;
    cx.ext.get_or_default::<Opener>().request(cx.app, &e);
    Some(Closed::ByUser)
}

/// The "Take the tutorial" card; true when its Start was pressed.
fn tutorial_card(ui: &mut Ui, minutes: u32) -> bool {
    let t = tokens(ui.ctx());
    let mut start = false;
    let r = Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(metrics::BORDER, t.control_border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(TextRole::Label.rich(TUTORIAL_CARD).color(t.text));
            ui.add(
                egui::Label::new(
                    TextRole::Caption
                        .rich(&format!("Three short lessons, about {minutes} min."))
                        .color(t.text_secondary),
                )
                .wrap(),
            );
            // a row of its own height: a right-to-left layout in a column would take all of the
            // column's height (and the sheet would grow with it)
            let row = Vec2::new(ui.available_width(), metrics::MIN_TARGET);
            ui.allocate_ui_with_layout(
                row,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| start = ui.add(Button::new(TUTORIAL_START).dense(true)).clicked(),
            );
        });
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(TUTORIAL_CARD, HitRole::Label, r.response.rect),
    );
    start
}

fn recents_ui(
    ui: &mut Ui,
    recents: &[PathBuf],
    selected: &mut Option<usize>,
    open: &mut Option<usize>,
) {
    caption(ui, "Recent files");
    if recents.is_empty() {
        note(
            ui,
            "No recent files yet. Files you open or save are listed here.",
        );
        return;
    }
    for (i, p) in recents.iter().take(8).enumerate() {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string());
        let dir = p
            .parent()
            .and_then(|d| d.file_name())
            .map(|d| d.to_string_lossy().into_owned());
        let r = row(
            ui,
            egui::Id::unique(("welcome-recent", i)),
            &RowSpec {
                label: &name,
                trailing: dir.as_deref(),
                selected: *selected == Some(i),
                value: Some(p.display().to_string()),
                ..Default::default()
            },
        );
        if r.clicked() {
            *selected = Some(i);
        }
        if r.double_clicked() {
            *open = Some(i);
        }
    }
    note(ui, "Double-click a file to open it.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeDoc;

    #[test]
    fn it_opens_at_start_only_without_a_document() {
        let mut app = AppState::default();
        assert!(show_at_start(&app));
        let mut w = Welcome::default();
        w.start(&app);
        assert!(w.is_open());
        assert!(!w.follow_document(&app));
        // a document replaces the empty one: the sheet closes by itself
        app.doc.project.graph.add_node(NodeDoc::new("x"));
        assert!(w.follow_document(&app));
        assert!(!w.is_open());
        // started once: a later empty document does not reopen it
        let mut app2 = AppState::default();
        w.start(&app2);
        assert!(!w.is_open());
        w.open(&app2);
        assert!(w.is_open());
        assert_eq!(w.template(), 0);
        // turned off in the prefs
        app2.prefs
            .extra
            .insert(PREF_AT_START.into(), serde_json::Value::Bool(false));
        assert!(!show_at_start(&app2));
        let mut w2 = Welcome::default();
        w2.start(&app2);
        assert!(!w2.is_open());
    }
}
