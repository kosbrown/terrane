//! The guided tutorial on screen (design C.5, C.6): the host that runs the step engine of
//! `terrane_app_core::tutorial`, the non-modal card, the spotlight outline and the arrow.
//!
//! The card floats in the bottom-right corner of the 3D view (bottom-left or top-right when the
//! target is under it), never takes input from the rest of the window and stays below sheets.
//! It names its target in words ("Look for: ..."), so the accent outline is never the only
//! signal; the outline pulses twice when a step starts, or stays still with Reduce motion. The
//! card is an AccessKit group "Tutorial: <lesson>, step n of m" and announces each step in a
//! polite live region; the engine never moves the keyboard focus. Escape closes the card only
//! while one of its controls has the focus.
//!
//! Keyboard: the card is a stop of the F6 pane cycle, between the inspector and the sidebar
//! (F6 from the inspector, Shift+F6 from the sidebar, focus its main button). When Next, Skip
//! or Back is pressed from the keyboard, the focus stays on the card's main button of the new
//! step, so the user can go on without Tab.
//!
//! The host also owns the Tutorials window (Help > Tutorials...), the first-run offer and the
//! progress in the prefs, and publishes the probe `/panels/tutorial` for scripts.

use std::sync::Arc;

use egui::{
    Align2, Context, CornerRadius, Frame, Id, Margin, Pos2, Rect, Stroke, StrokeKind, Vec2,
};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::keymap::Keymap;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::{AppState, PANES};
use terrane_app_core::tutorial::lesson::expand_args;
use terrane_app_core::tutorial::{
    Condition, Effect, Engine, Event, Known, Lesson, LessonTarget, Lessons, Progress, Step, load,
};
use terrane_core::graph::NodeId;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{Button, ButtonKind, IconButton};
use terrane_ui_kit::theme::{self, tokens};
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::progress::Progress as ProgressBar;

use crate::coach::{Offer, OfferChoice};
use crate::map_card::{self, MapParts};
use crate::templates;
use crate::templates_ui::Opener;
use crate::tour_card::{SKIP_CHAPTER, TourHost, TourState, page_height};
use crate::tutorial_facts::{FactsBuilder, Sources, resolve, target_node};
use crate::tutorial_reveal::Reveal;
use crate::tutorials_window::{Choice, LessonsView, TutorialsWindow};

/// The card's AccessKit group name and HitRegistry label.
pub const CARD_LABEL: &str = "Tutorial";
/// Pane name of the card in the HitRegistry and name of the probe.
pub const PANE: &str = "tutorial";
/// The icon button that closes the card.
pub const CLOSE: &str = "Close tutorial";
pub const BACK: &str = "Back";
pub const NEXT: &str = "Next";
pub const SKIP: &str = "Skip step";
pub const FINISH: &str = "Finish";
/// Footer text while the step's condition is not met.
pub const WAITING: &str = "Waiting for you";
/// Footer text when it is met.
pub const DONE: &str = "Done";
/// Start of the line that names the target.
pub const LOOK_FOR: &str = "Look for:";
/// Width of the card in points.
pub const CARD_WIDTH: f32 = 320.0;
/// Height of the card used before it has measured itself.
const FIRST_HEIGHT: f32 = 220.0;
/// Space between the card and the edge of the 3D view.
const CARD_MARGIN: f32 = 12.0;
/// Height kept free at the bottom of the 3D view: its tool bar (gesture hints, tool options)
/// and its caption line ("World ...") sit there.
pub const BOTTOM_RESERVE: f32 = 74.0;
/// While a lesson waits for the user, the facts are read again at least this often (seconds),
/// for changes that come without input (a build that finishes, a file that was read).
const POLL_S: f32 = 0.5;
/// The same while the project of the tour is being opened.
const OPEN_POLL_S: f32 = 0.05;
/// Space between a target and its outline.
const OUTLINE_GAP: f32 = 3.0;
/// Width of the outline and the arrow.
const STROKE: f32 = 2.0;
/// Length of the arrow head.
const ARROW_HEAD: f32 = 8.0;
/// One fade of the outline when a step starts (seconds); it fades twice.
const PULSE_S: f64 = 0.6;
/// The two fades take this long.
const PULSE_TOTAL_S: f64 = 2.0 * PULSE_S;

/// Where the card goes in `pane` for a card of `size`: the bottom-right corner, else the
/// bottom-left, else the top-right corner, the first that does not cover `target`.
pub fn card_rect(pane: Rect, size: Vec2, target: Option<Rect>) -> Rect {
    let mut inner = pane.shrink(CARD_MARGIN);
    inner.max.y = (pane.bottom() - BOTTOM_RESERVE).max(inner.top());
    let at = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), size);
    let right = (inner.right() - size.x).max(inner.left());
    let bottom = (inner.bottom() - size.y).max(inner.top());
    let candidates = [
        at(right, bottom),
        at(inner.left(), bottom),
        at(right, inner.top()),
        at(inner.left(), inner.top()),
    ];
    let covers = |r: &Rect| target.is_some_and(|t| r.intersects(t.expand(OUTLINE_GAP + STROKE)));
    candidates
        .iter()
        .find(|r| !covers(r))
        .copied()
        .unwrap_or(candidates[0])
}

/// The height that the card can have in `view`: from its margin at the top down to the tool bar.
fn card_room(view: Rect) -> f32 {
    view.height() - CARD_MARGIN - BOTTOM_RESERVE
}

/// The corner of `card` that stays put when the card's height changes, and where it is: the
/// card keeps the edge of the 3D view that it sits on, so a taller step never moves it off its
/// corner (and a click never lands between two placements).
pub fn anchor_of(pane: Rect, card: Rect) -> (Align2, Pos2) {
    let right = card.center().x > pane.center().x;
    let bottom = card.center().y > pane.center().y;
    let x = if right { card.right() } else { card.left() };
    let y = if bottom { card.bottom() } else { card.top() };
    let align = match (right, bottom) {
        (true, true) => Align2::RIGHT_BOTTOM,
        (false, true) => Align2::LEFT_BOTTOM,
        (true, false) => Align2::RIGHT_TOP,
        (false, false) => Align2::LEFT_TOP,
    };
    (align, Pos2::new(x, y))
}

/// The arrow from the card's edge to the outline of `target` (start, tip); `None` when they
/// overlap.
pub fn arrow(card: Rect, target: Rect) -> Option<(Pos2, Pos2)> {
    let outline = target.expand(OUTLINE_GAP);
    if card.intersects(outline) {
        return None;
    }
    let from = card.center();
    let to = outline.center();
    let start = border_point(card, from, to - from);
    let tip = border_point(outline, to, from - to);
    Some((start, tip))
}

/// Where the ray from `inside` (a point in `rect`) in direction `dir` leaves `rect`.
fn border_point(rect: Rect, inside: Pos2, dir: Vec2) -> Pos2 {
    let limit = |d: f32, p: f32, lo: f32, hi: f32| {
        if d > 0.0 {
            (hi - p) / d
        } else if d < 0.0 {
            (lo - p) / d
        } else {
            f32::INFINITY
        }
    };
    let t = limit(dir.x, inside.x, rect.left(), rect.right()).min(limit(
        dir.y,
        inside.y,
        rect.top(),
        rect.bottom(),
    ));
    if t.is_finite() {
        inside + dir * t
    } else {
        inside
    }
}

/// Opacity factor of the outline `since` seconds after the step started: two fades, then
/// steady; always steady with Reduce motion.
pub fn pulse(since: f64, reduce_motion: bool) -> f32 {
    if reduce_motion || !(0.0..PULSE_TOTAL_S).contains(&since) {
        return 1.0;
    }
    let phase = (since / PULSE_S) * std::f64::consts::TAU;
    (0.65 + 0.35 * phase.cos()) as f32
}

/// The guided tutorial: lessons, progress, the running lesson, its card and the windows.
#[derive(Default)]
pub struct Tutorial {
    lessons: Option<Lessons>,
    progress: Option<Progress>,
    engine: Option<Engine>,
    facts: FactsBuilder,
    pub window: TutorialsWindow,
    pub offer: Offer,
    /// The parts about the nodes of the graph, in the card of a map lesson.
    map: MapParts,
    /// The tour of all nodes: it runs in `engine` as one lesson with a step for each node.
    pub tour: TourHost,
    /// The tour that starts when its project is open. A lesson that runs goes on until then: the
    /// user can say Cancel to "Discard changes?".
    starting: Option<Starting>,
    keymap: Option<Keymap>,
    /// App time when the shown step started (for the pulse).
    entered_at: f64,
    /// (lesson, step) of the last frame, to notice a new step.
    shown_step: Option<(String, usize)>,
    /// The last announcement (the live region).
    announcement: Option<String>,
    /// A control of the card had keyboard focus in the last frame.
    card_focus: bool,
    target_found: Option<bool>,
    reveal: Reveal,
    card_size: Option<Vec2>,
    /// The template the open document came from (resume needs it, see [`Tutorial::start`]).
    opened_template: Option<String>,
    /// Give the card's main button the keyboard focus in the next frame.
    refocus: bool,
    /// The card is the focused stop of the F6 cycle.
    card_stop: bool,
    /// The focused pane ([`PANES`] index) of the last frame.
    last_pane: usize,
}

/// See [`Tutorial::starting`].
struct Starting {
    engine: Engine,
    /// The start came from the keyboard or from another window: the card gets the focus.
    focus: bool,
}

/// What the card's controls did this frame.
#[derive(Debug, Default)]
struct CardInput {
    back: bool,
    next: bool,
    skip: bool,
    close: bool,
    button: bool,
    focus: bool,
}

/// What a frame of the card needs from the last frame.
struct Place {
    pivot: Align2,
    anchor: Pos2,
    /// Height of the page of a tour step.
    page_height: f32,
    /// The height that the card can have.
    room: f32,
    /// The height that the card had.
    card_height: f32,
}

impl Tutorial {
    /// Load the lessons (once) and the progress (from the prefs, once).
    fn ensure(&mut self, app: &AppState) {
        if self.lessons.is_none() {
            let known = Known {
                registry: app.registry(),
                templates: Some(&templates::TEMPLATE_NAMES),
                display_modes: None,
            };
            let lessons = load(&known);
            for e in &lessons.errors {
                eprintln!("terrane: tutorial: {e}");
            }
            self.lessons = Some(lessons);
        }
        if self.progress.is_none() {
            self.progress = Some(Progress::from_prefs(&app.prefs.extra));
        }
        self.tour.ensure(app);
    }

    fn lessons(&self) -> &[Arc<Lesson>] {
        self.lessons.as_ref().map_or(&[], |l| &l.lessons)
    }

    fn progress(&self) -> Progress {
        self.progress.clone().unwrap_or_default()
    }

    /// Minutes of the first lessons, without the group Maps (the Welcome card), and of the first
    /// one (the offer).
    pub fn minutes(&mut self, app: &AppState) -> (u32, u32) {
        self.ensure(app);
        let basic = self.lessons().iter().filter(|l| !l.is_map());
        let all = basic.map(|l| l.minutes).sum();
        let first = self.lessons().first().map_or(0, |l| l.minutes);
        (all, first)
    }

    /// The first-run offer was answered before.
    pub fn offer_seen(&mut self, app: &AppState) -> bool {
        self.ensure(app);
        self.progress().offer_seen
    }

    /// Remember that the offer was answered and save the prefs.
    pub fn set_offer_seen(&mut self, app: &mut AppState) {
        self.ensure(app);
        let mut p = self.progress();
        p.offer_seen = true;
        self.progress = Some(p);
        self.save(app);
    }

    /// A lesson or the tour is running, or the tour is about to start.
    pub fn is_running(&self) -> bool {
        self.engine.is_some() || self.starting.is_some()
    }

    /// A lesson is running (not the tour, which does not ask the user to build something).
    pub fn is_lesson(&self) -> bool {
        self.engine.is_some() && !self.tour.is_shown()
    }

    /// Start the tour of all nodes at the node of type `type_id`, or where it stopped. `focus`:
    /// the control that started it goes away, so the card gets the keyboard focus.
    pub fn start_tour(
        &mut self,
        app: &mut AppState,
        opener: &mut Opener,
        type_id: Option<&str>,
        focus: bool,
    ) {
        self.ensure(app);
        let Some(tour) = self.tour.tour() else {
            return;
        };
        let lesson = Arc::new(tour.lesson(app.registry()));
        let index = self.tour.start_index(type_id);
        let focus = focus || self.card_focus;
        if self.tour.is_shown() {
            self.engine = None;
        }
        self.tour.stop(app);
        self.starting = None;
        if lesson.steps.is_empty() || !self.tour.start(app, opener) {
            return;
        }
        self.offer.hide();
        self.window.close();
        let engine = Engine::new(lesson, index);
        self.starting = Some(Starting { engine, focus });
        if self.tour.is_shown() {
            self.show_tour();
        }
    }

    /// The project of the tour is open: its card takes the place of a lesson that ran.
    fn show_tour(&mut self) {
        if let Some(s) = self.starting.take() {
            self.engine = Some(s.engine);
            self.refocus = s.focus;
            self.shown_step = None;
        }
    }

    /// Start the lesson `id`: from step 1, or where it stopped (resume, design C.3).
    pub fn start(
        &mut self,
        app: &mut AppState,
        id: &str,
        from_start: bool,
        ctx: &Context,
        cx_probes: &ScriptProbes,
    ) {
        self.ensure(app);
        let Some(lesson) = self.lessons.as_ref().and_then(|l| l.get(id)).cloned() else {
            app.toast(
                Status::Warning,
                format!("The lesson {id:?} is not available."),
            );
            return;
        };
        let index = if from_start {
            0
        } else {
            let sources = Sources {
                probes: cx_probes,
                registry: &HitRegistry::frame(ctx),
                opened_template: self.opened_template.clone(),
                card_focus: false,
            };
            let facts = self.facts.build(app, &lesson, &lesson.steps[0], &sources);
            self.progress().resume_index(&lesson, &facts)
        };
        self.offer.hide();
        self.window.close();
        self.tour.stop(app);
        self.starting = None;
        self.engine = Some(Engine::new(lesson, index));
        self.shown_step = None;
        self.save(app);
    }

    /// Start the first lesson that is not done (the Welcome card and the offer).
    pub fn start_first_open(&mut self, app: &mut AppState, ctx: &Context, probes: &ScriptProbes) {
        self.ensure(app);
        let progress = self.progress();
        if let Some(id) = progress.first_open(self.lessons()).map(|l| l.id.clone()) {
            self.start(app, &id, false, ctx, probes);
        }
    }

    /// Apply a command of the Tutorial actions (`tutorial.next` and the others).
    pub fn command(&mut self, app: &mut AppState, event: Event<'_>) {
        let now = app.clock();
        if self.tour.is_shown() && matches!(event, Event::Skip) {
            self.skip_chapter();
            return;
        }
        if let Some(e) = self.engine.as_mut() {
            let effects = e.on(event, now);
            self.apply(app, effects);
        }
    }

    /// Go to the first node of the next chapter of the tour.
    fn skip_chapter(&mut self) {
        let Some(e) = &self.engine else {
            return;
        };
        let next = self.tour.tour().and_then(|t| t.next_chapter(e.index()));
        if let Some(next) = next {
            let e = Engine::new(e.lesson().clone(), next);
            self.announcement = Some(e.announcement());
            self.engine = Some(e);
        }
    }

    /// Follow the project of the tour, and show the node of its step.
    fn follow_tour(&mut self, ctx: &egui::Context, app: &mut AppState, opener: &Opener) {
        if !self.tour.is_running() {
            return;
        }
        let shown = self.tour.is_shown();
        match self.tour.follow(app, opener) {
            TourState::Opening => {}
            TourState::Shown => {
                self.show_tour();
                if let Some(e) = &self.engine {
                    self.tour.show_step(ctx, app, e.index());
                }
            }
            TourState::Ended => {
                self.tour.stop(app);
                self.starting = None;
                if shown {
                    self.engine = None;
                }
            }
        }
    }

    /// One frame: the facts, the engine, the card, the Tutorials window and the offer.
    pub fn ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, opened_template: Option<String>) {
        self.ensure(cx.app);
        self.opened_template = opened_template;
        let reg = HitRegistry::frame(ctx);
        let opener = cx.ext.get_or_default::<Opener>();
        self.follow_tour(ctx, cx.app, opener);
        if self.is_lesson() {
            let probes = cx.ext.get_or_default::<ScriptProbes>();
            self.feed_facts(cx.app, probes, &reg);
        }
        let lesson = self.engine.as_ref().map(|e| e.lesson().id.as_str());
        cx.app.ui.node_captions = map_card::captions(cx.app, lesson);
        self.pane_cycle(ctx, cx.app);
        self.card(ctx, cx.app, &reg);
        let view = LessonsView {
            lessons: self.lessons().to_vec(),
            progress: self.progress(),
            errors: self.lessons.as_ref().map_or(0, |l| l.errors.len()),
            tour: self.tour.tour().cloned(),
            place: self.tour.place(),
            registry: cx.app.registry().clone(),
        };
        match self.window.ui(ctx, &view) {
            Some(Choice::Lesson { lesson, from_start }) => {
                let probes = cx.ext.get_or_default::<ScriptProbes>().clone();
                self.start(cx.app, &lesson, from_start, ctx, &probes);
            }
            Some(Choice::Tour(type_id)) => {
                let opener = cx.ext.get_or_default::<Opener>();
                self.start_tour(cx.app, opener, type_id.as_deref(), true);
            }
            None => {}
        }
        let area = reg.pane("viewport").map_or(ctx.content_rect(), |e| e.rect);
        let (_, first_minutes) = self.minutes(cx.app);
        match self.offer.ui(ctx, area, first_minutes) {
            Some(OfferChoice::Start) => {
                self.set_offer_seen(cx.app);
                let probes = cx.ext.get_or_default::<ScriptProbes>().clone();
                self.start_first_open(cx.app, ctx, &probes);
            }
            Some(OfferChoice::NotNow) => self.set_offer_seen(cx.app),
            None => {}
        }
        self.schedule_repaint(ctx, cx.app);
        let probe = self.probe();
        cx.ext.get_or_default::<ScriptProbes>().set(PANE, probe);
    }

    /// Ask for the next frame only when something can change without input: the pulse of the
    /// outline, the automatic advance of a met step, and a slow poll of the facts while the
    /// lesson waits. Input repaints by itself.
    fn schedule_repaint(&self, ctx: &Context, app: &AppState) {
        if self.starting.is_some() {
            // the project of the tour is read in the background
            ctx.request_repaint_after_secs(OPEN_POLL_S);
        }
        let Some(engine) = &self.engine else {
            return;
        };
        let now = app.clock();
        let reduce = theme::current(ctx).settings.reduce_motion;
        let pulsing = !reduce && (0.0..PULSE_TOTAL_S).contains(&(now - self.entered_at));
        if pulsing || self.shown_step.is_none() {
            ctx.request_repaint();
        } else if let Some(s) = engine.advance_in(now) {
            ctx.request_repaint_after_secs((s as f32).min(POLL_S));
        } else {
            ctx.request_repaint_after_secs(POLL_S);
        }
    }

    /// The card's stop in the F6 cycle, between the last pane and the first: F6 from the last
    /// pane (or Shift+F6 from the first) focuses the card's main button instead of wrapping;
    /// the next F6 (Shift+F6) leaves it for the first (last) pane.
    fn pane_cycle(&mut self, ctx: &Context, app: &mut AppState) {
        if self.card_stop && !self.card_focus && !self.refocus {
            // the focus left the card another way (a click)
            self.card_stop = false;
        }
        let n = PANES.len();
        let pane = app.ui.pane;
        let last = self.last_pane;
        if self.engine.is_some() && pane != last {
            let forward = pane == (last + 1) % n;
            let wrapped = (last == n - 1 && pane == 0) || (last == 0 && pane == n - 1);
            if self.card_stop {
                self.card_stop = false;
                app.ui.pane = if forward { 0 } else { n - 1 };
                if self.card_focus {
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                }
            } else if wrapped {
                self.card_stop = true;
                self.refocus = true;
                app.ui.pane = last;
            }
        } else if self.engine.is_none() {
            self.card_stop = false;
        }
        self.last_pane = app.ui.pane;
    }

    fn feed_facts(&mut self, app: &mut AppState, probes: &ScriptProbes, reg: &HitRegistry) {
        let Some(engine) = &self.engine else {
            return;
        };
        let sources = Sources {
            probes,
            registry: reg,
            opened_template: self.opened_template.clone(),
            card_focus: self.card_focus,
        };
        let facts = self
            .facts
            .build(app, engine.lesson(), engine.step(), &sources);
        self.command(app, Event::Facts(&facts));
    }

    fn apply(&mut self, app: &mut AppState, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::SaveProgress => self.save(app),
                Effect::Announce(text) => self.announcement = Some(text),
                Effect::Finish => {
                    self.stop_shown_tour(app);
                    if let Some(e) = self.engine.take() {
                        app.toast(
                            Status::Ok,
                            format!("Lesson complete: {}.", e.lesson().title),
                        );
                    }
                }
                Effect::Close => {
                    self.stop_shown_tour(app);
                    self.engine = None;
                }
            }
        }
    }

    /// The card closes: the tour stops, but not a tour that waits for its project while the card
    /// shows a lesson.
    fn stop_shown_tour(&mut self, app: &mut AppState) {
        if self.tour.is_shown() {
            self.tour.stop(app);
        }
    }

    /// Record the running lesson's place and write the progress into the prefs.
    fn save(&mut self, app: &mut AppState) {
        if self.tour.is_shown() {
            // the tour keeps its own place
            return;
        }
        let mut progress = self.progress();
        if let Some(e) = &self.engine {
            progress.record(e.lesson(), e.index(), e.finished());
        }
        let mut prefs = app.prefs.clone();
        progress.write(&mut prefs.extra);
        app.prefs.extra = prefs.extra.clone();
        app.queue(Action::SetPrefs(Box::new(prefs)));
        self.progress = Some(progress);
    }

    /// Draw the card, the outline and the arrow, and act on the card's buttons.
    fn card(&mut self, ctx: &Context, app: &mut AppState, reg: &HitRegistry) {
        let Some(engine) = &self.engine else {
            self.card_focus = false;
            self.target_found = None;
            app.ui.graph_ports.clear();
            return;
        };
        let key = (engine.lesson().id.clone(), engine.index());
        let entered = self.shown_step.as_ref() != Some(&key);
        if entered {
            self.shown_step = Some(key);
            self.entered_at = app.clock();
            self.announcement = Some(engine.announcement());
        }
        let step = engine.step().clone();
        // the ports of the step show on their cards even when the cards are folded
        app.ui.graph_ports = step_ports(app, &step);
        let target_rect = step.target.as_ref().and_then(|t| resolve(app, reg, t));
        // a new step whose node is out of the graph's view: the graph pans to it, once
        if entered
            && target_rect.is_none()
            && let Some(id) = step.target.as_ref().and_then(|t| target_node(app, t))
        {
            app.ui.graph_reveal = Some(id);
        }
        app.ui.inspector_reveal = self.reveal.ask(
            ctx,
            app,
            reg,
            (&engine.lesson().id, engine.index()),
            step.target.as_ref(),
        );
        self.target_found = step.target.as_ref().map(|_| target_rect.is_some());
        let pane = reg.pane("viewport").map_or(ctx.content_rect(), |e| e.rect);
        let size = self
            .card_size
            .unwrap_or(Vec2::new(CARD_WIDTH, FIRST_HEIGHT));
        // the card stays below the toolbar of the 3D view
        let view_area = reg.by_label("Viewport image").map_or(pane, |e| e.rect);
        let rect = card_rect(view_area, size, target_rect);
        let sheet_open = !reg.by_role(HitRole::Sheet).is_empty();
        if let Some(target) = target_rect {
            let reduce = theme::current(ctx).settings.reduce_motion;
            let alpha = pulse(app.clock() - self.entered_at, reduce);
            // the arrow only runs inside the 3D view; elsewhere it would cross other controls
            let in_view = pane.intersects(target);
            spotlight(ctx, target, (!sheet_open && in_view).then_some(rect), alpha);
        }
        let keymap = self.keymap.get_or_insert_with(Keymap::new);
        let hint = missing_hint(app, keymap, step.target.as_ref(), target_rect.is_some());
        let last_chapter = self
            .tour
            .tour()
            .is_none_or(|t| t.next_chapter(engine.index()).is_none());
        let view = CardView {
            engine,
            hint: hint.as_deref(),
            announcement: self.announcement.as_deref(),
            refocus: std::mem::take(&mut self.refocus),
            header: self
                .tour
                .is_shown()
                .then(|| self.tour.header(engine.index())),
            last_chapter,
            card_focus: self.card_focus,
            busy: app.runs_node_action(),
        };
        let (pivot, anchor) = anchor_of(view_area, rect);
        let room = card_room(view_area);
        let place = Place {
            pivot,
            anchor,
            page_height: page_height(room, ctx.content_rect().height()),
            room,
            card_height: size.y,
        };
        let (input, drawn) = view.show(ctx, place, &mut self.tour, &mut self.map, app);
        self.card_size = Some(drawn.size());
        // egui drops the focus when Escape is pressed, before any widget runs: the focus of the
        // last frame says whether the Escape was meant for the card
        let had_focus = self.card_focus || input.focus;
        let escape = had_focus && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        self.card_focus = input.focus;
        if input.button
            && let Some(b) = &step.button
        {
            self.run_button(app, b);
        }
        let event = if input.close || escape {
            Some(Event::Close)
        } else if input.back {
            Some(Event::Back)
        } else if input.skip {
            Some(Event::Skip)
        } else if input.next {
            Some(Event::Next)
        } else {
            None
        };
        if let Some(e) = event {
            // a button pressed from the keyboard keeps the focus on the card
            self.refocus = had_focus && !matches!(e, Event::Close);
            self.command(app, e);
        }
    }

    /// Run a step's button ("Use the sample image").
    fn run_button(
        &self,
        app: &mut AppState,
        button: &terrane_app_core::tutorial::lesson::StepButton,
    ) {
        let dir = templates::find_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        match Action::from_id(&button.action, &expand_args(&button.args, &dir)) {
            Ok(a) => app.queue(a),
            Err(e) => app.toast(Status::Error, e),
        }
    }

    /// The probe `/panels/tutorial`.
    fn probe(&self) -> Value {
        let progress = self.progress();
        let engine = self.engine.as_ref();
        json!({
            "open": engine.is_some(),
            "window": self.window.is_open(),
            "offer": self.offer.is_shown(),
            "lesson": engine.map(|e| e.lesson().id.clone()),
            "step": engine.map(|e| e.index() + 1),
            "step_id": engine.map(|e| e.step().id.clone()),
            "of": engine.map(|e| e.lesson().steps.len()),
            "title": engine.map(|e| e.step().title.clone()),
            "waiting": engine.is_some_and(Engine::waiting),
            "met": engine.is_some_and(Engine::met),
            "target_found": self.target_found,
            "card_focus": self.card_focus,
            "card_stop": self.card_stop,
            "announcement": self.announcement,
            "progress": progress.lessons.iter().map(|(id, p)| {
                (id.clone(), json!({"step": p.step, "done": p.done}))
            }).collect::<serde_json::Map<_, _>>(),
            "offer_seen": progress.offer_seen,
            "tour": self.tour.probe(),
            "available": self.lessons().iter().map(|l| l.id.clone()).collect::<Vec<_>>(),
            "errors": self.lessons.as_ref().map_or(Vec::new(), |l| l.errors.clone()),
        })
    }
}

/// Where to find a target that is not on the screen now (`None` when it is found or there is
/// none).
fn missing_hint(
    app: &AppState,
    keymap: &Keymap,
    target: Option<&LessonTarget>,
    found: bool,
) -> Option<String> {
    let target = target.filter(|_| !found)?;
    let pane = match target {
        LessonTarget::Label { pane, .. } => pane.clone(),
        LessonTarget::Pane { pane } => Some(pane.clone()),
        LessonTarget::NodeType { .. } => Some("editor".into()),
    };
    let show = |what: &str, id: &str| {
        keymap
            .shortcut_text(id)
            .map(|k| format!("Show the {what} with {k}."))
    };
    let hint = match pane.as_deref() {
        Some("inspector") if !app.ui.inspector_visible => show("inspector", "view.inspector"),
        Some("sidebar") if !app.ui.sidebar_visible => show("sidebar", "view.sidebar"),
        Some("editor") if graph_hidden(app) => show("graph", "view.graph_panel"),
        Some("editor") if app.ui.editor_tab != "graph" => show("graph", "view.graph"),
        // a node outside the visible part of the graph
        Some("editor") => keymap
            .shortcut_text("view.frame")
            .map(|k| format!("Press {k} on the graph to see all of the nodes.")),
        _ => None,
    };
    Some(hint.unwrap_or_else(|| "It is not on the screen now.".into()))
}

/// The ports a step asks for: the port of its target and both ends of every wire it waits for
/// (on the first node of each type). The graph shows them on folded cards.
fn step_ports(app: &AppState, step: &Step) -> Vec<(NodeId, String)> {
    let first = |type_id: &str| {
        app.doc
            .project
            .graph
            .nodes
            .iter()
            .find(|(_, n)| n.type_id == type_id)
            .map(|(id, _)| *id)
    };
    let mut out = Vec::new();
    if let Some(t @ LessonTarget::NodeType { port: Some(p), .. }) = &step.target
        && let Some(id) = target_node(app, t)
    {
        out.push((id, p.clone()));
    }
    for c in step.done_when.walk() {
        if let Condition::EdgeAdded { from, to } = c {
            if let Some(id) = first(&from.type_id) {
                out.push((id, format!("out:{}", from.port)));
            }
            if let Some(id) = first(&to.type_id) {
                out.push((id, format!("in:{}", to.port)));
            }
        }
    }
    out
}

/// The graph panel is hidden, or the viewport is maximized over it.
fn graph_hidden(app: &AppState) -> bool {
    use terrane_app_core::layout::Maximized;
    match app.ui.layout.maximized {
        Some(Maximized::Graph) => false,
        Some(Maximized::Viewport) => true,
        None => !app.ui.layout.graph_visible,
    }
}

/// The 2 px accent outline 3 px outside the target, and the arrow from the card.
fn spotlight(ctx: &Context, target: Rect, card: Option<Rect>, alpha: f32) {
    let t = tokens(ctx);
    let color = t.accent.gamma_multiply(alpha);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        Id::unique("terrane-tutorial-spotlight"),
    ));
    painter.rect_stroke(
        target.expand(OUTLINE_GAP),
        CornerRadius::same(metrics::RADIUS_CONTROL),
        Stroke::new(STROKE, color),
        StrokeKind::Outside,
    );
    let Some((start, tip)) = card.and_then(|c| arrow(c, target)) else {
        return;
    };
    let stroke = Stroke::new(STROKE, t.accent);
    painter.line_segment([start, tip], stroke);
    let back = (start - tip).normalized() * ARROW_HEAD;
    let side = back.rot90() * 0.5;
    painter.line_segment([tip, tip + back + side], stroke);
    painter.line_segment([tip, tip + back - side], stroke);
}

/// What the card shows.
struct CardView<'a> {
    engine: &'a Engine,
    hint: Option<&'a str>,
    announcement: Option<&'a str>,
    /// Give the main button (Next, Finish or Skip step) the keyboard focus.
    refocus: bool,
    /// The line of a tour step ("Erosion. Node 59 of 111"); `None` in a lesson.
    header: Option<String>,
    /// The tour is in its last chapter: there is nothing to skip to.
    last_chapter: bool,
    /// The card had the keyboard focus in the last frame.
    card_focus: bool,
    /// A node action runs (a render): the step does not wait for the user.
    busy: bool,
}

impl CardView<'_> {
    /// Draw the card at `place`; returns what its controls did and its rect.
    fn show(
        &self,
        ctx: &Context,
        place: Place,
        tour: &mut TourHost,
        map: &mut MapParts,
        app: &mut AppState,
    ) -> (CardInput, Rect) {
        let t = tokens(ctx);
        let mut input = CardInput::default();
        let area = egui::Area::new(Id::unique("terrane-tutorial-card"))
            .order(egui::Order::Middle)
            .pivot(place.pivot)
            .fixed_pos(place.anchor)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(metrics::BORDER, t.control_border))
                    .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
                    .inner_margin(Margin::same(12))
                    .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.set_width(CARD_WIDTH - 24.0);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        self.header(ui, &mut input);
                        if self.header.is_some() {
                            let index = self.engine.index();
                            let (h, had) = (place.page_height, self.card_focus);
                            tour.step_ui(ui, app, index, h, had, &mut input.focus);
                        } else {
                            self.body(ui, &mut input);
                            let lesson = &self.engine.lesson().id;
                            input.focus |= map.show(ui, app, lesson, place.room, place.card_height);
                        }
                        self.footer(ui, &mut input);
                    });
            });
        let rect = area.response.rect;
        let e = self.engine;
        let of = e.lesson().steps.len();
        let group = format!(
            "{CARD_LABEL}: {}, step {} of {of}",
            e.lesson().title,
            e.index() + 1
        );
        ctx.accesskit_node_builder(area.response.id, |b| {
            b.set_role(egui::accesskit::Role::Group);
            b.set_label(group.clone());
        });
        if let Some(text) = self.announcement {
            ctx.accesskit_node_builder(Id::unique("terrane-tutorial-live"), |b| {
                b.set_role(egui::accesskit::Role::Label);
                b.set_live(egui::accesskit::Live::Polite);
                b.set_label(text.to_string());
            });
        }
        HitRegistry::register(
            ctx,
            HitEntry::new(CARD_LABEL, HitRole::Popover, rect)
                .with_value(format!("step {} of {of}", e.index() + 1)),
        );
        HitRegistry::register(
            ctx,
            HitEntry::new(PANE, HitRole::Pane, rect).with_pane(PANE),
        );
        (input, rect)
    }

    fn header(&self, ui: &mut egui::Ui, input: &mut CardInput) {
        let t = tokens(ui.ctx());
        let e = self.engine;
        let of = e.lesson().steps.len();
        ui.horizontal(|ui| {
            let title = match &self.header {
                Some(tour) => tour.clone(),
                None => format!("{CARD_LABEL} \u{b7} {}", e.lesson().title),
            };
            ui.label(TextRole::Caption.rich(&title).color(t.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui.add(IconButton::new(Icon::Close, CLOSE));
                input.focus |= r.has_focus();
                input.close |= r.clicked();
            });
        });
        if self.header.is_some() {
            // the line above has the number
            return;
        }
        let step_text = format!("Step {} of {of}", e.index() + 1);
        let fraction = (e.index() + 1) as f32 / of.max(1) as f32;
        ui.add(
            ProgressBar::new(Some(fraction))
                .label(step_text)
                .percent(false),
        );
    }

    fn body(&self, ui: &mut egui::Ui, input: &mut CardInput) {
        let t = tokens(ui.ctx());
        let step = self.engine.step();
        let r = ui.label(TextRole::Title.rich(&step.title).color(t.text));
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(&step.title, HitRole::Label, &r).with_pane(PANE),
        );
        for sentence in &step.body {
            ui.add(egui::Label::new(TextRole::Body.rich(sentence).color(t.text)).wrap());
        }
        if let Some(words) = &step.look_for {
            let mut text = format!("{LOOK_FOR} {words}");
            if let Some(h) = self.hint {
                text.push(' ');
                text.push_str(h);
            }
            ui.add(egui::Label::new(TextRole::Caption.rich(&text).color(t.text_secondary)).wrap());
        }
        if let Some(b) = &step.button {
            let r = ui.add(Button::new(&b.label).dense(true));
            note_focus(&r, input);
            input.button |= r.clicked();
        }
    }

    fn footer(&self, ui: &mut egui::Ui, input: &mut CardInput) {
        let t = tokens(ui.ctx());
        let e = self.engine;
        // a manual step has no status: Next is the way on
        let status = if e.met() {
            Some((Icon::Success, DONE, t.ok))
        } else if e.waiting() {
            Some((Icon::Clock, WAITING, t.text_secondary))
        } else {
            None
        };
        if let Some((icon, text, color)) = status {
            ui.horizontal(|ui| {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::splat(metrics::ICON), egui::Sense::hover());
                if self.busy && !e.met() {
                    // the row keeps its place, so that the buttons do not move
                    return;
                }
                icons::paint(ui, r, icon, metrics::ICON, color);
                let label = ui.label(TextRole::Caption.rich(text).color(t.text));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(text, HitRole::Label, &label).with_pane(PANE),
                );
            });
        }
        ui.horizontal(|ui| {
            let back = ui.add_enabled(e.index() > 0, Button::new(BACK).dense(true));
            note_focus(&back, input);
            input.back |= back.clicked();
            if self.header.is_some() && !self.last_chapter {
                let r = ui.add(
                    Button::new(SKIP_CHAPTER)
                        .dense(true)
                        .kind(ButtonKind::Plain),
                );
                note_focus(&r, input);
                input.skip |= r.clicked();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let primary = if e.is_last() { FINISH } else { NEXT };
                let r = if e.met() || e.is_manual() {
                    let r = ui.add(Button::primary(primary).dense(true));
                    input.next |= r.clicked();
                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input.next |= enter;
                    r
                } else {
                    let r = ui.add(Button::new(SKIP).dense(true).kind(ButtonKind::Plain));
                    input.skip |= r.clicked();
                    r
                };
                if self.refocus {
                    r.request_focus();
                }
                note_focus(&r, input);
            });
        });
    }
}

/// Note the focus of a card control.
fn note_focus(r: &egui::Response, input: &mut CardInput) {
    input.focus |= r.has_focus();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
    }

    #[test]
    fn a_step_names_its_target_port_and_both_ends_of_its_wires() {
        let mut reg = terrane_core::registry::Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut app = AppState::new(Arc::new(reg));
        let g = &mut app.doc.project.graph;
        let water = g.add_node(terrane_core::graph::NodeDoc::new("water.water_bodies"));
        let tint = g.add_node(terrane_core::graph::NodeDoc::new("color.water_tint"));
        let step: Step = serde_json::from_value(json!({
            "id": "water-depth", "title": "T", "body": ["B."],
            "target": {"node_type": "water.water_bodies", "port": "out:water_depth"},
            "look_for": "Water depth.",
            "done_when": {"kind": "all", "of": [
                {"kind": "edge_added", "from": {"type": "water.water_bodies", "port": "water_depth"},
                 "to": {"type": "color.water_tint", "port": "water_depth"}},
                {"kind": "edge_added", "from": {"type": "water.water_bodies", "port": "water_type"},
                 "to": {"type": "color.water_tint", "port": "water_type"}}]}
        }))
        .expect("step");
        let ports = step_ports(&app, &step);
        for want in [
            (water, "out:water_depth"),
            (tint, "in:water_depth"),
            (water, "out:water_type"),
            (tint, "in:water_type"),
        ] {
            assert!(
                ports.contains(&(want.0, want.1.to_string())),
                "{want:?} in {ports:?}"
            );
        }
    }

    #[test]
    fn the_card_moves_away_from_its_target() {
        let pane = rect(240.0, 76.0, 1060.0, 518.0);
        let size = Vec2::new(320.0, 200.0);
        let bottom_right = card_rect(pane, size, None);
        // above the tool bar and the caption line of the 3D view
        assert_eq!(bottom_right, rect(968.0, 320.0, 320.0, 200.0));
        assert!(bottom_right.bottom() <= pane.bottom() - BOTTOM_RESERVE);
        let under = rect(1100.0, 450.0, 40.0, 24.0);
        assert_eq!(
            card_rect(pane, size, Some(under)).min,
            Pos2::new(252.0, 320.0)
        );
        let wide = rect(240.0, 400.0, 1060.0, 24.0);
        assert_eq!(
            card_rect(pane, size, Some(wide)).min,
            Pos2::new(968.0, 88.0)
        );
        let far = rect(10.0, 10.0, 20.0, 20.0);
        assert_eq!(card_rect(pane, size, Some(far)), bottom_right);
    }

    /// The 3D view of a window of 1600x1000: a card as high as its room ends above the tool bar
    /// and the caption line.
    #[test]
    fn the_highest_card_stays_above_the_tool_bar() {
        let view = rect(272.0, 120.0, 1008.0, 496.0);
        let size = Vec2::new(CARD_WIDTH, card_room(view));
        let card = card_rect(view, size, None);
        assert_eq!(card.top(), view.top() + CARD_MARGIN);
        assert_eq!(card.bottom(), view.bottom() - BOTTOM_RESERVE);
    }

    #[test]
    fn the_card_is_anchored_at_its_corner_of_the_view() {
        let pane = rect(240.0, 76.0, 1060.0, 518.0);
        let size = Vec2::new(320.0, 200.0);
        let br = card_rect(pane, size, None);
        assert_eq!(anchor_of(pane, br), (Align2::RIGHT_BOTTOM, br.max));
        let tr = card_rect(pane, size, Some(rect(240.0, 400.0, 1060.0, 24.0)));
        assert_eq!(anchor_of(pane, tr), (Align2::RIGHT_TOP, tr.right_top()));
    }

    #[test]
    fn the_arrow_runs_from_the_card_edge_to_the_outline() {
        let card = rect(600.0, 400.0, 300.0, 200.0);
        let target = rect(100.0, 450.0, 100.0, 100.0);
        let (start, tip) = arrow(card, target).expect("apart");
        assert_eq!(start, Pos2::new(600.0, 500.0));
        assert_eq!(tip, Pos2::new(203.0, 500.0));
        assert!(
            arrow(card, rect(650.0, 450.0, 10.0, 10.0)).is_none(),
            "overlap"
        );
    }

    #[test]
    fn the_outline_pulses_twice_unless_motion_is_reduced() {
        assert_eq!(pulse(0.0, false), 1.0);
        assert!((pulse(0.3, false) - 0.3).abs() < 1e-6);
        assert_eq!(pulse(PULSE_TOTAL_S, false), 1.0);
        assert_eq!(pulse(0.3, true), 1.0);
        assert_eq!(pulse(-1.0, false), 1.0);
    }
}
