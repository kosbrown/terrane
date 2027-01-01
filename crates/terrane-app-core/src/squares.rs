//! The squares of a running preview or build: which progress they show, when they come and go, and where
//! they are drawn (the bar with the Graph and Stack tabs or the status bar, as
//! [`ProgressPlace`] says, else over the 3D view).
//!
//! The evaluator counts ([`NodeProgress`]); [`PreviewSquares`] decides what is calm to show:
//!
//! - A request shows its squares when it has run for [`SHOW_AFTER`]. Most previews are quicker
//!   and show nothing.
//! - Every rung (256, 512, 1024 px ...) runs the nodes again, so each has its own squares. The
//!   squares of a finished rung stay full, and they start again only for a rung that runs
//!   longer than [`SHOW_AFTER`]. So the quick first rungs do not make the squares jump back, and
//!   a long rung shows its own true count instead of a full row while the app still works.
//! - A new request (each step of a drag on a value) holds the squares of the old one, still,
//!   until its own are due after [`SHOW_AFTER`] or it ends. So they never start again at every
//!   step, and they do not blink when the steps are uneven or when the old request is slow to
//!   stop: while the app works, squares that are on the screen stay on the screen.
//! - Squares stay for [`SHOW_AT_LEAST`] from the frame that first showed them, so a request
//!   that is a little longer than the delay does not flash them. This is only for a window: the
//!   automation and the tests see the state as it is.
//!
//! A build is another process: it sends the states of its nodes, and they show at once.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Rect, Ui};
use terrane_core::eval::progress::{NodeProgress, NodeRun};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::{graph_tokens, tokens};
use terrane_ui_kit::tokens::Tokens;
use terrane_ui_kit::widgets::node_squares::{self, Square, SquaresLayout};

use crate::state::prefs::ProgressPlace;

/// A running request, and each rung after the first shown one, has its squares after this time.
pub const SHOW_AFTER: Duration = Duration::from_millis(250);
/// Squares that are on the screen stay at least this long.
pub const SHOW_AT_LEAST: Duration = Duration::from_millis(400);

/// A progress that is due at `at`.
#[derive(Clone, Debug)]
struct Next {
    res: u32,
    progress: Arc<NodeProgress>,
    at: Instant,
}

/// The progress on the screen.
#[derive(Clone, Debug)]
struct Shown {
    res: u32,
    progress: Arc<NodeProgress>,
    /// The first frame that showed it.
    since: Instant,
}

/// Which progress the squares show at a time. The caller gives the time, so the rules are
/// testable without waiting.
#[derive(Clone, Debug, Default)]
pub struct PreviewSquares {
    /// Start of the running request.
    started: Option<Instant>,
    current: Option<Shown>,
    /// `current` belongs to a request that was replaced.
    held: bool,
    /// Takes the place of `current` at its own time.
    next: Option<Next>,
    /// No request runs: `current` goes at this time.
    until: Option<Instant>,
}

impl PreviewSquares {
    fn expire(&mut self, now: Instant) {
        if self.until.is_some_and(|u| u <= now) {
            self.current = None;
            self.until = None;
        }
    }

    /// A new request replaces the running one.
    pub fn request(&mut self, now: Instant) {
        self.expire(now);
        self.next = None;
        self.started = Some(now);
        self.held = self.current.is_some();
        self.until = None;
    }

    /// The rung of `res` px of the running request begins, or begins again after a GPU fault.
    pub fn rung(&mut self, now: Instant, res: u32, progress: Arc<NodeProgress>) {
        let Some(started) = self.started else {
            return;
        };
        let at = match (&self.next, &self.current) {
            // the same rung again: its finished nodes stay finished
            (Some(n), _) if n.res == res => n.at,
            (_, Some(c)) if !self.held && c.res == res => now,
            (_, Some(_)) if !self.held => now + SHOW_AFTER,
            _ => started + SHOW_AFTER,
        };
        self.next = Some(Next { res, progress, at });
    }

    /// The newest step of the running request, also when its squares do not show yet.
    pub fn running(&self) -> Option<(u32, &Arc<NodeProgress>)> {
        self.started?;
        let next = self.next.as_ref().map(|n| (n.res, &n.progress));
        let current = self.current.as_ref().filter(|_| !self.held);
        next.or(current.map(|c| (c.res, &c.progress)))
    }

    /// The request finished or failed.
    pub fn end(&mut self, now: Instant) {
        self.next = None;
        self.started = None;
        self.until = self.current.as_ref().map(|c| c.since + SHOW_AT_LEAST);
        self.expire(now);
    }

    /// The user or the app cancelled the request.
    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// The progress to show in the frame at `now`. `linger` keeps the squares of a finished
    /// request for [`SHOW_AT_LEAST`].
    pub fn at(&mut self, now: Instant, linger: bool) -> Option<&NodeProgress> {
        if self.started.is_none() && !linger {
            self.cancel();
        }
        self.expire(now);
        if let Some(n) = self.next.take_if(|n| n.at <= now) {
            // the same rung again is no new picture
            let again = self
                .current
                .as_ref()
                .filter(|c| !self.held && c.res == n.res);
            self.current = Some(Shown {
                res: n.res,
                progress: n.progress,
                since: again.map_or(now, |c| c.since),
            });
            self.held = false;
        }
        self.current.as_ref().map(|c| &*c.progress)
    }
}

/// One node of the squares: its state, the category string of its type and its finished part in
/// percent.
pub type NodeSquare = (NodeRun, &'static str, u8);

/// The squares of this frame and the bar that the user chose for them. Whoever draws them takes
/// them out: that bar first, then the 3D view, so they are never in two places. While the graph
/// is maximised there is no 3D view: the graph bar takes what the status bar has no space for,
/// and what neither has space for is over the graph.
#[derive(Debug, Default)]
pub struct FrameSquares(pub Option<Vec<NodeSquare>>, pub ProgressPlace);

/// The colour of a node's category, as on its card.
pub fn category_color(t: &Tokens, cat: &str) -> egui::Color32 {
    t.pack_color(cat)
}

fn square(t: &Tokens, (run, cat, percent): NodeSquare) -> Square {
    match run {
        NodeRun::Waiting => Square::Waiting,
        NodeRun::Running => Square::Running(percent),
        NodeRun::Done => Square::Done(category_color(t, cat)),
        NodeRun::Failed => Square::Failed,
    }
}

/// Draw the squares in the `free` part of the bar with the Graph and Stack tabs, if they belong
/// there or the 3D view does not show (`view`). With too little space they stay in `frame` for
/// the 3D view.
pub fn draw_in_bar(ui: &Ui, frame: &mut FrameSquares, free: Rect, view: bool, now: Option<f64>) {
    if view && frame.1 != ProgressPlace::GraphBar {
        return;
    }
    draw(ui, frame, now, "editor", |n, words, ppp| {
        node_squares::in_bar(free, n, words, ppp)
    });
}

/// The squares in the status bar begin at a multiple of this, so they hold still while the
/// numbers of the texts before them get wider or narrower.
const STATUS_STEP: f32 = 24.0;

/// As [`draw_in_bar`], for the status bar.
pub fn draw_in_status(ui: &Ui, frame: &mut FrameSquares, mut free: Rect, now: Option<f64>) {
    if frame.1 != ProgressPlace::StatusBar {
        return;
    }
    free.min.x = (free.min.x / STATUS_STEP).ceil() * STATUS_STEP;
    draw(ui, frame, now, "statusbar", |n, words, ppp| {
        node_squares::in_status(free, n, words, ppp)
    });
}

/// The plate over the graph ends above the names of the ports at the bottom of the graph.
const GRAPH_BOTTOM: f32 = 32.0;

/// As [`draw_over_view`], over the maximised graph `graph`, which hides the 3D view.
pub fn draw_over_graph(ui: &Ui, frame: &mut FrameSquares, graph: Rect, now: Option<f64>) {
    draw(ui, frame, now, "editor", |n, words, ppp| {
        node_squares::over_view(graph, graph.bottom() - GRAPH_BOTTOM, &[], n, words, ppp)
    });
}

/// Draw the squares that the bar did not take over the 3D view `view`, on a plate of the
/// captions that ends at `bottom`. `others` are the parts of the view that are drawn there too
/// (the camera gizmo, the cards of the tools).
pub fn draw_over_view(
    ui: &Ui,
    frame: &mut FrameSquares,
    view: Rect,
    bottom: f32,
    others: &[Rect],
    now: Option<f64>,
) {
    draw(ui, frame, now, "viewport", |n, words, ppp| {
        node_squares::over_view(view, bottom, others, n, words, ppp)
    });
}

/// `now` is the time for the pulse; `None` without animations.
fn draw(
    ui: &Ui,
    frame: &mut FrameSquares,
    now: Option<f64>,
    pane: &'static str,
    place: impl FnOnce(usize, egui::Vec2, f32) -> Option<SquaresLayout>,
) {
    let Some(nodes) = &frame.0 else { return };
    let painter = ui.painter();
    let words = node_squares::words_size(painter, nodes.len());
    let Some(l) = place(nodes.len(), words, painter.pixels_per_point()) else {
        return;
    };
    let t = tokens(ui.ctx());
    let graph = graph_tokens(ui.ctx());
    let squares: Vec<Square> = nodes.iter().map(|n| square(&graph, *n)).collect();
    let done = nodes.iter().filter(|n| n.0 == NodeRun::Done).count();
    let plate = t.panel.gamma_multiply(PLATE_ALPHA);
    node_squares::paint(
        painter,
        &t,
        &graph,
        &l,
        &squares,
        now.map(node_squares::pulse),
        plate,
    );
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(
            node_squares::text(done, nodes.len()),
            HitRole::Label,
            l.rect(),
        )
        .with_pane(pane),
    );
    frame.0 = None;
}

/// Opacity of the plate behind words on the 3D image: the image can have any colour (a dark sky
/// in the light theme, bright snow in the dark theme), the plate keeps them readable.
pub const PLATE_ALPHA: f32 = 0.96;

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeId;

    fn rung() -> Arc<NodeProgress> {
        Arc::new(NodeProgress::of_nodes([NodeId(1), NodeId(2)]))
    }

    /// Whether `s` shows `p` at `ms`.
    struct Clock(Instant);
    impl Clock {
        fn at(&self, ms: u64) -> Instant {
            self.0 + Duration::from_millis(ms)
        }
        fn shows(&self, s: &mut PreviewSquares, ms: u64, p: &Arc<NodeProgress>) -> bool {
            s.at(self.at(ms), true)
                .is_some_and(|x| std::ptr::eq(x, &**p))
        }
        fn empty(&self, s: &mut PreviewSquares, ms: u64) -> bool {
            s.at(self.at(ms), true).is_none()
        }
    }

    #[test]
    fn a_quick_preview_shows_nothing() {
        let c = Clock(Instant::now());
        let mut s = PreviewSquares::default();
        s.request(c.at(0));
        s.rung(c.at(35), 256, rung());
        s.rung(c.at(90), 512, rung());
        assert!(c.empty(&mut s, 249));
        s.end(c.at(240));
        for ms in [240, 251, 600] {
            assert!(c.empty(&mut s, ms), "{ms}");
        }
        // events that come late do not show it again
        s.rung(c.at(300), 1024, rung());
        assert!(c.empty(&mut s, 900));
    }

    #[test]
    fn a_later_rung_starts_again_only_when_it_is_long() {
        let c = Clock(Instant::now());
        let (a, b, d, e) = (rung(), rung(), rung(), rung());
        let mut s = PreviewSquares::default();
        s.request(c.at(0));
        s.rung(c.at(40), 256, a);
        // the first rung was quick: the delay counts from the request
        s.rung(c.at(100), 512, b.clone());
        assert!(c.empty(&mut s, 200));
        assert!(c.shows(&mut s, 250, &b));
        // the next rung is quick: the full squares stay
        s.rung(c.at(1000), 1024, d.clone());
        assert!(c.shows(&mut s, 1200, &b));
        s.rung(c.at(1200), 2048, e.clone());
        assert!(c.shows(&mut s, 1449, &b));
        assert!(c.shows(&mut s, 1450, &e));
        // the same rung again after a GPU fault: at once
        s.rung(c.at(2000), 2048, d.clone());
        assert!(c.shows(&mut s, 2000, &d));
        s.end(c.at(3000));
        assert!(c.empty(&mut s, 3000));
    }

    #[test]
    fn a_drag_does_not_restart_the_squares_at_each_step() {
        let c = Clock(Instant::now());
        let (a, b) = (rung(), rung());
        let mut s = PreviewSquares::default();
        s.request(c.at(0));
        s.rung(c.at(40), 256, a.clone());
        assert!(c.shows(&mut s, 500, &a));
        // steps every 50 ms: the old squares hold still
        for k in 0..20 {
            let t = 500 + k * 50;
            s.request(c.at(t));
            s.rung(c.at(t + 35), 256, rung());
            assert!(c.shows(&mut s, t + 40, &a), "{t}");
        }
        // the drag pauses: the last request shows its own
        s.request(c.at(1500));
        s.rung(c.at(1540), 256, b.clone());
        assert!(c.shows(&mut s, 1749, &a) && c.shows(&mut s, 1750, &b));
        // one slow step: no gap between the old and the new squares
        let d = rung();
        s.request(c.at(2000));
        s.rung(c.at(2040), 256, d.clone());
        assert!(c.shows(&mut s, 2249, &b) && c.shows(&mut s, 2250, &d));
        s.cancel();
        assert!(c.empty(&mut s, 2251));
    }

    #[test]
    fn an_uneven_drag_does_not_make_the_squares_blink() {
        let c = Clock(Instant::now());
        let mut s = PreviewSquares::default();
        // short pauses, then two quick steps; a frame every 10 ms
        let steps = [0, 300, 400, 1000, 1100, 1700, 1900, 2100, 2800];
        for ms in (0..3200).step_by(10) {
            if steps.contains(&ms) {
                s.request(c.at(ms));
            }
            if ms >= 30 && steps.contains(&(ms - 30)) {
                s.rung(c.at(ms), 256, rung());
            }
            assert_eq!(c.empty(&mut s, ms), ms < 250, "{ms}");
        }
        // the new request waits for the old one to stop: no hole
        s.request(c.at(4000));
        assert!(!c.empty(&mut s, 5000));
        let a = rung();
        s.rung(c.at(5000), 256, a.clone());
        assert!(c.shows(&mut s, 5000, &a));
        // everything from the cache: the held squares go with the end of the request
        s.request(c.at(6000));
        s.end(c.at(6020));
        assert!(c.empty(&mut s, 6020));
    }

    #[test]
    fn squares_that_come_late_do_not_flash() {
        let c = Clock(Instant::now());
        let a = rung();
        let mut s = PreviewSquares::default();
        // the request before was slow to stop: the first rung begins after the delay
        s.request(c.at(0));
        assert!(c.empty(&mut s, 990));
        s.rung(c.at(1000), 256, a.clone());
        assert!(c.shows(&mut s, 1000, &a));
        s.end(c.at(1030));
        assert!(c.shows(&mut s, 1399, &a) && c.empty(&mut s, 1400));
        // no frame between the first rung and the end: nothing to keep
        s.request(c.at(2000));
        s.rung(c.at(2040), 256, a.clone());
        s.end(c.at(3000));
        assert!(c.empty(&mut s, 3000));
        // held squares that are new stay long enough, too
        s.request(c.at(4000));
        s.rung(c.at(4040), 256, a.clone());
        assert!(c.shows(&mut s, 4250, &a));
        s.request(c.at(4260));
        s.end(c.at(4290));
        assert!(c.shows(&mut s, 4649, &a) && c.empty(&mut s, 4650));
    }

    #[test]
    fn squares_do_not_flash_when_the_request_ends_just_after_they_came() {
        let c = Clock(Instant::now());
        let a = rung();
        let mut s = PreviewSquares::default();
        s.request(c.at(0));
        s.rung(c.at(40), 256, a.clone());
        assert!(c.shows(&mut s, 250, &a));
        s.end(c.at(270));
        assert!(c.shows(&mut s, 649, &a) && c.empty(&mut s, 650));
        // without lingering (the automation, tests) they end with the request
        assert!(s.at(c.at(271), false).is_none());
        // a held picture of an older request does not linger
        s.request(c.at(1000));
        s.rung(c.at(1040), 256, a.clone());
        assert!(c.shows(&mut s, 1250, &a));
        s.request(c.at(2000));
        s.end(c.at(2050));
        assert!(c.empty(&mut s, 2050));
    }
}
