//! Panel `export_color`: "Export color image" (owner's request of 2026-12-24 for a finished
//! colour map; design part D.1). File > Export..., File > Export color image... and the
//! inspector's Map style section open its sheet:
//!
//! ```text
//! +- Export color image ---------------------------------------------+
//! | Save the color output as one image, seen from the top.           |
//! | Size    [ 1024 px | 2048 px | 4096 px | 8192 px ]                |
//! | Format  [ PNG | WebP | EXR ]                                     |
//! | [x] Show waves                                                   |
//! | Paints the water with waves and foam. Turn it off for a game     |
//! | engine or Blender.                                               |
//! | 2048 x 2048 pixels.                                              |
//! |                                            [Cancel]  [Export...] |
//! +------------------------------------------------------------------+
//! ```
//!
//! Export... opens the save browser; the chosen file runs the action
//! `file.export_color_image_to` (scripts run it directly), which evaluates the colour on a
//! worker thread ([`export_color_image`]). While it works a sheet says "Making the image..."
//! with Cancel; a toast says "Saved <file>." at the end.
//!
//! Scripts read `/panels/export_color`: `sheet`, `size`, `format`, `waves` (null when
//! the colour cannot have them), `browsing`, `busy` and `last` (`outcome`: saved, cancelled or
//! failed; `path`, `size_px`, `format`, `waves`, `message`).

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, ExportArgs};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::file_browser::{FileBrowser, FileFilter};
use terrane_app_core::generate::HeightJob;
use terrane_app_core::map_style::applied;
use terrane_app_core::map_style::export::{
    EXPORT_PANEL, ExportSettings, ExportedImage, ImageFormat, NO_COLOUR_OUTPUT, SIZES_PX, TITLE,
    colour_source, default_name, export_color_image,
};
use terrane_app_core::map_style::water_look::{WaterSources, sources_for};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_core::graph::PortRef;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::{controls, tokens};
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::import_flow::start_dir;

/// Panel id of the controller.
pub const EXPORT_ID: PanelId = EXPORT_PANEL;
/// The line under the title.
pub const INTRO: &str = "Save the color output as one image, seen from the top.";
/// The labels of the segmented controls.
pub const SIZE_LABEL: &str = "Size";
pub const FORMAT_LABEL: &str = "Format";
/// The switch of the water look, and the line under it.
pub const WAVES_LABEL: &str = "Show waves";
pub const WAVES_LINE: &str =
    "Paints the water with waves and foam. Turn it off for a game engine or Blender.";
/// The sheet's confirm button (it opens the save browser).
pub const EXPORT_BUTTON: &str = "Export...";
/// The save browser's confirm button.
pub const SAVE_CONFIRM: &str = "Export";
/// The line of the progress sheet.
pub const BUSY_LINE: &str = "Making the image...";
/// Tag of the save browser.
pub const SAVE_TAG: &str = "export-color-save";

/// What the last export did, for scripts.
#[derive(Clone, Debug, PartialEq)]
struct Last {
    outcome: &'static str,
    image: Option<ExportedImage>,
    message: Option<String>,
}

/// The controller of Export color image.
#[derive(Default)]
pub struct ExportColorPanel {
    /// The open sheet and its values.
    sheet: Option<ExportSettings>,
    /// The save browser is open for these values.
    browsing: Option<ExportSettings>,
    job: Option<HeightJob<ExportedImage>>,
    last: Option<Last>,
}

impl ExportColorPanel {
    pub fn new() -> Self {
        Self::default()
    }

    fn inbox(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(EXPORT_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::Export | Action::ExportColorImage => self.open_sheet(cx),
                Action::ExportColorImageTo(args) => self.start(cx, args),
                _ => {}
            }
        }
    }

    /// The colour of the export (of the selected colour Output, else of the first one) and the
    /// water that can have waves, or why there are no waves.
    fn sources(cx: &AppCtx<'_>) -> Option<(PortRef, Result<WaterSources, &'static str>)> {
        let project = &cx.app.doc.project;
        let preferred = cx.app.selection.nodes().iter().next().copied();
        let colour = colour_source(&project.graph, preferred)?;
        let style = applied(project).map(|r| r.kind);
        let water = sources_for(
            &project.graph,
            cx.app.bridge.engine().registry(),
            &colour,
            style,
        );
        Some((colour, water))
    }

    fn open_sheet(&mut self, cx: &mut AppCtx<'_>) {
        if colour_source(&cx.app.doc.project.graph, None).is_none() {
            cx.app.toast(Status::Warning, NO_COLOUR_OUTPUT);
            return;
        }
        let last = self.browsing.take().or(self.sheet.take());
        self.sheet = Some(last.unwrap_or_default());
    }

    fn open_browser(&mut self, cx: &mut AppCtx<'_>, settings: ExportSettings) {
        let format = settings.format;
        let name = default_name(cx.app.doc.name(), format);
        let filter_name = format!("{} images", format.label());
        let browser = FileBrowser::save_file(start_dir(cx.app), name)
            .with_title(TITLE)
            .with_confirm(SAVE_CONFIRM)
            .with_filter(FileFilter::new(filter_name, &[format.extension()]));
        cx.open_file_browser(SAVE_TAG, browser);
        self.browsing = Some(settings);
    }

    fn browser_result(&mut self, cx: &mut AppCtx<'_>) {
        let Some(settings) = self.browsing else {
            return;
        };
        match cx.take_file_choice(SAVE_TAG) {
            Some(Some(c)) => {
                self.browsing = None;
                let args = ExportArgs {
                    path: c.path,
                    settings,
                };
                cx.app.queue(Action::ExportColorImageTo(args));
            }
            Some(None) => self.browsing = None,
            None if !cx.files.is_open() => self.browsing = None,
            None => {}
        }
    }

    /// Export to `args.path` on a worker thread (the colour of the selected colour Output,
    /// else of the first one).
    fn start(&mut self, cx: &mut AppCtx<'_>, args: ExportArgs) {
        let Some((source, water)) = Self::sources(cx) else {
            self.failed(cx, NO_COLOUR_OUTPUT.to_string());
            return;
        };
        let opts = cx.app.bridge.opts(&cx.app.doc);
        let engine = cx.app.bridge.engine().clone();
        let snap = cx.app.doc.snapshot();
        let (settings, path) = (args.settings, &args.path);
        match export_color_image(&engine, snap, source, water.ok(), opts, settings, path) {
            Ok(job) => self.job = Some(job),
            Err(e) => self.failed(cx, e),
        }
    }

    fn failed(&mut self, cx: &mut AppCtx<'_>, reason: String) {
        cx.app
            .toast(Status::Error, format!("Cannot export the image: {reason}"));
        self.last = Some(Last {
            outcome: "failed",
            image: None,
            message: Some(reason),
        });
    }

    fn poll(&mut self, cx: &mut AppCtx<'_>) {
        let Some(result) = self.job.as_ref().and_then(HeightJob::poll) else {
            return;
        };
        self.job = None;
        match result {
            Ok(image) => {
                cx.app
                    .toast(Status::Ok, format!("Saved {}.", image.path.display()));
                self.last = Some(Last {
                    outcome: "saved",
                    image: Some(image),
                    message: None,
                });
            }
            Err(e) => self.failed(cx, e),
        }
    }

    fn sheets(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        if self.job.is_some() {
            if busy_sheet(ctx) {
                // dropping the job cancels the evaluation
                self.job = None;
                self.last = Some(Last {
                    outcome: "cancelled",
                    image: None,
                    message: None,
                });
            }
            return;
        }
        let Some(mut settings) = self.sheet.take() else {
            return;
        };
        let world = cx.app.doc.project.world.rect.size();
        let no_waves = Self::sources(cx).and_then(|(_, water)| water.err());
        match settings_sheet(ctx, &mut settings, no_waves, [world.x, world.y]) {
            SheetAnswer::Waiting => self.sheet = Some(settings),
            SheetAnswer::Cancel => {}
            SheetAnswer::Export => self.open_browser(cx, settings),
        }
    }

    fn probe(&self, cx: &mut AppCtx<'_>) {
        let shown = self.sheet.or(self.browsing);
        let waves = shown
            .filter(|_| Self::sources(cx).is_some_and(|(_, water)| water.is_ok()))
            .map(|s| s.waves);
        let last = self.last.as_ref().map(|l| {
            json!({
                "outcome": l.outcome,
                "path": l.image.as_ref().map(|i| i.path.display().to_string()),
                "size_px": l.image.as_ref().map(|i| i.size_px),
                "format": l.image.as_ref().map(|i| i.format.id()),
                "waves": l.image.as_ref().map(|i| i.waves),
                "message": l.message,
            })
        });
        cx.ext.get_or_default::<ScriptProbes>().set(
            EXPORT_ID.as_str(),
            json!({
                "sheet": self.sheet.is_some(),
                "size": shown.map(|s| s.size_px),
                "format": shown.map(|s| s.format.id()),
                "waves": waves,
                "browsing": self.browsing.is_some(),
                "busy": self.job.is_some(),
                "last": last.unwrap_or(Value::Null),
            }),
        );
    }
}

impl Panel for ExportColorPanel {
    fn id(&self) -> PanelId {
        EXPORT_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        self.inbox(cx);
        self.browser_result(cx);
        self.poll(cx);
        self.sheets(ctx, cx);
        if self.job.is_some() {
            ctx.request_repaint();
        }
        self.probe(cx);
    }
}

/// The answer of the settings sheet this pass.
enum SheetAnswer {
    Waiting,
    Cancel,
    Export,
}

fn settings_sheet(
    ctx: &egui::Context,
    settings: &mut ExportSettings,
    no_waves: Option<&'static str>,
    world_m: [f64; 2],
) -> SheetAnswer {
    let r = Sheet::new("export-color-image", TITLE)
        .width(520.0)
        .message(INTRO)
        .focus_default()
        .button("Cancel", SheetButtonRole::Cancel)
        .button(EXPORT_BUTTON, SheetButtonRole::Default)
        .show(ctx, |ui| sheet_body(ui, settings, no_waves, world_m));
    if r.cancelled {
        SheetAnswer::Cancel
    } else if r.pressed == Some(1) {
        SheetAnswer::Export
    } else {
        SheetAnswer::Waiting
    }
}

fn sheet_body(
    ui: &mut Ui,
    settings: &mut ExportSettings,
    no_waves: Option<&'static str>,
    world_m: [f64; 2],
) {
    let t = tokens(ui.ctx());
    let size_labels: Vec<String> = SIZES_PX.iter().map(|s| format!("{s} px")).collect();
    let size_labels: Vec<&str> = size_labels.iter().map(String::as_str).collect();
    let mut size_index = SIZES_PX
        .iter()
        .position(|s| *s == settings.size_px)
        .unwrap_or(1);
    let format_labels: Vec<&str> = ImageFormat::ALL.iter().map(|f| f.label()).collect();
    let mut format_index = ImageFormat::ALL
        .iter()
        .position(|f| *f == settings.format)
        .unwrap_or(0);
    egui::Grid::new("export-color-fields")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(TextRole::Label.rich(SIZE_LABEL).color(t.text_secondary));
            ui.add(Segmented::new(SIZE_LABEL, &mut size_index, &size_labels));
            ui.end_row();
            ui.label(TextRole::Label.rich(FORMAT_LABEL).color(t.text_secondary));
            ui.add(Segmented::new(
                FORMAT_LABEL,
                &mut format_index,
                &format_labels,
            ));
            ui.end_row();
        });
    settings.size_px = SIZES_PX[size_index.min(SIZES_PX.len() - 1)];
    settings.format = ImageFormat::ALL[format_index.min(ImageFormat::ALL.len() - 1)];
    let caption = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
    };
    ui.add_enabled_ui(no_waves.is_none(), |ui| {
        // the choice of the user stays while the switch is not available
        let mut on = settings.waves && no_waves.is_none();
        if controls::checkbox(ui, &mut on, WAVES_LABEL).changed() {
            settings.waves = on;
        }
    });
    caption(ui, no_waves.unwrap_or(WAVES_LINE));
    caption(ui, &pixels_caption(settings.size_px, world_m));
}

/// "2048 x 1024 pixels." for an image `width_px` wide of a world of `world_m` metres.
pub fn pixels_caption(width_px: u32, world_m: [f64; 2]) -> String {
    let depth = if world_m[0] > 0.0 {
        (f64::from(width_px) * world_m[1] / world_m[0])
            .round()
            .max(1.0) as u32
    } else {
        width_px
    };
    format!("{width_px} x {depth} pixels.")
}

/// The progress sheet; true when the user cancelled.
fn busy_sheet(ctx: &egui::Context) -> bool {
    let r = Sheet::new("export-color-busy", TITLE)
        .message(BUSY_LINE)
        .button("Cancel", SheetButtonRole::Cancel)
        .show(ctx, |_| {});
    r.cancelled || r.pressed == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_follows_the_world_shape() {
        assert_eq!(
            pixels_caption(2048, [8192.0, 8192.0]),
            "2048 x 2048 pixels."
        );
        assert_eq!(
            pixels_caption(2048, [8192.0, 4096.0]),
            "2048 x 1024 pixels."
        );
        assert_eq!(pixels_caption(1024, [0.0, 10.0]), "1024 x 1024 pixels.");
    }
}
