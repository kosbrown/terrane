//! The Build tab's state and its per-frame work (plan 5 "Build tab", 2.9, 2.10).
//!
//! [`BuildState`] lives in the panels' shared `Extensions`, so the panel (which works every
//! frame, drawn or not) and the inspector's Build tab (drawn only when shown) use one value.
//! Each frame [`BuildState::tick`]:
//!
//! - follows the toolbar's profile pop-up (`BuildProfileChoice`);
//! - takes the forwarded actions Build (Ctrl+B), Cancel build (Ctrl+.), Plan and Open folder;
//! - polls the plan and build children ([`crate::child::ChildRun`]) and folds their output into
//!   [`PlanSummary`] and [`BuildProgress`];
//! - re-plans a while after the profile or the document changed, when the tab is shown;
//! - starts a build in two steps: first the app stops its preview and its cards and gives its
//!   memory back ([`crate::room`]), then the child starts with what is free;
//! - while a build runs: keeps the app's limits on (`EngineBridge::set_build_running`: no
//!   preview, cache 1 GiB, GPU pool 256 MiB), samples the resident memory of
//!   the app and the child, and the longest gap between two frames (the app stays responsive);
//! - publishes `/panels/build` for scripts.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::debug::build_report::Recorder;
use terrane_app_core::debug::last_run::{BuildEnd, BuildNow, signal_word};
use terrane_app_core::debug::show_folder;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::file_browser::{FileBrowser, home_dir};
use terrane_app_core::image_size::{self, ProfileWidth};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::panel::Extensions;
use terrane_app_core::state::AppState;
use terrane_core::build::export::{DEFAULT_NAME, OUTPUT_TAG};
use terrane_core::build::profile::{BuildProfile, DEFAULT_OUT_DIR, ProfileCompute};
use terrane_core::eval::budget::default_limit;
use terrane_core::eval::heap::give_back_free_blocks;
use terrane_core::eval::threads::available_cores;
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::image_size::{ImageSize, stored_width};
use terrane_core::params::ParamValue;
use terrane_panel_sidebar::toolbar::{BuildProfileChoice, PROFILES};
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::image_size_field::take_left_behind;

use crate::PANEL_ID;
use crate::child::{ChildEvent, ChildRun, ChildSpec, PROFILE_FILE};
use crate::editor::{ProfileEditor, budget_text, region_fractions, saved_profiles};
use crate::launch::{
    AppFacts, ChildMode, ChildSettings, child_args, child_budget, find_cli, resolve_out_dir,
};
use crate::memory::{RssPeaks, rss_of};
use crate::progress::{BuildProgress, Outcome, PlanSummary, SmallerSize};
use crate::report::{self, ReportPart};
use crate::room::{MemoryReader, ROOM_TIME, Room, app_memory};
use crate::variants::{VariantProgress, Variants};

/// Wait after the last change before the estimate is planned again.
pub const PLAN_DEBOUNCE: Duration = Duration::from_millis(800);
/// The tab counts as shown for this long after it was last drawn.
pub const TAB_SHOWN_FOR: Duration = Duration::from_millis(500);
/// Interval of the memory samples while a build runs.
pub const RSS_INTERVAL: Duration = Duration::from_millis(250);
/// Frames are asked for at least this often while a child runs (progress, cancel).
pub const REPAINT_WHILE_RUNNING: Duration = Duration::from_millis(200);
/// The same while a build waits for its room.
const REPAINT_WHILE_STARTING: Duration = Duration::from_millis(30);
/// Log lines kept (the newest).
pub const LOG_LINES: usize = 400;
/// Folder under the system's temporary folder for the document snapshots.
pub const SNAPSHOT_DIR: &str = "terrane-build";

/// The command's flag that continues a cancelled build from its journal.
pub const RESUME_FLAG: &str = "--resume";
/// The command's flag that leaves out the checks of the free memory and disk before the start.
pub const FORCE_FLAG: &str = "--force";
/// The Output node's parameter with the base name of its files.
const OUTPUT_NAME_PARAM: &str = "name";

/// The tag of the output folder's file question.
const OUT_DIR_TAG: &str = "build.out_dir";

/// Exit code of the command when a check before the start refused the build.
const EXIT_REFUSED: i32 = 3;

/// How a build child starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Launch {
    /// A new build (an earlier journal in the output folder is removed by the command).
    Fresh,
    /// Continue the journal of a cancelled or stopped build.
    Resume,
    /// The same without the checks of the free memory and disk before the start. The build
    /// still stops when the computer runs out of memory.
    ForceResume,
}

impl Launch {
    fn resumes(self) -> bool {
        self != Self::Fresh
    }

    /// The flags of the command.
    fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Fresh => &[],
            Self::Resume => &[RESUME_FLAG],
            Self::ForceResume => &[RESUME_FLAG, FORCE_FLAG],
        }
    }

    /// For the report.
    fn word(self) -> &'static str {
        match self {
            Self::Fresh => "Build",
            Self::Resume => "Resume",
            Self::ForceResume => "Force resume",
        }
    }
}

/// A child that can start: only the memory for it is not known yet.
struct Prepared {
    mode: ChildMode,
    facts: AppFacts,
    profile: BuildProfile,
    /// The document snapshot.
    project: PathBuf,
    /// The arguments after the usual ones.
    extra: Vec<OsString>,
    spec: ChildSpec,
}

impl Prepared {
    /// Start the child while the app holds `app_rss` bytes. Returns its threads too. `report`
    /// makes the report of a build.
    fn start(
        mut self,
        app_rss: u64,
        report: impl FnOnce(&BuildProfile, &ChildSettings) -> Option<Arc<Recorder>>,
    ) -> Result<(ChildRun, u32), String> {
        self.facts.app_rss = app_rss;
        let p = &self.profile;
        let inherit = p.compute == ProfileCompute::Inherit;
        let settings = ChildSettings::resolve(&self.facts, p.threads, inherit, p.mem_budget);
        let report = report(p, &settings);
        let spec = &mut self.spec;
        spec.report = report;
        spec.args = child_args(
            self.mode,
            &self.project,
            &spec.profile_path,
            &spec.out_dir,
            &settings,
        );
        spec.args.append(&mut self.extra);
        Ok((ChildRun::start(self.spec)?, settings.threads))
    }
}

/// A build that waits until the app has made room for it.
struct Starting {
    room: Room,
    child: Prepared,
    how: Launch,
}

/// The estimate shown in the tab.
#[derive(Default)]
pub enum PlanState {
    /// Nothing planned yet.
    #[default]
    None,
    Running(ChildRun, Vec<String>, Vec<String>),
    Ready(PlanSummary, Vec<String>),
    Failed(String),
}

/// One build started from the app.
pub struct BuildRun {
    pub run: ChildRun,
    pub progress: BuildProgress,
    /// The variant that runs (seed variants, HL15).
    pub variant: VariantProgress,
    pub out_dir: PathBuf,
    pub threads: u32,
    /// Pixels across the world.
    pub res: u32,
    pub log: Vec<String>,
    pub files_found: Option<Vec<(String, bool)>>,
    pub manifest_complete: Option<bool>,
    pub exit_code: Option<i32>,
    /// Started with Resume.
    pub resumed: bool,
    /// The signal that ended the child.
    pub signal: Option<i32>,
    pub rss: RssPeaks,
    /// The report of this build.
    pub report: Arc<Recorder>,
    /// Longest time between two frames while the child ran.
    pub max_frame_gap: Duration,
    pub elapsed_s: f64,
}

impl BuildRun {
    /// Whether the child still runs.
    pub fn running(&self) -> bool {
        !self.run.finished()
    }

    /// For the debug report: the child ended and gave no result (a signal, or a code that the
    /// command does not use), and the user did not cancel it. A child that did not start is not
    /// lost: its message says why.
    fn lost(&self) -> Option<BuildEnd> {
        let known = self.exit_code.is_some_and(|c| (0..=3).contains(&c));
        let started = self.run.pid().is_some();
        let lost = started && !self.running() && !known && !self.run.cancel_sent();
        lost.then(|| BuildEnd {
            signal: self.signal,
            code: self.exit_code,
            report: self.report.report(),
        })
    }

    /// What the state file of debug mode says about the build.
    fn now(&self) -> BuildNow {
        BuildNow {
            pid: self.run.pid(),
            res: self.res,
            phase: self.progress.phase.clone(),
            done: self.progress.done,
            total: self.progress.total,
        }
    }

    /// Whether the run ended early with its journal kept (cancelled, stopped, or ended by an
    /// error or by the system after the tiles were started), so a resume can continue it (plan
    /// 2.5 "Journal and resume"). A resume that the command refused (too
    /// little free memory or disk) did not touch the journal: the user can try again.
    pub fn resumable(&self) -> bool {
        let refused = self.resumed && self.exit_code == Some(EXIT_REFUSED);
        !self.running()
            && match self.progress.outcome {
                Some(Outcome::Cancelled | Outcome::Stopped(_)) => true,
                Some(Outcome::Failed(_)) => refused || self.progress.sweeping(),
                _ => false,
            }
    }
}

/// The Build tab's state (one per window, in `Extensions`).
#[derive(Default)]
pub struct BuildState {
    pub editor: ProfileEditor,
    /// Seed variants of the next build (HL15).
    pub variants: Variants,
    pub plan: PlanState,
    pub build: Option<BuildRun>,
    /// The next build, before its child starts.
    starting: Option<Starting>,
    /// Reads the memory of the app before a build.
    memory: Option<MemoryReader>,
    /// The part "Build report" of the tab.
    pub(crate) report: ReportPart,
    /// Builds started in this session.
    pub builds_started: u64,
    /// The toolbar's profile choice seen last.
    seen_choice: Option<usize>,
    /// The names of the profile pop-up seen last (they change with the document's saved ones).
    seen_names: Vec<String>,
    /// What the estimate was planned for: (document revision, profile).
    planned_for: Option<(u64, BuildProfile)>,
    /// When the inputs of the estimate last changed.
    changed_at: Option<Instant>,
    pub(crate) tab_drawn_at: Option<Instant>,
    /// A drag on an image size field is open (one undo step until the release).
    pub(crate) size_drag: bool,
    last_frame: Option<Instant>,
    last_rss: Option<Instant>,
    /// A resume was asked for (the tab's buttons); taken by the next tick.
    resume_requested: Option<Launch>,
    /// A build was started: the tab goes to its top, where the progress is.
    pub(crate) show_run: bool,
    /// A message for the tab (a refusal or a start failure).
    pub message: Option<(Status, String)>,
    /// The `terrane` command, looked up once.
    cli: Option<Option<PathBuf>>,
}

impl BuildState {
    /// The per-frame work (see the module documentation).
    pub fn tick(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        self.follow_toolbar(cx);
        self.follow_saved_profiles(cx);
        if let Some((before, new)) = take_left_behind(ctx) {
            let before = ImageSize::new(before[0], before[1]);
            if let Some(tx) = image_size::set_field(&cx.app.doc.project, before, new, false) {
                cx.app.queue(Action::Apply(tx));
            }
        }
        self.follow_image_size(cx);
        self.take_actions(cx);
        self.take_out_dir_choice(cx);
        if !click_pending(ctx) {
            self.poll_plan();
            self.poll_starting(cx);
            self.poll_build(cx);
        }
        self.maybe_replan(cx);
        self.report.tick(ctx, cx);
        let busy = self.build.as_ref().is_some_and(BuildRun::running)
            || matches!(self.plan, PlanState::Running(..));
        if self.starting.is_some() {
            ctx.request_repaint_after(REPAINT_WHILE_STARTING);
        } else if busy {
            ctx.request_repaint_after(REPAINT_WHILE_RUNNING);
        }
        let probe = self.probe(cx.app);
        cx.ext
            .get_or_default::<terrane_app_core::automation::probes::ScriptProbes>()
            .set(PANEL_ID.as_str(), probe);
    }

    /// The `terrane` command, if found.
    pub fn cli(&mut self) -> Option<PathBuf> {
        self.cli.get_or_insert_with(find_cli).clone()
    }

    /// Use `cli` as the `terrane` command (`None`: there is none) instead of looking it up.
    pub fn set_cli(&mut self, cli: Option<PathBuf>) {
        self.cli = Some(cli);
    }

    /// Read the memory of the app with `read` before a build (tests).
    pub fn set_memory_reader(&mut self, read: MemoryReader) {
        self.memory = Some(read);
    }

    /// Whether the estimate is for the edited profile and the document as it is now.
    pub fn plan_is_current(&self, revision: u64) -> bool {
        self.planned_for
            .as_ref()
            .is_some_and(|(r, p)| *r == revision && *p == self.editor.profile)
    }

    /// Whether the app makes room for a build that starts then.
    pub fn starting(&self) -> bool {
        self.starting.is_some()
    }

    /// Whether a build child runs or is about to start.
    pub fn building(&self) -> bool {
        self.starting() || self.build.as_ref().is_some_and(BuildRun::running)
    }

    /// Load entry `index` of the profile pop-up.
    pub fn select_profile(&mut self, app: &AppState, index: usize) {
        let saved = saved_profiles(&app.doc.project.settings);
        self.editor.load(&saved, index, app.prefs.perf.low_priority);
    }

    /// The tab's profile pop-up picked entry `index`: load it and, when the toolbar lists a
    /// profile of that name (the built-in ones), show it there too, so the toolbar never names
    /// another profile than the one Build uses.
    pub fn pick_profile(&mut self, app: &AppState, ext: &mut Extensions, index: usize) {
        self.select_profile(app, index);
        if let Some(i) = PROFILES.iter().position(|n| *n == self.editor.profile.name) {
            *ext.get_or_default::<BuildProfileChoice>() = BuildProfileChoice(i);
            self.seen_choice = Some(i);
        }
    }

    /// Start a build with the edited profile (refused with a message when it cannot start).
    /// A fresh build removes the journal of an earlier unfinished build in the output folder.
    pub fn start_build(&mut self, cx: &mut AppCtx<'_>) {
        self.launch(cx, Launch::Fresh);
    }

    /// Whether the last build of this session can be resumed: it was cancelled or stopped, no
    /// build runs and the edited profile still writes into its output folder.
    pub fn can_resume(&self, app: &AppState) -> bool {
        !self.starting()
            && self
                .build
                .as_ref()
                .is_some_and(|b| b.resumable() && b.out_dir == self.out_dir(app))
    }

    /// Ask for [`Self::resume_build`] on the next frame (the tab's Resume button).
    pub fn request_resume(&mut self) {
        self.resume_requested = Some(Launch::Resume);
    }

    /// The same for the tab's Force resume button: the command does not check the free memory
    /// and disk before the start.
    pub fn request_force_resume(&mut self) {
        self.resume_requested = Some(Launch::ForceResume);
    }

    /// Continue the last cancelled or stopped build (`terrane build --resume`): the finished
    /// tiles in its journal are kept. The command refuses when the document or the profile
    /// changed since (another build key).
    pub fn resume_build(&mut self, cx: &mut AppCtx<'_>) {
        self.resume(cx, Launch::Resume);
    }

    fn resume(&mut self, cx: &mut AppCtx<'_>, how: Launch) {
        if !self.can_resume(cx.app) {
            let msg = "There is no cancelled build in this output folder to resume.".to_string();
            cx.app.toast(Status::Warning, msg.clone());
            self.message = Some((Status::Warning, msg));
            return;
        }
        self.launch(cx, how);
    }

    fn launch(&mut self, cx: &mut AppCtx<'_>, how: Launch) {
        self.show_run = true;
        cx.app.ui.inspector_visible = true;
        cx.app.ui.inspector_tab = "build";
        match self.begin(cx, how) {
            Ok(starting) => {
                self.starting = Some(starting);
                self.message = None;
            }
            Err(msg) => self.refuse(cx, msg),
        }
    }

    /// Cancel the running build, or the one that is about to start: then the last build of this
    /// session stays as it is.
    pub fn cancel_build(&mut self, cx: &mut AppCtx<'_>) {
        if self.starting.take().is_some() {
            cx.app.bridge.set_build_running(false);
            cx.app
                .toast(Status::Warning, "Build cancelled.".to_string());
        } else if let Some(b) = self.build.as_mut().filter(|b| b.running()) {
            b.run.cancel();
        }
    }

    /// Plan the edited profile now (the estimate).
    pub fn start_plan(&mut self, cx: &mut AppCtx<'_>) {
        let revision = cx.app.doc.revision();
        self.planned_for = Some((revision, self.editor.profile.clone()));
        self.changed_at = None;
        let plan = self.prepare(cx, ChildMode::Plan, Launch::Fresh);
        self.plan = match plan.and_then(|p| p.start(rss_of("self").unwrap_or(0), |_, _| None)) {
            Ok((run, _)) => PlanState::Running(run, Vec::new(), Vec::new()),
            Err(msg) => PlanState::Failed(msg),
        };
    }

    /// Open the output folder of the last build (or of the edited profile) in the file manager.
    pub fn open_folder(&mut self, cx: &mut AppCtx<'_>) {
        let dir = match &self.build {
            Some(b) => b.out_dir.clone(),
            None => self.out_dir(cx.app),
        };
        if !dir.is_dir() {
            cx.app.toast(
                Status::Warning,
                format!("{} does not exist yet. Build first.", dir.display()),
            );
            return;
        }
        show_folder(Path::new("xdg-open"), &dir);
    }

    /// Ask for the folder that holds the build's output folder.
    pub fn choose_out_dir(&self, cx: &mut AppCtx<'_>) {
        let out_dir = self.out_dir(cx.app);
        // the output folder itself is one level down (see `out_dir_in`) and may not exist yet
        let start = out_dir.ancestors().skip(1).find(|p| p.is_dir());
        let start = start.unwrap_or(Path::new("/"));
        cx.open_file_browser(
            OUT_DIR_TAG,
            FileBrowser::choose_folder(start).with_title("Build: choose a folder"),
        );
    }

    fn take_out_dir_choice(&mut self, cx: &mut AppCtx<'_>) {
        let Some(folder) = cx.take_file_path(OUT_DIR_TAG) else {
            return;
        };
        let template = out_dir_in(&folder, &self.editor.profile.out_dir);
        if template != self.editor.profile.out_dir {
            self.editor.profile.out_dir = template;
        }
    }

    /// The output folder of the edited profile.
    pub fn out_dir(&self, app: &AppState) -> PathBuf {
        let filled = self.editor.profile.out_dir_for(app.doc.name());
        let home = home_dir().unwrap_or_else(std::env::temp_dir);
        resolve_out_dir(&filled, app.doc.path.as_deref(), &home)
    }

    /// The Output nodes of the document in graph order, each labelled with the base name of
    /// its files (see [`output_labels`]).
    pub fn output_nodes(app: &AppState) -> Vec<OutputEntry> {
        let reg = app.registry();
        let outputs: Vec<(NodeId, String)> = app
            .doc
            .project
            .graph
            .nodes
            .iter()
            .filter(|(_, n)| !n.bypass)
            .filter(|(_, n)| {
                reg.spec(&n.type_id)
                    .is_some_and(|spec| spec.tags.contains(&OUTPUT_TAG))
            })
            .map(|(id, n)| (*id, output_file_name(n).to_string()))
            .collect();
        output_labels(outputs)
    }

    fn follow_toolbar(&mut self, cx: &mut AppCtx<'_>) {
        let choice = cx.ext.get_or_default::<BuildProfileChoice>().0;
        // the first frame loads the toolbar's profile with the app's preferences
        if self.seen_choice != Some(choice) {
            self.select_profile(cx.app, choice);
            // only a choice of the user changes the document, not the first frame
            if self.seen_choice.is_some() {
                self.keep_picked_width(cx.app);
            }
        }
        self.seen_choice = Some(choice);
    }

    /// Use a size with which the build fits into the memory (one undo step for the image).
    pub fn use_smaller(&mut self, app: &mut AppState, size: SmallerSize) {
        match size {
            SmallerSize::Image(width) => {
                let world = &app.doc.project.world;
                let width = ImageSize::nearest(world, width).map_or(width, |s| s.width);
                if let Err(e) = app.commit(image_size::set_width(width)) {
                    app.toast(Status::Error, e.to_string());
                    return;
                }
            }
            SmallerSize::Context(px) => self.editor.profile.context_res = px,
        }
        // The refused build is of no use any more.
        if !self.building() {
            self.build = None;
        }
    }

    /// The user picked a profile: a project that has its own image size takes the width of the
    /// profile, as from the menu of presets (one undo step). When the height for this width is
    /// outside the limits, the width is the nearest one that is possible with the shape. A project
    /// without an image size stays as it is.
    pub fn keep_picked_width(&self, app: &mut AppState) {
        let Some(stored) = stored_width(&app.doc.project.settings) else {
            return;
        };
        let world = &app.doc.project.world;
        let width = ImageSize::nearest(world, self.editor.profile.res).map_or(stored, |s| s.width);
        if width != stored
            && let Err(e) = app.commit(image_size::set_width(width))
        {
            app.toast(Status::Error, e.to_string());
        }
    }

    /// The build has the image width of the document, and the other panels show the width that a
    /// document without one builds with.
    fn follow_image_size(&mut self, cx: &mut AppCtx<'_>) {
        let settings = &cx.app.doc.project.settings;
        self.editor
            .follow_width(&saved_profiles(settings), stored_width(settings));
        self.editor.follow_world(&cx.app.doc.project.world);
        *cx.ext.get_or_default::<ProfileWidth>() = ProfileWidth(self.editor.profile.res);
    }

    /// The document's saved profiles changed (another document, or an undone save): keep the
    /// edited saved profile selected by its name, or go back to the toolbar's profile when the
    /// document has no profile of that name. Without this the pop-up's index would point at
    /// another profile (a missing entry was shown as the last built-in one, Region x4).
    fn follow_saved_profiles(&mut self, cx: &mut AppCtx<'_>) {
        let saved = saved_profiles(&cx.app.doc.project.settings);
        let names = ProfileEditor::names(&saved);
        if names == self.seen_names {
            return;
        }
        self.seen_names = names;
        if self.editor.selected < BuildProfile::built_in().len() {
            return;
        }
        match self
            .seen_names
            .iter()
            .position(|n| *n == self.editor.profile.name)
        {
            Some(i) => self.editor.selected = i,
            None => {
                let choice = cx.ext.get_or_default::<BuildProfileChoice>().0;
                self.select_profile(cx.app, choice);
            }
        }
    }

    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        if let Some(how) = self.resume_requested.take() {
            self.resume(cx, how);
        }
        for a in cx.app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::Build => self.start_build(cx),
                Action::CancelBuild => self.cancel_build(cx),
                Action::BuildPlan => self.start_plan(cx),
                Action::OpenBuildFolder => self.open_folder(cx),
                _ => {}
            }
        }
    }

    /// Stop the other work of the app and make room in the memory; the build child starts when
    /// that is done ([`Self::poll_starting`]).
    fn begin(&mut self, cx: &mut AppCtx<'_>, how: Launch) -> Result<Starting, String> {
        if self.building() {
            return Err("A build is already running.".into());
        }
        let problems = self.editor.profile.problems();
        if !problems.is_empty() {
            return Err(problems.join(" "));
        }
        if Self::output_nodes(cx.app).is_empty() {
            return Err("The document has no Output node. Add one to choose what to build.".into());
        }
        let child = self.prepare(cx, ChildMode::Build, how)?;
        cx.app.bridge.set_build_running(true);
        let check = cx.app.debug.as_ref().map(|d| d.check.clone());
        if let Some(c) = &check {
            c.cancel();
        }
        let work = Arc::new(cx.app.bridge.app_work());
        let cache = work.clone();
        let room = Room::start(
            move || work.busy() || check.as_ref().is_some_and(|c| c.is_running()),
            move || {
                cache.shrink_cache();
                give_back_free_blocks();
            },
            self.memory.get_or_insert_with(app_memory).clone(),
            ROOM_TIME,
        );
        match room {
            Ok(room) => Ok(Starting { room, child, how }),
            Err(e) => {
                cx.app.bridge.set_build_running(false);
                Err(e)
            }
        }
    }

    /// Start the build child when the room for it is made.
    fn poll_starting(&mut self, cx: &mut AppCtx<'_>) {
        let Some(app_rss) = self.starting.as_ref().and_then(|s| s.room.ready()) else {
            return;
        };
        let Some(Starting { child, how, .. }) = self.starting.take() else {
            return;
        };
        cx.app.bridge.keep_cache_small();
        let (out_dir, res) = (child.spec.out_dir.clone(), child.profile.res);
        let variants = self.variants.count;
        let mut report = None;
        let started = child.start(app_rss, |profile, settings| {
            let r = report::recorder(cx, profile, settings, how.word(), variants, &out_dir);
            report = Some(r.clone());
            Some(r)
        });
        match (started, report) {
            (Ok((run, threads)), Some(report)) => {
                self.builds_started += 1;
                self.build = Some(BuildRun {
                    run,
                    progress: BuildProgress::default(),
                    variant: VariantProgress::default(),
                    out_dir,
                    threads,
                    res,
                    log: Vec::new(),
                    files_found: None,
                    manifest_complete: None,
                    exit_code: None,
                    resumed: how.resumes(),
                    signal: None,
                    rss: RssPeaks::new(default_limit()),
                    report,
                    max_frame_gap: Duration::ZERO,
                    elapsed_s: 0.0,
                });
            }
            (started, _) => {
                cx.app.bridge.set_build_running(false);
                self.refuse(cx, started.err().unwrap_or_default());
            }
        }
    }

    /// The build does not start: say why.
    fn refuse(&mut self, cx: &mut AppCtx<'_>, msg: String) {
        cx.app.toast(Status::Error, msg.clone());
        self.message = Some((Status::Error, msg));
    }

    /// Everything that a plan or build child needs, as the document and the profile are now.
    fn prepare(
        &mut self,
        cx: &mut AppCtx<'_>,
        mode: ChildMode,
        how: Launch,
    ) -> Result<Prepared, String> {
        let program = self.cli().ok_or_else(|| {
            format!(
                "The terrane command was not found next to the app. Set {} to its path.",
                crate::launch::CLI_ENV
            )
        })?;
        let profile = self.editor.profile.clone();
        let profile_json = serde_json::to_string_pretty(&profile)
            .map_err(|e| format!("The build profile could not be written: {e}"))?;
        let dir = snapshot_dir(mode);
        let project = dir.join(format!("{}.terrane", file_stem(cx.app.doc.name())));
        let snapshot = cx
            .app
            .doc
            .project
            .save_job(project.clone())
            .map_err(|e| format!("The document could not be prepared for the build: {e}"))?;
        let mut extra = Vec::new();
        if mode == ChildMode::Build {
            extra.extend(self.variants.args());
            extra.extend(how.flags().iter().map(|f| (*f).into()));
        }
        Ok(Prepared {
            mode,
            facts: app_facts(cx),
            profile,
            project,
            extra,
            spec: ChildSpec {
                program,
                args: Vec::new(),
                snapshot,
                profile_path: dir.join(PROFILE_FILE),
                profile_json,
                out_dir: self.out_dir(cx.app),
                report: None,
            },
        })
    }

    fn poll_plan(&mut self) {
        let PlanState::Running(run, lines, log) = &mut self.plan else {
            return;
        };
        let mut exited = None;
        for e in run.poll() {
            match e {
                ChildEvent::Line(l) => lines.push(l),
                ChildEvent::Log(l) => log.push(l),
                ChildEvent::Exited { code, .. } => exited = Some(code),
                ChildEvent::Failed(m) => {
                    self.plan = PlanState::Failed(m);
                    return;
                }
                ChildEvent::Started(_) | ChildEvent::Files(_) | ChildEvent::Signal(_) => {}
            }
        }
        let Some(code) = exited else { return };
        let text = lines.join("\n");
        let parsed = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| PlanSummary::from_json(&v));
        self.plan = match (code, parsed) {
            (Some(0), Some(summary)) => PlanState::Ready(summary, std::mem::take(log)),
            _ => PlanState::Failed(last_reason(log, &text)),
        };
    }

    fn tab_shown(&self) -> bool {
        self.tab_drawn_at
            .is_some_and(|t| t.elapsed() < TAB_SHOWN_FOR)
    }

    fn poll_build(&mut self, cx: &mut AppCtx<'_>) {
        let shown = self.tab_shown();
        let Some(b) = self.build.as_mut() else { return };
        if !b.running() {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last_frame {
            b.max_frame_gap = b.max_frame_gap.max(now - last);
        }
        self.last_frame = Some(now);
        for e in b.run.poll() {
            apply_event(b, e);
        }
        b.elapsed_s = b.run.elapsed_s();
        // Without a fraction the line of the viewport moves, so the user sees that it works.
        if b.progress.fraction() > 0.0 {
            cx.app.bridge.set_build_fraction(b.progress.fraction());
        }
        cx.app.bridge.set_build_nodes(&b.progress.nodes);
        if let Some(d) = &mut cx.app.debug {
            if b.running() {
                d.build_now(Some(b.now()));
            } else {
                if let Some(end) = b.lost() {
                    d.build_ended(&end);
                }
                d.build_now(None);
            }
        }
        let sampled = self.last_rss.is_none_or(|t| now - t >= RSS_INTERVAL);
        if sampled {
            self.last_rss = Some(now);
            b.rss.sample(
                rss_of("self"),
                b.run.pid().and_then(|p| rss_of(&p.to_string())),
            );
        }
        if !b.running() {
            self.report.forget();
            self.last_frame = None;
            cx.app.bridge.set_build_running(false);
            let (status, text) = outcome_toast(b);
            // the tab says the same, and the message would hide the report
            let complete = b.progress.outcome == Some(Outcome::Complete);
            if complete || !shown {
                cx.app.toast(status, text);
            }
        }
    }

    fn maybe_replan(&mut self, cx: &mut AppCtx<'_>) {
        if !self.tab_shown() || self.building() || matches!(self.plan, PlanState::Running(..)) {
            return;
        }
        let key = (cx.app.doc.revision(), self.editor.profile.clone());
        if self.planned_for.as_ref() == Some(&key) {
            self.changed_at = None;
            return;
        }
        let since = *self.changed_at.get_or_insert_with(Instant::now);
        if since.elapsed() >= PLAN_DEBOUNCE {
            self.start_plan(cx);
        }
    }

    /// The `/panels/build` probe.
    fn probe(&self, app: &AppState) -> Value {
        let p = &self.editor.profile;
        let auto_budget = auto_mem_budget();
        let outputs = Self::output_nodes(app);
        let size = image_size::shown(&app.doc.project, ProfileWidth(p.res));
        let region = p
            .region
            .map(|r| region_fractions(&app.doc.project.world.rect, &r));
        json!({
            "state": match &self.build {
                _ if self.starting() => "starting",
                Some(b) if b.running() => "running",
                Some(_) => "finished",
                None => "idle",
            },
            "profile": p.name,
            "res": p.res,
            "image_size": [size.width, size.height],
            "tile": p.tile,
            "area": if p.region.is_some() { "region" } else { "whole" },
            "region": region,
            "out_dir_template": p.out_dir,
            "variants": self.variants.count,
            "outputs": outputs.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(),
            "outputs_share_a_name": outputs.iter().any(|o| o.shares_file_name),
            "mem_budget_auto": p.mem_budget.is_none(),
            "mem_budget_bytes": p.mem_budget.unwrap_or(auto_budget),
            "mem_budget_text": budget_text(p.mem_budget, auto_budget),
            "edited": self.editor.edited(),
            "builds_started": self.builds_started,
            "message": self.message.as_ref().map(|m| m.1.clone()),
            "plan": plan_probe(&self.plan),
            "plan_current": self.plan_is_current(app.doc.revision()),
            "can_resume": self.can_resume(app),
            "build": self.build.as_ref().filter(|_| !self.starting()).map(build_probe),
            "app_eval_threads": app.bridge.effective_threads(),
            "app_build_mode": app.bridge.build_running(),
        })
    }
}

/// The output template `template` moved into `folder`: the chosen folder and the last part of
/// the template, so each project and profile still gets its own folder.
fn out_dir_in(folder: &Path, template: &str) -> String {
    let last = Path::new(template.trim()).file_name();
    folder
        .join(last.unwrap_or(DEFAULT_OUT_DIR.as_ref()))
        .display()
        .to_string()
}

/// Fold one child event into the run.
fn apply_event(b: &mut BuildRun, e: ChildEvent) {
    match e {
        ChildEvent::Line(l) => {
            let phase = b.progress.phase.clone();
            b.progress.apply_line(&l);
            b.variant.apply_line(&l);
            if b.progress.phase != phase {
                push_log(&mut b.log, format!("phase: {}", b.progress.phase));
            }
        }
        ChildEvent::Log(l) => {
            b.progress.apply_log(&l);
            push_log(&mut b.log, l);
        }
        ChildEvent::Files(f) => b.files_found = Some(f),
        ChildEvent::Exited {
            code,
            manifest_complete,
        } => {
            b.exit_code = code;
            b.manifest_complete = manifest_complete;
            // A child that did not stop in time was ended by a signal.
            if code.is_none() && b.run.cancel_sent() && b.progress.outcome.is_none() {
                b.progress.outcome = Some(Outcome::Cancelled);
            }
            // SIGTERM from another program ends the child like a cancel
            if b.progress.outcome == Some(Outcome::Cancelled) && !b.run.cancelling() {
                let why = "the system or another program asked the build to stop";
                b.progress.outcome = Some(Outcome::Stopped(why.into()));
            }
            // the last line says nothing about a stop from outside
            let last = b.log.last();
            let last = last.filter(|l| b.signal != Some(9) && !l.starts_with("phase: "));
            let reason = match (last, b.signal) {
                (None, Some(s)) => Some(format!(
                    "the system or another program stopped it ({})",
                    signal_word(s)
                )),
                (last, _) => last.cloned(),
            };
            b.progress.exited(code, reason.as_deref());
        }
        ChildEvent::Failed(m) => {
            push_log(&mut b.log, m.clone());
            b.progress.outcome = Some(Outcome::Failed(m));
        }
        ChildEvent::Signal(s) => b.signal = Some(s),
        ChildEvent::Started(_) => {}
    }
}

fn push_log(log: &mut Vec<String>, line: String) {
    if log.last() == Some(&line) {
        return;
    }
    log.push(line);
    if log.len() > LOG_LINES {
        log.drain(..log.len() - LOG_LINES);
    }
}

/// The toast at the end of a build.
fn outcome_toast(b: &BuildRun) -> (Status, String) {
    let files = b.progress.files.len();
    match &b.progress.outcome {
        Some(Outcome::Complete) => (
            Status::Ok,
            format!(
                "Build complete: {} in {}.",
                crate::tab::files_word(files),
                b.out_dir.display()
            ),
        ),
        Some(Outcome::Cancelled) => (
            Status::Warning,
            "Build cancelled. Resume continues it with the finished tiles; Build starts again."
                .into(),
        ),
        Some(Outcome::Stopped(m)) => (Status::Warning, format!("Build stopped: {m}")),
        Some(Outcome::Failed(m)) => match &b.progress.memory {
            Some(problem) => (Status::Error, crate::tab::memory_text(problem)),
            None => (Status::Error, format!("Build failed: {m}")),
        },
        None => (Status::Error, "Build ended without a result.".into()),
    }
}

fn plan_probe(p: &PlanState) -> Value {
    match p {
        PlanState::None => json!({"state": "none"}),
        PlanState::Running(..) => json!({"state": "running"}),
        PlanState::Failed(m) => json!({"state": "failed", "error": m}),
        PlanState::Ready(s, log) => json!({
            "state": "ready",
            "tiles": s.tiles,
            "seconds": s.seconds,
            "disk_bytes": s.disk_bytes(),
            "peak_bytes": s.peak_bytes,
            "refused": s.disk_refused,
            "memory_refused": s.memory.is_some(),
            "backends": s.backends.len(),
            "gpu_nodes": s.gpu_nodes(),
            "notices": s.notices,
            "log": log,
        }),
    }
}

fn build_probe(b: &BuildRun) -> Value {
    let p = &b.progress;
    let found = b
        .files_found
        .as_ref()
        .map(|f| !f.is_empty() && f.iter().all(|(_, ok)| *ok));
    json!({
        "running": b.running(),
        "phase": p.phase,
        "step": p.step(),
        "node": p.work.as_ref().map(|w| w.node.as_str()),
        "memory_refused": p.memory.is_some(),
        "done": p.done,
        "total": p.total,
        "percent": (p.fraction() * 100.0).round(),
        "tiles_finished": p.grid.finished_tiles(),
        "tiles_skipped": p.grid.skipped_tiles(),
        "grid": [p.grid.cols, p.grid.rows],
        "outcome": p.outcome.as_ref().map(Outcome::name),
        "files": p.files,
        "files_found": found,
        "manifest_complete": b.manifest_complete,
        "exit_code": b.exit_code,
        "out_dir": b.out_dir.display().to_string(),
        "variant": b.variant.to_json(),
        "notices": p.notices,
        "fallbacks": p.fallbacks,
        "child_threads": b.threads,
        "child_threads_reported": p.threads,
        "backend": p.backend,
        "cancel_sent": b.run.cancel_sent(),
        "log_lines": b.log.len(),
        "elapsed_s": b.elapsed_s,
        "max_frame_gap_ms": b.max_frame_gap.as_secs_f64() * 1000.0,
        "rss": b.rss.to_json(),
        "report": report::probe(&b.report),
    })
}

/// The reason of a failed plan: its last log line, else its output.
fn last_reason(log: &[String], text: &str) -> String {
    log.iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| {
            if text.trim().is_empty() {
                "The plan command gave no result.".into()
            } else {
                text.to_string()
            }
        })
}

/// The facts of the app for the child settings; its memory comes later ([`Prepared::start`]).
fn app_facts(cx: &AppCtx<'_>) -> AppFacts {
    let compute = cx.gpu.compute.as_ref().filter(|c| c.usable());
    AppFacts {
        cores: available_cores(),
        app_threads: cx.app.bridge.configured_threads(),
        app_policy: cx.app.prefs.perf.compute,
        adapter: compute.map(|c| c.adapter()),
        allow_software: compute.is_some_and(|c| c.executor.caps().allow_software),
        gpu_mem_pref_mib: cx.app.prefs.perf.gpu_mem_budget,
        total_budget: default_limit(),
        app_rss: 0,
    }
}

/// An Output node as the Build tab lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputEntry {
    /// The Output node.
    pub id: NodeId,
    /// The base name of its files.
    pub file_name: String,
    /// The text of its toggle: the file name, with " (2)", " (3)"... when an earlier output
    /// has the same file name, so every toggle reads differently.
    pub label: String,
    /// True when another output writes files with the same base name.
    pub shares_file_name: bool,
}

/// The base name of an Output node's files, as the build names them: its Name parameter, else
/// [`DEFAULT_NAME`] ("terrain"; `OutputSettings::name_or_default`).
pub fn output_file_name(node: &NodeDoc) -> &str {
    match node.params.get(OUTPUT_NAME_PARAM) {
        Some(ParamValue::Text(name)) if !name.trim().is_empty() => name.trim(),
        _ => DEFAULT_NAME,
    }
}

/// The Build tab's entries for `outputs` (node and file base name, in graph order). Outputs
/// that share a file name get a number from the second one on ("terrain", "terrain (2)"),
/// skipping numbers another output already uses as its name.
pub fn output_labels(outputs: Vec<(NodeId, String)>) -> Vec<OutputEntry> {
    let mut taken: HashSet<String> = outputs.iter().map(|(_, name)| name.clone()).collect();
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut entries: Vec<OutputEntry> = outputs
        .into_iter()
        .map(|(id, file_name)| {
            let count = seen.entry(file_name.clone()).or_insert(0);
            *count += 1;
            let label = if *count == 1 {
                file_name.clone()
            } else {
                next_free_label(&file_name, count, &mut taken)
            };
            OutputEntry {
                id,
                file_name,
                label,
                shares_file_name: false,
            }
        })
        .collect();
    for entry in &mut entries {
        entry.shares_file_name = seen.get(&entry.file_name).is_some_and(|&n| n > 1);
    }
    entries
}

/// "name (n)" for the first free `n` from `*number` on; records it in `taken` and `number`.
fn next_free_label(name: &str, number: &mut u32, taken: &mut HashSet<String>) -> String {
    loop {
        let label = format!("{name} ({number})");
        if taken.insert(label.clone()) {
            return label;
        }
        *number += 1;
    }
}

/// The memory budget a build gets when its profile leaves the budget at Auto: the shared
/// budget of app and child minus what the app uses now, the rule [`ChildSettings::resolve`]
/// applies when it starts the child.
pub fn auto_mem_budget() -> u64 {
    child_budget(default_limit(), rss_of("self").unwrap_or(0), None)
}

/// The folder of this process's snapshots for `mode`.
fn snapshot_dir(mode: ChildMode) -> PathBuf {
    let kind = match mode {
        ChildMode::Plan => "plan",
        ChildMode::Build => "build",
    };
    std::env::temp_dir()
        .join(SNAPSHOT_DIR)
        .join(std::process::id().to_string())
        .join(kind)
}

/// A file name for the document name (path separators replaced).
fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect();
    if s.trim().is_empty() || Path::new(&s).file_name().is_none() {
        "untitled".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_names_become_safe_file_names() {
        assert_eq!(file_stem("alps"), "alps");
        assert_eq!(file_stem("a/b"), "a-b");
        assert_eq!(file_stem(" "), "untitled");
        assert_eq!(file_stem(".."), "untitled");
    }

    #[test]
    fn the_log_keeps_the_newest_lines_without_repeats() {
        let mut log = Vec::new();
        for i in 0..(LOG_LINES + 10) {
            push_log(&mut log, format!("l{i}"));
            push_log(&mut log, format!("l{i}"));
        }
        assert_eq!(log.len(), LOG_LINES);
        assert_eq!(log.last().map(String::as_str), Some("l409"));
    }

    fn output_node(name: Option<&str>, label: Option<&str>) -> NodeDoc {
        let mut node: NodeDoc =
            serde_json::from_value(json!({"type_id": "basic.output"})).expect("a node document");
        if let Some(name) = name {
            node.params
                .set(OUTPUT_NAME_PARAM, ParamValue::Text(name.to_string()));
        }
        node.label = label.map(str::to_string);
        node
    }

    #[test]
    fn a_chosen_folder_keeps_the_last_part_of_the_template() {
        let maps = Path::new("/data/my maps");
        let own = "/data/my maps/{project}-{profile}";
        assert_eq!(out_dir_in(maps, DEFAULT_OUT_DIR), own);
        assert_eq!(out_dir_in(maps, "/old/place/{project}-{profile}"), own);
        assert_eq!(out_dir_in(maps, "{project}/{res}"), "/data/my maps/{res}");
        assert_eq!(out_dir_in(maps, " "), own);
        assert_eq!(out_dir_in(maps, "/"), own);
    }

    #[test]
    fn an_output_is_named_after_its_files() {
        let named = |name, label| output_file_name(&output_node(name, label)).to_string();
        assert_eq!(named(Some("height"), None), "height");
        assert_eq!(named(Some(" colour "), Some("Colour map")), "colour");
        assert_eq!(
            named(Some("  "), Some("Colour map")),
            "terrain",
            "the build's default name, not the title"
        );
        assert_eq!(named(None, None), DEFAULT_NAME);
    }

    fn labels(names: &[&str]) -> Vec<(String, bool)> {
        let outputs = names
            .iter()
            .enumerate()
            .map(|(i, name)| (NodeId(i as u64), name.to_string()))
            .collect();
        output_labels(outputs)
            .into_iter()
            .map(|o| (o.label, o.shares_file_name))
            .collect()
    }

    fn label_texts(names: &[&str]) -> Vec<String> {
        labels(names).into_iter().map(|(label, _)| label).collect()
    }

    #[test]
    fn two_unnamed_outputs_read_terrain_and_terrain_2() {
        let unnamed = output_file_name(&output_node(None, None)).to_string();
        let outputs = vec![(NodeId(3), unnamed.clone()), (NodeId(7), unnamed)];
        let entries = output_labels(outputs);
        let texts: Vec<&str> = entries.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(texts, ["terrain", "terrain (2)"]);
        assert_eq!(entries[1].id, NodeId(7));
        assert!(
            entries
                .iter()
                .all(|o| o.file_name == "terrain" && o.shares_file_name)
        );
    }

    #[test]
    fn outputs_with_distinct_names_keep_them_unnumbered() {
        assert_eq!(
            labels(&["height", "colour", "terrain"]),
            [
                ("height".to_string(), false),
                ("colour".to_string(), false),
                ("terrain".to_string(), false)
            ]
        );
    }

    #[test]
    fn duplicate_names_are_numbered_in_graph_order() {
        assert_eq!(
            label_texts(&["height", "colour", "height", "height"]),
            ["height", "colour", "height (2)", "height (3)"]
        );
    }

    #[test]
    fn a_number_never_repeats_another_outputs_name() {
        assert_eq!(
            label_texts(&["height", "height", "height (2)"]),
            ["height", "height (3)", "height (2)"]
        );
    }

    #[test]
    fn the_auto_memory_budget_is_what_a_build_gets() {
        let auto = auto_mem_budget();
        assert!(auto >= terrane_core::build::profile::MIN_MEM_BUDGET);
        assert!(auto <= default_limit().max(terrane_core::build::profile::MIN_MEM_BUDGET));
    }

    #[test]
    fn a_failed_plan_names_its_last_log_line() {
        assert_eq!(last_reason(&["a".into(), "b".into(), " ".into()], ""), "b");
        assert_eq!(last_reason(&[], "{}"), "{}");
        assert!(last_reason(&[], "").contains("no result"));
    }
}
