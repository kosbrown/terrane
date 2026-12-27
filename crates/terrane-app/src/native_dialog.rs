//! The file dialog of the desktop: the host side of [`terrane_app_core::native_dialog`].
//!
//! `rfd` shows the dialog through the file chooser of the XDG desktop portal and connects it to
//! the app window (Wayland and X11). Each question runs on its own thread, because a dialog can
//! stay open for minutes; the window goes on drawing and takes the answer from a channel.
//!
//! `rfd` returns `None` for a cancel and for a failure, so the thread first asks the portal for
//! its file chooser ([`portal_has_file_chooser`]), and takes a very fast `None` as a failure
//! ([`FASTEST_CANCEL`]). Both failures give [`NativeAnswer::Unavailable`], and the app shows its
//! own browser.
//!
//! Scripts, `--offscreen` and the one-shot outputs never ask the desktop ([`enabled`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use rfd::FileDialog;
use terrane_app_core::file_browser::{BrowserMode, FileFilter, home_dir};
use terrane_app_core::native_dialog::{NativeAnswer, NativeFileRequest};

use crate::cli::Args;

/// `builtin` uses the browser of the app; `system` (or unset) the dialog of the desktop.
pub const FILE_DIALOGS_ENV: &str = "TERRANE_FILE_DIALOGS";

/// How long the portal may take to answer the first question (it can start only then).
const PORTAL_TIMEOUT: Duration = Duration::from_secs(3);

/// A person needs longer than this to close a dialog: an earlier `None` means that no dialog
/// opened.
const FASTEST_CANCEL: Duration = Duration::from_millis(300);

const PORTAL_NAME: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";

/// Whether this run uses the dialog of the desktop: only the plain window does, so that scripts
/// and recordings give the same result on every machine. `choice` is the value of
/// [`FILE_DIALOGS_ENV`].
pub fn enabled(args: &Args, choice: Option<&str>) -> bool {
    let automated = args.offscreen
        || args.script.is_some()
        || args.record_frames.is_some()
        || args.screenshot.is_some()
        || args.dump_ui.is_some()
        || args.measure_frame_time;
    let builtin = match choice.map(str::trim) {
        None | Some("" | "system") => false,
        Some("builtin") => true,
        Some(other) => {
            crate::log::warn(&format!(
                "{FILE_DIALOGS_ENV}={other:?}: use system or builtin; system is used"
            ));
            false
        }
    };
    !automated && !builtin
}

/// The dialogs of the window: starts each one and collects the answers.
pub struct NativeDialogs {
    answers: Receiver<(u64, NativeAnswer)>,
    sender: Sender<(u64, NativeAnswer)>,
}

impl NativeDialogs {
    pub fn new() -> Self {
        let (sender, answers) = unbounded();
        Self { answers, sender }
    }

    /// Open the dialog for `request` over the window of `frame`. Returns at once; the answer
    /// comes from [`NativeDialogs::try_answer`] after a repaint of `ctx`.
    pub fn open(&self, request: NativeFileRequest, frame: &eframe::Frame, ctx: &egui::Context) {
        let dialog = dialog_for(&request).set_parent(frame);
        let (id, mode) = (request.id, request.mode);
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        let started = std::thread::Builder::new()
            .name("terrane-file-dialog".into())
            .spawn(move || {
                // The window can be gone by now; then nobody needs the answer.
                let _ = sender.send((id, ask_desktop(mode, dialog)));
                ctx.request_repaint();
            });
        if let Err(e) = started {
            crate::log::warn(&format!("file dialog: cannot start its thread: {e}"));
            let _ = self.sender.send((id, NativeAnswer::Unavailable));
        }
    }

    /// The next answer, if one is there: the number of its request and the answer.
    pub fn try_answer(&self) -> Option<(u64, NativeAnswer)> {
        self.answers.try_recv().ok()
    }
}

/// Show the dialog and wait for its answer.
fn ask_desktop(mode: BrowserMode, dialog: FileDialog) -> NativeAnswer {
    if let Err(e) = portal_has_file_chooser() {
        crate::log::info(&format!(
            "the desktop has no file dialog ({e}); the app uses its own"
        ));
        return NativeAnswer::Unavailable;
    }
    let opened = Instant::now();
    let path = match mode {
        BrowserMode::Open => dialog.pick_file(),
        BrowserMode::Save => dialog.save_file(),
        BrowserMode::Folder => dialog.pick_folder(),
    };
    let answer = answer_of(path, opened.elapsed());
    if answer == NativeAnswer::Unavailable {
        crate::log::info("the file dialog of the desktop did not open; the app uses its own");
    }
    answer
}

/// The answer for the path `rfd` returned after `shown_for`.
fn answer_of(path: Option<PathBuf>, shown_for: Duration) -> NativeAnswer {
    match path {
        Some(path) => NativeAnswer::Chosen(path),
        None if shown_for < FASTEST_CANCEL => NativeAnswer::Unavailable,
        None => NativeAnswer::Cancelled,
    }
}

/// Ask the portal for the version of its file chooser. The portal has that interface only when
/// the desktop can show a file dialog. The bus starts the portal when it does not run yet.
fn portal_has_file_chooser() -> zbus::Result<()> {
    let bus = zbus::blocking::connection::Builder::session()?
        .method_timeout(PORTAL_TIMEOUT)
        .build()?;
    bus.call_method(
        Some(PORTAL_NAME),
        PORTAL_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(FILE_CHOOSER, "version"),
    )?;
    Ok(())
}

/// The `rfd` dialog for a request, without its parent window.
fn dialog_for(request: &NativeFileRequest) -> FileDialog {
    let mut dialog = FileDialog::new()
        .set_title(&request.title)
        .set_directory(start_folder(&request.dir));
    for filter in &request.filters {
        dialog = dialog.add_filter(&filter.name, &filter_extensions(filter));
    }
    if request.mode == BrowserMode::Save {
        dialog = dialog.set_file_name(&request.name);
    }
    dialog
}

/// `dir` when it exists, else the home folder.
fn start_folder(dir: &Path) -> PathBuf {
    if dir.is_dir() {
        return dir.to_path_buf();
    }
    home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// The extensions for `rfd`: `*` for all files (`rfd` drops a filter without extensions), and
/// each extension in lower and upper case, because some desktops compare them exactly.
fn filter_extensions(filter: &FileFilter) -> Vec<String> {
    if filter.extensions.is_empty() {
        return vec!["*".into()];
    }
    let mut out = Vec::new();
    for extension in &filter.extensions {
        for e in [extension.to_lowercase(), extension.to_uppercase()] {
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
