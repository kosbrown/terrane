//! The script runner: a per-frame state machine that both hosts drive (plan 4 "Automation").
//!
//! A host calls, every frame:
//!
//! 1. [`ScriptRunner::before_frame`] on the frame's `RawInput` (virtual time, injected events),
//! 2. the frame itself (`AppCore::ui`), then [`ScriptRunner::paint`] inside the same pass
//!    (captions, the pointer marker of recordings),
//! 3. [`ScriptRunner::after_frame`] with the context and the core (targets resolve in the
//!    `HitRegistry` of the frame just drawn),
//! 4. [`ScriptRunner::take_commands`], carrying out each [`HostCommand`]; a capture answers
//!    with [`ScriptRunner::on_capture`] (at once or some frames later), after which the host
//!    takes the commands again.
//!
//! The runner never blocks: waiting steps poll once per frame, so the window host keeps the UI
//! thread free (docs/dev/threads.md).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, ColorImage, Context, Event, FontId, Id, Key, LayerId, Modifiers,
    MouseWheelSource, MouseWheelUnit, Order, PointerButton, Pos2, RawInput, Stroke, TouchPhase,
    vec2,
};
use serde_json::{Value, json};
use terrane_ui_kit::hit::HitRegistry;

use super::clock::VirtualClock;
use super::probes::ScriptProbes;
use super::script::{Compare, Condition, Rgba, Step, StepKind, TARGET_RETRY_FRAMES, Target, Wait};
use super::target::{find_entry, resolve};
use crate::action::Action;
use crate::core::AppCore;
use crate::dispatch::{Outcome, dispatch};
use crate::keymap::Chord;
use crate::panel::Slot;
use crate::state::AppState;

/// Steps a single frame may complete (instant steps chain within one frame).
const MAX_STEPS_PER_FRAME: usize = 64;
/// Frames in a row without work that count as idle.
const IDLE_FRAMES: u32 = 2;

/// What the host must do for the runner.
#[derive(Clone, Debug, PartialEq)]
pub enum HostCommand {
    /// Capture the window image of the frame just drawn, write it as PNG to `save` (if any),
    /// and hand it to [`ScriptRunner::on_capture`].
    Capture { save: Option<PathBuf> },
    /// Write the host's UI dump (`AppCore::dump_ui` plus host facts) to `path`, with the keys
    /// of `extra` added at the top level. Report a failure with [`ScriptRunner::host_error`].
    DumpUi { path: PathBuf, extra: Value },
    /// The script ended: exit code 0 (passed) or 1 (a step failed).
    Finished { code: i32 },
}

/// Options of a run.
#[derive(Clone, Debug)]
pub struct RunnerOptions {
    /// Script name for messages (file name).
    pub name: String,
    /// Folder for relative screenshot and dump paths and the failure artefacts.
    pub out_dir: PathBuf,
    /// Frame step of the virtual clock, seconds.
    pub dt: f64,
    /// Paint a pointer marker where the script's pointer is (recordings).
    pub show_pointer: bool,
}

impl Default for RunnerOptions {
    fn default() -> Self {
        Self {
            name: "script".into(),
            out_dir: PathBuf::from("."),
            dt: super::clock::DEFAULT_DT,
            show_pointer: false,
        }
    }
}

/// The failure of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// 1-based script line (0 = before the first step).
    pub line: usize,
    /// Step key.
    pub step: String,
    /// The line as written.
    pub source: String,
    pub message: String,
}

impl Failure {
    fn to_json(&self) -> Value {
        json!({"line": self.line, "step": self.step, "source": self.source, "message": self.message})
    }
}

/// What the frame looked like (for conditions evaluated when a capture arrives).
#[derive(Clone, Debug)]
struct Snapshot {
    reg: HitRegistry,
    state: Value,
    ppp: f32,
    idle: bool,
    /// Where a failed golden comparison writes its image.
    out_dir: PathBuf,
}

#[derive(Clone, Debug)]
enum CaptureFor {
    Screenshot(PathBuf),
    Assert(Condition),
    Until(Condition, Instant),
    Failure,
}

#[derive(Clone, Debug)]
enum Phase {
    /// Begin the current step at the next `after_frame`.
    Start,
    /// Injected events are pending; then `n` more frames.
    Settle(u32),
    /// `n` more frames.
    Frames(u32),
    /// Poll a condition every frame until the wall-clock deadline.
    Until(Condition, Instant),
    /// Waiting for the host's image.
    Capture(CaptureFor, Snapshot),
    /// A drag held over a card, aiming next at its port `to` (a folded port shows once a
    /// wire is over the card).
    Reaim(Aim),
    Done,
}

/// The rest of a drag to a port that was not on screen when the drag began.
#[derive(Clone, Debug)]
struct Aim {
    to: Target,
    at: Pos2,
    button: PointerButton,
    modifiers: Modifiers,
    /// Keep the button down at the end.
    hold: bool,
}

enum Begin {
    /// The step finished in this frame.
    Done,
    /// The step continues over the next frames (phase set).
    Wait,
    Fail(String),
}

/// The JSON Lines script runner.
pub struct ScriptRunner {
    opts: RunnerOptions,
    steps: Vec<Step>,
    idx: usize,
    clock: VirtualClock,
    pending: VecDeque<Vec<Event>>,
    phase: Phase,
    caption: Option<(String, f64)>,
    pointer: Option<Pos2>,
    /// Where the last drag keeps the button down.
    held: Option<Pos2>,
    log: Vec<String>,
    idle_streak: u32,
    step_frames: u32,
    step_started: Instant,
    failure: Option<Failure>,
    finished: Option<i32>,
    commands: Vec<HostCommand>,
    last_snapshot: Option<Snapshot>,
    origin: f64,
    /// When the script ended: from then on time follows the wall clock again, continuing from
    /// the virtual time (egui's time must never run backwards).
    ended_at: Option<Instant>,
}

impl std::fmt::Debug for ScriptRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptRunner")
            .field("name", &self.opts.name)
            .field("step", &self.idx)
            .field("steps", &self.steps.len())
            .field("finished", &self.finished)
            .finish()
    }
}

impl ScriptRunner {
    /// A runner of `steps`.
    pub fn new(steps: Vec<Step>, opts: RunnerOptions) -> Self {
        Self {
            clock: VirtualClock::new(opts.dt),
            opts,
            steps,
            idx: 0,
            pending: VecDeque::new(),
            phase: Phase::Start,
            caption: None,
            pointer: None,
            held: None,
            log: Vec::new(),
            idle_streak: 0,
            step_frames: 0,
            step_started: Instant::now(),
            failure: None,
            finished: None,
            commands: Vec::new(),
            last_snapshot: None,
            origin: 0.0,
            ended_at: None,
        }
    }

    /// Put the core on the virtual clock (call once before the first frame).
    pub fn attach(&self, core: &mut AppCore) {
        core.set_virtual_clock(Some(self.clock.now()));
    }

    /// The egui time of the script's first frame (a host that already drew frames passes
    /// `ctx.input(|i| i.time)`, so egui's time never runs backwards). The app clock still
    /// starts at 0.
    pub fn set_time_origin(&mut self, origin: f64) {
        if origin.is_finite() && origin >= 0.0 {
            self.origin = origin;
        }
    }

    /// The virtual clock.
    pub fn clock(&self) -> &VirtualClock {
        &self.clock
    }

    /// The options.
    pub fn options(&self) -> &RunnerOptions {
        &self.opts
    }

    /// The exit code once the script ended (0 passed, 1 failed).
    pub fn finished(&self) -> Option<i32> {
        self.finished
    }

    /// The failure, if a step failed.
    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    /// Index of the current step.
    pub fn step_index(&self) -> usize {
        self.idx
    }

    /// True while a step polls a condition or waits for a capture (hosts may sleep a little
    /// between frames instead of spinning).
    pub fn is_waiting(&self) -> bool {
        matches!(self.phase, Phase::Until(..) | Phase::Capture(..))
    }

    /// Log lines since the last call ("line 3: click ...: ok").
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Commands for the host since the last call.
    pub fn take_commands(&mut self) -> Vec<HostCommand> {
        std::mem::take(&mut self.commands)
    }

    /// The app time in seconds: the virtual clock, plus the wall time since the script ended.
    pub fn app_time(&self) -> f64 {
        self.clock.now() + self.ended_at.map_or(0.0, |t| t.elapsed().as_secs_f64())
    }

    /// Before a frame: the virtual time and the events of this frame. Hosts keep calling it
    /// after the script ended (the time then runs on from the virtual time).
    pub fn before_frame(&mut self, raw: &mut RawInput) {
        raw.time = Some(self.origin + self.app_time());
        if self.ended_at.is_some() {
            return;
        }
        raw.predicted_dt = self.clock.dt() as f32;
        raw.focused = true;
        if let Some(events) = self.pending.pop_front() {
            for e in &events {
                match e {
                    Event::PointerMoved(p) | Event::PointerButton { pos: p, .. } => {
                        self.pointer = Some(*p)
                    }
                    Event::PointerGone => self.pointer = None,
                    _ => {}
                }
            }
            raw.events.extend(events);
        }
    }

    /// Inside the pass, after the core: the caption and, for recordings, the pointer marker.
    pub fn paint(&self, ctx: &Context) {
        let now = self.clock.now();
        let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("terrane-script")));
        if let Some((text, until)) = &self.caption
            && now < *until
        {
            let rect = ctx.content_rect();
            let font = FontId::proportional(18.0);
            let galley = painter.layout(
                text.clone(),
                font,
                Color32::WHITE,
                (rect.width() - 80.0).max(100.0),
            );
            let size = galley.size() + vec2(32.0, 18.0);
            let anchor =
                Align2::CENTER_BOTTOM.anchor_size(rect.center_bottom() - vec2(0.0, 48.0), size);
            painter.rect_filled(anchor, 8.0, Color32::from_black_alpha(200));
            painter.galley(anchor.min + vec2(16.0, 9.0), galley, Color32::WHITE);
        }
        if self.opts.show_pointer
            && let Some(p) = self.pointer
        {
            painter.circle(
                p,
                7.0,
                Color32::from_white_alpha(90),
                Stroke::new(1.5, Color32::from_rgb(0x3D, 0x8B, 0xFD)),
            );
        }
    }

    /// After a frame: run the script forward.
    pub fn after_frame(&mut self, ctx: &Context, core: &mut AppCore) {
        if self.ended_at.is_some() {
            core.set_virtual_clock(Some(self.app_time()));
            return;
        }
        self.clock.tick();
        core.set_virtual_clock(Some(self.clock.now()));
        if self.finished.is_some() {
            self.ended_at = Some(Instant::now());
            return;
        }
        self.idle_streak = if is_idle(core.app()) {
            self.idle_streak.saturating_add(1)
        } else {
            0
        };
        let snap = Snapshot {
            reg: HitRegistry::frame(ctx),
            state: state_json(core, self.idle_streak >= IDLE_FRAMES),
            ppp: ctx.pixels_per_point(),
            idle: self.idle_streak >= IDLE_FRAMES,
            out_dir: self.opts.out_dir.clone(),
        };
        self.last_snapshot = Some(snap.clone());
        for _ in 0..MAX_STEPS_PER_FRAME {
            match std::mem::replace(&mut self.phase, Phase::Start) {
                Phase::Start => {
                    if self.idx >= self.steps.len() {
                        self.finish_ok();
                        return;
                    }
                    match self.begin_step(core, &snap) {
                        Begin::Done => self.advance("ok"),
                        Begin::Wait => return,
                        Begin::Fail(m) => {
                            self.fail(m);
                            return;
                        }
                    }
                }
                Phase::Settle(n) => {
                    if !self.pending.is_empty() {
                        self.phase = Phase::Settle(n);
                        return;
                    }
                    if n == 0 {
                        self.advance("ok");
                    } else {
                        self.phase = Phase::Settle(n - 1);
                        return;
                    }
                }
                Phase::Frames(n) => {
                    if n <= 1 {
                        self.advance("ok");
                    } else {
                        self.phase = Phase::Frames(n - 1);
                        return;
                    }
                }
                Phase::Until(cond, deadline) => {
                    if needs_image(&cond) {
                        self.request_capture(CaptureFor::Until(cond, deadline), snap.clone(), None);
                        return;
                    }
                    match eval(&cond, &snap, None) {
                        Ok(()) => self.advance("ok"),
                        Err(m) if Instant::now() >= deadline => {
                            self.fail(format!("timed out: {m}"));
                            return;
                        }
                        Err(_) => {
                            self.phase = Phase::Until(cond, deadline);
                            return;
                        }
                    }
                }
                p @ Phase::Capture(..) => {
                    self.phase = p;
                    return;
                }
                Phase::Reaim(aim) => {
                    if !self.pending.is_empty() {
                        self.phase = Phase::Reaim(aim);
                        return;
                    }
                    self.finish_drag(&snap, aim);
                    return;
                }
                Phase::Done => {
                    self.phase = Phase::Done;
                    return;
                }
            }
        }
    }

    /// The host's answer to [`HostCommand::Capture`].
    pub fn on_capture(&mut self, image: Result<ColorImage, String>) {
        let Phase::Capture(why, snap) = std::mem::replace(&mut self.phase, Phase::Start) else {
            return;
        };
        match why {
            CaptureFor::Failure => {
                if let Err(e) = &image {
                    self.log.push(format!("failure.png not written: {e}"));
                }
                self.finish_failed();
            }
            CaptureFor::Screenshot(p) => match image {
                Ok(_) => self.advance(&format!("wrote {}", p.display())),
                Err(e) => self.fail(format!("screenshot {}: {e}", p.display())),
            },
            CaptureFor::Assert(cond) => match image {
                Ok(img) => match eval(&cond, &snap, Some(&img)) {
                    Ok(()) => self.advance("ok"),
                    Err(m) => self.fail(m),
                },
                Err(e) => self.fail(format!("no image for the pixel check: {e}")),
            },
            CaptureFor::Until(cond, deadline) => {
                let r = match &image {
                    Ok(img) => eval(&cond, &snap, Some(img)),
                    Err(e) => Err(format!("no image for the pixel check: {e}")),
                };
                match r {
                    Ok(()) => self.advance("ok"),
                    Err(m) if Instant::now() >= deadline => self.fail(format!("timed out: {m}")),
                    Err(_) => self.phase = Phase::Until(cond, deadline),
                }
            }
        }
    }

    /// A host command failed (for example a dump could not be written): the script fails.
    pub fn host_error(&mut self, message: impl Into<String>) {
        if self.finished.is_none() && self.failure.is_none() {
            self.fail(message.into());
        } else {
            self.log.push(message.into());
        }
    }

    fn out_path(&self, p: &Path) -> PathBuf {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.opts.out_dir.join(p)
        }
    }

    fn begin_step(&mut self, core: &mut AppCore, snap: &Snapshot) -> Begin {
        let Some(step) = self.steps.get(self.idx).cloned() else {
            return Begin::Done;
        };
        if self.step_frames == 0 {
            self.step_started = Instant::now();
        }
        match step.kind {
            StepKind::Action { id, args } => self.begin_action(core, &id, &args),
            StepKind::Click {
                target,
                button,
                count,
                modifiers,
                force,
            } => self.begin_click(snap, &target, button, count, modifiers, force),
            StepKind::Drag {
                from,
                to,
                button,
                steps,
                modifiers,
                hold,
            } => {
                let mut aim = Aim {
                    to,
                    at: Pos2::ZERO,
                    button,
                    modifiers,
                    hold,
                };
                self.begin_drag(snap, from.as_ref(), &mut aim, steps)
            }
            StepKind::Key { chord, .. } => {
                let ev = key_events(core, &chord);
                self.pending.push_back(ev);
                self.phase = Phase::Settle(1);
                Begin::Wait
            }
            StepKind::Type(text) => {
                self.pending.push_back(vec![Event::Text(text)]);
                self.phase = Phase::Settle(1);
                Begin::Wait
            }
            StepKind::Scroll {
                at,
                delta,
                modifiers,
            } => self.begin_scroll(snap, &at, delta, modifiers),
            StepKind::Wait(w) => self.begin_wait(snap, w, step.timeout),
            StepKind::Screenshot(p) => {
                let p = self.out_path(&p);
                self.request_capture(CaptureFor::Screenshot(p.clone()), snap.clone(), Some(p));
                Begin::Wait
            }
            StepKind::DumpUi(p) => {
                let path = self.out_path(&p);
                self.commands.push(HostCommand::DumpUi {
                    path,
                    extra: json!({"script": {"line": step.line, "state": snap.state}}),
                });
                Begin::Done
            }
            StepKind::Caption { text, seconds } => {
                self.log.push(format!("caption: {text}"));
                self.caption = Some((text, self.clock.now() + seconds));
                Begin::Done
            }
            StepKind::Assert(cond) => {
                if needs_image(&cond) {
                    self.request_capture(CaptureFor::Assert(cond), snap.clone(), None);
                    return Begin::Wait;
                }
                match eval(&cond, snap, None) {
                    Ok(()) => Begin::Done,
                    Err(m) => Begin::Fail(format!("assert failed: {m}")),
                }
            }
        }
    }

    /// Run the action of an action step; the app then settles for a frame.
    fn begin_action(&mut self, core: &mut AppCore, id: &str, args: &Value) -> Begin {
        let action = match Action::from_id(id, args) {
            Ok(a) => a,
            Err(e) => return Begin::Fail(e),
        };
        let app = core.app_mut();
        let action_id = action.id();
        let outcome = dispatch(app, action);
        app.action_log.record_one(action_id, &outcome);
        if let Some((s, t)) = outcome.toast() {
            app.toast(s, t);
        }
        match outcome {
            Outcome::Done | Outcome::Started => {
                self.phase = Phase::Settle(1);
                Begin::Wait
            }
            Outcome::NotAvailable(l) => Begin::Fail(format!(
                "action `{id}`: {l}: {}",
                crate::core::NOT_AVAILABLE
            )),
            Outcome::Refused(m) => Begin::Fail(format!("action `{id}` refused: {m}")),
            Outcome::Failed(m) => Begin::Fail(format!("action `{id}` failed: {m}")),
        }
    }

    /// The screen position of a target. A target that is not there yet gets
    /// [`TARGET_RETRY_FRAMES`] frames to appear: until then the step starts again next frame
    /// (`Err(Begin::Wait)`); after that it fails (`Err(Begin::Fail)`).
    fn target_or_retry(&mut self, snap: &Snapshot, t: &Target) -> Result<Pos2, Begin> {
        match resolve(&snap.reg, t) {
            Ok(p) => Ok(p),
            Err(_) if self.step_frames < TARGET_RETRY_FRAMES => {
                self.step_frames += 1;
                self.phase = Phase::Start;
                Err(Begin::Wait)
            }
            Err(e) => Err(Begin::Fail(e.0)),
        }
    }

    /// A click (or `count` clicks) on a target, with modifiers held. A disabled target fails
    /// unless `force` is set.
    fn begin_click(
        &mut self,
        snap: &Snapshot,
        target: &Target,
        button: PointerButton,
        count: u32,
        modifiers: Modifiers,
        force: bool,
    ) -> Begin {
        let pos = match self.target_or_retry(snap, target) {
            Ok(p) => p,
            Err(b) => return b,
        };
        if !force
            && let Ok(Some(e)) = find_entry(&snap.reg, target)
            && !e.enabled
        {
            // A new pop-up or dialog is laid out once invisible (and disabled) before it
            // is shown: give it the same frames as a target that is not there yet.
            if self.step_frames < TARGET_RETRY_FRAMES {
                self.step_frames += 1;
                self.phase = Phase::Start;
                return Begin::Wait;
            }
            return Begin::Fail(format!(
                "{:?} is disabled (add \"force\": true to click it anyway)",
                e.label
            ));
        }
        self.pending.push_back(vec![Event::PointerMoved(pos)]);
        if modifiers != Modifiers::NONE {
            self.pending
                .push_back(vec![Event::ModifiersChanged(modifiers)]);
        }
        for _ in 0..count {
            self.pending
                .push_back(vec![button_event(pos, button, true, modifiers)]);
            self.pending
                .push_back(vec![button_event(pos, button, false, modifiers)]);
        }
        if modifiers != Modifiers::NONE {
            self.pending
                .push_back(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }
        self.phase = Phase::Settle(1);
        Begin::Wait
    }

    /// A drag from one target to `aim.to` in `steps` pointer moves; without `from` the drag that
    /// the last step held goes on.
    fn begin_drag(
        &mut self,
        snap: &Snapshot,
        from: Option<&Target>,
        aim: &mut Aim,
        steps: u32,
    ) -> Begin {
        let a = match (from, self.held) {
            (Some(_), Some(_)) => {
                return Begin::Fail("drag: the last drag is held; go on without `from`".into());
            }
            (None, None) => return Begin::Fail("drag: no drag is held; give `from`".into()),
            (None, Some(at)) => at,
            (Some(from), None) => match self.target_or_retry(snap, from) {
                Ok(p) => p,
                Err(Begin::Fail(e)) => return Begin::Fail(format!("drag from: {e}")),
                Err(b) => return b,
            },
        };
        let press = from.is_some();
        let b = match resolve(&snap.reg, &aim.to) {
            Ok(p) => p,
            Err(e) => match folded_port_card(&snap.reg, &aim.to) {
                // a port of a folded card: hold the wire over the card first
                Some(card) => {
                    self.press_and_move(a, card, press, steps, aim);
                    aim.at = card;
                    self.phase = Phase::Reaim(aim.clone());
                    return Begin::Wait;
                }
                None => return Begin::Fail(format!("drag to: {e}")),
            },
        };
        self.press_and_move(a, b, press, steps, aim);
        self.end_drag(b, aim);
        self.phase = Phase::Settle(1);
        Begin::Wait
    }

    /// Press at `a`, unless the button is down, and move to `b` in `steps` pointer moves.
    fn press_and_move(&mut self, a: Pos2, b: Pos2, press: bool, steps: u32, aim: &Aim) {
        self.pending.push_back(vec![
            Event::ModifiersChanged(aim.modifiers),
            Event::PointerMoved(a),
        ]);
        if press {
            let down = button_event(a, aim.button, true, aim.modifiers);
            self.pending.push_back(vec![down]);
        }
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            self.pending
                .push_back(vec![Event::PointerMoved(a.lerp(b, t))]);
        }
    }

    /// Release the button at `b`, or keep it down for the next step.
    fn end_drag(&mut self, b: Pos2, aim: &Aim) {
        self.held = aim.hold.then_some(b);
        if !aim.hold {
            self.pending.push_back(vec![
                button_event(b, aim.button, false, aim.modifiers),
                Event::ModifiersChanged(Modifiers::NONE),
            ]);
        }
    }

    /// The end of a drag held over a card: on to the port, which shows now, and release.
    fn finish_drag(&mut self, snap: &Snapshot, aim: Aim) {
        let at = aim.at;
        let resolved = resolve(&snap.reg, &aim.to);
        let b = *resolved.as_ref().unwrap_or(&at);
        for i in 1..=REAIM_STEPS {
            let t = i as f32 / REAIM_STEPS as f32;
            self.pending
                .push_back(vec![Event::PointerMoved(at.lerp(b, t))]);
        }
        self.end_drag(b, &aim);
        match resolved {
            Ok(_) => self.phase = Phase::Settle(1),
            Err(e) => self.fail(format!("drag to: {e} (also with the wire over its card)")),
        }
    }

    /// A mouse wheel scroll over a target, with modifiers held.
    fn begin_scroll(
        &mut self,
        snap: &Snapshot,
        at: &Target,
        delta: egui::Vec2,
        modifiers: Modifiers,
    ) -> Begin {
        let p = match self.target_or_retry(snap, at) {
            Ok(p) => p,
            Err(b) => return b,
        };
        self.pending.push_back(vec![Event::PointerMoved(p)]);
        self.pending.push_back(vec![
            Event::ModifiersChanged(modifiers),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta,
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers,
            },
            Event::ModifiersChanged(Modifiers::NONE),
        ]);
        self.phase = Phase::Settle(1);
        Begin::Wait
    }

    /// A wait for frames, for seconds of the virtual clock, or until a condition holds (at most
    /// `timeout` seconds).
    fn begin_wait(&mut self, snap: &Snapshot, w: Wait, timeout: f64) -> Begin {
        match w {
            Wait::Frames(0) => Begin::Done,
            Wait::Frames(n) => {
                self.phase = Phase::Frames(n);
                Begin::Wait
            }
            Wait::Seconds(s) => match self.clock.frames_for(s) {
                0 => Begin::Done,
                n => {
                    self.phase = Phase::Frames(n);
                    Begin::Wait
                }
            },
            Wait::Until(cond) => {
                let deadline = self.step_started + Duration::from_secs_f64(timeout);
                if !needs_image(&cond) && eval(&cond, snap, None).is_ok() {
                    return Begin::Done;
                }
                self.phase = Phase::Until(cond, deadline);
                Begin::Wait
            }
        }
    }

    fn request_capture(&mut self, why: CaptureFor, snap: Snapshot, save: Option<PathBuf>) {
        self.phase = Phase::Capture(why, snap);
        self.commands.push(HostCommand::Capture { save });
    }

    fn advance(&mut self, what: &str) {
        if let Some(s) = self.steps.get(self.idx) {
            self.log.push(format!(
                "line {}: {}: {what} ({:.0} ms)",
                s.line,
                s.kind.name(),
                self.step_started.elapsed().as_secs_f64() * 1000.0
            ));
        }
        self.idx += 1;
        self.step_frames = 0;
        self.step_started = Instant::now();
        self.phase = Phase::Start;
    }

    fn finish_ok(&mut self) {
        self.log.push(format!(
            "{}: {} steps passed ({} frames, {:.2} s virtual)",
            self.opts.name,
            self.steps.len(),
            self.clock.frame(),
            self.clock.now()
        ));
        self.finished = Some(0);
        self.ended_at = Some(Instant::now());
        self.phase = Phase::Done;
        self.commands.push(HostCommand::Finished { code: 0 });
    }

    fn fail(&mut self, message: String) {
        let f = match self.steps.get(self.idx) {
            Some(s) => Failure {
                line: s.line,
                step: s.kind.name().to_string(),
                source: s.source.clone(),
                message,
            },
            None => Failure {
                line: 0,
                step: String::new(),
                source: String::new(),
                message,
            },
        };
        self.log.push(format!(
            "line {}: {}: FAILED: {}",
            f.line, f.step, f.message
        ));
        self.failure = Some(f);
        self.pending.clear();
        let snap = self.last_snapshot.clone().unwrap_or(Snapshot {
            reg: HitRegistry::default(),
            state: Value::Null,
            ppp: 1.0,
            idle: false,
            out_dir: self.opts.out_dir.clone(),
        });
        let png = self.opts.out_dir.join("failure.png");
        self.request_capture(CaptureFor::Failure, snap, Some(png));
    }

    fn finish_failed(&mut self) {
        let failure = self.failure.as_ref().map(Failure::to_json);
        let state = self
            .last_snapshot
            .as_ref()
            .map(|s| s.state.clone())
            .unwrap_or(Value::Null);
        self.commands.push(HostCommand::DumpUi {
            path: self.opts.out_dir.join("failure.json"),
            extra: json!({
                "script": {"name": self.opts.name, "failure": failure, "state": state},
            }),
        });
        self.finished = Some(1);
        self.ended_at = Some(Instant::now());
        self.phase = Phase::Done;
        self.commands.push(HostCommand::Finished { code: 1 });
    }
}

/// Pointer moves from a card to its port once the card shows the port.
const REAIM_STEPS: u32 = 4;

/// The centre of the card of a port target whose card is on screen but whose port is not (a
/// folded port).
fn folded_port_card(reg: &HitRegistry, to: &Target) -> Option<Pos2> {
    match to {
        Target::Node {
            node,
            port: Some(_),
            ..
        } => reg.node(*node).map(|e| e.rect.center()),
        _ => None,
    }
}

fn button_event(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    }
}

/// No preview, node action, file job or queued action runs.
pub fn is_idle(app: &AppState) -> bool {
    app.bridge.is_idle() && app.jobs.is_empty() && app.io_jobs.is_empty() && app.queued() == 0
}

/// The state snapshot that `state` conditions read with a JSON pointer.
///
/// ```text
/// /title /frames /clock /idle
/// /doc/{name, path, dirty, revision, nodes, edges, node_ids, types/<id>}
/// /selection/{nodes, primary, edges}
/// /history/{len, can_undo, can_redo, undo_label, redo_label}
/// /ui/{sidebar_visible, inspector_visible, editor_tab, sidebar_tab, inspector_tab, tool,
///      move_mode, palette_open, confirm, pane, layout}
/// /ui/layout/{library, library_width, properties_width, graph_height, graph_visible,
///      maximized, minimap, sheet, forced, saved}  (sizes of the last frame; `saved` is the
///      `ui.layout` of the prefs in memory)
/// /tabs/<slot pane name>      selected panel id per slot
/// /toasts                     texts of the visible toasts
/// /preview/{idle, target}
/// /panels/<name>/...          what panels publish through ScriptProbes
/// ```
pub fn state_json(core: &mut AppCore, idle: bool) -> Value {
    let title = core.window_title();
    let frames = core.frames();
    let mut tabs = serde_json::Map::new();
    for s in Slot::ALL {
        if let Some(id) = core.selected_tab(s) {
            tabs.insert(s.pane().to_string(), json!(id.as_str()));
        }
    }
    let toasts: Vec<Value> = core
        .toasts()
        .items()
        .iter()
        .map(|t| json!(t.text))
        .collect();
    let probes = core
        .extensions()
        .get::<ScriptProbes>()
        .map(ScriptProbes::to_json)
        .unwrap_or_else(|| json!({}));
    let app = core.app();
    let g = &app.doc.project.graph;
    let types: serde_json::Map<String, Value> = g
        .nodes
        .iter()
        .map(|(id, n)| (id.0.to_string(), json!(n.type_id)))
        .collect();
    json!({
        "title": title,
        "frames": frames,
        "clock": app.clock(),
        "idle": idle,
        "doc": {
            "name": app.doc.name(),
            "path": app.doc.path.as_ref().map(|p| p.display().to_string()),
            "dirty": app.doc.is_dirty(),
            "revision": app.doc.revision(),
            "nodes": g.nodes.len(),
            "edges": g.edges.len(),
            "node_ids": g.nodes.keys().map(|k| k.0).collect::<Vec<_>>(),
            "types": types,
        },
        "selection": {
            "nodes": app.selection.nodes().iter().map(|n| n.0).collect::<Vec<_>>(),
            "primary": app.selection.primary().map(|n| n.0),
            "edges": app.selection.edges().len(),
        },
        "history": {
            "len": app.history.len(),
            "can_undo": app.history.can_undo(),
            "can_redo": app.history.can_redo(),
            "undo_label": app.history.undo_label(),
            "redo_label": app.history.redo_label(),
        },
        "ui": {
            "sidebar_visible": app.ui.sidebar_visible,
            "inspector_visible": app.ui.inspector_visible,
            "editor_tab": app.ui.editor_tab,
            "sidebar_tab": app.ui.sidebar_tab,
            "inspector_tab": app.ui.inspector_tab,
            "tool": format!("{:?}", app.ui.tool).to_lowercase(),
            "move_mode": format!("{:?}", app.ui.move_mode).to_lowercase(),
            "palette_open": app.ui.palette_open,
            "confirm": app.ui.confirm.is_some(),
            "pane": app.ui.pane_name(),
            "layout": layout_json(app),
        },
        "tabs": tabs,
        "toasts": toasts,
        "preview": {
            "idle": app.bridge.is_idle(),
            "target": app.bridge.last_target().map(|p| format!("{p:?}")),
        },
        "panels": probes,
    })
}

/// `/ui/layout`: the panel layout of the last frame and the saved form.
fn layout_json(app: &crate::state::AppState) -> Value {
    use crate::layout::LibraryShown;
    let l = &app.ui.layout;
    let fit = &l.fit;
    let (library, width) = match fit.library {
        LibraryShown::Open(w) => ("open", Some(w)),
        LibraryShown::Rail => ("rail", None),
        LibraryShown::Hidden => ("hidden", None),
    };
    json!({
        "library": library,
        "library_width": width,
        "properties_width": fit.properties,
        "graph_height": fit.graph,
        "graph_visible": l.graph_visible,
        "maximized": l.maximized.map(|m| format!("{m:?}").to_lowercase()),
        "minimap": l.minimap,
        "sheet": fit.sheet.is_some(),
        "forced": fit.library_forced,
        "saved": serde_json::to_value(&app.prefs.ui.layout).unwrap_or(Value::Null),
    })
}

fn needs_image(c: &Condition) -> bool {
    match c {
        Condition::Pixel { .. } | Condition::Golden { .. } => true,
        Condition::All(v) | Condition::Any(v) => v.iter().any(needs_image),
        Condition::Not(c) => needs_image(c),
        _ => false,
    }
}

/// The input events of a key chord in one frame. Ctrl C, Ctrl X and Ctrl V become the copy, cut
/// and paste events egui expects (paste with the app's clipboard); every other key is a press and
/// a release.
fn key_events(core: &AppCore, chord: &Chord) -> Vec<Event> {
    let m = Modifiers {
        alt: chord.alt,
        ctrl: chord.ctrl,
        shift: chord.shift,
        mac_cmd: false,
        command: chord.ctrl,
    };
    let mut ev = vec![Event::ModifiersChanged(m)];
    let clipboard = chord.ctrl && !chord.alt && !chord.shift;
    match chord.key {
        Key::C if clipboard => ev.push(Event::Copy),
        Key::X if clipboard => ev.push(Event::Cut),
        Key::V if clipboard => ev.push(Event::Paste(
            core.app().clipboard.clone().unwrap_or_default(),
        )),
        key => {
            for pressed in [true, false] {
                ev.push(Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: m,
                });
            }
        }
    }
    ev.push(Event::ModifiersChanged(Modifiers::NONE));
    ev
}

/// Evaluate a condition; `Err` says what did not hold.
fn eval(c: &Condition, snap: &Snapshot, img: Option<&ColorImage>) -> Result<(), String> {
    match c {
        Condition::Idle => {
            if snap.idle {
                Ok(())
            } else {
                Err("the app is not idle".into())
            }
        }
        Condition::All(v) => v.iter().try_for_each(|c| eval(c, snap, img)),
        Condition::Any(v) => {
            let mut why = Vec::new();
            for c in v {
                match eval(c, snap, img) {
                    Ok(()) => return Ok(()),
                    Err(m) => why.push(m),
                }
            }
            Err(format!("none holds: {}", why.join("; ")))
        }
        Condition::Not(c) => match eval(c, snap, img) {
            Ok(()) => Err("the negated condition holds".into()),
            Err(_) => Ok(()),
        },
        Condition::State { pointer, compare } => {
            let v = snap.state.pointer(pointer);
            compare_value(pointer, v, compare)
        }
        Condition::Target {
            target,
            exists,
            enabled,
            selected,
            focused,
            value,
        } => eval_target(
            snap,
            target,
            *exists,
            *enabled,
            *selected,
            *focused,
            value.as_deref(),
        ),
        Condition::Golden {
            path,
            pane,
            tolerance,
            max_differ,
        } => eval_golden(
            snap,
            img.ok_or("no image")?,
            path,
            pane.as_deref(),
            *tolerance,
            *max_differ,
        ),
        Condition::Pixel {
            at,
            eq,
            ne,
            tolerance,
        } => eval_pixel(snap, img.ok_or("no image")?, at, *eq, *ne, *tolerance),
    }
}

/// A target condition: whether the target exists and, when it must, its enabled, selected and
/// focused flags (`None` is not checked) and its value.
fn eval_target(
    snap: &Snapshot,
    target: &Target,
    exists: bool,
    enabled: Option<bool>,
    selected: Option<bool>,
    focused: Option<bool>,
    value: Option<&str>,
) -> Result<(), String> {
    let found = find_entry(&snap.reg, target);
    let entry = match (found, exists) {
        (Ok(_), false) => return Err(format!("{target:?} exists")),
        (Err(_), false) => return Ok(()),
        (Err(e), true) => return Err(e.0),
        (Ok(None), true) => return Ok(()),
        (Ok(Some(e)), true) => e,
    };
    let check = |what: &str, want: Option<bool>, got: Option<bool>| -> Result<(), String> {
        match want {
            Some(w) if got != Some(w) => Err(format!(
                "{:?}: {what} is {}, expected {w}",
                entry.label,
                got.map_or("unknown".to_string(), |g| g.to_string())
            )),
            _ => Ok(()),
        }
    };
    check("enabled", enabled, Some(entry.enabled))?;
    check("selected", selected, entry.selected)?;
    check("focused", focused, Some(entry.focused))?;
    if let Some(v) = value
        && entry.value.as_deref() != Some(v)
    {
        return Err(format!(
            "{:?}: value is {:?}, expected {v:?}",
            entry.label, entry.value
        ));
    }
    Ok(())
}

/// A golden condition: the image, or the part of one pane, matches the golden PNG at `path`.
fn eval_golden(
    snap: &Snapshot,
    img: &ColorImage,
    path: &Path,
    pane: Option<&str>,
    tolerance: u8,
    max_differ: f64,
) -> Result<(), String> {
    let part = match pane {
        None => img.clone(),
        Some(p) => {
            let rect = snap
                .reg
                .pane(p)
                .ok_or_else(|| format!("no pane {p:?}"))?
                .rect;
            super::golden::crop(img, rect, snap.ppp)
                .ok_or_else(|| format!("pane {p:?} is outside the image"))?
        }
    };
    super::golden::check(
        &part,
        path,
        tolerance,
        max_differ,
        super::golden::bless_requested(),
        &snap.out_dir,
    )
    .map(|_| ())
}

/// A pixel condition: the pixel under a target is (`eq`) or is not (`ne`) a colour, within
/// `tolerance` per channel.
fn eval_pixel(
    snap: &Snapshot,
    img: &ColorImage,
    at: &Target,
    eq: Option<Rgba>,
    ne: Option<Rgba>,
    tolerance: u8,
) -> Result<(), String> {
    let p = resolve(&snap.reg, at).map_err(|e| e.0)?;
    let (x, y) = (
        (p.x * snap.ppp).floor() as i64,
        (p.y * snap.ppp).floor() as i64,
    );
    let [w, h] = img.resolution();
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        return Err(format!("pixel ({x}, {y}) is outside the {w} x {h} image"));
    }
    let c = img.pixels()[y as usize * w + x as usize].to_srgba_unmultiplied();
    let close = |want: [u8; 4]| (0..3).all(|i| c[i].abs_diff(want[i]) <= tolerance);
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if let Some(want) = eq
        && !close(want.0)
    {
        return Err(format!(
            "pixel ({x}, {y}) is {}, expected {} (tolerance {tolerance})",
            hex(c),
            hex(want.0)
        ));
    }
    if let Some(not) = ne
        && close(not.0)
    {
        return Err(format!(
            "pixel ({x}, {y}) is {}, expected anything but {} (tolerance {tolerance})",
            hex(c),
            hex(not.0)
        ));
    }
    Ok(())
}

fn compare_value(pointer: &str, v: Option<&Value>, c: &Compare) -> Result<(), String> {
    let shown = v.map_or("nothing".to_string(), Value::to_string);
    let num = v.and_then(Value::as_f64);
    let ok = match c {
        Compare::Exists(want) => (v.is_some_and(|v| !v.is_null())) == *want,
        Compare::Eq(want) => v.is_some_and(|v| json_eq(v, want)),
        Compare::Ne(want) => !v.is_some_and(|v| json_eq(v, want)),
        Compare::Gt(x) => num.is_some_and(|n| n > *x),
        Compare::Ge(x) => num.is_some_and(|n| n >= *x),
        Compare::Lt(x) => num.is_some_and(|n| n < *x),
        Compare::Le(x) => num.is_some_and(|n| n <= *x),
        Compare::Contains(want) => match (v, want) {
            (Some(Value::String(s)), Value::String(w)) => s.contains(w.as_str()),
            (Some(Value::Array(a)), w) => a.iter().any(|x| json_eq(x, w)),
            (Some(Value::Object(o)), Value::String(k)) => o.contains_key(k),
            _ => false,
        },
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "state {pointer} is {shown}, expected {}",
            describe(c)
        ))
    }
}

fn describe(c: &Compare) -> String {
    match c {
        Compare::Eq(v) => format!("= {v}"),
        Compare::Ne(v) => format!("!= {v}"),
        Compare::Gt(x) => format!("> {x}"),
        Compare::Ge(x) => format!(">= {x}"),
        Compare::Lt(x) => format!("< {x}"),
        Compare::Le(x) => format!("<= {x}"),
        Compare::Contains(v) => format!("to contain {v}"),
        Compare::Exists(true) => "to exist".into(),
        Compare::Exists(false) => "not to exist".into(),
    }
}

/// JSON equality with numbers compared by value (10 == 10.0).
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

#[cfg(test)]
mod tests;
