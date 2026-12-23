//! The time badge of a node card (HL11; own design).
//!
//! After a preview rung, the right end of a card's info line shows how long the node's steps took
//! and how often it ran in this session ("42 ms · 3×"); a node that failed adds the error count
//! in the error colour ("1 failed"). The badge is drawn only from the zoom where card titles are
//! drawn ([`crate::view::TEXT_MIN_ZOOM`]); below it the card shows only its status dot. The
//! numbers come from [`NodeStatusInfo`], which the engine bridge fills when a rung arrives: the
//! card only formats them. Times are of a preview rung, not of a build, so the card's tooltip
//! names the rung's resolution ([`CardTiming::tooltip`]).

use egui::{Align2, FontFamily, FontId, Painter, Pos2, Rect, Ui, pos2};
use terrane_app_core::engine_bridge::{NodeStatusInfo, short_time};
use terrane_core::graph::NodeId;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};

use crate::canvas::PANE;

/// HitRegistry label of a drawn badge (its value is the badge text, its node the card's node).
pub const BADGE_LABEL: &str = "Node time";

/// Gap between the error count and the time, in canvas pixels at 100 % zoom.
const ERROR_GAP: f32 = 6.0;

/// What a card says about the node's last preview runs.
#[derive(Clone, Debug, PartialEq)]
pub struct CardTiming {
    /// Compute time of the node in its last computing rung, milliseconds.
    pub time_ms: Option<f64>,
    /// Resolution of that rung, pixels.
    pub res: Option<u32>,
    /// Rungs that computed the node in this session.
    pub runs: u32,
    /// Rungs in which the node failed in this session.
    pub errors: u32,
}

impl CardTiming {
    /// The badge of a node status; `None` before the node ran or failed once.
    pub fn of(info: &NodeStatusInfo) -> Option<Self> {
        if info.time_ms.is_none() && info.errors == 0 {
            return None;
        }
        Some(Self {
            time_ms: info.time_ms,
            res: info.time_res,
            runs: info.runs,
            errors: info.errors,
        })
    }

    /// The time and run count, e.g. "42 ms · 3×"; `None` while the node never computed.
    pub fn time_text(&self) -> Option<String> {
        self.time_ms
            .map(|ms| format!("{} · {}×", short_time(ms), self.runs))
    }

    /// The error count in words, e.g. "2 failed"; `None` without errors.
    pub fn errors_text(&self) -> Option<String> {
        (self.errors > 0).then(|| format!("{} failed", self.errors))
    }

    /// The badge as one line (time, then errors), for the HitRegistry value and the dump.
    pub fn badge_text(&self) -> String {
        [self.time_text(), self.errors_text()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// One sentence for the card's tooltip that says which rung the time is from.
    pub fn tooltip(&self) -> String {
        let time = match (self.time_ms, self.res) {
            (Some(ms), Some(res)) => format!("Last run {} on the {res} px preview", short_time(ms)),
            (Some(ms), None) => format!("Last run {}", short_time(ms)),
            (None, _) => "Not computed yet".to_string(),
        };
        let runs = plural(self.runs, "run");
        let errors = plural(self.errors, "error");
        format!("{time} · {runs} and {errors} in this session")
    }
}

/// Draw `timing` right-aligned at `right_center` of a card at zoom `z` and register the visible
/// part of the badge in the HitRegistry (pane "editor"). Returns the drawn rect.
pub fn paint(
    ui: &Ui,
    painter: &Painter,
    right_center: Pos2,
    z: f32,
    timing: &CardTiming,
    node: NodeId,
) -> Rect {
    let tokens = tokens(ui.ctx());
    let font = FontId::new(metrics::TEXT_CAPTION * z, FontFamily::Monospace);
    let mut drawn = Rect::from_min_max(right_center, right_center);
    let mut right = right_center.x;
    if let Some(text) = timing.time_text() {
        let r = painter.text(
            pos2(right, right_center.y),
            Align2::RIGHT_CENTER,
            text,
            font.clone(),
            tokens.text_secondary,
        );
        drawn = drawn.union(r);
        right = r.left() - ERROR_GAP * z;
    }
    if let Some(text) = timing.errors_text() {
        let r = painter.text(
            pos2(right, right_center.y),
            Align2::RIGHT_CENTER,
            text,
            font,
            tokens.status_text(Status::Error),
        );
        drawn = drawn.union(r);
    }
    let visible = drawn.intersect(painter.clip_rect());
    if visible.is_positive() {
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(BADGE_LABEL, HitRole::Label, visible)
                .with_node(node.0)
                .with_value(timing.badge_text())
                .with_pane(PANE),
        );
    }
    drawn
}

/// "1 run", "3 runs".
fn plural(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(time_ms: Option<f64>, res: Option<u32>, runs: u32, errors: u32) -> NodeStatusInfo {
        NodeStatusInfo {
            time_ms,
            time_res: res,
            runs,
            errors,
            ..Default::default()
        }
    }

    #[test]
    fn a_node_that_never_ran_has_no_badge() {
        assert_eq!(CardTiming::of(&NodeStatusInfo::default()), None);
    }

    #[test]
    fn the_badge_shows_time_and_runs() {
        let t = CardTiming::of(&info(Some(42.4), Some(1024), 3, 0)).expect("badge");
        assert_eq!(t.time_text().as_deref(), Some("42 ms · 3×"));
        assert_eq!(t.errors_text(), None);
        assert_eq!(t.badge_text(), "42 ms · 3×");
    }

    #[test]
    fn a_time_below_a_millisecond_is_not_shown_as_zero() {
        let t = CardTiming::of(&info(Some(0.2), Some(256), 1, 0)).expect("badge");
        assert_eq!(t.badge_text(), "<1 ms · 1×");
    }

    #[test]
    fn a_failed_node_shows_its_error_count() {
        let t = CardTiming::of(&info(None, None, 0, 2)).expect("badge");
        assert_eq!(t.time_text(), None);
        assert_eq!(t.badge_text(), "2 failed");
        let t = CardTiming::of(&info(Some(1500.0), Some(512), 1, 1)).expect("badge");
        assert_eq!(t.badge_text(), "1.5 s · 1× · 1 failed");
    }

    #[test]
    fn the_tooltip_names_the_preview_rung() {
        let t = CardTiming::of(&info(Some(42.0), Some(1024), 1, 0)).expect("badge");
        assert_eq!(
            t.tooltip(),
            "Last run 42 ms on the 1024 px preview · 1 run and 0 errors in this session"
        );
        let t = CardTiming::of(&info(None, None, 0, 3)).expect("badge");
        assert_eq!(
            t.tooltip(),
            "Not computed yet · 0 runs and 3 errors in this session"
        );
    }
}
