//! Reference overlay (plan 4 "Viewport tools": Reference overlay; image, opacity, placement,
//! lock; never affects builds). Owner: A8.
//!
//! Terrain > Reference overlay (`terrain.reference`) opens a card in the viewport: the image file
//! (Browse... opens the file dialog; or a path, relative paths start at the document's folder),
//! opacity, Locked, Fit to world and
//! Remove. The settings live in the project settings under [`SETTINGS_KEY`] (an undoable
//! `SetSetting` edit that does not touch the preview or a build). The image is drawn on the
//! terrain, draped on a 16 x 16 grid of displayed heights, north at the top of the image. While
//! the card is open and the overlay is not locked, Navigate's primary button places it: drag a
//! corner to resize, drag inside to move (each drag one undo step). The View tab's "Reference
//! overlay" box shows or hides it.

use std::path::{Path, PathBuf};

use egui::{Color32, ColorImage, Mesh, PointerButton, Pos2, Rect, Stroke, TextureHandle, Ui, vec2};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_core::region::DRect;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::slider_field::SliderField;

use crate::tools::region::{RectGrab, corners, drag_rect, draw_rect, rect_hit};
use crate::tools::transform::ToolCx;
use crate::view_tab::ViewOptions;

/// Project setting of the overlay.
pub const SETTINGS_KEY: &str = "viewport.reference";
/// Largest edge of the uploaded image.
pub const MAX_TEXTURE_PX: u32 = 1024;
/// Largest image file read.
pub const MAX_FILE_BYTES: u64 = 256 << 20;
/// The picture formats the file dialog lists.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "tif", "tiff", "exr"];
/// The tag of the overlay's file question.
const BROWSE_TAG: &str = "viewport.reference";
/// Cells of the draped grid per side.
const GRID: usize = 16;

/// The stored overlay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceSettings {
    /// Image file; relative to the document's folder when not absolute.
    pub path: String,
    /// Placement in world metres: [min x, min y, max x, max y].
    pub rect: [f64; 4],
    pub opacity: f32,
    pub locked: bool,
}

impl ReferenceSettings {
    pub fn drect(&self) -> DRect {
        DRect::new(
            DVec2::new(self.rect[0], self.rect[1]),
            DVec2::new(self.rect[2], self.rect[3]),
        )
    }

    pub fn set_drect(&mut self, r: DRect) {
        self.rect = [r.min.x, r.min.y, r.max.x, r.max.y];
    }

    /// The settings of a document, if any (bad values are ignored).
    pub fn of(app: &AppState) -> Option<Self> {
        let v = app.doc.project.settings.get(SETTINGS_KEY)?;
        let s: ReferenceSettings = serde_json::from_value(v.clone()).ok()?;
        (s.rect.iter().all(|x| x.is_finite()) && s.drect().size().min_element() > 0.0).then_some(s)
    }

    /// The image file for a document at `doc_path`.
    pub fn file(&self, doc_path: Option<&Path>) -> PathBuf {
        let p = PathBuf::from(&self.path);
        if p.is_absolute() {
            p
        } else {
            doc_path
                .and_then(Path::parent)
                .map_or(p.clone(), |d| d.join(&p))
        }
    }
}

/// The edit that stores (or removes) the overlay.
pub fn settings_tx(label: &str, s: Option<&ReferenceSettings>) -> Transaction {
    Transaction::new(label).with(Edit::SetSetting {
        key: SETTINGS_KEY.into(),
        value: s.and_then(|s| serde_json::to_value(s).ok()),
    })
}

/// Read an image file into RGBA, its longer side at most [`MAX_TEXTURE_PX`].
pub fn load_image(path: &Path) -> Result<ColorImage, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{}: the file is too large.", path.display()));
    }
    let img = image::ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("{}: {e}", path.display()))?
        .decode()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let img = if img.width().max(img.height()) > MAX_TEXTURE_PX {
        img.thumbnail(MAX_TEXTURE_PX, MAX_TEXTURE_PX)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[derive(Clone, Debug)]
struct RefDrag {
    grab: RectGrab,
    start: ReferenceSettings,
    a: DVec2,
}

/// The overlay: its card, image cache and placement.
#[derive(Default)]
pub struct ReferenceOverlay {
    open: bool,
    texture: Option<(PathBuf, TextureHandle, [usize; 2])>,
    error: Option<(PathBuf, String)>,
    path_buf: String,
    /// Browse... was pressed; [`ReferenceOverlay::file_question`] asks.
    browse: bool,
    drag: Option<RefDrag>,
    pending: Option<(String, Option<ReferenceSettings>)>,
    drawn: bool,
}

impl std::fmt::Debug for ReferenceOverlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReferenceOverlay")
            .field("open", &self.open)
            .field("drawn", &self.drawn)
            .finish()
    }
}

impl ReferenceOverlay {
    /// Open or close the card.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.path_buf.clear();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Placement takes Navigate's primary button while the card is open and the overlay exists
    /// and is not locked (Alt + drag and the middle button still navigate).
    pub fn claims_primary(&self, app: &AppState) -> bool {
        self.open && ReferenceSettings::of(app).is_some_and(|s| !s.locked)
    }

    /// Ask for the picture after Browse..., and take the answer of the file dialog.
    pub fn file_question(&mut self, cx: &mut AppCtx<'_>, view: &mut ViewOptions) {
        if std::mem::take(&mut self.browse) {
            cx.open_file_browser(
                BROWSE_TAG,
                FileBrowser::open_file(self.start_folder(cx.app))
                    .with_title("Choose a picture")
                    .with_filter(FileFilter::new("Pictures", IMAGE_EXTENSIONS)),
            );
        }
        if let Some(path) = cx.take_file_path(BROWSE_TAG) {
            self.path_buf = path.display().to_string();
            self.use_path(cx.app, view);
        }
    }

    /// The folder of the present picture, else of the document, else the home folder.
    fn start_folder(&self, app: &AppState) -> PathBuf {
        let doc = app.doc.path.as_deref();
        let picture = ReferenceSettings::of(app).map(|s| s.file(doc));
        [picture.as_deref(), doc]
            .into_iter()
            .flatten()
            .filter_map(Path::parent)
            .find(|d| d.is_dir())
            .map(Path::to_path_buf)
            .or_else(home_dir)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    /// Set the picture of the path field; a new overlay covers the world.
    fn use_path(&mut self, app: &AppState, view: &mut ViewOptions) {
        let path = self.path_buf.trim();
        if path.is_empty() {
            return;
        }
        let mut s = ReferenceSettings::of(app).unwrap_or_else(|| {
            let w = app.doc.project.world.rect;
            ReferenceSettings {
                path: String::new(),
                rect: [w.min.x, w.min.y, w.max.x, w.max.y],
                opacity: 0.6,
                locked: false,
            }
        });
        s.path = path.to_string();
        self.error = None;
        self.pending = Some(("Set reference".into(), Some(s)));
        view.reference = true;
    }

    fn texture_for(
        &mut self,
        ctx: &egui::Context,
        file: &Path,
    ) -> Option<(egui::TextureId, [usize; 2])> {
        if let Some((p, t, s)) = &self.texture
            && p == file
        {
            return Some((t.id(), *s));
        }
        if self.error.as_ref().is_some_and(|(p, _)| p == file) {
            return None;
        }
        match load_image(file) {
            Ok(img) => {
                let size = img.resolution();
                let tex = ctx.load_texture("viewport-reference", img, egui::TextureOptions::LINEAR);
                let id = tex.id();
                self.texture = Some((file.to_path_buf(), tex, size));
                self.error = None;
                Some((id, size))
            }
            Err(e) => {
                self.texture = None;
                self.error = Some((file.to_path_buf(), e));
                None
            }
        }
    }

    /// One frame: draw the image and handle placement (`navigate`: the Navigate tool is active).
    pub fn frame(&mut self, cx: &mut ToolCx<'_>, view: &mut ViewOptions, navigate: bool) {
        self.drawn = false;
        if let Some((label, s)) = self.pending.take() {
            cx.app.queue(Action::Apply(settings_tx(&label, s.as_ref())));
            if s.is_some() {
                view.reference = true;
            }
        }
        let Some(s) = ReferenceSettings::of(cx.app) else {
            self.drag = None;
            return;
        };
        if !(view.reference || self.open) {
            return;
        }
        let r = s.drect();
        if view.reference && cx.backend.is_some_and(|b| b.draws_reference()) {
            // the renderer drapes the image (V2); only the placement frame is painted here
            self.drawn = true;
            self.place(cx, &s, navigate);
            return;
        }
        let file = s.file(cx.app.doc.path.as_deref());
        let Some((tex, _)) = self.texture_for(cx.ui.ctx(), &file) else {
            return;
        };
        let c = corners(&r);
        let painter = cx.painter();
        let mut mesh = Mesh::with_texture(tex);
        let tint = Color32::WHITE.gamma_multiply(s.opacity.clamp(0.0, 1.0));
        let mut idx = vec![None; (GRID + 1) * (GRID + 1)];
        for j in 0..=GRID {
            for i in 0..=GRID {
                let u = i as f64 / GRID as f64;
                let v = j as f64 / GRID as f64;
                // v = 0 is the top row of the image = north (max y)
                let p = DVec2::new(
                    c[0].x + (c[1].x - c[0].x) * u,
                    r.max.y - (r.max.y - r.min.y) * v,
                );
                if let Some(sp) = cx.screen_of(p) {
                    idx[j * (GRID + 1) + i] = Some(mesh.vertices.len() as u32);
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: sp,
                        uv: Pos2::new(u as f32, v as f32),
                        color: tint,
                    });
                }
            }
        }
        for j in 0..GRID {
            for i in 0..GRID {
                let at = |a: usize, b: usize| idx[(j + b) * (GRID + 1) + i + a];
                if let (Some(a), Some(b), Some(cc), Some(d)) =
                    (at(0, 0), at(1, 0), at(1, 1), at(0, 1))
                {
                    mesh.add_triangle(a, b, cc);
                    mesh.add_triangle(a, cc, d);
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
        self.drawn = true;
        self.place(cx, &s, navigate);
    }

    /// Placement of the overlay while the card is open (the frame, corner and move drags).
    fn place(&mut self, cx: &mut ToolCx<'_>, s: &ReferenceSettings, navigate: bool) {
        let r = s.drect();
        if !(self.open && navigate) {
            return;
        }
        let accent = tokens(cx.ui.ctx()).accent;
        let scr = draw_rect(
            cx,
            &r,
            if s.locked {
                accent.gamma_multiply(0.4)
            } else {
                accent
            },
            !s.locked,
            Some(&format!("Reference {:.0} %", s.opacity * 100.0)),
        );
        if s.locked {
            return;
        }
        let resp = cx.response;
        if resp.drag_started_by(PointerButton::Primary) && !cx.mods().alt {
            let p = cx.press_origin().unwrap_or_default();
            let g = cx.ground(p).map(|g| g.truncate());
            let grab = rect_hit(&scr, &r, p, g);
            if grab != RectGrab::New
                && let Some(a) = g
            {
                self.drag = Some(RefDrag {
                    grab,
                    start: s.clone(),
                    a,
                });
            }
        }
        if let Some(d) = self.drag.clone() {
            if resp.dragged_by(PointerButton::Primary)
                && let Some(now) = resp.interact_pointer_pos()
                && let Some(b) = cx.ground(now)
                && let Some(nr) = drag_rect(d.grab, Some(d.start.drect()), d.a, b.truncate(), 0.0)
            {
                let mut ns = d.start.clone();
                ns.set_drect(nr);
                if ns != *s {
                    cx.commit(
                        settings_tx("Place reference", Some(&ns)),
                        Some("reference/place".into()),
                    );
                }
            }
            if resp.drag_stopped_by(PointerButton::Primary)
                || !cx.ui.input(|i| i.pointer.any_down())
            {
                self.drag = None;
                cx.app.queue(Action::EndGesture);
            }
        }
    }

    /// The place of the card in the viewport `rect`, while it is open.
    pub fn card_rect(&self, rect: Rect) -> Option<Rect> {
        self.open
            .then(|| Rect::from_min_size(rect.min + vec2(12.0, 68.0), vec2(300.0, 196.0)))
    }

    /// The card (while open).
    pub fn card(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState, view: &mut ViewOptions) {
        let Some(r) = self.card_rect(rect) else {
            return;
        };
        let t = tokens(ui.ctx());
        let cur = ReferenceSettings::of(app);
        ui.painter().rect(
            r,
            metrics::RADIUS_SURFACE as f32,
            t.card,
            Stroke::new(metrics::BORDER, t.control_border),
            egui::StrokeKind::Inside,
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new("Reference overlay", HitRole::Label, r).with_pane("viewport"),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(10.0)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            controls::label(ui, TextRole::Label.rich("Reference overlay").color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(Button::new("Close").dense(true)).clicked() {
                    self.open = false;
                }
            });
        });
        if self.path_buf.is_empty()
            && let Some(s) = &cur
        {
            self.path_buf = s.path.clone();
        }
        let mut commit_path = false;
        ui.horizontal(|ui| {
            let te = ui.add(
                egui::TextEdit::singleline(&mut self.path_buf)
                    .hint_text("Image file (PNG, JPEG ...)")
                    .desired_width(130.0),
            );
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response("Reference image", HitRole::TextField, &te),
            );
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                commit_path = true;
            }
            if ui.add(Button::new("Use").dense(true)).clicked() {
                commit_path = true;
            }
            if ui.add(Button::new("Browse...").dense(true)).clicked() {
                self.browse = true;
            }
        });
        if commit_path {
            self.use_path(app, view);
        }
        if let Some((_, e)) = &self.error {
            ui.add(egui::Label::new(TextRole::Caption.rich(e).color(t.error)).wrap());
        }
        if let Some(mut s) = cur {
            let mut op = f64::from(s.opacity);
            ui.horizontal(|ui| {
                controls::label(
                    ui,
                    TextRole::Caption.rich("Opacity").color(t.text_secondary),
                );
                ui.allocate_ui(vec2(200.0, 26.0), |ui| {
                    if ui
                        .add(SliderField::new("Opacity", &mut op, 0.0..=1.0).show_label(false))
                        .changed()
                    {
                        s.opacity = op as f32;
                        app.queue(Action::Apply(
                            settings_tx("Reference opacity", Some(&s))
                                .coalescing("reference/opacity"),
                        ));
                    }
                });
            });
            ui.horizontal(|ui| {
                let mut locked = s.locked;
                if controls::checkbox(ui, &mut locked, "Locked").changed() {
                    s.locked = locked;
                    self.pending = Some(("Lock reference".into(), Some(s.clone())));
                }
                if ui.add(Button::new("Fit to world").dense(true)).clicked() {
                    let mut n = s.clone();
                    n.set_drect(app.doc.project.world.rect);
                    self.pending = Some(("Place reference".into(), Some(n)));
                }
                if ui.add(Button::new("Remove").dense(true)).clicked() {
                    self.pending = Some(("Remove reference".into(), None));
                    self.path_buf.clear();
                    self.texture = None;
                }
            });
            controls::label(
                ui,
                TextRole::Caption
                    .rich("Shown in the viewport only; never in a build.")
                    .color(t.text_secondary),
            );
        }
    }

    pub fn probe(&self, app: &AppState) -> Value {
        let s = ReferenceSettings::of(app);
        json!({
            "open": self.open,
            "drawn": self.drawn,
            "settings": s.as_ref().map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            "error": self.error.as_ref().map(|e| e.1.clone()),
            "dragging": self.drag.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_resolve_paths() {
        let s = ReferenceSettings {
            path: "ref.png".into(),
            rect: [0.0, 0.0, 100.0, 50.0],
            opacity: 0.5,
            locked: false,
        };
        let mut app = AppState::default();
        assert_eq!(ReferenceSettings::of(&app), None);
        let tx = settings_tx("Set reference", Some(&s));
        app.commit(tx).expect("commit");
        assert_eq!(ReferenceSettings::of(&app), Some(s.clone()));
        assert!(app.history.can_undo());
        assert_eq!(
            s.file(Some(Path::new("/a/b/doc.terrane"))),
            PathBuf::from("/a/b/ref.png")
        );
        assert_eq!(s.file(None), PathBuf::from("ref.png"));
        let mut t = s.clone();
        t.set_drect(DRect::new(DVec2::new(5.0, 5.0), DVec2::new(1.0, 2.0)));
        assert_eq!(t.rect, [1.0, 2.0, 5.0, 5.0]);
        app.commit(settings_tx("Remove reference", None))
            .expect("commit");
        assert_eq!(ReferenceSettings::of(&app), None);
    }

    #[test]
    fn the_file_dialog_starts_at_the_picture_then_at_the_document() {
        let pictures = std::env::temp_dir().canonicalize().expect("temp");
        let docs = Path::new(env!("CARGO_MANIFEST_DIR"));
        let overlay = ReferenceOverlay::default();
        let mut app = AppState::default();
        let home = home_dir().unwrap_or_else(|| PathBuf::from("/"));
        assert_eq!(overlay.start_folder(&app), home);
        app.doc.path = Some(docs.join("doc.terrane"));
        assert_eq!(overlay.start_folder(&app), docs);
        for (picture, folder) in [
            (pictures.join("ref.png"), pictures.as_path()),
            (PathBuf::from("src/ref.png"), &docs.join("src")),
            (PathBuf::from("/no/such/folder/ref.png"), docs),
        ] {
            let s = ReferenceSettings {
                path: picture.display().to_string(),
                rect: [0.0, 0.0, 100.0, 50.0],
                opacity: 0.5,
                locked: false,
            };
            app.commit(settings_tx("Set reference", Some(&s)))
                .expect("commit");
            assert_eq!(overlay.start_folder(&app), folder);
        }
    }

    #[test]
    fn images_load_and_shrink() {
        let dir = std::env::temp_dir().join(format!("terrane-a8-ref-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let p = dir.join("big.png");
        image::RgbaImage::from_pixel(2048, 512, image::Rgba([200, 10, 10, 255]))
            .save(&p)
            .expect("save");
        let img = load_image(&p).expect("load");
        assert_eq!(img.resolution(), [1024, 256]);
        assert!(load_image(&dir.join("missing.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = ReferenceOverlay::default();
        assert!(!o.is_open());
        o.toggle();
        assert!(o.is_open());
    }
}
