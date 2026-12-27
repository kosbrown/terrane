//! The file dialog of the desktop: the host side of [`terrane_app_core::native_dialog`].
//!
//! The dialog comes from the file chooser of the XDG desktop portal ([`portal`]) and belongs to
//! the app window on X11 and Wayland ([`parent`]). Each question runs on its own thread, because
//! a dialog can stay open for minutes; the window goes on drawing and takes the events from a
//! channel. When the question no longer waits in the app, its dialog is closed
//! ([`NativeDialogs::keep_only`]).
//!
//! When the portal is missing, does not answer or cannot show the dialog, the answer is
//! [`NativeAnswer::Unavailable`] and the app shows its own browser.
//!
//! Scripts, `--offscreen` and the one-shot outputs never ask the desktop ([`enabled`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use terrane_app_core::file_browser::home_dir;
use terrane_app_core::native_dialog::{NativeAnswer, NativeFileRequest};

use crate::cli::Args;

mod parent;
mod portal;

use parent::ParentWindow;
use portal::Cancel;

/// `builtin` uses the browser of the app; `system` (or unset) the dialog of the desktop.
pub const FILE_DIALOGS_ENV: &str = "TERRANE_FILE_DIALOGS";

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

/// What happens to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    /// The desktop took the question and shows its dialog.
    Opened,
    Answer(NativeAnswer),
}

/// The dialogs of the window: starts each one, closes it on a cancel and collects the events.
pub struct NativeDialogs {
    events: Receiver<(u64, DialogEvent)>,
    sender: Sender<(u64, DialogEvent)>,
    /// The requests that may still have a dialog.
    open: HashMap<u64, Arc<Cancel>>,
    /// The bus of the portal; `None` is the session bus.
    bus: Option<String>,
}

impl NativeDialogs {
    pub fn new() -> Self {
        Self::on_bus(None)
    }

    fn on_bus(bus: Option<String>) -> Self {
        let (sender, events) = unbounded();
        Self {
            events,
            sender,
            open: HashMap::new(),
            bus,
        }
    }

    /// Open the dialog for `request` over `window`. Returns at once; the events come from
    /// [`NativeDialogs::try_event`] after a repaint of `ctx`.
    pub fn open(
        &mut self,
        mut request: NativeFileRequest,
        window: &(impl HasWindowHandle + HasDisplayHandle),
        ctx: &egui::Context,
    ) {
        request.dir = start_folder(&request.dir);
        let id = request.id;
        let parent = ParentWindow::of(window);
        let cancel = Arc::new(Cancel::default());
        self.open.insert(id, cancel.clone());
        let (sender, ctx, bus) = (self.sender.clone(), ctx.clone(), self.bus.clone());
        let started = std::thread::Builder::new()
            .name("terrane-file-dialog".into())
            .spawn(move || {
                let send = |event| {
                    // The window can be gone by now; then nobody needs the event.
                    let _ = sender.send((id, event));
                    ctx.request_repaint();
                };
                let opened = || send(DialogEvent::Opened);
                let answer = portal::ask(bus.as_deref(), &request, parent, &cancel, opened)
                    .unwrap_or_else(|e| {
                        crate::log::info(&format!(
                            "no file dialog of the desktop ({e}); the app uses its own"
                        ));
                        NativeAnswer::Unavailable
                    });
                send(DialogEvent::Answer(answer));
            });
        if let Err(e) = started {
            crate::log::warn(&format!("file dialog: cannot start its thread: {e}"));
            let answer = DialogEvent::Answer(NativeAnswer::Unavailable);
            let _ = self.sender.send((id, answer));
        }
    }

    /// Close the dialog of every request except `waiting`.
    pub fn keep_only(&mut self, waiting: Option<u64>) {
        self.open.retain(|id, cancel| {
            let keep = Some(*id) == waiting;
            if !keep {
                cancel.cancel();
            }
            keep
        });
    }

    /// The next event, if one is there, with the number of its request.
    pub fn try_event(&self) -> Option<(u64, DialogEvent)> {
        self.events.try_recv().ok()
    }
}

/// `dir` when it exists, else the home folder.
fn start_folder(dir: &Path) -> PathBuf {
    if dir.is_dir() {
        return dir.to_path_buf();
    }
    home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
mod tests;
