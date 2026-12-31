//! Template grid (Templates tab and the Welcome sheet) and the [`Opener`] that turns a template
//! into the open document: Blank at once, others read on the IO threads; unsaved changes ask
//! first ("Discard changes?", the destructive button is never the default).

use egui::{Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::focus_ring;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::sidebar::SidebarTab;
use crate::templates::{self, BLANK, Catalog, TemplateEntry, TemplateLoad};
use crate::util::{caption, note};

/// Opens templates; shared through `Extensions` by the Templates tab and the Welcome sheet,
/// polled once per frame by the overlay host ([`crate::overlays`]).
#[derive(Default)]
pub struct Opener {
    confirm: Option<TemplateEntry>,
    load: Option<TemplateLoad>,
    /// The last template that became the document (for scripts).
    pub opened: Option<String>,
    /// The document generation ([`AppState::document_generation`]) of that document.
    opened_generation: u64,
}

impl Opener {
    /// The template the open document came from: [`Opener::opened`] while that document is
    /// still the open one (another file opened since gives `None`).
    pub fn current(&self, app: &AppState) -> Option<String> {
        self.opened
            .clone()
            .filter(|_| self.opened_generation == app.document_generation())
    }

    /// Open `entry` (asks first when the document has unsaved changes).
    pub fn request(&mut self, app: &mut AppState, entry: &TemplateEntry) {
        if !entry.available() {
            app.toast(Status::Info, format!("{}: Not available yet.", entry.name));
            return;
        }
        if app.doc.is_dirty() {
            self.confirm = Some(entry.clone());
        } else {
            self.start(app, entry);
        }
    }

    fn start(&mut self, app: &mut AppState, entry: &TemplateEntry) {
        if entry.name == BLANK {
            app.replace_document(Document::new("Untitled"));
            self.opened = Some(BLANK.into());
            self.opened_generation = app.document_generation();
            return;
        }
        match templates::start_load(app, entry) {
            Ok(job) => self.load = job,
            Err(e) => app.toast(Status::Error, format!("Cannot open the template: {e}")),
        }
    }

    /// A template is being read.
    pub fn busy(&self) -> bool {
        self.load.is_some()
    }

    /// The template waiting for the "Discard changes?" answer.
    pub fn confirming(&self) -> Option<&str> {
        self.confirm.as_ref().map(|e| e.name.as_str())
    }

    /// Answer the confirmation (`true`: discard the changes and open).
    pub fn answer(&mut self, app: &mut AppState, discard: bool) {
        if let Some(e) = self.confirm.take()
            && discard
        {
            self.start(app, &e);
        }
    }

    /// Take a finished load; returns true when a template became the document.
    pub fn poll(&mut self, app: &mut AppState) -> bool {
        let Some(job) = &self.load else {
            return false;
        };
        let Some(r) = job.ticket.try_take() else {
            return false;
        };
        let name = job.name.clone();
        let dir = job.dir.clone();
        let document = job.document;
        self.load = None;
        if document != app.document_generation() {
            // Another document was opened or made while the template was read: it stays.
            return false;
        }
        match r {
            Ok(Ok(loaded)) => {
                for w in &loaded.report.warnings {
                    app.toast(Status::Warning, w.clone());
                }
                app.replace_document(templates::into_document(&name, dir.as_deref(), loaded));
                self.opened = Some(name);
                self.opened_generation = app.document_generation();
                true
            }
            Ok(Err(e)) => {
                app.toast(Status::Error, format!("Cannot open {name}: {e}"));
                false
            }
            Err(e) => {
                app.toast(Status::Error, format!("Cannot open {name}: {e}"));
                false
            }
        }
    }

    /// The confirmation sheet, if one is pending.
    pub fn ui(&mut self, ctx: &egui::Context, app: &mut AppState) {
        let Some(e) = &self.confirm else {
            return;
        };
        let r = Sheet::new(
            "template-discard",
            format!("Discard changes to {}?", app.doc.name()),
        )
        .message(format!(
            "Opening {} replaces the document. Your changes will be lost if you do not save them.",
            e.name
        ))
        .button("Cancel", SheetButtonRole::Cancel)
        .button("Discard changes", SheetButtonRole::Destructive)
        .show(ctx, |_| {});
        if r.cancelled {
            self.answer(app, false);
        } else if r.pressed == Some(1) {
            self.answer(app, true);
        }
    }
}

/// Size of a template card.
pub const CARD: Vec2 = Vec2::new(96.0, 106.0);

/// Height of the name area under a card's image: two caption lines (names such as "Imported
/// Heightmap" or "Layered Construction" wrap at the card width and must not be cut off).
pub const CARD_LABEL_H: f32 = 36.0;

/// The name of a card laid out at the card width: at most two lines, elided with "…" after that.
pub fn card_label(ui: &Ui, name: &str, width: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple(name.to_owned(), TextRole::Caption.font(), color, width);
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = false;
    ui.painter().layout_job(job)
}

/// One template card: a thumbnail (or an icon), the name below. Unavailable templates are drawn
/// dimmed and say so in their tooltip. Registers as `Thumbnail` under the name.
pub fn card(ui: &mut Ui, e: &TemplateEntry, selected: bool, size: Vec2) -> Response {
    let t = tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let avail = e.available();
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, avail, selected, &e.name));
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let img = Rect::from_min_size(rect.min, Vec2::new(size.x, size.y - CARD_LABEL_H));
        let hovered = response.hovered() || response.has_focus();
        let fill = if hovered && avail {
            t.row_hover
        } else {
            t.card
        };
        p.rect_filled(img, CornerRadius::same(metrics::RADIUS_SURFACE), fill);
        let border = if selected { t.accent } else { t.separator };
        p.rect_stroke(
            img,
            CornerRadius::same(metrics::RADIUS_SURFACE),
            Stroke::new(if selected { 2.0 } else { metrics::BORDER }, border),
            StrokeKind::Inside,
        );
        let fg = if avail {
            t.text_secondary
        } else {
            t.text_secondary.gamma_multiply(metrics::DISABLED_OPACITY)
        };
        if e.name == BLANK {
            let g = p.layout_no_wrap("Empty".into(), TextRole::Caption.font(), fg);
            p.galley(img.center() - g.size() * 0.5, g, fg);
        } else {
            let icon = if e.path.is_some() {
                Icon::Mountain
            } else {
                Icon::Clock
            };
            icons::paint(
                ui,
                Rect::from_center_size(img.center(), Vec2::splat(24.0)),
                icon,
                24.0,
                fg,
            );
        }
        let text = if avail {
            t.text
        } else {
            t.text_secondary.gamma_multiply(0.8)
        };
        let g = card_label(ui, &e.name, size.x, text);
        p.with_clip_rect(rect).galley(
            egui::pos2(rect.left(), img.bottom() + 4.0),
            g,
            Color32::PLACEHOLDER,
        );
        focus_ring(ui, img, &response);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(e.name.as_str(), HitRole::Thumbnail, &response)
            .with_enabled(avail)
            .with_selected(selected)
            .with_value(if avail { "available" } else { "not installed" }),
    );
    if avail {
        response
    } else {
        response
            .on_hover_text("Not installed yet: the template documents arrive with the node packs.")
    }
}

/// A wrapping grid of cards; returns `(index, double_clicked)` of a clicked card.
pub fn grid(
    ui: &mut Ui,
    entries: &[TemplateEntry],
    selected: Option<usize>,
    size: Vec2,
) -> Option<(usize, bool)> {
    let mut out = None;
    let per_row = ((ui.available_width() + 8.0) / (size.x + 8.0))
        .floor()
        .max(1.0) as usize;
    for (r, chunk) in entries.chunks(per_row).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (c, e) in chunk.iter().enumerate() {
                let i = r * per_row + c;
                let resp = card(ui, e, selected == Some(i), size);
                if resp.clicked() {
                    out = Some((i, false));
                }
                if resp.double_clicked() {
                    out = Some((i, true));
                }
            }
        });
        ui.add_space(8.0);
    }
    out
}

/// The Templates tab: the grid; a click opens the template.
#[derive(Default)]
pub struct TemplatesTab {
    selected: Option<usize>,
}

impl SidebarTab for TemplatesTab {
    fn id(&self) -> &'static str {
        "templates"
    }
    fn title(&self) -> &str {
        "Templates"
    }
    fn probe(&self) -> serde_json::Value {
        serde_json::json!({ "selected": self.selected })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let entries = cx.ext.get_or_default::<Catalog>().ensure().to_vec();
        caption(ui, &templates::summary(&entries));
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("templates-grid")
            .max_height((ui.available_height() - 40.0).max(80.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                picked = grid(ui, &entries, self.selected, CARD);
            });
        if let Some((i, _)) = picked
            && let Some(e) = entries.get(i)
        {
            self.selected = Some(i);
            cx.ext.get_or_default::<Opener>().request(cx.app, e);
        }
        note(
            ui,
            "A template opens as a new document; save it under a name of your own.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::project::format::Project;

    #[test]
    fn every_template_name_fits_its_card_without_being_cut_off() {
        let ctx = egui::Context::default();
        terrane_ui_kit::fonts::install(&ctx);
        let mut checked = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for size in [CARD, crate::welcome::CARD] {
                for e in templates::scan(None) {
                    let g = card_label(ui, &e.name, size.x, Color32::WHITE);
                    assert_eq!(g.text(), e.name, "{} elided at {}", e.name, size.x);
                    assert!(g.size().x <= size.x + 0.5, "{} too wide", e.name);
                    assert!(
                        4.0 + g.size().y <= CARD_LABEL_H,
                        "{} needs {} px under the image",
                        e.name,
                        g.size().y
                    );
                    checked += 1;
                }
            }
        });
        out.textures_delta.clear();
        assert_eq!(checked, 38);
    }

    #[test]
    fn opener_opens_blank_and_files_and_asks_when_dirty() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("canyon.terrane");
        let mut p = Project::new("in file");
        p.graph
            .add_node(terrane_core::graph::NodeDoc::new("trial.noise"));
        p.save(&path).unwrap();
        let entries = templates::scan(Some(d.path()));
        let canyon = entries.iter().find(|e| e.name == "Canyon").unwrap();
        let mut app = AppState::default();
        let mut o = Opener::default();
        o.request(&mut app, canyon);
        assert!(o.busy());
        let t0 = std::time::Instant::now();
        while !o.poll(&mut app) {
            assert!(t0.elapsed().as_secs() < 20, "load finishes");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.doc.project.name, "Canyon");
        assert!(app.doc.path.is_none());
        assert_eq!(app.doc.project.graph.nodes.len(), 1);
        assert_eq!(o.opened.as_deref(), Some("Canyon"));
        assert_eq!(o.current(&app).as_deref(), Some("Canyon"));
        // unavailable: a toast, nothing else
        let missing = entries.iter().find(|e| e.name == "Dune Field").unwrap();
        o.request(&mut app, missing);
        assert!(!o.busy());
        assert_eq!(app.pending_toasts().len(), 1);
        // dirty: ask first; cancel keeps the document, discard opens Blank
        app.doc.mark_dirty();
        o.request(&mut app, &entries[0]);
        assert_eq!(o.confirming(), Some("Blank"));
        o.answer(&mut app, false);
        assert_eq!(app.doc.project.graph.nodes.len(), 1);
        o.request(&mut app, &entries[0]);
        o.answer(&mut app, true);
        assert!(app.doc.project.graph.nodes.is_empty());
        assert!(!app.doc.is_dirty());
        assert_eq!(o.opened.as_deref(), Some("Blank"));
        assert!(!o.poll(&mut app));
        app.replace_document(Document::new("Other"));
        assert_eq!(o.current(&app), None, "another document is open now");
        assert_eq!(o.opened.as_deref(), Some("Blank"));
    }

    #[test]
    fn a_template_read_while_another_document_opens_does_not_replace_it() {
        let d = tempfile::tempdir().unwrap();
        Project::new("in file")
            .save(&d.path().join("canyon.terrane"))
            .unwrap();
        let entries = templates::scan(Some(d.path()));
        let canyon = entries.iter().find(|e| e.name == "Canyon").unwrap();
        let mut app = AppState::default();
        let mut o = Opener::default();
        o.request(&mut app, canyon);
        assert!(o.busy());
        app.replace_document(Document::new("Opened"));
        app.doc.mark_dirty();
        let t0 = std::time::Instant::now();
        while o.busy() {
            assert!(!o.poll(&mut app), "the template does not open");
            assert!(t0.elapsed().as_secs() < 20, "load finishes");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.doc.project.name, "Opened");
        assert!(app.doc.is_dirty());
        assert_eq!(o.current(&app), None);
    }
}
