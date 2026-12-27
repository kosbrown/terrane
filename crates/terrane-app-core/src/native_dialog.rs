//! The file dialog of the desktop, as the core sees it.
//!
//! A [`FileBrowser`] is the description of a file question (mode, title, folder, name,
//! filters). When the host can show the desktop's own dialog ([`HostInfo::native_dialogs`]),
//! the core sends the question as a [`NativeFileRequest`] and shows a small waiting sheet; the
//! host says when the dialog is open and answers later with a [`NativeAnswer`]. A question that
//! is cancelled in the app leaves [`AppCore::waiting_file_dialog`]; the host then closes its
//! dialog. When the desktop has no file dialog, the core
//! shows the browser it kept, and asks the desktop no more in this session.
//!
//! [`AppCore::waiting_file_dialog`]: crate::core::AppCore::waiting_file_dialog
//! [`FileBrowser`]: crate::file_browser::FileBrowser
//! [`HostInfo::native_dialogs`]: crate::ctx::HostInfo::native_dialogs

use std::path::PathBuf;

use egui::{Context, Key};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::file_browser::{BrowserMode, FileBrowser, FileFilter};

/// The line of the waiting sheet.
const WAITING_MESSAGE: &str = "The file dialog is open.";

/// One question for the desktop's file dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeFileRequest {
    /// The number of the question; the answer carries it.
    pub id: u64,
    pub mode: BrowserMode,
    pub title: String,
    /// The folder the dialog starts in.
    pub dir: PathBuf,
    /// The name in the name field (Save mode).
    pub name: String,
    /// The file types, the first one active (none in Folder mode).
    pub filters: Vec<FileFilter>,
}

/// The answer of the desktop's file dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeAnswer {
    /// A file or folder was chosen.
    Chosen(PathBuf),
    /// The user closed the dialog without a choice.
    Cancelled,
    /// The desktop has no file dialog, or it did not open.
    Unavailable,
}

/// How the open file question is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DialogStage {
    /// Not shown yet.
    #[default]
    New,
    /// The browser of the app shows it.
    BuiltIn,
    /// The desktop was asked: the number of the request, and whether its dialog is open.
    Waiting { id: u64, opened: bool },
    /// The desktop's dialog gave a name that got an extension, and that file exists: the
    /// Replace sheet asks.
    AskReplace,
}

/// The request number `id` for the question of `browser`.
pub(crate) fn request_for(id: u64, browser: &FileBrowser) -> NativeFileRequest {
    let filters = match browser.mode() {
        BrowserMode::Folder => Vec::new(),
        BrowserMode::Open | BrowserMode::Save => browser.filters().to_vec(),
    };
    NativeFileRequest {
        id,
        mode: browser.mode(),
        title: browser.title().to_string(),
        dir: browser.dir().to_path_buf(),
        name: browser.name().to_string(),
        filters,
    }
}

/// The sheet that covers the app from the question to the answer of the desktop. It says that the
/// dialog is open only when it is (`opened`). Returns true when the user
/// cancels with the button or Escape. A click beside the sheet does nothing: it can be a click
/// that only brings the app window to the front.
pub(crate) fn waiting_sheet(ctx: &Context, title: &str, opened: bool) -> bool {
    let mut sheet = Sheet::new("native-file-dialog", title);
    if opened {
        sheet = sheet.message(WAITING_MESSAGE);
    }
    let r = sheet
        .button("Cancel", SheetButtonRole::Cancel)
        .show(ctx, |_| {});
    r.pressed.is_some() || (r.cancelled && ctx.input(|i| i.key_pressed(Key::Escape)))
}
