//! The New from Image sheet: pick a picture (typed path or the file dialog), choose
//! K-means or Quantiles and the number of colours, see the colours, Create. The picture is read
//! and the colours are taken on the IO threads; the UI never waits.

use std::path::PathBuf;

use egui::{Context, CornerRadius, Ui, vec2};
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::panel::AppCtx;
use terrane_color::Palette;
use terrane_core::eval::threads::{IoThreads, IoTicket};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{Button, text_field};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};
use terrane_ui_kit::widgets::stepper_field::StepperField;

use crate::image_palette::{METHODS, extract, method};

/// Title of the sheet (also its HitRegistry label).
pub const TITLE: &str = "New from Image";

/// The tag of the sheet's file question.
const BROWSE_TAG: &str = "colors.image";

/// The picture formats the browser lists.
pub const IMAGE_EXTENSIONS: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".tif", ".tiff", ".exr"];

/// What the sheet did this frame.
#[derive(Debug)]
pub enum ImageOutcome {
    Open,
    /// Start reading: the caller runs [`ImageSheet::start`] with the IO threads.
    Read,
    Create(Box<Palette>),
    Cancel,
}

type Job = IoTicket<Result<Palette, String>>;

/// The sheet's state.
#[derive(Default)]
pub struct ImageSheet {
    pub path: String,
    pub method: usize,
    pub count: f64,
    /// The id and name the palette gets.
    pub id: String,
    pub name: String,
    pub preview: Option<Palette>,
    pub message: Option<String>,
    job: Option<(Job, bool)>,
    /// The file dialog is open; the sheet waits behind it.
    browsing: bool,
    /// The settings the preview was made with.
    made_with: Option<(String, usize, usize)>,
}

impl ImageSheet {
    /// A sheet that will make a palette with `id`.
    pub fn new(id: String) -> Self {
        Self {
            count: 6.0,
            id,
            ..Default::default()
        }
    }

    /// True while the picture is read.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn settings(&self) -> (String, usize, usize) {
        (
            self.path.trim().to_string(),
            self.method,
            self.count as usize,
        )
    }

    /// Read the picture on `io`; with `create`, the palette is created when ready.
    pub fn start(&mut self, io: &IoThreads, create: bool) {
        let path = PathBuf::from(self.path.trim());
        if self.path.trim().is_empty() {
            self.message = Some("Choose a picture first.".into());
            return;
        }
        let m = method(self.method, self.count as usize);
        let id = self.id.clone();
        let name = if self.name.trim().is_empty() {
            path.file_stem()
                .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                .unwrap_or_else(|| "Picture colours".into())
        } else {
            self.name.trim().to_string()
        };
        self.made_with = Some(self.settings());
        self.message = Some("Reading the picture...".into());
        self.job = Some((io.submit(move || extract(&path, m, &id, &name)), create));
    }

    /// Finish a read. Returns the palette when it was read with `create`.
    pub fn poll(&mut self) -> Option<Palette> {
        let (job, create) = self.job.take()?;
        match job.try_take() {
            None => {
                self.job = Some((job, create));
                None
            }
            Some(Ok(Ok(p))) => {
                self.message = Some(format!("{} colours.", p.gradient.len()));
                self.preview = Some(p.clone());
                create.then_some(p)
            }
            Some(Ok(Err(e))) => {
                self.preview = None;
                self.message = Some(e);
                None
            }
            Some(Err(e)) => {
                self.preview = None;
                self.message = Some(format!("Cannot read the picture: {e}"));
                None
            }
        }
    }

    /// The answer of the file dialog, if it is there: the chosen picture is read.
    fn take_choice(&mut self, cx: &mut AppCtx<'_>) -> ImageOutcome {
        match cx.take_file_choice(BROWSE_TAG) {
            Some(choice) => {
                self.browsing = false;
                if let Some(c) = choice {
                    self.path = c.path.display().to_string();
                    return ImageOutcome::Read;
                }
            }
            // another question took its place
            None if !cx.files.is_open() => self.browsing = false,
            None => {}
        }
        ImageOutcome::Open
    }

    /// Draw the sheet (nothing while the file dialog is open).
    pub fn show(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) -> ImageOutcome {
        if self.browsing {
            let outcome = self.take_choice(cx);
            if !self.browsing {
                ctx.request_repaint();
            }
            return outcome;
        }
        let mut action = None;
        let r = Sheet::new("terrane-colors-image", TITLE)
            .message("Take the main colours of a picture, from dark to light.")
            .width(440.0)
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Create", SheetButtonRole::Default)
            .show(ctx, |ui| action = self.body(ui, cx));
        if r.cancelled {
            return ImageOutcome::Cancel;
        }
        if let Some(a) = action {
            return a;
        }
        if r.pressed == Some(1) {
            // the preview is up to date: create at once, else read first
            if let Some(p) = &self.preview
                && self.made_with.as_ref() == Some(&self.settings())
                && !self.busy()
            {
                return ImageOutcome::Create(Box::new(p.clone()));
            }
            if let Some((_, create)) = &mut self.job {
                *create = true;
                return ImageOutcome::Open;
            }
            return ImageOutcome::Read;
        }
        ImageOutcome::Open
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) -> Option<ImageOutcome> {
        let t = tokens(ui.ctx());
        let mut out = None;
        ui.label(TextRole::Caption.rich("Picture").color(t.text_secondary));
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.set_width((ui.available_width() - 100.0).max(120.0));
                text_field(ui, &mut self.path, "Image file", "/path/to/picture.png");
            });
            if ui.add(Button::new("Browse...")).clicked() {
                let dir = PathBuf::from(self.path.trim())
                    .parent()
                    .filter(|d| d.is_dir())
                    .map(PathBuf::from)
                    .or_else(home_dir)
                    .unwrap_or_else(|| PathBuf::from("/"));
                let browser = FileBrowser::open_file(dir)
                    .with_title("Choose a picture")
                    .with_filter(FileFilter::new("Pictures", IMAGE_EXTENSIONS));
                cx.open_file_browser(BROWSE_TAG, browser);
                self.browsing = true;
            }
        });
        ui.label(TextRole::Caption.rich("Name").color(t.text_secondary));
        text_field(
            ui,
            &mut self.name,
            "Palette name from image",
            "The file name",
        );
        ui.horizontal(|ui| {
            ui.add(Segmented::new("Method", &mut self.method, &METHODS));
            ui.add_space(8.0);
            ui.add(
                StepperField::new("Colours", &mut self.count, 2.0..=16.0)
                    .step(1.0)
                    .decimals(0)
                    .show_label(true),
            );
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy(), Button::new("Preview"))
                .clicked()
            {
                out = Some(ImageOutcome::Read);
            }
            if let Some(m) = &self.message {
                ui.label(TextRole::Caption.rich(m).color(t.text_secondary));
            }
        });
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 22.0), egui::Sense::hover());
        match &self.preview {
            Some(p) => crate::draw::paint_strip(ui.painter(), rect, p, t.control_border),
            None => {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(4), t.field);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_read_previews_then_creates() {
        let io = IoThreads::start().unwrap();
        let mut s = ImageSheet::new("user.bands".into());
        s.start(&io, false);
        assert_eq!(s.message.as_deref(), Some("Choose a picture first."));
        assert!(!s.busy());
        s.path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/bands.png")
            .display()
            .to_string();
        s.count = 4.0;
        s.start(&io, false);
        assert!(s.busy());
        io.wait_idle();
        assert!(s.poll().is_none(), "preview only");
        let p = s.preview.clone().unwrap();
        assert_eq!(p.gradient.len(), 4);
        assert_eq!(p.name, "bands");
        assert_eq!(p.id, "user.bands");
        s.start(&io, true);
        io.wait_idle();
        assert_eq!(s.poll(), Some(p));
        s.path = "/nonexistent.png".into();
        s.start(&io, true);
        io.wait_idle();
        assert!(s.poll().is_none());
        assert!(s.preview.is_none());
        assert!(s.message.unwrap().contains("Cannot read"));
    }
}
