//! The client of `org.freedesktop.portal.FileChooser`: one connection for each dialog.
//!
//! `OpenFile` and `SaveFile` return at once with a request object; its `Response` signal comes
//! when the dialog closes. The signal has a code: 0 for a choice, 1 for a cancel, and any other
//! number when the desktop could not show the dialog. A cancel in the app closes the request and
//! the connection, which also ends the wait for the signal.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use terrane_app_core::file_browser::{BrowserMode, FileFilter};
use terrane_app_core::native_dialog::{NativeAnswer, NativeFileRequest};
use zbus::blocking::{Connection, MessageIterator, connection};
use zbus::message::{Flags, Message};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::parent::ParentWindow;

/// How long the portal may take to answer a call (the bus can start it only then). The dialog
/// itself can stay open as long as the user wants.
pub(super) const PORTAL_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) const PORTAL_NAME: &str = "org.freedesktop.portal.Desktop";
pub(super) const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
pub(super) const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
pub(super) const REQUEST: &str = "org.freedesktop.portal.Request";
const BUS_NAME: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// The codes of the `Response` signal that are not a failure.
const RESPONSE_CHOSEN: u32 = 0;
const RESPONSE_CANCELLED: u32 = 1;

/// The kind of a filter pattern: a file name pattern (1 is a MIME type).
const FILTER_GLOB: u32 = 0;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Cancels a dialog from the window thread, at any point of its life.
#[derive(Default)]
pub struct Cancel(Mutex<State>);

#[derive(Default)]
enum State {
    /// The desktop is not asked yet.
    #[default]
    Before,
    /// The connection of the dialog, and its request object once the portal named it.
    Asked(Connection, Option<OwnedObjectPath>),
    Cancelled,
}

impl Cancel {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Close the dialog, or keep it from opening. Does not wait for the desktop.
    pub fn cancel(&self) {
        let before = std::mem::replace(&mut *self.state(), State::Cancelled);
        if let State::Asked(bus, request) = before {
            if let Some(close) = request.and_then(|r| close_message(&r).ok()) {
                // An error means that the dialog is gone already.
                let _ = bus.send(&close);
            }
            // The portal closes the dialogs of an app that left the bus. A request that has no
            // object yet ends this way.
            let _ = bus.close();
        }
    }

    fn is_cancelled(&self) -> bool {
        matches!(*self.state(), State::Cancelled)
    }

    /// Note how to close the dialog. False when it is cancelled already.
    fn set_asked(&self, bus: &Connection, request: Option<OwnedObjectPath>) -> bool {
        let mut state = self.state();
        if matches!(*state, State::Cancelled) {
            return false;
        }
        *state = State::Asked(bus.clone(), request);
        true
    }
}

/// `Close` of a request object, without a reply.
fn close_message(request: &OwnedObjectPath) -> zbus::Result<Message> {
    Message::method_call(request, "Close")?
        .destination(PORTAL_NAME)?
        .interface(REQUEST)?
        .with_flags(Flags::NoReplyExpected)?
        .build(&())
}

/// Show the dialog for `question` over `parent` and wait for its answer. `opened` runs when the
/// portal took the question. An error means that the desktop cannot show the dialog.
pub fn ask(
    address: Option<&str>,
    question: &NativeFileRequest,
    parent: ParentWindow,
    cancel: &Cancel,
    opened: impl FnOnce(),
) -> Result<NativeAnswer, Error> {
    // This check runs to its end after a cancel too: without a portal the next question goes to
    // the browser of the app at once.
    let bus = connect(address)?;
    check_file_chooser(&bus)?;
    if !cancel.set_asked(&bus, None) {
        return Ok(NativeAnswer::Cancelled);
    }
    let answer = show(&bus, question, parent, cancel, opened);
    if cancel.is_cancelled() {
        return Ok(NativeAnswer::Cancelled);
    }
    // After a failure the portal must not show the dialog late.
    let _ = bus.close();
    answer
}

fn connect(address: Option<&str>) -> zbus::Result<Connection> {
    match address {
        Some(address) => connection::Builder::address(address)?,
        None => connection::Builder::session()?,
    }
    .method_timeout(PORTAL_TIMEOUT)
    .build()
}

/// Ask the portal for the version of its file chooser. The portal has that interface only when
/// the desktop can show a file dialog. The bus starts the portal when it does not run yet.
fn check_file_chooser(bus: &Connection) -> zbus::Result<()> {
    bus.call_method(
        Some(PORTAL_NAME),
        PORTAL_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(FILE_CHOOSER, "version"),
    )?;
    Ok(())
}

fn show(
    bus: &Connection,
    question: &NativeFileRequest,
    parent: ParentWindow,
    cancel: &Cancel,
    opened: impl FnOnce(),
) -> Result<NativeAnswer, Error> {
    // Listen before the call, so that no signal is lost.
    let messages = MessageIterator::from(bus);
    for rule in [
        format!("type='signal',sender='{PORTAL_NAME}',interface='{REQUEST}',member='Response'"),
        format!("type='signal',sender='{BUS_NAME}',member='NameOwnerChanged',arg0='{PORTAL_NAME}'"),
    ] {
        bus.call_method(Some(BUS_NAME), BUS_PATH, Some(BUS_NAME), "AddMatch", &rule)?;
    }
    // The desktop needs the exported parent as long as its dialog is open.
    let parent = parent.export();
    let method = match question.mode {
        BrowserMode::Open | BrowserMode::Folder => "OpenFile",
        BrowserMode::Save => "SaveFile",
    };
    let request: OwnedObjectPath = bus
        .call_method(
            Some(PORTAL_NAME),
            PORTAL_PATH,
            Some(FILE_CHOOSER),
            method,
            &(parent.identifier(), &question.title, options(question)),
        )?
        .body()
        .deserialize()?;
    if !cancel.set_asked(bus, Some(request.clone())) {
        // The cancel came before the request had an object.
        return Ok(NativeAnswer::Cancelled);
    }
    opened();
    wait_for_response(messages, &request)
}

/// The options of the call; the desktop picks its own words for the buttons.
fn options(question: &NativeFileRequest) -> HashMap<&'static str, Value<'_>> {
    let mut folder = question.dir.as_os_str().as_bytes().to_vec();
    folder.push(0);
    let mut options = HashMap::from([
        (
            "handle_token",
            Value::from(format!("terrane_{}", question.id)),
        ),
        ("modal", Value::from(true)),
        ("current_folder", Value::from(folder)),
    ]);
    match question.mode {
        BrowserMode::Open => {}
        BrowserMode::Save => {
            options.insert("current_name", Value::from(question.name.as_str()));
        }
        BrowserMode::Folder => {
            options.insert("directory", Value::from(true));
        }
    }
    let filters: Vec<(&str, Vec<(u32, String)>)> = question
        .filters
        .iter()
        .map(|f| (f.name.as_str(), patterns(f)))
        .collect();
    if !filters.is_empty() {
        options.insert("filters", Value::from(filters));
    }
    options
}

/// The file name patterns of a filter: `*` for all files, else each extension in lower and
/// upper case, because some desktops compare them exactly.
pub(super) fn patterns(filter: &FileFilter) -> Vec<(u32, String)> {
    if filter.extensions.is_empty() {
        return vec![(FILTER_GLOB, "*".into())];
    }
    let mut out = Vec::new();
    for extension in &filter.extensions {
        for e in [extension.to_lowercase(), extension.to_uppercase()] {
            let pattern = (FILTER_GLOB, format!("*.{e}"));
            if !out.contains(&pattern) {
                out.push(pattern);
            }
        }
    }
    out
}

/// Wait until the dialog for `request` closes.
fn wait_for_response(
    messages: MessageIterator,
    request: &OwnedObjectPath,
) -> Result<NativeAnswer, Error> {
    for message in messages {
        let message = message?;
        let header = message.header();
        let member = header.member().map(|m| m.as_str());
        if member == Some("NameOwnerChanged") {
            let (_, old, _): (String, String, String) = message.body().deserialize()?;
            if !old.is_empty() {
                return Err("the desktop portal stopped".into());
            }
        }
        if member == Some("Response") && header.path() == Some(&**request) {
            let (code, results): (u32, HashMap<String, OwnedValue>) =
                message.body().deserialize()?;
            return answer_of(code, results);
        }
    }
    Err("the session bus stopped".into())
}

fn answer_of(code: u32, mut results: HashMap<String, OwnedValue>) -> Result<NativeAnswer, Error> {
    match code {
        RESPONSE_CHOSEN => {
            let uris = results.remove("uris").ok_or("an answer without a file")?;
            let uris = Vec::<String>::try_from(uris)?;
            let uri = uris.first().ok_or("an answer without a file")?;
            let path = path_of(uri).ok_or("the file is not in a local folder")?;
            Ok(NativeAnswer::Chosen(path))
        }
        RESPONSE_CANCELLED => Ok(NativeAnswer::Cancelled),
        code => Err(format!("the portal answered with code {code}").into()),
    }
}

/// The path of a `file:` address of this machine.
pub(super) fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let text = rest.strip_prefix("localhost").unwrap_or(rest).as_bytes();
    if text.first() != Some(&b'/') {
        return None;
    }
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let code = (text[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(text[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    Some(OsString::from_vec(out).into())
}
