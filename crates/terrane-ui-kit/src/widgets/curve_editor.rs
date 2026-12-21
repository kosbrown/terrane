//! Curve editor (K2; `Curve1D` params): knots `[x, y]` with x in 0..1, joined by the monotone
//! cubic of `terrane_core::ops::curve` (Fritsch-Carlson; flat outside the end knots). The
//! editor keeps at least [`MIN_KNOTS`] knots with x strictly increasing (at least [`MIN_GAP`]
//! apart), so the value it writes is always a valid `ParamValue::Curve1D`.
//!
//! Pointer: click on an empty spot of the plot adds a knot there; drag a knot to move it (its x
//! stays between its neighbours); drag a knot more than [`TEAR_OFF`] px out of the plot and let
//! go, or double-click it, to delete it.
//!
//! Keyboard: Tab focuses each knot; arrows move the focused knot by 0.01 of the range (Shift:
//! 0.1); Delete or Backspace deletes it (focus moves to a neighbour); Insert adds a knot on the
//! curve halfway to the next knot. The row under the plot edits the selected knot's x and y.
//!
//! HitRegistry labels (editor labelled `Curve`): `Curve` (pane, value = knot count), `Curve knot
//! N` (slider, value `x, y`, selected flag), `Curve knot x`, `Curve knot y` (number fields),
//! `Delete knot` (button).

use std::ops::RangeInclusive;

use egui::{
    CornerRadius, DragValue, EventFilter, Key, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, Widget, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::Icon;
use crate::theme::controls::IconButton;
use crate::theme::tokens;
use crate::tokens::metrics;

/// Fewest knots a curve keeps.
pub const MIN_KNOTS: usize = 2;
/// Smallest x distance between two knots.
pub const MIN_GAP: f32 = 0.01;
/// Distance (points) outside the plot at which a dragged knot is deleted on release.
pub const TEAR_OFF: f32 = 32.0;
/// Margin around the plot so that the end knots stay inside the widget.
pub const MARGIN: f32 = 10.0;

/// Value of the monotone cubic through `knots` at `x` (the curve of
/// `terrane_core::ops::curve::MonotoneCurve`, evaluated in f64). Knots must be sorted by x;
/// with no knots the result is `x`, with one it is that knot's y.
pub fn eval_curve(knots: &[[f32; 2]], x: f32) -> f32 {
    let n = knots.len();
    if n == 0 {
        return x;
    }
    if n == 1 || x.is_nan() || x <= knots[0][0] {
        return knots[0][1];
    }
    if x >= knots[n - 1][0] {
        return knots[n - 1][1];
    }
    let xs: Vec<f64> = knots.iter().map(|p| f64::from(p[0])).collect();
    let ys: Vec<f64> = knots.iter().map(|p| f64::from(p[1])).collect();
    let d: Vec<f64> = (0..n - 1)
        .map(|i| {
            let h = xs[i + 1] - xs[i];
            if h > 0.0 {
                (ys[i + 1] - ys[i]) / h
            } else {
                0.0
            }
        })
        .collect();
    let mut ms = vec![0.0; n];
    ms[0] = d[0];
    ms[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        ms[i] = if d[i - 1] * d[i] <= 0.0 {
            0.0
        } else {
            (d[i - 1] + d[i]) / 2.0
        };
    }
    for i in 0..n - 1 {
        if d[i] == 0.0 {
            ms[i] = 0.0;
            ms[i + 1] = 0.0;
            continue;
        }
        let a = ms[i] / d[i];
        let b = ms[i + 1] / d[i];
        let s = a * a + b * b;
        if s > 9.0 {
            let t = 3.0 / s.sqrt();
            ms[i] = t * a * d[i];
            ms[i + 1] = t * b * d[i];
        }
    }
    let xf = f64::from(x);
    let i = (xs.partition_point(|&v| v <= xf).max(1) - 1).min(n - 2);
    let h = xs[i + 1] - xs[i];
    if h <= 0.0 {
        return knots[i][1];
    }
    let t = (xf - xs[i]) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    let v = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]
        + (t3 - 2.0 * t2 + t) * h * ms[i]
        + (-2.0 * t3 + 3.0 * t2) * ys[i + 1]
        + (t3 - t2) * h * ms[i + 1];
    v as f32
}

/// Put `knots` into the form the editor keeps: finite, x clamped to 0..1, y clamped to `y`,
/// sorted, at least [`MIN_GAP`] apart (later duplicates dropped) and at least [`MIN_KNOTS`]
/// (the identity of the range is used when fewer are left). Returns whether anything changed.
pub fn normalize_knots(knots: &mut Vec<[f32; 2]>, y: &RangeInclusive<f32>) -> bool {
    let (lo, hi) = ordered(y);
    let before = knots.clone();
    let mut v: Vec<[f32; 2]> = knots
        .iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(lo, hi)])
        .collect();
    v.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(v.len());
    for p in v {
        if out.last().is_none_or(|q| p[0] - q[0] >= MIN_GAP - 1e-6) {
            out.push(p);
        }
    }
    if out.len() < MIN_KNOTS {
        out = vec![[0.0, lo], [1.0, hi]];
    }
    *knots = out;
    *knots != before
}

/// Add a knot at `p` (x clamped to 0..1, y to `y`); returns its index, or `None` when another
/// knot is closer than [`MIN_GAP`] in x or a value is not finite.
pub fn insert_knot(
    knots: &mut Vec<[f32; 2]>,
    p: [f32; 2],
    y: &RangeInclusive<f32>,
) -> Option<usize> {
    if !(p[0].is_finite() && p[1].is_finite()) {
        return None;
    }
    let (lo, hi) = ordered(y);
    let x = p[0].clamp(0.0, 1.0);
    if knots.iter().any(|k| (k[0] - x).abs() < MIN_GAP) {
        return None;
    }
    let i = knots.partition_point(|k| k[0] < x);
    knots.insert(i, [x, p[1].clamp(lo, hi)]);
    Some(i)
}

/// The knot to insert after knot `i` with Insert: halfway in x to the next knot (or to the
/// previous one for the last knot), on the curve. `None` when there is no room.
pub fn midpoint_after(knots: &[[f32; 2]], i: usize) -> Option<[f32; 2]> {
    if knots.len() < 2 || i >= knots.len() {
        return None;
    }
    let (a, b) = if i + 1 < knots.len() {
        (knots[i][0], knots[i + 1][0])
    } else {
        (knots[i - 1][0], knots[i][0])
    };
    if b - a < 2.0 * MIN_GAP {
        return None;
    }
    let x = (a + b) * 0.5;
    Some([x, eval_curve(knots, x)])
}

/// Move knot `i` to `p`: x stays at least [`MIN_GAP`] from its neighbours and in 0..1, y in
/// `y`. Returns the position it got (the order of the knots never changes).
pub fn move_knot(
    knots: &mut [[f32; 2]],
    i: usize,
    p: [f32; 2],
    y: &RangeInclusive<f32>,
) -> Option<[f32; 2]> {
    if i >= knots.len() || !(p[0].is_finite() && p[1].is_finite()) {
        return None;
    }
    let (lo, hi) = ordered(y);
    let xmin = if i > 0 {
        knots[i - 1][0] + MIN_GAP
    } else {
        0.0
    };
    let xmax = if i + 1 < knots.len() {
        knots[i + 1][0] - MIN_GAP
    } else {
        1.0
    };
    let x = if xmin <= xmax {
        p[0].clamp(xmin, xmax)
    } else {
        knots[i][0]
    };
    knots[i] = [x, p[1].clamp(lo, hi)];
    Some(knots[i])
}

/// Delete knot `i` unless only [`MIN_KNOTS`] are left; returns whether it was deleted.
pub fn delete_knot(knots: &mut Vec<[f32; 2]>, i: usize) -> bool {
    if i < knots.len() && knots.len() > MIN_KNOTS {
        knots.remove(i);
        true
    } else {
        false
    }
}

fn ordered(r: &RangeInclusive<f32>) -> (f32, f32) {
    let (a, b) = (*r.start(), *r.end());
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if a.is_finite() && b.is_finite() && b > a {
        (a, b)
    } else {
        (0.0, 1.0)
    }
}

/// Screen mapping of a plot.
#[derive(Clone, Copy, Debug)]
struct Plot {
    rect: Rect,
    lo: f32,
    hi: f32,
}

impl Plot {
    fn value_to_screen(self, p: [f32; 2]) -> Pos2 {
        Pos2::new(
            self.rect.left() + p[0] * self.rect.width(),
            self.rect.bottom() - (p[1] - self.lo) / (self.hi - self.lo) * self.rect.height(),
        )
    }

    fn screen_to_value(self, s: Pos2) -> [f32; 2] {
        [
            (s.x - self.rect.left()) / self.rect.width().max(1.0),
            self.lo
                + (self.rect.bottom() - s.y) / self.rect.height().max(1.0) * (self.hi - self.lo),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct EditorState {
    selected: Option<usize>,
    focus_next: Option<usize>,
    grab: Vec2,
}

/// A curve editor.
pub struct CurveEditor<'a> {
    label: String,
    knots: &'a mut Vec<[f32; 2]>,
    y: RangeInclusive<f32>,
    height: f32,
}

impl<'a> CurveEditor<'a> {
    /// An editor for `knots` (y range 0..1, plot 160 px high).
    pub fn new(label: impl Into<String>, knots: &'a mut Vec<[f32; 2]>) -> Self {
        Self {
            label: label.into(),
            knots,
            y: 0.0..=1.0,
            height: 160.0,
        }
    }

    /// The y range of the plot (values are clamped to it).
    pub fn y_range(mut self, y: RangeInclusive<f32>) -> Self {
        self.y = y;
        self
    }

    /// Plot height in points (at least 80).
    pub fn height(mut self, h: f32) -> Self {
        self.height = h.max(80.0);
        self
    }
}

fn knot_label(label: &str, i: usize) -> String {
    format!("{label} knot {}", i + 1)
}

impl Widget for CurveEditor<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let CurveEditor {
            label,
            knots,
            y,
            height,
        } = self;
        let (lo, hi) = ordered(&y);
        let mut changed = normalize_knots(knots, &(lo..=hi));
        let base = ui.make_persistent_id(("terrane-ui-kit::curve", label.as_str()));
        let mut st: EditorState = ui.data(|d| d.get_temp(base)).unwrap_or_default();
        if st.selected.is_some_and(|s| s >= knots.len()) {
            st.selected = None;
        }

        let out = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let w = ui.available_width().max(160.0);
            let (outer, area) = ui.allocate_exact_size(Vec2::new(w, height), Sense::CLICK);
            area.widget_info(|| WidgetInfo::labeled(egui::Role::Canvas, ui.is_enabled(), &label));
            let plot = Plot {
                rect: outer.shrink(MARGIN),
                lo,
                hi,
            };
            let responses: Vec<Response> = knots
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let r = Rect::from_center_size(
                        plot.value_to_screen(*k),
                        Vec2::splat(metrics::MIN_TARGET),
                    );
                    ui.interact(r, base.with(("knot", i)), Sense::click_and_drag())
                })
                .collect();
            if let Some(f) = st.focus_next.take()
                && let Some(r) = responses.get(f)
            {
                r.request_focus();
            }
            let edits = knot_interactions(ui, &plot, &responses, knots, &mut st);
            changed |= edits.changed;
            changed |= add_knot_on_click(&area, &plot, knots, &mut st);
            if let Some(i) = edits.delete
                && delete_knot(knots, i)
            {
                changed = true;
                let n = i.min(knots.len() - 1);
                st.selected = Some(n);
                if responses.get(i).is_some_and(Response::has_focus) {
                    st.focus_next = Some(n);
                }
            }
            if ui.is_rect_visible(outer) {
                paint_plot(ui, outer, &plot, knots, &st, &responses, edits.tearing);
            }
            register_knots(ui, &label, &responses, knots, &st, &area);
            changed |= selected_knot_row(ui, &label, &plot, knots, &mut st);
            area
        });
        ui.data_mut(|d| d.insert_temp(base, st));
        let mut r = out.inner.union(out.response);
        if changed {
            r.mark_changed();
        }
        r
    }
}

/// What the pointer and the keys did to the knots in one frame (moves and inserts are applied
/// at once; a delete waits until the loop over the knots is done).
struct KnotEdits {
    changed: bool,
    /// The knot to delete (double click, Delete, or released outside the tear-off zone).
    delete: Option<usize>,
    /// The knot dragged outside the tear-off zone.
    tearing: Option<usize>,
}

/// Select, drag, tear off, double-click and the keys (arrows move, Delete removes, Insert adds
/// after) of each knot.
fn knot_interactions(
    ui: &Ui,
    plot: &Plot,
    responses: &[Response],
    knots: &mut Vec<[f32; 2]>,
    st: &mut EditorState,
) -> KnotEdits {
    let (lo, hi) = (plot.lo, plot.hi);
    let yr = lo..=hi;
    let tear_zone = plot.rect.expand(TEAR_OFF);
    let mut edits = KnotEdits {
        changed: false,
        delete: None,
        tearing: None,
    };
    for (i, resp) in responses.iter().enumerate() {
        if resp.drag_started() || resp.clicked() || resp.gained_focus() {
            st.selected = Some(i);
        }
        if resp.drag_started()
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
        {
            st.grab = plot.value_to_screen(knots[i]) - p;
            resp.request_focus();
        }
        if (resp.dragged() || resp.drag_stopped())
            && let Some(p) = resp.interact_pointer_pos()
        {
            if !tear_zone.contains(p) && knots.len() > MIN_KNOTS {
                edits.tearing = Some(i);
            } else {
                let v = plot.screen_to_value(p + st.grab);
                if move_knot(knots, i, v, &yr).is_some() {
                    edits.changed = true;
                }
            }
        }
        if resp.drag_stopped()
            && let Some(p) = resp.interact_pointer_pos()
            && !tear_zone.contains(p)
        {
            edits.delete = Some(i);
        }
        if resp.double_clicked() {
            edits.delete = Some(i);
        }
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (dx, dy) = crate::widgets::color_well::arrow_steps(ui);
            if dx != 0.0 || dy != 0.0 {
                let k = knots[i];
                let p = [k[0] + dx * 0.01, k[1] + dy * 0.01 * (hi - lo)];
                if move_knot(knots, i, p, &yr).is_some_and(|n| n != k) {
                    edits.changed = true;
                }
            }
            let (del, ins) = ui.input(|inp| {
                (
                    inp.key_pressed(Key::Delete) || inp.key_pressed(Key::Backspace),
                    inp.key_pressed(Key::Insert),
                )
            });
            if del {
                edits.delete = Some(i);
            } else if ins
                && let Some(m) = midpoint_after(knots, i)
                && let Some(j) = insert_knot(knots, m, &yr)
            {
                st.selected = Some(j);
                st.focus_next = Some(j);
                edits.changed = true;
            }
        }
    }
    edits
}

/// A click on the empty plot adds a knot there; returns whether one was added.
fn add_knot_on_click(
    area: &Response,
    plot: &Plot,
    knots: &mut Vec<[f32; 2]>,
    st: &mut EditorState,
) -> bool {
    if area.clicked()
        && let Some(p) = area.interact_pointer_pos()
        && let Some(j) = insert_knot(knots, plot.screen_to_value(p), &(plot.lo..=plot.hi))
    {
        st.selected = Some(j);
        st.focus_next = Some(j);
        return true;
    }
    false
}

/// Paint the field, the quarter grid, the identity diagonal, the curve and the knots (a torn-off
/// knot in red, the selected one in the accent colour, the focused one with a ring).
fn paint_plot(
    ui: &Ui,
    outer: Rect,
    plot: &Plot,
    knots: &[[f32; 2]],
    st: &EditorState,
    responses: &[Response],
    tearing: Option<usize>,
) {
    let t = tokens(ui.ctx());
    let p = ui.painter();
    p.rect(
        outer,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        t.field,
        Stroke::new(metrics::BORDER, t.control_border),
        StrokeKind::Inside,
    );
    for q in 1..4 {
        let f = q as f32 / 4.0;
        let x = plot.rect.left() + plot.rect.width() * f;
        let yv = plot.rect.top() + plot.rect.height() * f;
        p.line_segment(
            [
                Pos2::new(x, plot.rect.top()),
                Pos2::new(x, plot.rect.bottom()),
            ],
            Stroke::new(1.0, t.separator),
        );
        p.line_segment(
            [
                Pos2::new(plot.rect.left(), yv),
                Pos2::new(plot.rect.right(), yv),
            ],
            Stroke::new(1.0, t.separator),
        );
    }
    p.rect_stroke(
        plot.rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, t.separator),
        StrokeKind::Middle,
    );
    p.extend(Shape::dashed_line(
        &[plot.rect.left_bottom(), plot.rect.right_top()],
        Stroke::new(1.0, t.control_border),
        4.0,
        4.0,
    ));
    let n = 96;
    let pts: Vec<Pos2> = (0..=n)
        .map(|s| {
            let x = s as f32 / n as f32;
            plot.value_to_screen([x, eval_curve(knots, x).clamp(plot.lo, plot.hi)])
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0, t.accent)));
    for (i, k) in knots.iter().enumerate() {
        let c = plot.value_to_screen(*k);
        let sel = st.selected == Some(i);
        let focused = responses.get(i).is_some_and(Response::has_focus);
        let hot = responses.get(i).is_some_and(|r| r.hovered() || r.dragged());
        if tearing == Some(i) {
            p.circle(c, 5.0, t.field, Stroke::new(2.0, t.error));
            continue;
        }
        let (fill, stroke) = if sel {
            (t.accent, Stroke::new(2.0, t.text))
        } else {
            (t.text, Stroke::new(1.5, t.field))
        };
        p.circle(c, if hot { 6.0 } else { 5.0 }, fill, stroke);
        if focused {
            p.circle_stroke(c, 9.0, Stroke::new(metrics::FOCUS_RING, t.focus));
        }
    }
}

/// Register the knots and the plot.
fn register_knots(
    ui: &Ui,
    label: &str,
    responses: &[Response],
    knots: &[[f32; 2]],
    st: &EditorState,
    area: &Response,
) {
    for (i, resp) in responses.iter().enumerate() {
        if let Some(k) = knots.get(i) {
            let lbl = knot_label(label, i);
            resp.widget_info(|| WidgetInfo::labeled(egui::Role::Slider, true, &lbl));
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(lbl.as_str(), HitRole::Slider, resp)
                    .with_value(format!("{:.3}, {:.3}", k[0], k[1]))
                    .with_selected(st.selected == Some(i)),
            );
        }
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Pane, area)
            .with_pane(label)
            .with_value(knots.len().to_string()),
    );
}

/// The row of the selected knot: its x and y fields and a delete button. Returns whether the
/// knots changed.
fn selected_knot_row(
    ui: &mut Ui,
    label: &str,
    plot: &Plot,
    knots: &mut Vec<[f32; 2]>,
    st: &mut EditorState,
) -> bool {
    let t = tokens(ui.ctx());
    let (lo, hi) = (plot.lo, plot.hi);
    let yr = lo..=hi;
    let mut changed = false;
    let sel = st.selected.unwrap_or(0).min(knots.len().saturating_sub(1));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(
            egui::Label::new(
                TextRole::Label
                    .rich(&format!("Knot {}", sel + 1))
                    .color(t.text_secondary),
            )
            .selectable(false),
        );
        let mut k = knots[sel];
        let xl = format!("{label} knot x");
        let yl = format!("{label} knot y");
        let rx = ui
            .add_sized(
                Vec2::new(64.0, metrics::CONTROL_HEIGHT_DENSE),
                DragValue::new(&mut k[0])
                    .range(0.0..=1.0)
                    .speed(0.005)
                    .fixed_decimals(3),
            )
            .accessible_name(xl.as_str());
        let ry = ui
            .add_sized(
                Vec2::new(64.0, metrics::CONTROL_HEIGHT_DENSE),
                DragValue::new(&mut k[1])
                    .range(lo..=hi)
                    .speed(0.005 * (hi - lo))
                    .fixed_decimals(3),
            )
            .accessible_name(yl.as_str());
        if (rx.changed() || ry.changed()) && move_knot(knots, sel, k, &yr).is_some() {
            changed = true;
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(xl.as_str(), HitRole::NumberField, &rx)
                .with_value(format!("{:.3}", knots[sel][0])),
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(yl.as_str(), HitRole::NumberField, &ry)
                .with_value(format!("{:.3}", knots[sel][1])),
        );
        let del = ui.add_enabled(
            knots.len() > MIN_KNOTS,
            IconButton::new(Icon::Trash, "Delete knot"),
        );
        if del.clicked() && delete_knot(knots, sel) {
            st.selected = Some(sel.min(knots.len() - 1));
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_matches_monotone_cubic() {
        let id = [[0.0, 0.0], [1.0, 1.0]];
        assert!((eval_curve(&id, 0.3) - 0.3).abs() < 1e-6);
        assert_eq!(eval_curve(&id, -1.0), 0.0);
        assert_eq!(eval_curve(&id, 2.0), 1.0);
        assert_eq!(eval_curve(&id, f32::NAN), 0.0);
        assert_eq!(eval_curve(&[], 0.4), 0.4);
        assert_eq!(eval_curve(&[[0.5, 0.7]], 0.1), 0.7);
        // Monotone: no overshoot between monotone knots.
        let k = [[0.0, 0.0], [0.3, 0.8], [0.35, 0.82], [1.0, 1.0]];
        let mut prev = 0.0;
        for s in 0..=200 {
            let v = eval_curve(&k, s as f32 / 200.0);
            assert!(v + 1e-6 >= prev && v <= 1.0 + 1e-6);
            prev = v;
        }
        // Passes through the knots.
        for p in k {
            assert!((eval_curve(&k, p[0]) - p[1]).abs() < 1e-5);
        }
    }

    #[test]
    fn normalize() {
        let y = 0.0..=1.0;
        let mut k = vec![
            [0.5, 2.0],
            [f32::NAN, 0.0],
            [0.2, 0.1],
            [0.201, 0.3],
            [-1.0, 0.0],
        ];
        assert!(normalize_knots(&mut k, &y));
        assert_eq!(k, vec![[0.0, 0.0], [0.2, 0.1], [0.5, 1.0]]);
        assert!(!normalize_knots(&mut k, &y));
        let mut few = vec![[0.5, 0.5]];
        normalize_knots(&mut few, &(-1.0..=1.0));
        assert_eq!(few, vec![[0.0, -1.0], [1.0, 1.0]]);
        // A broken range falls back to 0..1.
        let mut k2 = vec![[0.0, 5.0], [1.0, -5.0]];
        normalize_knots(&mut k2, &(f32::NAN..=1.0));
        assert_eq!(k2, vec![[0.0, 1.0], [1.0, 0.0]]);
    }

    #[test]
    fn insert_move_delete() {
        let y = 0.0..=1.0;
        let mut k = vec![[0.0, 0.0], [1.0, 1.0]];
        assert_eq!(insert_knot(&mut k, [0.5, 0.2], &y), Some(1));
        assert_eq!(insert_knot(&mut k, [0.505, 0.2], &y), None);
        assert_eq!(insert_knot(&mut k, [f32::NAN, 0.2], &y), None);
        assert_eq!(insert_knot(&mut k, [0.75, 3.0], &y), Some(2));
        assert_eq!(k[2], [0.75, 1.0]);
        // Moving past a neighbour stops short of it.
        let m = move_knot(&mut k, 1, [0.9, 0.4], &y).unwrap_or_default();
        assert!((m[0] - 0.74).abs() < 1e-6 && m[1] == 0.4);
        assert_eq!(move_knot(&mut k, 0, [-0.5, -0.5], &y), Some([0.0, 0.0]));
        assert_eq!(move_knot(&mut k, 9, [0.0, 0.0], &y), None);
        assert!(delete_knot(&mut k, 1));
        assert!(delete_knot(&mut k, 1));
        assert!(!delete_knot(&mut k, 0));
        assert!(!delete_knot(&mut k, 5));
        assert_eq!(k.len(), MIN_KNOTS);
    }

    #[test]
    fn midpoints() {
        let k = vec![[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]];
        assert_eq!(midpoint_after(&k, 0), Some([0.25, 0.25]));
        assert_eq!(midpoint_after(&k, 2), Some([0.75, 0.75]));
        assert_eq!(midpoint_after(&k, 3), None);
        assert_eq!(midpoint_after(&[[0.0, 0.0], [0.015, 0.0]], 0), None);
        assert_eq!(midpoint_after(&[[0.0, 0.0]], 0), None);
    }

    #[test]
    fn plot_mapping_round_trips() {
        let p = Plot {
            rect: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 50.0)),
            lo: -1.0,
            hi: 1.0,
        };
        let s = p.value_to_screen([0.25, 0.5]);
        assert_eq!(s, Pos2::new(35.0, 32.5));
        assert_eq!(p.screen_to_value(s), [0.25, 0.5]);
        assert_eq!(knot_label("Curve", 0), "Curve knot 1");
    }
}
