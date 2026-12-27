//! The gate, the mapping to the portal, and the whole way to a file chooser and back: a private
//! `dbus-daemon` with a fake portal ([`FileChooser`]). The tests need the program `dbus-daemon`
//! (Debian and Fedora: package `dbus-daemon`) and fail without it.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clap::Parser;
use raw_window_handle::{
    DisplayHandle, HandleError, RawDisplayHandle, RawWindowHandle, WindowHandle, XlibDisplayHandle,
    XlibWindowHandle,
};
use terrane_app_core::file_browser::{BrowserMode, FileFilter};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::portal::{PORTAL_NAME, PORTAL_PATH, PORTAL_TIMEOUT, REQUEST, path_of, patterns};
use super::*;

/// How long the fake portal shows a dialog before it answers.
const SHOWN_FOR: Duration = Duration::from_millis(500);
/// How long the slow portal needs for its first answer.
const SLOW_START: Duration = Duration::from_millis(1200);
/// A test fails when the next event takes longer.
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

fn request(mode: BrowserMode, dir: &Path) -> NativeFileRequest {
    NativeFileRequest {
        id: 1,
        mode,
        title: "Import heightmap".into(),
        dir: dir.to_path_buf(),
        name: "terrain.png".into(),
        filters: match mode {
            BrowserMode::Folder => Vec::new(),
            _ => vec![
                FileFilter::new("Height images", &["png", "r16"]),
                FileFilter::all(),
            ],
        },
    }
}

#[test]
fn only_the_plain_window_uses_the_desktop() {
    let args = |a: &[&str]| Args::parse_from(std::iter::once("terrane-app").chain(a.to_vec()));
    let plain = args(&["a.terrane", "--theme", "light"]);
    for choice in [None, Some(""), Some("system"), Some("other")] {
        assert!(enabled(&plain, choice), "{choice:?}");
    }
    assert!(!enabled(&plain, Some("builtin")));
    for automated in [
        &["--offscreen"][..],
        &["--script", "s.jsonl"],
        &["--record-frames", "d"],
        &["--screenshot", "s.png"],
        &["--dump-ui", "-"],
        &["--measure-frame-time"],
    ] {
        assert!(!enabled(&args(automated), None), "{automated:?}");
        assert!(!enabled(&args(automated), Some("system")), "{automated:?}");
    }
}

fn globs(g: &[&str]) -> Vec<(u32, String)> {
    g.iter().map(|g| (0, g.to_string())).collect()
}

#[test]
fn filters_name_both_cases_and_all_files() {
    assert_eq!(patterns(&FileFilter::all()), globs(&["*"]));
    let images = FileFilter::new("Pictures", &[".png", "r16", "123"]);
    let both = globs(&["*.png", "*.PNG", "*.r16", "*.R16", "*.123"]);
    assert_eq!(patterns(&images), both);
}

#[test]
fn a_missing_start_folder_becomes_the_home_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(start_folder(d.path()), d.path());
    let home = home_dir().unwrap_or_else(|| "/".into());
    assert_eq!(start_folder(&d.path().join("gone")), home);
}

#[test]
fn only_a_local_file_address_is_a_path() {
    let path = |uri| path_of(uri).map(|p| p.display().to_string());
    assert_eq!(path("file:///a/b%20c.png").unwrap(), "/a/b c.png");
    assert_eq!(path("file://localhost/a%25%2").unwrap(), "/a%%2");
    assert_eq!(path("file:///100%\u{e9}").unwrap(), "/100%\u{e9}");
    assert_eq!(path("file://server/a.png"), None);
    assert_eq!(path("sftp://server/a.png"), None);
}

/// A window on X11 with this number, or a window without a system handle.
struct TestWindow(Option<u64>);

impl HasWindowHandle for TestWindow {
    #[allow(unsafe_code)]
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let id = self.0.ok_or(HandleError::NotSupported)?;
        let raw = RawWindowHandle::Xlib(XlibWindowHandle::new(id));
        // SAFETY: an Xlib handle is only a number; nothing asks an X server for it here.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for TestWindow {
    #[allow(unsafe_code)]
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0));
        // SAFETY: the handle has no pointer.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

/// A bus of its own, without any service that the machine offers.
struct PrivateBus {
    daemon: Child,
    address: String,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:dir={}</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            dir.path().display()
        );
        std::fs::write(&config, text).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("the portal tests need the program dbus-daemon");
        let mut address = String::new();
        let out = daemon.stdout.take().unwrap();
        BufReader::new(out).read_line(&mut address).unwrap();
        let address = address.trim().to_string();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Self {
            daemon,
            address,
            _dir: dir,
        }
    }

    fn connect(&self) -> Connection {
        zbus::blocking::connection::Builder::address(self.address.as_str())
            .unwrap()
            .build()
            .unwrap()
    }

    fn dialogs(&self) -> NativeDialogs {
        NativeDialogs::on_bus(Some(self.address.clone()))
    }

    /// Ask for a dialog over X11 window 0x2a and wait for its answer.
    fn ask(&self, mode: BrowserMode) -> NativeAnswer {
        let mut dialogs = self.dialogs();
        open(&mut dialogs, mode);
        answer(&dialogs)
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn open(dialogs: &mut NativeDialogs, mode: BrowserMode) {
    let ctx = egui::Context::default();
    dialogs.open(
        request(mode, Path::new("/usr")),
        &TestWindow(Some(0x2a)),
        &ctx,
    );
}

fn next_event(dialogs: &NativeDialogs) -> DialogEvent {
    let (id, event) = dialogs.events.recv_timeout(EVENT_TIMEOUT).expect("event");
    assert_eq!(id, 1);
    event
}

fn answer(dialogs: &NativeDialogs) -> NativeAnswer {
    loop {
        if let DialogEvent::Answer(a) = next_event(dialogs) {
            return a;
        }
    }
}

/// What the fake portal does with a dialog.
#[derive(Clone, Copy, PartialEq)]
enum Portal {
    /// Answer with this address.
    Chooses(&'static str),
    /// Close the dialog with this response code.
    Closes(u32),
    /// The call fails at once.
    Fails,
    /// The dialog stays open.
    Waits,
    /// As `Waits`, but the first answer of the portal takes [`SLOW_START`].
    StartsSlowly,
}

/// One call that the fake portal got.
#[derive(Debug, Default)]
struct Call {
    method: &'static str,
    parent: String,
    title: String,
    options: HashMap<String, OwnedValue>,
}

struct FileChooser {
    portal: Portal,
    calls: mpsc::Sender<Call>,
    bus: Connection,
}

impl FileChooser {
    /// Note the call and answer it from another thread, as a portal does: the reply names a
    /// request object, and its `Response` signal comes later, only to the caller.
    fn dialog(
        &self,
        call: Call,
        header: &zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = <&str>::try_from(&call.options["handle_token"])
            .unwrap()
            .to_string();
        let caller = header.sender().unwrap().to_string();
        let sender = caller[1..].replace('.', "_");
        let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
        self.calls.send(call).unwrap();
        let (code, uris) = match self.portal {
            Portal::Fails => return Err(zbus::fdo::Error::Failed("no dialog".into())),
            Portal::Chooses(uri) => (0u32, vec![uri]),
            Portal::Closes(code) => (code, Vec::new()),
            Portal::Waits | Portal::StartsSlowly => (u32::MAX, Vec::new()),
        };
        let (bus, object) = (self.bus.clone(), path.clone());
        let calls = self.calls.clone();
        std::thread::spawn(move || {
            let request = Request { calls };
            bus.object_server().at(object.as_str(), request).unwrap();
            if code == u32::MAX {
                return;
            }
            std::thread::sleep(SHOWN_FOR);
            let results = HashMap::from([("uris", Value::from(uris))]);
            let body = (code, results);
            bus.emit_signal(Some(caller), object, REQUEST, "Response", &body)
                .unwrap();
        });
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }
}

/// The request object of a dialog.
struct Request {
    calls: mpsc::Sender<Call>,
}

#[zbus::interface(name = "org.freedesktop.portal.Request")]
impl Request {
    fn close(&self) {
        let call = Call {
            method: "Close",
            ..Call::default()
        };
        let _ = self.calls.send(call);
    }
}

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
impl FileChooser {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        if self.portal == Portal::StartsSlowly {
            std::thread::sleep(SLOW_START);
        }
        4
    }

    fn open_file(
        &self,
        parent: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let call = Call {
            method: "OpenFile",
            parent,
            title,
            options,
        };
        self.dialog(call, &header)
    }

    fn save_file(
        &self,
        parent: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let call = Call {
            method: "SaveFile",
            parent,
            title,
            options,
        };
        self.dialog(call, &header)
    }
}

/// Put a fake portal on `bus` (it stays as long as the connection).
fn start_portal(bus: &PrivateBus, portal: Portal) -> (Connection, mpsc::Receiver<Call>) {
    let connection = bus.connect();
    let (calls, got) = mpsc::channel();
    let chooser = FileChooser {
        portal,
        calls,
        bus: connection.clone(),
    };
    connection.object_server().at(PORTAL_PATH, chooser).unwrap();
    connection.request_name(PORTAL_NAME).unwrap();
    (connection, got)
}

/// The text of a byte-string option (a path that ends with a zero byte).
fn path_option(options: &HashMap<String, OwnedValue>, key: &str) -> String {
    let bytes = Vec::<u8>::try_from(options[key].try_clone().unwrap()).unwrap();
    String::from_utf8(bytes)
        .unwrap()
        .strip_suffix('\0')
        .unwrap()
        .into()
}

#[test]
fn the_portal_gets_the_question_and_its_path_comes_back() {
    let bus = PrivateBus::start();
    let chosen = Portal::Chooses("file:///data/my%20maps/H%C3%B6he.PNG");
    let (_portal, calls) = start_portal(&bus, chosen);
    let answer = NativeAnswer::Chosen("/data/my maps/H\u{f6}he.PNG".into());

    assert_eq!(bus.ask(BrowserMode::Open), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "OpenFile");
    assert_eq!(call.parent, "x11:2a");
    assert_eq!(call.title, "Import heightmap");
    assert_eq!(path_option(&call.options, "current_folder"), "/usr");
    type Filters = Vec<(String, Vec<(u32, String)>)>;
    let filters = Filters::try_from(call.options["filters"].try_clone().unwrap()).unwrap();
    let images = globs(&["*.png", "*.PNG", "*.r16", "*.R16"]);
    assert_eq!(
        filters,
        [
            ("Height images".into(), images),
            ("All files".into(), globs(&["*"])),
        ]
    );
    assert!(!call.options.contains_key("directory"));

    assert_eq!(bus.ask(BrowserMode::Save), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "SaveFile");
    assert_eq!(call.parent, "x11:2a");
    let name = <&str>::try_from(&call.options["current_name"]).unwrap();
    assert_eq!(name, "terrain.png");

    assert_eq!(bus.ask(BrowserMode::Folder), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "OpenFile");
    assert_eq!(call.parent, "x11:2a");
    assert!(bool::try_from(&call.options["directory"]).unwrap());
    assert!(!call.options.contains_key("filters"));
}

#[test]
fn a_window_without_a_handle_still_gets_a_dialog() {
    let bus = PrivateBus::start();
    let (_portal, calls) = start_portal(&bus, Portal::Closes(1));
    let mut dialogs = bus.dialogs();
    let question = request(BrowserMode::Open, Path::new("/"));
    dialogs.open(question, &TestWindow(None), &egui::Context::default());
    assert_eq!(answer(&dialogs), NativeAnswer::Cancelled);
    assert_eq!(calls.try_recv().unwrap().parent, "");
}

#[test]
fn a_cancel_in_the_portal_is_a_cancel() {
    let bus = PrivateBus::start();
    let (_portal, _calls) = start_portal(&bus, Portal::Closes(1));
    let mut dialogs = bus.dialogs();
    open(&mut dialogs, BrowserMode::Open);
    assert_eq!(next_event(&dialogs), DialogEvent::Opened);
    let cancelled = DialogEvent::Answer(NativeAnswer::Cancelled);
    assert_eq!(next_event(&dialogs), cancelled);
}

#[test]
fn a_portal_that_cannot_show_the_dialog_gives_unavailable() {
    let bus = PrivateBus::start();
    // no portal on the bus
    assert_eq!(bus.ask(BrowserMode::Open), NativeAnswer::Unavailable);
    // code 2: its back end failed after a while; the others: an answer that has no local file
    for portal in [
        Portal::Closes(2),
        Portal::Closes(0),
        Portal::Chooses("sftp://server/a.png"),
        Portal::Fails,
    ] {
        let (connection, calls) = start_portal(&bus, portal);
        assert_eq!(bus.ask(BrowserMode::Save), NativeAnswer::Unavailable);
        assert!(calls.try_recv().is_ok(), "the portal was asked");
        connection.release_name(PORTAL_NAME).unwrap();
    }
}

#[test]
fn a_portal_that_does_not_answer_gives_unavailable_after_the_timeout() {
    let bus = PrivateBus::start();
    // has the name, but serves nothing and answers nothing
    let silent = bus.connect();
    silent.request_name(PORTAL_NAME).unwrap();
    let start = Instant::now();
    assert_eq!(bus.ask(BrowserMode::Open), NativeAnswer::Unavailable);
    let waited = start.elapsed();
    assert!(waited >= PORTAL_TIMEOUT, "{waited:?}: the portal was asked");
    assert!(waited < PORTAL_TIMEOUT * 2, "{waited:?}");
    // a cancel does not hide the failure from the next question
    let mut dialogs = bus.dialogs();
    open(&mut dialogs, BrowserMode::Open);
    dialogs.keep_only(None);
    assert_eq!(answer(&dialogs), NativeAnswer::Unavailable);
}

#[test]
fn a_portal_that_stops_gives_unavailable() {
    let bus = PrivateBus::start();
    let (portal, _calls) = start_portal(&bus, Portal::Waits);
    let mut dialogs = bus.dialogs();
    open(&mut dialogs, BrowserMode::Open);
    assert_eq!(next_event(&dialogs), DialogEvent::Opened);
    portal.close().unwrap();
    assert_eq!(answer(&dialogs), NativeAnswer::Unavailable);
}

#[test]
fn a_cancel_in_the_app_closes_the_dialog() {
    let bus = PrivateBus::start();
    let (_portal, calls) = start_portal(&bus, Portal::Waits);
    let mut dialogs = bus.dialogs();
    open(&mut dialogs, BrowserMode::Save);
    assert_eq!(next_event(&dialogs), DialogEvent::Opened);
    assert_eq!(calls.recv().unwrap().method, "SaveFile");
    // a dialog that the app waits for stays
    dialogs.keep_only(Some(1));
    assert!(calls.recv_timeout(SHOWN_FOR).is_err());
    dialogs.keep_only(None);
    let close = calls.recv_timeout(EVENT_TIMEOUT).unwrap();
    assert_eq!(close.method, "Close");
    assert_eq!(answer(&dialogs), NativeAnswer::Cancelled);
}

#[test]
fn a_cancel_while_the_portal_starts_opens_no_dialog() {
    let bus = PrivateBus::start();
    let (_portal, calls) = start_portal(&bus, Portal::StartsSlowly);
    let mut dialogs = bus.dialogs();
    open(&mut dialogs, BrowserMode::Save);
    std::thread::sleep(SLOW_START / 4);
    assert_eq!(dialogs.try_event(), None, "not open yet");
    dialogs.keep_only(None);
    // the answer is the only event: the dialog never opened
    let cancelled = DialogEvent::Answer(NativeAnswer::Cancelled);
    assert_eq!(next_event(&dialogs), cancelled);
    assert!(calls.recv_timeout(SHOWN_FOR).is_err(), "no dialog");
}
