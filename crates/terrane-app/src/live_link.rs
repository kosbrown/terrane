//! Live link to Blender (HL31, own design): sends the viewed height and its colour to a Blender
//! add-on (`tools/blender-addon`) after each preview update.
//!
//! Two ways out, each switched on in the window File > Live link to Blender...:
//!
//! 1. **Watched folder** ([`folder`]): every update writes the heights, the colour and then the
//!    manifest `terrane-live.json`, each through a temporary file and a rename.
//! 2. **Local socket** ([`server`]): a Unix socket (default) or 127.0.0.1, never another
//!    address, with a new token for each start; the address and token go into the connection
//!    file `live-link.json` in the config folder (mode 0600), where the add-on finds them.
//!
//! The panel itself only watches the preview: when a new generation arrives it hands two `Arc`
//! clones to the live-link thread ([`worker`]), which converts, writes and sends. The settings
//! live in the prefs under `live_link`. The frame format is in [`frame`].

pub mod folder;
pub mod frame;
pub mod server;
pub mod worker;

use std::path::{Path, PathBuf};

use egui::{Context, Ui};
use serde::{Deserialize, Serialize};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::debug::private;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::file_browser::{FileBrowser, home_dir};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_panel_shell::frame::DialogWindow;
use terrane_panel_shell::settings::appearance::{note, row};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{Button, checkbox, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::widgets::segmented::Segmented;

use frame::Snapshot;
use server::Endpoint;
use worker::{Job, LinkStatus, Targets, Worker};

/// Panel id that receives File > Live link to Blender... (`dispatch::owner_panel`).
pub const PANEL_ID: PanelId = PanelId("live_link");
/// Window title.
pub const TITLE: &str = "Live link to Blender";
/// Pane name in the `HitRegistry` and name of the script probe.
pub const PANE: &str = "live_link";
/// Prefs key of the settings.
pub const PREFS_KEY: &str = "live_link";
/// File name of the connection file in the config folder.
pub const CONNECTION_FILE: &str = "live-link.json";
/// File name of the Unix socket.
const SOCKET_FILE: &str = "live-link.sock";
/// File browser tag of the folder choice.
const FOLDER_TAG: &str = "live-link-folder";
/// Labels of the window's controls (docs/names.md, HL31 row).
pub const FOLDER_TOGGLE: &str = "Export to a folder";
pub const SOCKET_TOGGLE: &str = "Serve a local socket";
pub const CHOOSE_FOLDER: &str = "Choose folder...";
pub const COPY_TOKEN: &str = "Copy token";
const SOCKET_ROW: &str = "Socket";
/// Labels of the socket kinds, in [`SocketKind`] order.
const SOCKET_KIND_LABELS: [&str; 2] = ["Unix socket", "127.0.0.1"];
/// Content width of the window in points (a folder path of about 50 characters on one line).
const WINDOW_WIDTH: f32 = 460.0;
/// Largest content height of the window in points.
const WINDOW_MAX_HEIGHT: f32 = 520.0;

/// The kind of local socket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocketKind {
    /// A Unix socket in the runtime folder (only this user can open it).
    #[default]
    Unix,
    /// TCP on 127.0.0.1.
    Loopback,
}

impl SocketKind {
    const ALL: [SocketKind; 2] = [SocketKind::Unix, SocketKind::Loopback];
}

/// The live link's settings (prefs key [`PREFS_KEY`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveLinkSettings {
    /// Export each update to the watched folder.
    pub folder_on: bool,
    /// The watched folder; `None` = [`default_folder`].
    pub folder: Option<PathBuf>,
    /// Serve the local socket.
    pub socket_on: bool,
    pub socket_kind: SocketKind,
    /// TCP port on 127.0.0.1; 0 takes a free port.
    pub port: u16,
}

impl LiveLinkSettings {
    /// The settings stored in the prefs (defaults when missing or not valid).
    pub fn from_prefs(state: &AppState) -> Self {
        state
            .prefs
            .extra
            .get(PREFS_KEY)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    /// The watched folder in use.
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder.clone().or_else(default_folder)
    }

    /// Where frames go with these settings; `config_dir` holds the connection file.
    pub fn targets(&self, config_dir: Option<&Path>) -> Targets {
        let socket = self.socket_on.then(|| match self.socket_kind {
            SocketKind::Loopback => Some(Endpoint::loopback(self.port)),
            SocketKind::Unix => socket_dir(config_dir).map(|d| Endpoint::Unix(d.join(SOCKET_FILE))),
        });
        Targets {
            folder: self.folder_on.then(|| self.folder()).flatten(),
            socket: socket.flatten(),
            connection_file: config_dir.map(|d| d.join(CONNECTION_FILE)),
        }
    }
}

/// The default watched folder: `$XDG_DATA_HOME/terrane/live-link`, else
/// `$HOME/.local/share/terrane/live-link`.
pub fn default_folder() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(p) if p.is_absolute() => p,
        _ => home_dir()?.join(".local/share"),
    };
    Some(base.join("terrane/live-link"))
}

/// The folder of the Unix socket: `$XDG_RUNTIME_DIR/terrane` (private to the user), else the
/// config folder.
fn socket_dir(config_dir: Option<&Path>) -> Option<PathBuf> {
    match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(p) if p.is_absolute() => Some(p.join("terrane")),
        _ => config_dir.map(Path::to_path_buf),
    }
}

/// The live-link panel: the window, and the hand-over of each new preview to the thread.
#[derive(Default)]
pub struct LiveLinkPanel {
    open: bool,
    /// Settings as last read from or written to the prefs.
    settings: Option<LiveLinkSettings>,
    /// Targets the thread was last given.
    targets: Option<Targets>,
    /// Generation of the last preview handed over.
    sent_generation: Option<u64>,
    /// The viewed output is not a height (nothing to send).
    not_a_height: bool,
    worker: Option<Worker>,
    worker_error: Option<String>,
}

impl LiveLinkPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open the window for every File > Live link to Blender... in the inbox.
    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            if let Ok(f) = a.into_any().downcast::<Forwarded>()
                && matches!(f.action, Action::LiveLink)
            {
                self.open = true;
            }
        }
        if let Some(path) = cx.take_file_path(FOLDER_TAG) {
            let mut s = self.settings(cx.app);
            s.folder = Some(path);
            self.store(cx.app, s);
        }
    }

    fn settings(&mut self, state: &AppState) -> LiveLinkSettings {
        self.settings
            .get_or_insert_with(|| LiveLinkSettings::from_prefs(state))
            .clone()
    }

    /// Keep changed settings and save them in the prefs.
    fn store(&mut self, state: &mut AppState, settings: LiveLinkSettings) {
        if self.settings.as_ref() == Some(&settings) {
            return;
        }
        let mut prefs = state.prefs.clone();
        if let Ok(v) = serde_json::to_value(&settings) {
            prefs.extra.insert(PREFS_KEY.into(), v);
        }
        state.queue(Action::SetPrefs(Box::new(prefs)));
        self.settings = Some(settings);
    }

    /// Give the thread new targets when they changed, and the newest preview when it is new.
    fn feed(&mut self, state: &AppState) {
        let targets = self.settings(state).targets(state.config_dir.as_deref());
        let active = targets.folder.is_some() || targets.socket.is_some();
        if self.targets.as_ref() != Some(&targets) {
            if self.worker.is_none() && active {
                match Worker::start() {
                    Ok(w) => self.worker = Some(w),
                    Err(e) => self.worker_error = Some(e),
                }
            }
            if let Some(w) = &self.worker {
                w.send(Job::Targets(targets.clone()));
            }
            self.targets = Some(targets);
            // a new target gets the current picture at once
            self.sent_generation = None;
        }
        if !active {
            return;
        }
        let Some(latest) = state.bridge.latest() else {
            return;
        };
        if self.sent_generation == Some(latest.generation) {
            return;
        }
        self.sent_generation = Some(latest.generation);
        let source = source_name(state, latest.target.node);
        match Snapshot::new(latest.generation, &latest.data, latest.color(), source) {
            Some(s) => {
                self.not_a_height = false;
                if let Some(w) = &self.worker {
                    w.send(Job::Snapshot(s));
                }
            }
            None => self.not_a_height = true,
        }
    }

    fn status(&self) -> LinkStatus {
        self.worker.as_ref().map(Worker::status).unwrap_or_default()
    }

    fn window(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let window = DialogWindow {
            title: TITLE,
            pane: PANE,
            width: WINDOW_WIDTH,
            max_height: WINDOW_MAX_HEIGHT,
            close_on_escape: true,
            centred: false,
        };
        let r = window.show(ctx, |ui| self.body(ui, cx));
        if r.closed {
            self.open = false;
        }
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let mut s = self.settings(cx.app);
        let status = self.status();
        folder_section(ui, cx, &mut s, &status);
        ui.add_space(4.0);
        socket_section(ui, &mut s, &status);
        ui.add_space(4.0);
        section_header(ui, "Status");
        note(ui, &self.status_line(&status));
        note(
            ui,
            "In Blender, install the add-on from tools/blender-addon and open the Terrane tab of \
             the 3D view's sidebar.",
        );
        self.store(cx.app, s);
    }

    fn status_line(&self, st: &LinkStatus) -> String {
        if let Some(e) = &self.worker_error {
            return format!("The live link cannot start: {e}");
        }
        let on = self
            .targets
            .as_ref()
            .is_some_and(|t| t.folder.is_some() || t.socket.is_some());
        if !on {
            return "Off. Switch on a folder or a socket to send the 3D view.".into();
        }
        if self.not_a_height {
            return "The 3D view does not show a height, so nothing is sent.".into();
        }
        match st.last_frame {
            Some((generation, w, h)) => format!(
                "Update {generation} sent: {w} x {h} pixels{}, in {:.0} ms.",
                if st.last_with_color {
                    " with colour"
                } else {
                    ""
                },
                st.last_ms
            ),
            None => "Waiting for a height in the 3D view.".into(),
        }
    }

    fn probe(&mut self, cx: &mut AppCtx<'_>) {
        let s = self.settings(cx.app);
        let st = self.status();
        let value = json!({
            "open": self.open,
            "folder_on": s.folder_on,
            "folder": s.folder().map(|p| p.display().to_string()),
            "socket_on": s.socket_on,
            "socket_kind": s.socket_kind,
            "frames": st.frames,
            "generation": st.last_frame.map(|f| f.0),
            "with_color": st.last_with_color,
            "manifest": st.manifest.as_ref().map(|p| p.display().to_string()),
            "folder_error": st.folder_error,
            "socket_kind_running": st.socket.as_ref().map(|s| s.0.clone()),
            "socket_address": st.socket.as_ref().map(|s| s.1.clone()),
            "socket_error": st.socket_error,
            "clients": st.clients,
            "refused": st.refused,
        });
        cx.ext.get_or_default::<ScriptProbes>().set(PANE, value);
    }
}

/// Name of the node that made the height: its own label, else its type's.
fn source_name(state: &AppState, node: terrane_core::graph::NodeId) -> String {
    let Some(n) = state.doc.project.graph.nodes.get(&node) else {
        return String::new();
    };
    n.label.clone().unwrap_or_else(|| {
        state
            .registry()
            .spec(&n.type_id)
            .map_or_else(|| n.type_id.clone(), |s| s.label.to_string())
    })
}

fn folder_section(ui: &mut Ui, cx: &mut AppCtx<'_>, s: &mut LiveLinkSettings, st: &LinkStatus) {
    let t = tokens(ui.ctx());
    section_header(ui, "Watched folder");
    checkbox(ui, &mut s.folder_on, FOLDER_TOGGLE);
    let folder = s.folder();
    let text = folder
        .as_ref()
        .map_or("No folder chosen".to_string(), |p| p.display().to_string());
    row(ui, "Folder", |ui| {
        ui.add(egui::Label::new(TextRole::Label.rich(&text).color(t.text)).truncate())
            .on_hover_text(&text);
    });
    if ui.add(Button::new(CHOOSE_FOLDER)).clicked() {
        let start = folder
            .filter(|p| p.is_dir())
            .or_else(home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        cx.open_file_browser(
            FOLDER_TAG,
            FileBrowser::choose_folder(start).with_title("Live link: choose a folder"),
        );
    }
    match &st.folder_error {
        Some(e) => note(ui, &format!("Cannot write the folder: {e}")),
        None => note(
            ui,
            "Each update writes the height and the colour, then terrane-live.json. \
             The add-on loads the files when that file changes.",
        ),
    }
}

fn socket_section(ui: &mut Ui, s: &mut LiveLinkSettings, st: &LinkStatus) {
    section_header(ui, "Local socket");
    checkbox(ui, &mut s.socket_on, SOCKET_TOGGLE);
    let mut index = SocketKind::ALL
        .iter()
        .position(|k| *k == s.socket_kind)
        .unwrap_or(0);
    row(ui, SOCKET_ROW, |ui| {
        ui.add(Segmented::new(SOCKET_ROW, &mut index, &SOCKET_KIND_LABELS));
    });
    s.socket_kind = SocketKind::ALL.get(index).copied().unwrap_or_default();
    if let Some(e) = &st.socket_error {
        note(ui, &format!("The socket cannot start: {e}"));
    }
    match &st.socket {
        Some((_, address, token)) => {
            let clients = match st.clients {
                1 => "1 client".to_string(),
                n => format!("{n} clients"),
            };
            note(ui, &format!("Listening on {address}. {clients}."));
            if ui.add(Button::new(COPY_TOKEN)).clicked() {
                ui.ctx().copy_text(token.clone());
            }
            note(
                ui,
                "Only programs on this computer can connect, and only with the token. The add-on \
                 reads the address and the token from live-link.json in the config folder.",
            );
        }
        None => note(ui, "Off. The socket never listens on a network address."),
    }
}

impl Panel for LiveLinkPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the window floats over every slot.
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.take_actions(cx);
        self.feed(cx.app);
        if self.open {
            self.window(ctx, cx);
        }
        self.probe(cx);
        // the thread works on its own; poll its status while something is on
        if self.worker.is_some() {
            if let Some((_, _, token)) = self.status().socket {
                private::with(&cx.app.private, |p| p.word(&token));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_to_off_and_survive_the_prefs() {
        let mut state = AppState::default();
        let s = LiveLinkSettings::from_prefs(&state);
        assert_eq!(s, LiveLinkSettings::default());
        assert!(!s.folder_on && !s.socket_on);
        let on = LiveLinkSettings {
            folder_on: true,
            folder: Some("/tmp/x".into()),
            socket_on: true,
            socket_kind: SocketKind::Loopback,
            port: 7777,
        };
        state
            .prefs
            .extra
            .insert(PREFS_KEY.into(), serde_json::to_value(&on).expect("json"));
        assert_eq!(LiveLinkSettings::from_prefs(&state), on);
        // a value that does not parse gives the defaults
        state.prefs.extra.insert(PREFS_KEY.into(), json!("bad"));
        assert_eq!(
            LiveLinkSettings::from_prefs(&state),
            LiveLinkSettings::default()
        );
    }

    #[test]
    fn targets_follow_the_switches() {
        let config = Path::new("/cfg");
        let off = LiveLinkSettings::default().targets(Some(config));
        assert_eq!(off.folder, None);
        assert_eq!(off.socket, None);
        let s = LiveLinkSettings {
            folder_on: true,
            folder: Some("/out".into()),
            socket_on: true,
            socket_kind: SocketKind::Loopback,
            port: 0,
        };
        let t = s.targets(Some(config));
        assert_eq!(t.folder.as_deref(), Some(Path::new("/out")));
        assert_eq!(t.socket, Some(Endpoint::loopback(0)));
        assert_eq!(
            t.connection_file.as_deref(),
            Some(Path::new("/cfg/live-link.json"))
        );
        let unix = LiveLinkSettings {
            socket_kind: SocketKind::Unix,
            ..s
        }
        .targets(Some(config));
        assert!(
            matches!(&unix.socket, Some(Endpoint::Unix(p)) if p.ends_with(SOCKET_FILE)),
            "{unix:?}"
        );
    }

    /// The add-on's own client (`tools/blender-addon/tests/live_client.py`) against the app's
    /// socket: the right token gets the frame, a wrong token is refused. Skipped without python3.
    #[test]
    fn the_addon_client_reads_the_app_socket_and_a_wrong_token_is_refused() {
        use std::process::Command;
        if Command::new("python3").arg("--version").output().is_err() {
            eprintln!("python3 not found; the add-on client check is skipped");
            return;
        }
        let client = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/blender-addon/tests/live_client.py");
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = dir.path().join(CONNECTION_FILE);
        for socket in [
            Endpoint::loopback(0),
            Endpoint::Unix(dir.path().join(SOCKET_FILE)),
        ] {
            let worker = Worker::start().expect("start");
            worker.send(Job::Targets(Targets {
                folder: None,
                socket: Some(socket),
                connection_file: Some(conn.clone()),
            }));
            worker.send(Job::Snapshot(frame::tests::snapshot(true)));
            let start = std::time::Instant::now();
            while worker.status().frames == 0 {
                assert!(start.elapsed().as_secs() < 10, "no frame");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let run = |extra: &[&str]| {
                Command::new("python3")
                    .arg(&client)
                    .arg(&conn)
                    .args(extra)
                    .output()
                    .expect("python3 runs")
            };
            let ok = run(&[]);
            assert_eq!(ok.status.code(), Some(0), "{ok:?}");
            let header: serde_json::Value = serde_json::from_slice(&ok.stdout).expect("json");
            assert_eq!(header["generation"], 7);
            assert_eq!(header["color_bytes"], 24);
            let refused = run(&["--token", "wrong"]);
            assert_eq!(refused.status.code(), Some(3), "{refused:?}");
            assert!(String::from_utf8_lossy(&refused.stderr).contains("wrong token"));
        }
    }

    #[test]
    fn the_menu_item_opens_the_window() {
        use terrane_app_core::action::info;
        use terrane_app_core::dispatch::owner_panel;
        let i = info("file.live_link").expect("the action exists");
        assert_eq!(i.label, "Live link to Blender...");
        assert_eq!(owner_panel(&Action::LiveLink), Some(PANEL_ID));
    }
}
