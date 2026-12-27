//! The update check: at start (at most once a day, Settings > Appearance > Check for updates at
//! start) and from Help > Check for updates. It only offers a newer version; nothing is
//! downloaded or changed before the user presses Update.
//!
//! - [`source`]: GitHub through `curl`, or a folder in tests; what a request sends.
//! - [`release`]: reading GitHub's answer, which versions are newer, checksum files.
//! - [`unpack`]: the safe unpacking of a package.
//! - [`install`]: how this program was installed, and the update of each kind.
//!
//! [`UpdatePanel`] draws nothing itself: it shows toasts (offer, progress, result) and reacts to
//! their buttons. The network and the disk are used on a worker thread only. The check at start
//! runs only when the host put [`AtStart`] in (a normal start in a window: no script, no
//! screenshot, not `--offscreen`, not in CI). Its errors are silent; those of the Help menu show.
//! Its offer waits until the Welcome sheet and the tutorial have closed.
//!
//! Restart uses the app's normal Quit with its question about unsaved changes. The host starts
//! the new program after the window has closed ([`take_restart`]).

pub mod install;
pub mod release;
pub mod source;
#[cfg(test)]
pub mod testing;
pub mod unpack;

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Context, Ui};
use semver::Version;
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot, ToastEvents};
use terrane_app_core::state::prefs::UpdatePrefs;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::toast::ToastEvent;

use crate::cli::Args;
use install::{Done, Install, Restart, Surroundings};
use release::Release;
use source::{Progress, Source, Stop};

/// Panel id that receives Help > Check for updates (`dispatch::owner_panel`), and the name of
/// the script probe.
pub const PANEL_ID: PanelId = PanelId("update");

/// Labels of the offer's buttons (docs/names.md, "Update check").
const UPDATE: &str = "Update";
const WHAT_IS_NEW: &str = "What is new";
const LATER: &str = "Later";
const SKIP: &str = "Skip this version";
const RESTART: &str = "Restart";
const CANCEL: &str = "Cancel";

/// Seconds between two checks at start.
const DAY: u64 = 24 * 60 * 60;
/// The pass in which the check at start begins (the first frame is on the screen then).
const FIRST_PASS: u32 = 3;

/// The program that takes the place of this one after the window has closed.
static NEXT_PROGRAM: Mutex<Option<Restart>> = Mutex::new(None);

fn set_restart(next: Option<Restart>) {
    *NEXT_PROGRAM.lock().unwrap_or_else(|p| p.into_inner()) = next;
}

/// The program to start now that the app has closed, when the user pressed Restart.
pub fn take_restart() -> Option<Restart> {
    NEXT_PROGRAM
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
}

/// In the core's extensions: this run may check at start.
pub struct AtStart;

/// Whether this run may check at start: a normal start in a window, not in CI (`ci`: the value
/// of the variable `CI`).
pub fn may_check_at_start(args: &Args, ci: Option<&str>) -> bool {
    let in_ci = ci.is_some_and(|v| !v.is_empty() && v != "false" && v != "0");
    !in_ci && !crate::startup::is_automation(args)
}

/// Whether the check at start is due at `now` (Unix seconds). A time in the future (a clock that
/// was set back) does not count.
fn is_due(prefs: &UpdatePrefs, now: u64) -> bool {
    prefs.at_start && !(prefs.last_check..prefs.last_check.saturating_add(DAY)).contains(&now)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The result of a worker thread.
enum Answer {
    Checked(Result<Release, String>),
    Installed(Release, Result<Done, Stop>),
}

/// A running worker thread.
struct Job {
    answer: Receiver<Answer>,
    progress: Arc<Progress>,
    /// The release of an update; `None` for a check.
    release: Option<Release>,
    thread: Option<JoinHandle<()>>,
}

impl Job {
    /// Run `work` on its own thread; the window wakes up for the answer.
    fn start(
        ctx: &Context,
        release: Option<Release>,
        work: impl FnOnce(&Progress) -> Answer + Send + 'static,
    ) -> Option<Job> {
        let (send, answer) = channel();
        let progress = Arc::new(Progress::default());
        let (shared, ctx) = (progress.clone(), ctx.clone());
        let thread = std::thread::Builder::new()
            .name("terrane-update".into())
            .spawn(move || {
                let _ = send.send(work(&shared));
                ctx.request_repaint();
            })
            .ok()?;
        Some(Job {
            answer,
            progress,
            release,
            thread: Some(thread),
        })
    }
}

impl Drop for Job {
    /// The app closes during a download: stop it and wait until its files are gone. A check has
    /// no files and is not waited for.
    fn drop(&mut self) {
        self.progress.cancel();
        if self.release.is_some()
            && let Some(t) = self.thread.take()
        {
            let _ = t.join();
        }
    }
}

/// What the toast of this panel shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shown {
    Offer(Release),
    Download(Version),
    Installed(Version, Restart),
}

/// The update panel (no face of its own; see the module text).
pub struct UpdatePanel {
    source: Source,
    current: Version,
    install: Install,
    passes: u32,
    job: Option<Job>,
    /// The Help menu asked: the answer is shown whatever it is.
    asked: bool,
    /// An offer of the check at start that waits for a quiet window.
    waiting: Option<Release>,
    toast: Option<(u64, Shown)>,
    /// The version that is installed and starts at the next start.
    installed: Option<(Version, Restart)>,
    /// Restart was pressed: the app is closing, or asks about unsaved changes.
    restarting: bool,
    /// The last page opened, for scripts.
    opened: Option<String>,
}

impl Default for UpdatePanel {
    fn default() -> Self {
        let current = Version::parse(env!("CARGO_PKG_VERSION"));
        Self::new(
            Source::from_process(),
            // Cargo accepts no other versions
            current.unwrap_or(Version::new(u64::MAX, 0, 0)),
            Install::detect(&Surroundings::from_process()),
        )
    }
}

impl UpdatePanel {
    pub fn new(source: Source, current: Version, install: Install) -> Self {
        Self {
            source,
            current,
            install,
            passes: 0,
            job: None,
            asked: false,
            waiting: None,
            toast: None,
            installed: None,
            restarting: false,
            opened: None,
        }
    }

    fn check(&mut self, ctx: &Context) {
        if self.job.is_none() {
            let source = self.source.clone();
            self.job = Job::start(ctx, None, move |_| {
                Answer::Checked(source.latest().and_then(|a| Release::parse(&a)))
            });
        }
    }

    /// The check at start, once, when it is due. The time counts from the question, not the
    /// answer: without a connection the next start does not ask again the same day.
    fn check_at_start(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, now: u64) {
        self.passes = self.passes.saturating_add(1);
        if self.passes < FIRST_PASS && cx.ext.get::<AtStart>().is_some() {
            ctx.request_repaint();
        }
        if self.passes != FIRST_PASS
            || cx.ext.remove::<AtStart>().is_none()
            || !is_due(&cx.app.prefs.update, now)
        {
            return;
        }
        let mut prefs = cx.app.prefs.clone();
        prefs.update.last_check = now;
        cx.app.queue(Action::SetPrefs(Box::new(prefs)));
        self.check(ctx);
    }

    /// Help > Check for updates.
    fn take_actions(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            if let Ok(f) = a.into_any().downcast::<Forwarded>()
                && matches!(f.action, Action::CheckUpdates)
            {
                match self.job.as_ref().map(|j| j.release.as_ref()) {
                    // a download runs: show it again
                    Some(Some(r)) => {
                        let version = r.version.clone();
                        self.show(cx, Shown::Download(version));
                        self.focus(ctx, cx);
                    }
                    _ => {
                        self.asked = true;
                        self.check(ctx);
                    }
                }
            }
        }
    }

    fn poll(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let Some(job) = &self.job else {
            // the thread could not start
            if std::mem::take(&mut self.asked) {
                cannot_check(cx, "the check does not start");
            }
            return;
        };
        let answer = match job.answer.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => {
                if let Some((id, Shown::Download(v))) = &self.toast {
                    cx.toasts
                        .set_text(*id, download_text(v, job.progress.percent()));
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
                return;
            }
            // the thread ended without an answer
            Err(TryRecvError::Disconnected) => match job.release.clone() {
                None => Answer::Checked(Err("the check stopped".into())),
                Some(r) => Answer::Installed(r, Err("the update stopped".into())),
            },
        };
        self.job = None;
        match answer {
            Answer::Checked(r) => self.checked(ctx, cx, r),
            Answer::Installed(release, r) => self.updated(cx, release, r),
        }
    }

    fn checked(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, answer: Result<Release, String>) {
        let asked = std::mem::take(&mut self.asked);
        let release = match answer {
            Ok(r) => r,
            Err(reason) => {
                if asked {
                    cannot_check(cx, &reason);
                }
                return;
            }
        };
        if asked {
            self.waiting = None;
            match self.installed.clone() {
                Some((v, r)) if v.cmp_precedence(&release.version).is_ge() => {
                    self.show(cx, Shown::Installed(v, r));
                }
                _ if release.is_newer_than(&self.current) => {
                    self.show(cx, Shown::Offer(release));
                }
                _ => {
                    self.close_toast(cx);
                    cx.toasts.push(Status::Ok, "You have the newest version.");
                }
            }
            self.focus(ctx, cx);
        } else if self.offers_at_start(&release, &cx.app.prefs.update) {
            self.waiting = Some(release);
        }
    }

    /// Whether the check at start offers `release`: newer, not skipped, with its files.
    fn offers_at_start(&self, release: &Release, prefs: &UpdatePrefs) -> bool {
        release.is_newer_than(&self.current)
            && prefs.skip.as_deref() != Some(release.version.to_string().as_str())
            && self.install.is_ready(release)
    }

    fn updated(&mut self, cx: &mut AppCtx<'_>, release: Release, result: Result<Done, Stop>) {
        self.close_toast(cx);
        match result {
            Ok(Done::Installed(restart)) => {
                let version = release.version;
                crate::log::info(&format!("update: Terrane {version} is installed"));
                self.installed = Some((version.clone(), restart.clone()));
                self.show(cx, Shown::Installed(version, restart));
            }
            Ok(Done::OpenPage) => self.open_page(cx, &release.page),
            Err(Stop::Cancelled) => {}
            Err(Stop::Failed(reason)) => update_failed(cx, &reason),
        }
    }

    /// Give the first button of this panel's toast the keyboard focus, unless a field or button
    /// has it: for the answer to Help > Check for updates.
    fn focus(&self, ctx: &Context, cx: &mut AppCtx<'_>) {
        if let Some((id, _)) = &self.toast
            && ctx.memory(|m| m.focused().is_none())
        {
            cx.toasts.focus(*id);
        }
    }

    /// Show `what` in place of this panel's present toast.
    fn show(&mut self, cx: &mut AppCtx<'_>, what: Shown) {
        self.close_toast(cx);
        let (status, text, actions) = match &what {
            Shown::Offer(r) => (
                Status::Info,
                format!(
                    "Terrane {} is available. You have {}.",
                    r.version, self.current
                ),
                vec![UPDATE, WHAT_IS_NEW, LATER, SKIP],
            ),
            Shown::Download(v) => (
                Status::Info,
                download_text(v, self.job.as_ref().map_or(0, |j| j.progress.percent())),
                vec![CANCEL],
            ),
            Shown::Installed(v, _) => (
                Status::Ok,
                format!("Terrane {v} is installed. Restart to use it."),
                vec![RESTART],
            ),
        };
        let actions = actions.into_iter().map(String::from).collect();
        let id = cx.toasts.push_actions(status, text, actions, None);
        self.toast = Some((id, what));
    }

    fn close_toast(&mut self, cx: &mut AppCtx<'_>) {
        if let Some((id, _)) = self.toast.take() {
            cx.toasts.dismiss(id);
        }
    }

    /// The buttons of this panel's toast. Its Close button is the same as Later; during a
    /// download it only hides the progress.
    fn take_toast_events(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let Some((id, _)) = self.toast else { return };
        let is_mine = |e: &&ToastEvent| match e {
            ToastEvent::Action(i, _) | ToastEvent::Closed(i) | ToastEvent::Expired(i) => *i == id,
        };
        let Some(event) = cx
            .ext
            .get::<ToastEvents>()
            .and_then(|e| e.0.iter().find(is_mine).cloned())
        else {
            return;
        };
        let Some((_, shown)) = self.toast.take() else {
            return;
        };
        let ToastEvent::Action(_, button) = event else {
            return;
        };
        match (shown, button) {
            (Shown::Offer(r), 0) => self.start_update(ctx, cx, r),
            (Shown::Offer(r), 1) => {
                self.open_page(cx, &r.page);
                // the offer stays until it is answered
                self.show(cx, Shown::Offer(r));
            }
            (Shown::Offer(r), 3) => {
                let mut prefs = cx.app.prefs.clone();
                prefs.update.skip = Some(r.version.to_string());
                cx.app.queue(Action::SetPrefs(Box::new(prefs)));
            }
            (Shown::Download(_), _) => {
                if let Some(j) = &self.job {
                    j.progress.cancel();
                }
            }
            (Shown::Installed(_, r), _) => {
                self.restarting = true;
                set_restart(Some(r));
                cx.app.queue(Action::Quit);
            }
            (Shown::Offer(_), _) => {} // Later
        }
    }

    fn start_update(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, release: Release) {
        if self.install == Install::Other {
            self.open_page(cx, &release.page);
            return;
        }
        let (install, source) = (self.install.clone(), self.source.clone());
        let version = release.version.clone();
        // a check that still runs has no more use
        self.asked = false;
        self.job = Job::start(ctx, Some(release.clone()), move |progress| {
            let done = install::install(&install, &release, &source, progress);
            Answer::Installed(release, done)
        });
        if self.job.is_some() {
            self.show(cx, Shown::Download(version));
        } else {
            update_failed(cx, "the update does not start");
        }
    }

    /// After Restart: when the user chose Cancel in the question about unsaved changes, the app
    /// goes on and the toast comes back.
    fn watch_restart(&mut self, cx: &mut AppCtx<'_>) {
        if !self.restarting || cx.app.ui.confirm.is_some() || cx.app.ui.quit {
            return;
        }
        self.restarting = false;
        set_restart(None);
        if let Some((v, r)) = self.installed.clone() {
            self.show(cx, Shown::Installed(v, r));
        }
    }

    /// Open a page of the project in the browser. With the test source it is only recorded.
    fn open_page(&mut self, cx: &mut AppCtx<'_>, page: &str) {
        if !release::is_ours(page) {
            return;
        }
        self.opened = Some(page.to_string());
        if !self.source.is_real() {
            return;
        }
        let page = page.to_string();
        if let Some(io) = cx.app.io() {
            drop(io.submit(move || {
                let r = std::process::Command::new("xdg-open").arg(&page).status();
                if !r.is_ok_and(|s| s.success()) {
                    crate::log::warn(&format!("update: cannot open {page}"));
                }
            }));
        }
    }

    fn probe(&self, prefs: &UpdatePrefs) -> Value {
        json!({
            "at_start": prefs.at_start,
            "skip": prefs.skip,
            "current": self.current.to_string(),
            "busy": self.job.is_some(),
            "waiting": self.waiting.as_ref().map(|r| r.version.to_string()),
            "shown": self.toast.as_ref().map(|(_, s)| match s {
                Shown::Offer(_) => "offer",
                Shown::Download(_) => "download",
                Shown::Installed(..) => "installed",
            }),
            "installed": self.installed.as_ref().map(|(v, _)| v.to_string()),
            "opened": self.opened,
        })
    }
}

fn download_text(version: &Version, percent: u32) -> String {
    format!("Downloading Terrane {version}: {percent} %")
}

fn cannot_check(cx: &mut AppCtx<'_>, reason: &str) {
    cx.toasts.push(
        Status::Warning,
        format!("Cannot check for updates: {reason}"),
    );
}

fn update_failed(cx: &mut AppCtx<'_>, reason: &str) {
    let text = format!("The update failed: {reason}. Your version did not change.");
    crate::log::warn(&text);
    cx.toasts.push(Status::Error, text);
}

/// Whether the start of the app is over: no splash, no Welcome sheet, no tutorial or its offer
/// (their cards sit where the toasts are). Read from the probes these windows publish.
fn is_quiet(probes: &ScriptProbes) -> bool {
    let welcome = probes.get("welcome").unwrap_or(&Value::Null);
    let on = |v: &Value, key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let tutorial = probes.get("tutorial").unwrap_or(&Value::Null);
    !on(welcome, "open")
        && !on(welcome, "splash")
        && welcome.get("coach").is_none_or(Value::is_null)
        && !on(tutorial, "open")
}

impl Panel for UpdatePanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Check for updates"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.watch_restart(cx);
        self.take_toast_events(ctx, cx);
        self.take_actions(ctx, cx);
        self.check_at_start(ctx, cx, unix_now());
        self.poll(ctx, cx);
        if self.waiting.is_some()
            && cx.ext.get::<ScriptProbes>().is_some_and(is_quiet)
            && let Some(r) = self.waiting.take()
        {
            self.show(cx, Shown::Offer(r));
        }
        let probe = self.probe(&cx.app.prefs.update);
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set(PANEL_ID.as_str(), probe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use egui::{Event, PointerButton, RawInput, Rect, pos2, vec2};
    use sha2::Digest;
    use std::path::Path;
    use terrane_app_core::core::{AppCore, shell_panels};
    use terrane_app_core::ctx::{GpuHandles, HostInfo};
    use terrane_app_core::state::AppState;
    use terrane_core::registry::Registry;
    use terrane_ui_kit::hit::HitRegistry;

    /// The app core with the update panel, a release source in `dir/source` and prefs in
    /// `dir/config`.
    struct App {
        core: AppCore,
        ctx: Context,
        source: std::path::PathBuf,
    }

    impl App {
        /// `at_start`: a normal start in a window.
        fn new(dir: &Path, install: Install, at_start: bool) -> Self {
            let source = dir.join("source");
            let config = dir.join("config");
            std::fs::create_dir_all(&source).unwrap();
            let state = AppState::new(Arc::new(Registry::new())).with_config_dir(Some(config));
            let mut panels = shell_panels();
            panels.push(Box::new(UpdatePanel::new(
                Source::Folder(source.clone()),
                Version::new(1, 0, 0),
                install,
            )));
            let mut core = AppCore::new(panels, HostInfo::default()).with_state(state);
            if at_start {
                core.extensions().insert(AtStart);
            }
            Self {
                core,
                ctx: Context::default(),
                source,
            }
        }

        fn release(&self, version: &str, files: &[(&str, u64)]) {
            let text = testing::answer(version, files);
            std::fs::write(self.source.join("latest.json"), text).unwrap();
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
                events,
                ..RawInput::default()
            };
            let core = &mut self.core;
            let mut out = self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
            out.textures_delta.clear();
        }

        /// Frames until the worker is done (and at least 6).
        fn settle(&mut self) {
            for i in 0..2000 {
                self.frame(Vec::new());
                if i > 5 && self.probe()["busy"] == false && self.core.app().queued() == 0 {
                    self.frame(Vec::new());
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the update did not end: {}", self.probe());
        }

        fn probe(&mut self) -> Value {
            let probes = self.core.extensions().get::<ScriptProbes>();
            probes.unwrap().get("update").unwrap().clone()
        }

        fn toasts(&mut self) -> Vec<String> {
            let t = self.core.toasts();
            t.items().iter().map(|t| t.text.clone()).collect()
        }

        fn clear(&mut self) {
            *self.core.toasts() = Default::default();
        }

        fn check(&mut self) {
            self.core.app_mut().queue_id("help.check_updates");
            self.settle();
        }

        fn click(&mut self, label: &str) {
            let reg = HitRegistry::frame(&self.ctx);
            let at = reg.by_label(label).unwrap_or_else(|| panic!("{label}"));
            let pos = at.center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.settle();
        }
    }

    const OFFER: &str = "Terrane 1.1.0 is available. You have 1.0.0.";

    #[test]
    fn the_check_at_start_offers_a_newer_version_and_later_asks_again() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(d.path(), Install::Other, true);
        a.release("1.1.0", &[]);
        a.settle();
        assert_eq!(a.toasts(), [OFFER]);
        assert_eq!(a.ctx.memory(|m| m.focused()), None, "it takes no focus");
        for b in [UPDATE, WHAT_IS_NEW, LATER, SKIP] {
            let reg = HitRegistry::frame(&a.ctx);
            let e = reg.by_label(b).unwrap_or_else(|| panic!("{b}"));
            assert!(e.rect.height() >= 24.0, "{b}");
        }
        a.click(LATER);
        assert!(a.toasts().is_empty());
        let p = a.core.app().prefs.update.clone();
        assert_eq!(p.skip, None);
        assert!(p.last_check > 0);
        drop(a);
        // the same day: no check; a later day: the offer again
        let mut a = App::new(d.path(), Install::Other, true);
        a.settle();
        assert!(a.toasts().is_empty());
        let mut a = App::new(d.path(), Install::Other, true);
        a.core.app_mut().prefs.update.last_check -= DAY;
        a.settle();
        assert_eq!(a.toasts(), [OFFER]);
    }

    #[test]
    fn a_skipped_version_is_not_offered_at_start_again() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(d.path(), Install::Other, true);
        a.release("1.1.0", &[]);
        a.settle();
        a.click(SKIP);
        assert!(a.toasts().is_empty());
        assert_eq!(a.core.app().prefs.update.skip.as_deref(), Some("1.1.0"));
        drop(a);
        let start = || {
            let mut a = App::new(d.path(), Install::Other, true);
            a.core.app_mut().prefs.update.last_check = 0;
            a
        };
        let mut a = start();
        a.settle();
        assert!(a.toasts().is_empty(), "{:?}", a.toasts());
        // the Help menu still shows it, and a newer one is offered
        a.check();
        assert_eq!(a.toasts(), [OFFER]);
        a.release("1.2.0", &[]);
        let mut a = start();
        a.settle();
        assert_eq!(a.toasts(), ["Terrane 1.2.0 is available. You have 1.0.0."]);
    }

    #[test]
    fn the_check_at_start_is_silent_when_it_has_nothing_to_offer() {
        let package = Install::Package {
            root: "/nonexistent/x".into(),
            prefix: None,
        };
        for (version, install) in [
            (None, Install::Other),
            (Some("1.0.0"), Install::Other),
            (Some("0.9.0"), Install::Other),
            // the release exists, its files are still being made
            (Some("1.1.0"), package),
        ] {
            let d = tempfile::tempdir().unwrap();
            let mut a = App::new(d.path(), install, true);
            if let Some(v) = version {
                a.release(v, &[]);
            }
            a.settle();
            assert!(a.toasts().is_empty(), "{version:?}: {:?}", a.toasts());
            assert!(a.core.app().prefs.update.last_check > 0, "it did ask");
        }
        // switched off, and a run that may not ask
        for (at_start, on) in [(true, false), (false, true)] {
            let d = tempfile::tempdir().unwrap();
            let mut a = App::new(d.path(), Install::Other, at_start);
            a.core.app_mut().prefs.update.at_start = on;
            a.release("1.1.0", &[]);
            a.settle();
            assert!(a.toasts().is_empty());
            assert_eq!(a.core.app().prefs.update.last_check, 0, "it did not ask");
        }
    }

    #[test]
    fn the_help_menu_always_shows_the_answer() {
        let d = tempfile::tempdir().unwrap();
        let mut a = App::new(d.path(), Install::Other, false);
        a.check();
        assert_eq!(
            a.toasts(),
            ["Cannot check for updates: there is no connection to GitHub"]
        );
        a.clear();
        a.release("1.0.0", &[]);
        a.check();
        assert_eq!(a.toasts(), ["You have the newest version."]);
        a.clear();
        a.release("1.1.0", &[]);
        a.check();
        a.check();
        assert_eq!(a.toasts(), [OFFER], "one offer, not two");
        assert!(
            a.ctx.memory(|m| m.focused()).is_some(),
            "Update has the focus"
        );
        assert_eq!(a.core.app().prefs.update.last_check, 0);
        // a build from source: both buttons open the page of the release
        a.click(WHAT_IS_NEW);
        let page = "https://github.com/kosbrown/terrane/releases/tag/v1.1.0";
        assert_eq!(a.probe()["opened"], page);
        assert_eq!(a.toasts(), [OFFER], "the offer stays");
        a.click(UPDATE);
        assert_eq!(a.probe()["opened"], page);
        assert!(a.toasts().is_empty());
    }

    #[test]
    fn update_installs_and_restart_asks_about_unsaved_changes() {
        let d = tempfile::tempdir().unwrap();
        let apps = d.path().join("apps");
        std::fs::create_dir(&apps).unwrap();
        let install = Install::Package {
            root: apps.join("present"),
            prefix: None,
        };
        let mut a = App::new(d.path(), install, false);
        let name = format!("terrane-1.1.0-linux-{}", std::env::consts::ARCH);
        let tar = format!("{name}.tar.gz");
        let bytes = testing::tar_gz(&testing::package(&name, "1.1.0").entries());
        let sum = format!("{tar}.sha256");
        let size = bytes.len() as u64;
        std::fs::write(a.source.join(&tar), &bytes).unwrap();
        std::fs::write(a.source.join(&sum), format!("{}  {tar}", "0".repeat(64))).unwrap();
        a.release("1.1.0", &[(&tar, size), (&sum, 90)]);
        a.check();
        a.click(UPDATE);
        assert_eq!(
            a.toasts(),
            ["The update failed: the checksum of the download is wrong. \
              Your version did not change."]
        );
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 0);
        a.clear();

        let hex: String = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        std::fs::write(a.source.join(&sum), format!("{hex}  {tar}")).unwrap();
        a.check();
        a.click(UPDATE);
        let installed = "Terrane 1.1.0 is installed. Restart to use it.";
        assert_eq!(a.toasts(), [installed]);
        assert!(apps.join(&name).join("bin/terrane-app").is_file());
        a.check();
        assert_eq!(a.toasts(), [installed], "not offered twice");

        // unsaved changes: Cancel keeps the app and the toast
        a.core.app_mut().doc.mark_dirty();
        a.click(RESTART);
        assert!(a.core.app().ui.confirm.is_some());
        assert!(!a.core.app().ui.quit);
        a.click("Cancel");
        assert_eq!(a.toasts(), [installed]);
        assert_eq!(take_restart(), None, "a later Quit does not restart");
        a.click(RESTART);
        a.click("Discard changes");
        assert!(a.core.app().ui.quit);
        let next = take_restart().expect("the new program starts");
        assert_eq!(next.program, apps.join(&name).join("bin/terrane-app"));
    }

    #[test]
    fn only_a_normal_start_checks() {
        let args = |a: &[&str]| Args::parse_from(std::iter::once("terrane-app").chain(a.to_vec()));
        assert!(may_check_at_start(&args(&[]), None));
        assert!(may_check_at_start(&args(&["x.terrane"]), Some("false")));
        assert!(!may_check_at_start(&args(&[]), Some("true")));
        for a in [
            &["--offscreen"][..],
            &["--script", "s.jsonl"],
            &["--screenshot", "x.png"],
            &["--dump-ui", "-"],
            &["--record-frames", "/tmp/x"],
        ] {
            assert!(!may_check_at_start(&args(a), None), "{a:?}");
        }
    }

    #[test]
    fn the_check_is_due_once_a_day() {
        let at = |last_check| UpdatePrefs {
            last_check,
            ..Default::default()
        };
        let now = 1_800_000_000;
        assert!(is_due(&at(0), now));
        assert!(!is_due(&at(now), now));
        assert!(!is_due(&at(now - DAY + 1), now));
        assert!(is_due(&at(now - DAY), now));
        assert!(is_due(&at(now + 5), now), "the clock was set back");
    }

    #[test]
    fn the_offer_waits_for_the_welcome_sheet_and_the_tutorial() {
        let quiet = |name: &str, v: Value| {
            let mut p = ScriptProbes::new();
            p.set(name, v);
            is_quiet(&p)
        };
        assert!(quiet("x", json!({})));
        assert!(quiet(
            "welcome",
            json!({"open": false, "splash": false, "coach": null})
        ));
        assert!(!quiet("welcome", json!({"open": true})));
        assert!(!quiet("welcome", json!({"splash": true})));
        assert!(!quiet("welcome", json!({"coach": 0})));
        assert!(!quiet("tutorial", json!({"open": true})));
    }
}
