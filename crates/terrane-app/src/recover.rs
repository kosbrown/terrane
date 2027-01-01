//! After a graphics reset Terrane starts again by itself, with the work.
//!
//! egui cannot draw on a new device in the same window, so the program is started again in the
//! same process (`exec`, as after an update). [`leave`] saves the work, ends the core (a build
//! child gets its normal cancel) and starts the program with the hidden arguments of
//! [`AfterReset`]; [`resume`] opens the work in the new program. The undo history is lost.
//!
//! The hosts never drop their egui painter on this way: wgpu waits for the dead card there and
//! can panic a second time.
//!
//! [`RecoverPanel`] also offers the unsaved work of a run that ended without its normal end.
//!
//! Resets that follow each other within [`IN_A_ROW_S`] count: after the second the new run
//! calculates on the CPU, after the third Terrane does not start again.

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{Context, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{DEVICE_LOST_MESSAGE, policy_name};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot, ToastEvents};
use terrane_app_core::state::autosave;
use terrane_app_core::state::autosave::record::{left_over, stop_offering};
use terrane_core::eval::threads::ThreadSetting;
use terrane_ui_kit::theme::ThemeMode;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::toast::ToastEvent;

use crate::cli::{AfterReset, Args, LossPlace, SimulatedLoss};
use crate::update::{install::Restart, is_quiet};

/// A reset this many seconds after the one before it counts as the next in a row.
const IN_A_ROW_S: u64 = 600;
/// From this reset in a row on, the new run calculates on the CPU.
const CPU_FROM: u32 = 2;
/// At this reset in a row Terrane does not start again.
const STOP_AT: u32 = 3;
/// Longest time for the end of the core; a thread that waits for the dead card can hold it.
const END_WAIT: Duration = Duration::from_secs(5);

/// The pass in which the start looks for unsaved work (the windows of the start are known then).
const FIRST_PASS: u32 = 3;

const UNSAVED_WORK: &str = "Terrane found unsaved work from the last time.";
const RECOVER: &str = "Recover";
const RESET_ONCE: &str = "The graphics card was reset. Terrane started again with your work.";
const RESET_AGAIN: &str = "The graphics card was reset again. Terrane now calculates on the CPU.";

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The number of this reset in a row, at `now`. A clock that was set back counts as "just now".
fn count(before: &AfterReset, now: u64) -> u32 {
    let in_a_row = now.saturating_sub(before.at) < IN_A_ROW_S;
    if in_a_row { before.resets + 1 } else { 1 }
}

/// Whether this run calculates on the CPU because of the resets before it.
pub fn on_cpu(args: &Args) -> bool {
    args.after.resets >= CPU_FROM
}

/// What happens after a loss.
#[derive(Debug)]
enum Next {
    /// Start again with these arguments.
    Restart(Vec<OsString>),
    /// End with this message.
    Stop(String),
    /// The user has just quit.
    Quit,
}

/// How this process ends.
#[derive(Clone, Debug)]
enum End {
    /// Another program takes its place.
    Exec(Restart, Vec<OsString>),
    Exit(i32),
}

/// The display device is lost: save the work, end the core and start Terrane again. It ends this
/// process in all cases.
pub fn leave(mut core: AppCore, args: &Args, message: &str) -> ! {
    crate::log::warn(&format!("display device lost: {message}"));
    let next = catch_unwind(AssertUnwindSafe(|| {
        save_and_decide(&mut core, args, message)
    }))
    .unwrap_or_else(|_| Next::Stop(DEVICE_LOST_MESSAGE.into()));
    // the app knows this end and starts again: it is no lost run
    if let Some(d) = &mut core.app_mut().debug {
        d.end_clean();
    }
    let end = match next {
        Next::Restart(a) => End::Exec(this_program(), a),
        Next::Stop(text) => {
            crate::log::error(&text);
            End::Exit(1)
        }
        // also the Restart button after an update quits
        Next::Quit => {
            crate::update::take_restart().map_or(End::Exit(0), |new| End::Exec(new, Vec::new()))
        }
    };
    // Without this thread a core that does not end would hold the window forever.
    let late = end.clone();
    let _ = std::thread::Builder::new()
        .name("reset-restart".into())
        .spawn(move || {
            std::thread::sleep(END_WAIT);
            if matches!(late, End::Exit(_)) {
                // the exit handlers of the driver can wait for the dead card too
                std::process::abort();
            }
            finish(late);
        });
    let _ = catch_unwind(AssertUnwindSafe(|| drop(core)));
    finish(end)
}

fn finish(end: End) -> ! {
    use std::os::unix::process::CommandExt;
    let code = match end {
        End::Exec(program, arguments) => {
            let e = program.command().args(arguments).exec();
            crate::log::error(&format!("cannot start {}: {e}", program.program.display()));
            1
        }
        End::Exit(code) => code,
    };
    std::process::exit(code)
}

/// This program; the new one at its place when an update replaced the file.
fn this_program() -> Restart {
    let exe = std::env::current_exe().unwrap_or_else(|_| "terrane-app".into());
    let program = match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) if !exe.exists() => s.into(),
        _ => exe,
    };
    Restart {
        program,
        app_image: false,
    }
}

fn save_and_decide(core: &mut AppCore, args: &Args, message: &str) -> Next {
    if core.app().ui.quit {
        core.end_work(false);
        return Next::Quit;
    }
    let now = unix_now();
    let mut after = AfterReset {
        resets: count(&args.after, now),
        at: now,
        ..AfterReset::default()
    };
    // The document that is still being read is the one the user wants. Changes in the open one come
    // first: the question about them can still wait in the queue.
    if let Some(file) = core.app().opening().filter(|_| !core.app().doc.is_dirty()) {
        core.app_mut().autosave.discard();
        return decide(args, after, Some(file));
    }
    let saved = core.save_after_loss(message);
    let doc = &core.app().doc;
    after.project = doc.path.clone();
    after.unsaved = doc.is_dirty();
    match saved {
        Ok(work) => after.work = Some(work),
        // The next run can take unchanged work from the project file.
        Err(_) if !doc.is_dirty() => return decide(args, after, doc.path.clone()),
        Err(e) => {
            return Next::Stop(format!("{DEVICE_LOST_MESSAGE} The autosave failed: {e}."));
        }
    }
    decide(args, after, None)
}

/// Restart or stop, by the number of resets. `file`: the project to open instead of saved work.
fn decide(args: &Args, after: AfterReset, file: Option<PathBuf>) -> Next {
    let work = after.work.as_deref().or(file.as_deref());
    if after.resets >= STOP_AT {
        return Next::Stop(match work {
            Some(p) => format!(
                "The graphics card was reset three times. Your work is in {}.",
                p.display()
            ),
            None => DEVICE_LOST_MESSAGE.into(),
        });
    }
    // A script would start from its first line again, on a document that it has changed.
    let scripted = args.script.is_some() || args.record_frames.is_some();
    if scripted && args.screenshot.is_none() && args.dump_ui.is_none() {
        let saved = work.map(|p| format!(" Your work was saved to {}.", p.display()));
        return Next::Stop(format!(
            "{DEVICE_LOST_MESSAGE}{}",
            saved.unwrap_or_default()
        ));
    }
    Next::Restart(arguments(args, after, file))
}

/// The arguments of the new run: those of this run without its document, template and script.
/// Every flag is named here, so a new one cannot be forgotten.
fn arguments(args: &Args, after: AfterReset, file: Option<PathBuf>) -> Vec<OsString> {
    let Args {
        file: _,
        template: _,
        fixtures,
        script: _,
        exit_after_script: _,
        screenshot,
        window_size,
        ui_scale,
        theme,
        no_animations,
        fixed_dt: _,
        config_dir,
        preview_res,
        threads,
        compute,
        gpu_adapter,
        gpu_mem,
        gpu_allow_software,
        dump_ui,
        record_frames: _,
        log_json,
        debug,
        offscreen,
        frames,
        simulate_device_loss,
        simulate_crash: _,
        measure_frame_time,
        offer_work: _,
        after: _,
    } = args;
    let mut a = Line::default();
    a.flag("--fixtures", *fixtures);
    a.value("--screenshot", screenshot.as_ref());
    a.value(
        "--window-size",
        window_size.map(|[w, h]| format!("{w}x{h}")),
    );
    a.value("--ui-scale", ui_scale.map(|s| s.to_string()));
    a.value("--theme", theme.map(theme_name));
    a.flag("--no-animations", *no_animations);
    a.value("--config-dir", config_dir.as_ref());
    a.value("--preview-res", preview_res.map(|r| r.to_string()));
    a.value("--threads", threads.map(threads_name));
    a.value("--compute", compute.map(policy_name));
    a.value("--gpu-adapter", gpu_adapter.as_ref());
    a.value("--gpu-mem", gpu_mem.map(|b| b.to_string()));
    a.flag("--gpu-allow-software", *gpu_allow_software);
    a.value("--dump-ui", dump_ui.as_ref());
    a.flag("--log-json", *log_json);
    a.flag("--debug", *debug);
    a.flag("--offscreen", *offscreen);
    a.value("--frames", frames.map(|n| n.to_string()));
    // the loss that happened is the first one
    for l in simulate_device_loss.iter().skip(1) {
        a.value("--simulate-device-loss", Some(loss_text(*l)));
    }
    a.flag("--measure-frame-time", *measure_frame_time);

    a.value("--after-resets", Some(after.resets.to_string()));
    a.value("--reset-at", Some(after.at.to_string()));
    a.value("--reset-work", after.work);
    a.value("--reset-project", after.project.filter(|_| file.is_none()));
    a.flag("--reset-unsaved", after.unsaved);
    if let Some(f) = file {
        a.0.extend(["--".into(), f.into()]);
    }
    a.0
}

/// A command line in the making. `--name=value`, so a value can start with a dash.
#[derive(Default)]
struct Line(Vec<OsString>);

impl Line {
    fn flag(&mut self, name: &str, on: bool) {
        self.0.extend(on.then(|| name.into()));
    }

    fn value(&mut self, name: &str, value: Option<impl Into<OsString>>) {
        if let Some(v) = value {
            let mut s = OsString::from(format!("{name}="));
            s.push(v.into());
            self.0.push(s);
        }
    }
}

fn theme_name(m: ThemeMode) -> &'static str {
    match m {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
        ThemeMode::MatchSystem => "system",
    }
}

fn threads_name(t: ThreadSetting) -> String {
    match t {
        ThreadSetting::Count(n) => n.to_string(),
        ThreadSetting::Auto | ThreadSetting::Inherit => "auto".into(),
    }
}

fn loss_text(l: SimulatedLoss) -> String {
    let place = match l.place {
        LossPlace::Start => "",
        LossPlace::Panels => ":panels",
        LossPlace::Paint => ":paint",
    };
    format!("{}{place}", l.frames)
}

/// In the core's extensions: this run starts after a graphics reset.
struct Restarted(&'static str);

/// In the core's extensions: this start looks for unsaved work.
struct OfferWork;

/// Open the work that [`leave`] saved, in a core whose state is in place.
pub fn resume(core: &mut AppCore, args: &Args) {
    if args.after.resets == 0 {
        if args.offer_work || !crate::startup::is_automation(args) {
            core.extensions().insert(OfferWork);
        }
        return;
    }
    let text = if on_cpu(args) {
        RESET_AGAIN
    } else {
        RESET_ONCE
    };
    core.extensions().insert(Restarted(text));
    if let Some(work) = &args.after.work {
        open_work(core, work, args.after.project.clone(), args.after.unsaved);
    }
}

fn open_work(core: &mut AppCore, work: &Path, project: Option<PathBuf>, unsaved: bool) {
    match autosave::recover_after_restart(core.app_mut(), work, project, unsaved) {
        Ok(warnings) => {
            for w in warnings {
                core.toasts().push(Status::Warning, w);
            }
        }
        Err(e) => {
            crate::log::error(&e);
            // the file stays, and this toast names it
            core.extensions().remove::<Restarted>();
            core.toasts().push(Status::Error, e);
        }
    }
}

/// Shows the toast after a graphics reset, and offers unsaved work at the start. It has no face
/// of its own.
#[derive(Default)]
pub struct RecoverPanel {
    passes: u32,
    /// The toast with the offer, and the autosave.
    offer: Option<(u64, PathBuf)>,
}

impl RecoverPanel {
    /// The offer waits until the windows of the start have closed.
    fn offer_at_start(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        if cx.ext.get::<OfferWork>().is_none() {
            return;
        }
        self.passes = self.passes.saturating_add(1);
        if self.passes < FIRST_PASS {
            ctx.request_repaint();
            return;
        }
        if !cx.ext.get::<ScriptProbes>().is_some_and(is_quiet) {
            return;
        }
        cx.ext.remove::<OfferWork>();
        if let Some(r) = cx.app.autosave.dir().and_then(|d| left_over(&d)) {
            let actions = vec![RECOVER.into()];
            let id = cx
                .toasts
                .push_actions(Status::Info, UNSAVED_WORK, actions, None);
            self.offer = Some((id, r.autosave));
        }
    }

    fn take_answer(&mut self, cx: &mut AppCtx<'_>) {
        let Some((id, _)) = &self.offer else { return };
        let mut events = cx.ext.get::<ToastEvents>().into_iter().flat_map(|e| &e.0);
        let recover = events.find_map(|e| match e {
            ToastEvent::Action(i, _) => (i == id).then_some(true),
            ToastEvent::Closed(i) | ToastEvent::Expired(i) => (i == id).then_some(false),
        });
        let Some(recover) = recover else { return };
        let Some((_, work)) = self.offer.take() else {
            return;
        };
        if recover {
            cx.app.queue(Action::Recover(work));
        } else if let Some(dir) = cx.app.autosave.dir() {
            stop_offering(&dir, &work);
        }
    }
}

impl Panel for RecoverPanel {
    fn id(&self) -> PanelId {
        PanelId("recover")
    }
    fn title(&self) -> &str {
        "Recover"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        if let Some(Restarted(text)) = cx.ext.remove::<Restarted>() {
            // it stays until the user has seen it: a reset can come while nobody is there
            cx.toasts
                .push_actions(Status::Warning, text, Vec::new(), None);
        }
        self.take_answer(cx);
        self.offer_at_start(ctx, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use terrane_app_core::action::Action;
    use terrane_app_core::ctx::HostInfo;
    use terrane_app_core::state::autosave::Autosaver;

    fn args(line: &[&str]) -> Args {
        Args::try_parse_from(["terrane-app"].iter().chain(line)).expect("arguments")
    }

    #[test]
    fn resets_count_only_within_ten_minutes() {
        let before = |resets, at| AfterReset {
            resets,
            at,
            ..AfterReset::default()
        };
        assert_eq!(count(&AfterReset::default(), 1_000_000), 1);
        assert_eq!(count(&before(1, 1000), 1599), 2);
        assert_eq!(count(&before(1, 1000), 1600), 1);
        assert_eq!(count(&before(2, 1000), 1001), 3);
        assert_eq!(count(&before(2, 1000), 900), 3, "the clock was set back");
    }

    #[test]
    fn the_new_run_has_the_settings_of_this_one() {
        let settings = [
            "--fixtures",
            "--window-size=900x700",
            "--ui-scale=1.5",
            "--theme=light",
            "--no-animations",
            "--config-dir=/a b",
            "--threads=3",
            "--compute=gpu",
            "--debug",
        ];
        let mut line = settings.to_vec();
        line.extend(["--template", "Blank", "--simulate-device-loss=1,7:paint"]);
        let after = AfterReset {
            resets: 2,
            at: 5,
            work: Some("/-w.terrane".into()),
            project: Some("-p.terrane".into()),
            unsaved: true,
        };
        let new = arguments(&args(&line), after.clone(), None);
        let new: Vec<&str> = new.iter().filter_map(|a| a.to_str()).collect();
        assert_eq!(new[..settings.len()], settings);
        let parsed = args(&new);
        assert_eq!((parsed.after, parsed.template), (after, None));
        assert_eq!(parsed.simulate_device_loss.len(), 1);

        let file = Some(PathBuf::from("-x.terrane"));
        let new = arguments(&args(&[]), AfterReset::default(), file.clone());
        let new: Vec<&str> = new.iter().filter_map(|a| a.to_str()).collect();
        assert_eq!(args(&new).file, file);
    }

    /// Another file waits in the queue, and the question about the changes was not asked yet.
    #[test]
    fn changes_are_saved_when_another_file_is_about_to_open() {
        let dir = tempfile::tempdir().expect("tmp");
        for dirty in [true, false] {
            let mut core = AppCore::new(Vec::new(), HostInfo::default());
            let app = core.app_mut();
            app.autosave = Autosaver::new(Some(dir.path().into()), 60);
            app.queue(Action::Open("other.terrane".into()));
            if dirty {
                app.doc.mark_dirty();
            }
            let Next::Restart(new) = save_and_decide(&mut core, &args(&[]), "lost") else {
                panic!("a restart");
            };
            let new = args(&new.iter().filter_map(|a| a.to_str()).collect::<Vec<_>>());
            assert_eq!(new.after.work.is_some(), dirty);
            assert_eq!(new.file.is_none(), dirty);
            drop(core);
            // with changes: the work is only read, not taken, by this look
            assert_eq!(autosave::record::left_over(dir.path()).is_some(), dirty);
            if dirty {
                stop_offering(dir.path(), &new.after.work.expect("work"));
            }
        }
    }

    /// A script without an output would run again on the document that it has changed.
    #[test]
    fn a_script_is_not_run_again() {
        let next = decide(
            &args(&["--script=a.jsonl"]),
            AfterReset {
                resets: 1,
                ..AfterReset::default()
            },
            None,
        );
        assert!(matches!(next, Next::Stop(_)), "{next:?}");
    }
}
