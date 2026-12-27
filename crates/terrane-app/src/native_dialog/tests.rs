//! The mapping to `rfd`, the gate, and the whole way to a file chooser: a private `dbus-daemon`
//! with a fake portal. The dialog side runs in a child process ([`child_asks_the_desktop`]),
//! because the bus address is an environment variable.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use clap::Parser;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::*;

/// Set in the child process: the mode of the dialog it asks for.
const CHILD_ENV: &str = "TERRANE_DIALOG_CHILD";
/// Starts the line on which the child prints the answer.
const ANSWER_MARK: &str = "ANSWER ";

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

#[test]
fn filters_name_both_cases_and_all_files() {
    assert_eq!(filter_extensions(&FileFilter::all()), ["*"]);
    let images = FileFilter::new("Pictures", &[".png", "r16", "123"]);
    assert_eq!(
        filter_extensions(&images),
        ["png", "PNG", "r16", "R16", "123"]
    );
}

#[test]
fn a_missing_start_folder_becomes_the_home_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(start_folder(d.path()), d.path());
    let home = home_dir().unwrap_or_else(|| "/".into());
    assert_eq!(start_folder(&d.path().join("gone")), home);
}

#[test]
fn a_very_fast_none_is_a_dialog_that_did_not_open() {
    let ms = Duration::from_millis;
    assert_eq!(answer_of(None, ms(20)), NativeAnswer::Unavailable);
    assert_eq!(answer_of(None, ms(900)), NativeAnswer::Cancelled);
    let chosen = NativeAnswer::Chosen("/a".into());
    assert_eq!(answer_of(Some("/a".into()), ms(20)), chosen);
}

/// The child process of the portal tests; does nothing in a normal test run.
#[test]
fn child_asks_the_desktop() {
    let Ok(mode) = std::env::var(CHILD_ENV) else {
        return;
    };
    let mode = match mode.as_str() {
        "open" => BrowserMode::Open,
        "save" => BrowserMode::Save,
        _ => BrowserMode::Folder,
    };
    let answer = ask_desktop(mode, dialog_for(&request(mode, Path::new("/usr"))));
    println!("\n{ANSWER_MARK}{answer:?}");
}

/// A bus of its own, without any service that the machine offers.
struct PrivateBus {
    daemon: Child,
    address: String,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    /// `None` when the machine has no `dbus-daemon`.
    fn start() -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:dir={}</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            dir.path().display()
        );
        std::fs::write(&config, text).unwrap();
        let started = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn();
        let mut daemon = match started {
            Ok(d) => d,
            Err(e) => {
                eprintln!("dbus-daemon: {e}: skipped");
                return None;
            }
        };
        let mut address = String::new();
        let out = daemon.stdout.take().unwrap();
        BufReader::new(out).read_line(&mut address).unwrap();
        let address = address.trim().to_string();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Some(Self {
            daemon,
            address,
            _dir: dir,
        })
    }

    /// Ask for a dialog in a child process on this bus; returns the printed answer.
    fn ask(&self, mode: &str) -> String {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("native_dialog::tests::child_asks_the_desktop")
            .env(CHILD_ENV, mode)
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            // no zenity: rfd starts it when the portal fails
            .env("PATH", "/nonexistent")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.lines()
            .find_map(|l| l.strip_prefix(ANSWER_MARK))
            .unwrap_or_else(|| panic!("no answer: {text}\n{out:?}"))
            .to_string()
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// What the fake portal does with a dialog.
#[derive(Clone, Copy)]
enum Portal {
    /// Answer with this URI.
    Chooses(&'static str),
    /// The user cancels after a moment.
    Cancels,
    /// The call fails at once.
    Fails,
}

/// One call that the fake portal got.
struct Call {
    method: &'static str,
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
    /// request object, and its `Response` signal comes later.
    fn dialog(
        &self,
        method: &'static str,
        title: &str,
        options: HashMap<String, OwnedValue>,
        header: &zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = <&str>::try_from(&options["handle_token"])
            .unwrap()
            .to_string();
        let sender = header.sender().unwrap().as_str()[1..].replace('.', "_");
        let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
        self.calls
            .send(Call {
                method,
                title: title.into(),
                options,
            })
            .unwrap();
        let (code, uris) = match self.portal {
            Portal::Fails => return Err(zbus::fdo::Error::Failed("no dialog".into())),
            Portal::Chooses(uri) => (0u32, vec![uri]),
            Portal::Cancels => (1u32, Vec::new()),
        };
        let (bus, object) = (self.bus.clone(), path.clone());
        std::thread::spawn(move || {
            std::thread::sleep(FASTEST_CANCEL + Duration::from_millis(200));
            let results = HashMap::from([("uris", Value::from(uris))]);
            let interface = "org.freedesktop.portal.Request";
            bus.emit_signal(
                None::<&str>,
                object,
                interface,
                "Response",
                &(code, results),
            )
            .unwrap();
        });
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }
}

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
impl FileChooser {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }

    fn open_file(
        &self,
        _parent: &str,
        title: &str,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.dialog("OpenFile", title, options, &header)
    }

    fn save_file(
        &self,
        _parent: &str,
        title: &str,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.dialog("SaveFile", title, options, &header)
    }
}

/// Put a fake portal on `bus` (it stays as long as the connection).
fn start_portal(bus: &PrivateBus, portal: Portal) -> (Connection, mpsc::Receiver<Call>) {
    let connection = zbus::blocking::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .build()
        .unwrap();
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
        .trim_end_matches('\0')
        .into()
}

#[test]
fn the_portal_gets_the_question_and_its_path_comes_back() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let chosen = Portal::Chooses("file:///data/my%20maps/H%C3%B6he.PNG");
    let (portal, calls) = start_portal(&bus, chosen);
    let answer = r#"Chosen("/data/my maps/Höhe.PNG")"#;

    assert_eq!(bus.ask("open"), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "OpenFile");
    assert_eq!(call.title, "Import heightmap");
    assert_eq!(path_option(&call.options, "current_folder"), "/usr");
    type Filters = Vec<(String, Vec<(u32, String)>)>;
    let filters = Filters::try_from(call.options["filters"].try_clone().unwrap()).unwrap();
    let globs = |g: &[&str]| g.iter().map(|g| (0, g.to_string())).collect::<Vec<_>>();
    assert_eq!(
        filters,
        [
            (
                "Height images".into(),
                globs(&["*.png", "*.PNG", "*.r16", "*.R16"])
            ),
            ("All files".into(), globs(&["*"])),
        ]
    );

    assert_eq!(bus.ask("save"), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "SaveFile");
    let name = <&str>::try_from(&call.options["current_name"]).unwrap();
    assert_eq!(name, "terrain.png");

    assert_eq!(bus.ask("folder"), answer);
    let call = calls.try_recv().unwrap();
    assert_eq!(call.method, "OpenFile");
    assert!(bool::try_from(&call.options["directory"]).unwrap());
    assert!(!call.options.contains_key("filters"));
    drop(portal);
}

#[test]
fn a_cancel_in_the_portal_is_a_cancel() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (_portal, _calls) = start_portal(&bus, Portal::Cancels);
    assert_eq!(bus.ask("open"), "Cancelled");
}

#[test]
fn no_portal_or_a_portal_that_fails_gives_unavailable() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let start = Instant::now();
    assert_eq!(bus.ask("open"), "Unavailable");
    assert!(start.elapsed() < PORTAL_TIMEOUT + Duration::from_secs(1));
    let (_portal, calls) = start_portal(&bus, Portal::Fails);
    assert_eq!(bus.ask("save"), "Unavailable");
    assert!(calls.try_recv().is_ok(), "the portal was asked");
}
