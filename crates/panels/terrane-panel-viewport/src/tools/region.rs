//! Region tool (plan 4 "Viewport tools": Region). Owner: A8.
//!
//! The tool edits the first `Region` parameter (a world rectangle, or none) of the selected node.
//! Drag on the ground to draw a new rectangle, drag a corner to resize it, drag inside to move it.
//! Snap rounds the corners to a grid step (1/100 of the world, 1-2-5). The bar shows the size and
//! has "Whole world" and "Clear". Each gesture is one undo step.
//!
//! The rectangle helpers ([`rect_hit`], [`drag_rect`], [`draw_rect`]) are shared with the
//! reference overlay's placement.

use egui::{Color32, PointerButton, Pos2, Rect, Stroke, Ui, vec2};
use glam::DVec2;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_core::params::ParamValue;
use terrane_core::region::DRect;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;

use crate::options_bar::ToolOptions;
use crate::tools::transform::{
    GRAB_PT, ToolCx, draw_polyline, draw_tag, find_target, fmt_m, set_param, snap, snap_step,
};

/// What a rectangle drag moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectGrab {
    /// Draw a new rectangle.
    New,
    /// Move the whole rectangle.
    Move,
    /// Drag a corner: 0 = (min x, min y), 1 = (max x, min y), 2 = (max x, max y), 3 = (min x,
    /// max y).
    Corner(usize),
}

/// The corners of a rectangle in [`RectGrab::Corner`] order.
pub fn corners(r: &DRect) -> [DVec2; 4] {
    [
        r.min,
        DVec2::new(r.max.x, r.min.y),
        r.max,
        DVec2::new(r.min.x, r.max.y),
    ]
}

/// What a press at screen point `p` grabs on `rect` (`ground` is the ground point under `p`).
pub fn rect_hit(
    screen: &[Option<Pos2>; 4],
    rect: &DRect,
    p: Pos2,
    ground: Option<DVec2>,
) -> RectGrab {
    for (i, s) in screen.iter().enumerate() {
        if let Some(s) = s
            && s.distance(p) <= GRAB_PT
        {
            return RectGrab::Corner(i);
        }
    }
    match ground {
        Some(g) if rect.contains(g) => RectGrab::Move,
        _ => RectGrab::New,
    }
}

/// The rectangle after dragging `grab` of `start` from ground point `a` to `b`; `None` when a
/// new rectangle has no area. `step` snaps the moved corners (0 = no snap).
pub fn drag_rect(
    grab: RectGrab,
    start: Option<DRect>,
    a: DVec2,
    b: DVec2,
    step: f64,
) -> Option<DRect> {
    let sn = |v: DVec2| DVec2::new(snap(v.x, step), snap(v.y, step));
    let r = match (grab, start) {
        (RectGrab::Move, Some(s)) => {
            let mut d = b - a;
            if step > 0.0 {
                d = sn(s.min + d) - s.min;
            }
            DRect {
                min: s.min + d,
                max: s.max + d,
            }
        }
        (RectGrab::Corner(i), Some(s)) => {
            let c = corners(&s);
            let moved = sn(c[i.min(3)] + (b - a));
            DRect::new(c[(i.min(3) + 2) % 4], moved)
        }
        _ => DRect::new(sn(a), sn(b)),
    };
    let sz = r.size();
    (sz.x > 0.0 && sz.y > 0.0 && r.min.is_finite() && r.max.is_finite()).then_some(r)
}

/// Draw a draped rectangle with corner handles and a size label; returns the corners on screen.
pub fn draw_rect(
    cx: &mut ToolCx<'_>,
    r: &DRect,
    color: Color32,
    handles: bool,
    label: Option<&str>,
) -> [Option<Pos2>; 4] {
    let painter = cx.painter();
    let c = corners(r);
    let mut line = Vec::with_capacity(4 * 24 + 1);
    for i in 0..4 {
        for k in 0..24 {
            line.push(cx.screen_of(c[i].lerp(c[(i + 1) % 4], k as f64 / 24.0)));
        }
    }
    line.push(line[0]);
    draw_polyline(
        &painter,
        &line,
        Stroke::new(3.0, Color32::BLACK.gamma_multiply(0.5)),
    );
    draw_polyline(&painter, &line, Stroke::new(1.5, color));
    let scr = [
        cx.screen_of(c[0]),
        cx.screen_of(c[1]),
        cx.screen_of(c[2]),
        cx.screen_of(c[3]),
    ];
    if handles {
        for (i, s) in scr.iter().enumerate() {
            let Some(s) = s else { continue };
            if cx.map.rect.contains(*s) {
                crate::tools::transform::register_handle(cx.ui, format!("Corner {}", i + 1), *s);
            }
            painter.rect(
                Rect::from_center_size(*s, vec2(8.0, 8.0)),
                1.0,
                Color32::WHITE,
                Stroke::new(1.0, color),
                egui::StrokeKind::Middle,
            );
        }
    }
    if let (Some(text), Some(top)) = (label, scr[3].or(scr[2])) {
        draw_tag(cx.ui, &painter, top + vec2(0.0, -20.0), text, color);
    }
    scr
}

#[derive(Clone, Debug)]
struct RegionDrag {
    grab: RectGrab,
    node: NodeId,
    param: &'static str,
    start: Option<DRect>,
    a: DVec2,
}

/// The Region tool.
#[derive(Debug, Default)]
pub struct RegionTool {
    pub snap: bool,
    drag: Option<RegionDrag>,
    clear: bool,
    whole: bool,
    shown: Option<(NodeId, Option<DRect>)>,
    message: Option<String>,
}

/// "8,192 x 8,192 m".
pub fn size_text(r: &DRect) -> String {
    let s = r.size();
    format!("{} x {} m", fmt_m(s.x), fmt_m(s.y))
}

impl RegionTool {
    pub fn reset(&mut self) {
        self.drag = None;
    }

    /// One frame: pointer, then the overlay.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        let t = match find_target(cx.app, Tool::Region) {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                self.shown = None;
                self.drag = None;
                return;
            }
        };
        self.message = None;
        let cur = match t.value {
            ParamValue::Region(r) => r,
            _ => None,
        };
        let accent = tokens(cx.ui.ctx()).accent;
        let label = cur.map(|r| format!("Region {}", size_text(&r)));
        let scr = match &cur {
            Some(r) => draw_rect(cx, r, accent, true, label.as_deref()),
            None => [None; 4],
        };
        let step = if self.snap || cx.mods().ctrl {
            snap_step(cx.world_size())
        } else {
            0.0
        };
        let r = cx.response;
        if r.drag_started_by(PointerButton::Primary) && !cx.mods().alt {
            let p = cx.press_origin().unwrap_or_default();
            let g = cx.ground(p).map(|g| g.truncate());
            if let Some(a) = g {
                let grab = match &cur {
                    Some(rect) => rect_hit(&scr, rect, p, g),
                    None => RectGrab::New,
                };
                self.drag = Some(RegionDrag {
                    grab,
                    node: t.node,
                    param: t.spec.id,
                    start: cur,
                    a,
                });
            }
        }
        if let Some(d) = self.drag.clone() {
            if r.dragged_by(PointerButton::Primary)
                && let Some(now) = r.interact_pointer_pos()
                && let Some(b) = cx.ground(now)
                && let Some(nr) = drag_rect(d.grab, d.start, d.a, b.truncate(), step)
                && Some(nr) != cur
            {
                cx.commit(
                    set_param("Set region", d.node, d.param, ParamValue::Region(Some(nr))),
                    Some(format!("region/{}/{}", d.node.0, d.param)),
                );
            }
            if r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                cx.app.queue(Action::EndGesture);
            }
        }
        self.shown = Some((t.node, cur));
    }

    pub fn after_bar(&mut self, app: &mut AppState) {
        let clear = std::mem::take(&mut self.clear);
        let whole = std::mem::take(&mut self.whole);
        if !(clear || whole) {
            return;
        }
        let Ok(t) = find_target(app, Tool::Region) else {
            return;
        };
        let v = if whole {
            Some(app.doc.project.world.rect)
        } else {
            None
        };
        let label = if whole { "Set region" } else { "Clear region" };
        app.queue(Action::Apply(set_param(
            label,
            t.node,
            t.spec.id,
            ParamValue::Region(v),
        )));
    }

    pub fn probe(&self) -> Value {
        let Some((node, r)) = &self.shown else {
            return json!({"message": self.message});
        };
        json!({
            "node": node.0,
            "rect": r.map(|r| [r.min.x, r.min.y, r.max.x, r.max.y]),
            "dragging": self.drag.as_ref().map(|d| format!("{:?}", d.grab)),
            "snap": self.snap,
        })
    }
}

impl ToolOptions for RegionTool {
    fn title(&self) -> &str {
        "Region"
    }
    fn ui(&mut self, ui: &mut Ui) {
        if let Some(m) = &self.message {
            controls::label(ui, TextRole::Body.rich(m));
            return;
        }
        let t = tokens(ui.ctx());
        let text = match self.shown.as_ref().and_then(|s| s.1) {
            Some(r) => size_text(&r),
            None => "Drag on the terrain to draw a region".into(),
        };
        controls::label(ui, TextRole::Caption.rich(&text).color(t.text_secondary));
        ui.add_space(8.0);
        controls::checkbox(ui, &mut self.snap, "Snap");
        ui.add_space(8.0);
        if ui.add(Button::new("Whole world").dense(true)).clicked() {
            self.whole = true;
        }
        if ui.add(Button::new("Clear").dense(true)).clicked() {
            self.clear = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn r(a: (f64, f64), b: (f64, f64)) -> DRect {
        DRect::new(DVec2::new(a.0, a.1), DVec2::new(b.0, b.1))
    }

    #[test]
    fn rectangles_are_drawn_moved_and_resized() {
        let a = DVec2::new(10.0, 20.0);
        let b = DVec2::new(110.0, 70.0);
        assert_eq!(
            drag_rect(RectGrab::New, None, b, a, 0.0),
            Some(r((10.0, 20.0), (110.0, 70.0)))
        );
        assert_eq!(drag_rect(RectGrab::New, None, a, a, 0.0), None);
        let s = r((0.0, 0.0), (100.0, 100.0));
        assert_eq!(
            drag_rect(RectGrab::Move, Some(s), a, a + DVec2::new(5.0, -5.0), 0.0),
            Some(r((5.0, -5.0), (105.0, 95.0)))
        );
        // the opposite corner stays
        assert_eq!(
            drag_rect(
                RectGrab::Corner(2),
                Some(s),
                s.max,
                DVec2::new(150.0, 40.0),
                0.0
            ),
            Some(r((0.0, 0.0), (150.0, 40.0)))
        );
        assert_eq!(
            drag_rect(
                RectGrab::Corner(0),
                Some(s),
                s.min,
                DVec2::new(-12.0, 33.0),
                10.0
            ),
            Some(r((-10.0, 30.0), (100.0, 100.0)))
        );
        assert_eq!(size_text(&r((0.0, 0.0), (8192.0, 100.0))), "8,192 x 100 m");
    }

    #[test]
    fn presses_grab_corners_inside_or_new() {
        let s = r((0.0, 0.0), (100.0, 100.0));
        let scr = [
            Some(pos2(0.0, 100.0)),
            Some(pos2(100.0, 100.0)),
            Some(pos2(100.0, 0.0)),
            None,
        ];
        assert_eq!(
            rect_hit(&scr, &s, pos2(99.0, 2.0), None),
            RectGrab::Corner(2)
        );
        assert_eq!(
            rect_hit(&scr, &s, pos2(50.0, 50.0), Some(DVec2::splat(50.0))),
            RectGrab::Move
        );
        assert_eq!(
            rect_hit(&scr, &s, pos2(500.0, 50.0), Some(DVec2::splat(500.0))),
            RectGrab::New
        );
        assert_eq!(corners(&s)[3], DVec2::new(0.0, 100.0));
    }
}
