//! Gradient editor (K2; `Gradient` params, the Colors tab, Palette Editor): a gradient bar with
//! stop markers under it and a row for the selected stop (colour well, position, delete). The
//! bar is a drop target for [`ColorDrop`] payloads: a dropped colour adds a stop where it lands,
//! a dropped gradient replaces the whole gradient.
//!
//! Pointer: click on the bar adds a stop with the colour the gradient has there; drag a marker
//! to move its stop (stops may pass each other; selection follows the stop); drag a marker more
//! than [`TEAR_OFF`] px below the markers and let go, or double-click it, to delete it.
//!
//! Keyboard: Tab focuses each marker; Left/Right move the focused stop by 0.01 (Shift: 0.1);
//! Delete or Backspace deletes it; Insert adds a stop halfway to the next one. A gradient keeps
//! at least one stop (`terrane_color::Gradient` rule).
//!
//! HitRegistry labels (editor labelled `Gradient`): `Gradient` (pane over the bar, value = stop
//! count), `Gradient stop N` (slider, value = position, selected flag), `Stop color` (colour
//! well, see `color_well`), `Stop position` (number field), `Delete stop` (button).

use egui::{
    CornerRadius, DragAndDrop, DragValue, EventFilter, Id, Key, Mesh, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo,
};
use terrane_color::{Gradient, GradientStop, Rgba};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::Icon;
use crate::theme::controls::IconButton;
use crate::theme::tokens;
use crate::tokens::metrics;
use crate::widgets::color_well::{ColorWell, paint_checker, to_color32};

/// Height of the gradient bar.
pub const BAR_HEIGHT: f32 = 24.0;
/// Edge of a drawn stop marker (its hit area is 24 x 24).
pub const MARKER: f32 = 12.0;
/// Distance (points) below the marker row at which a dragged stop is deleted on release.
pub const TEAR_OFF: f32 = 32.0;
/// Keyboard step of a stop position (Shift: ten times).
pub const KEY_STEP: f32 = 0.01;

/// A drag-and-drop payload the gradient editor accepts (sources: swatches, palette strips,
/// gradient rows). Start a drag with [`ColorDrop::start_drag`] or `Response::dnd_set_drag_payload`.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorDrop {
    /// One colour: becomes a new stop at the drop position.
    Color(Rgba),
    /// A whole gradient: replaces the edited one.
    Gradient(Gradient),
}

impl ColorDrop {
    /// Make this the current drag payload of `ctx`.
    pub fn start_drag(self, ctx: &egui::Context) {
        DragAndDrop::set_payload(ctx, self);
    }
}

/// Gradient position (0..1) of screen x over `bar`.
pub fn pos_at(bar: Rect, x: f32) -> f32 {
    if bar.width() <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    ((x - bar.left()) / bar.width()).clamp(0.0, 1.0)
}

/// Add a stop at `pos` with the colour the gradient has there; returns its index.
pub fn add_stop(g: &mut Gradient, pos: f32) -> Option<usize> {
    if !pos.is_finite() {
        return None;
    }
    let pos = pos.clamp(0.0, 1.0);
    let color = g.sample(pos);
    g.insert(GradientStop::new(pos, color)).ok()
}

/// Apply a drop at `pos`: a colour is inserted as a stop (its index is returned), a gradient
/// replaces `g` (returns `Some(0)`). `None` when the payload is not valid.
pub fn apply_drop(g: &mut Gradient, drop: &ColorDrop, pos: f32) -> Option<usize> {
    match drop {
        ColorDrop::Color(c) => {
            if !pos.is_finite() || !c.is_finite() {
                return None;
            }
            g.insert(GradientStop::new(pos.clamp(0.0, 1.0), *c)).ok()
        }
        ColorDrop::Gradient(n) => {
            if n.is_empty() {
                return None;
            }
            *g = n.clone();
            Some(0)
        }
    }
}

/// Position for a stop inserted after stop `i` with Insert: halfway to the next stop (to the
/// previous one for the last stop; to 1.0 or 0.0 for a single stop).
pub fn midpoint_after(g: &Gradient, i: usize) -> Option<f32> {
    let s = g.stops();
    if i >= s.len() {
        return None;
    }
    let p = if i + 1 < s.len() {
        (s[i].pos + s[i + 1].pos) * 0.5
    } else if i > 0 {
        (s[i - 1].pos + s[i].pos) * 0.5
    } else if s[i].pos < 0.5 {
        (s[i].pos + 1.0) * 0.5
    } else {
        s[i].pos * 0.5
    };
    Some(p)
}

/// Move stop `i` to `pos` (clamped to 0..1); returns its new index (stops stay sorted).
pub fn move_stop(g: &mut Gradient, i: usize, pos: f32) -> Option<usize> {
    let stop = *g.stops().get(i)?;
    if !pos.is_finite() {
        return None;
    }
    g.set(i, GradientStop::new(pos.clamp(0.0, 1.0), stop.color))
        .ok()
}

/// Delete stop `i` unless it is the last one; returns whether it was deleted.
pub fn delete_stop(g: &mut Gradient, i: usize) -> bool {
    g.remove(i).is_ok()
}

/// Per-editor state: stable keys for the stops (so a drag survives reordering).
#[derive(Clone, Debug, Default)]
struct EditorState {
    keys: Vec<u64>,
    next_key: u64,
    selected: Option<u64>,
    focus_next: Option<u64>,
    grab: f32,
}

impl EditorState {
    fn sync(&mut self, len: usize) {
        if self.keys.len() != len {
            self.keys = (0..len as u64).map(|k| k + self.next_key).collect();
            self.next_key += len as u64;
            self.selected = None;
        }
    }

    fn fresh(&mut self) -> u64 {
        let k = self.next_key;
        self.next_key += 1;
        k
    }

    fn index(&self, key: Option<u64>) -> Option<usize> {
        key.and_then(|k| self.keys.iter().position(|&x| x == k))
    }

    /// Stop `from` moved to index `to`.
    fn moved(&mut self, from: usize, to: usize) {
        if from < self.keys.len() {
            let k = self.keys.remove(from);
            self.keys.insert(to.min(self.keys.len()), k);
        }
    }

    fn inserted(&mut self, at: usize) -> u64 {
        let k = self.fresh();
        self.keys.insert(at.min(self.keys.len()), k);
        k
    }
}

/// A gradient editor.
pub struct GradientEditor<'a> {
    label: String,
    gradient: &'a mut Gradient,
    stop_row: bool,
}

impl<'a> GradientEditor<'a> {
    /// An editor for `gradient`.
    pub fn new(label: impl Into<String>, gradient: &'a mut Gradient) -> Self {
        Self {
            label: label.into(),
            gradient,
            stop_row: true,
        }
    }

    /// Show the row that edits the selected stop (default on).
    pub fn stop_row(mut self, show: bool) -> Self {
        self.stop_row = show;
        self
    }
}

/// Paint `g` into `rect` (checkerboard under translucent stops).
pub fn paint_gradient(painter: &egui::Painter, rect: Rect, g: &Gradient) {
    if g.stops().iter().any(|s| s.color.a < 1.0) {
        paint_checker(&painter.with_clip_rect(rect), rect, 6.0);
    }
    const N: usize = 64;
    let mut mesh = Mesh::default();
    for i in 0..=N {
        let u = i as f32 / N as f32;
        let c = to_color32(g.sample(u));
        let x = rect.left() + u * rect.width();
        mesh.colored_vertex(Pos2::new(x, rect.top()), c);
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), c);
    }
    for i in 0..N as u32 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(mesh);
}

impl Widget for GradientEditor<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let GradientEditor {
            label,
            gradient,
            stop_row,
        } = self;
        let base = ui.make_persistent_id(("terrane-ui-kit::gradient", label.as_str()));
        let mut st: EditorState = ui.data(|d| d.get_temp(base)).unwrap_or_default();
        st.sync(gradient.len());
        let mut changed = false;

        let out = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let (frame, bar_resp) = EditorFrame::allocate(ui, base);
            let responses = frame.marker_responses(ui, gradient, &st);
            if let Some(f) = st.focus_next.take()
                && let Some(i) = st.index(Some(f))
            {
                responses[i].request_focus();
            }
            let mut edits = marker_interactions(ui, &frame, &responses, gradient, &mut st);
            if bar_resp.clicked()
                && let Some(p) = bar_resp.interact_pointer_pos()
            {
                edits.insert_at = Some(pos_at(frame.track, p.x));
            }
            changed |= apply_marker_edits(&edits, &responses, gradient, &mut st);
            let (hovering, dropped) = frame.drop_target(ui, gradient, &mut st);
            changed |= dropped;
            frame.paint(ui, gradient, &st, &responses, edits.tearing, hovering);
            frame.register_hits(ui, &label, gradient, &st, &responses, &bar_resp);
            if stop_row {
                changed |= stop_row_ui(ui, gradient, &mut st);
            }
            bar_resp
        });
        ui.data_mut(|d| d.insert_temp(base, st));
        let mut r = out.inner.union(out.response);
        if changed {
            r.mark_changed();
        }
        r
    }
}

/// The ids and rectangles of the editor in one frame.
struct EditorFrame {
    base: Id,
    /// The gradient bar.
    bar: Rect,
    /// The row of stop markers under the bar.
    row: Rect,
    /// The bar inset by half a marker on each side: the markers stay inside the widget.
    track: Rect,
    /// A marker dragged below this y is torn off (deleted on release).
    tear_y: f32,
}

impl EditorFrame {
    /// Allocate the bar and the marker row; returns the frame and the response of the bar.
    fn allocate(ui: &mut Ui, base: Id) -> (Self, Response) {
        let w = ui.available_width().max(160.0);
        let (bar, bar_resp) = ui.allocate_exact_size(Vec2::new(w, BAR_HEIGHT), Sense::CLICK);
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, metrics::MIN_TARGET), Sense::hover());
        let track = Rect::from_x_y_ranges(
            bar.left() + MARKER * 0.5..=bar.right() - MARKER * 0.5,
            bar.y_range(),
        );
        let tear_y = row.bottom() + TEAR_OFF;
        let frame = Self {
            base,
            bar,
            row,
            track,
            tear_y,
        };
        (frame, bar_resp)
    }

    /// The x of a stop position on the track.
    fn marker_x(&self, pos: f32) -> f32 {
        self.track.left() + pos * self.track.width()
    }

    /// The hit area of the marker of a stop position.
    fn marker_hit_rect(&self, pos: f32) -> Rect {
        Rect::from_center_size(
            Pos2::new(self.marker_x(pos), self.row.center().y),
            Vec2::splat(metrics::MIN_TARGET),
        )
    }

    fn marker_id(&self, key: u64) -> Id {
        self.base.with(("stop", key))
    }

    /// One response per stop, with an id that follows the stop (its key), not its index.
    fn marker_responses(&self, ui: &Ui, gradient: &Gradient, st: &EditorState) -> Vec<Response> {
        gradient
            .stops()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                ui.interact(
                    self.marker_hit_rect(s.pos),
                    self.marker_id(st.keys[i]),
                    Sense::click_and_drag(),
                )
            })
            .collect()
    }

    /// The drop target over the bar and the markers: a dropped colour adds a stop, a dropped
    /// gradient replaces this one. Returns whether a drop hovers and whether one changed the
    /// gradient.
    fn drop_target(&self, ui: &Ui, gradient: &mut Gradient, st: &mut EditorState) -> (bool, bool) {
        let drop_rect = self.bar.union(self.row);
        let drop = ui.interact(drop_rect, self.base.with("drop"), Sense::hover());
        let hovering = drop.dnd_hover_payload::<ColorDrop>().is_some();
        let Some(payload) = drop.dnd_release_payload::<ColorDrop>() else {
            return (hovering, false);
        };
        let x = drop
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()))
            .map_or(0.5, |p| pos_at(self.track, p.x));
        let replaced = matches!(*payload, ColorDrop::Gradient(_));
        let Some(j) = apply_drop(gradient, &payload, x) else {
            return (hovering, false);
        };
        if replaced {
            st.sync(0);
            st.sync(gradient.len());
            st.selected = st.keys.first().copied();
        } else {
            let k = st.inserted(j);
            st.selected = Some(k);
        }
        (hovering, true)
    }

    /// Paint the bar, the drop highlight and the markers (a torn-off marker in red, the
    /// selected one with a line to the bar, the focused one with a ring).
    fn paint(
        &self,
        ui: &Ui,
        gradient: &Gradient,
        st: &EditorState,
        responses: &[Response],
        tearing: Option<u64>,
        hovering: bool,
    ) {
        let drop_rect = self.bar.union(self.row);
        if !ui.is_rect_visible(drop_rect) {
            return;
        }
        let t = tokens(ui.ctx());
        let p = ui.painter();
        paint_gradient(p, self.bar, gradient);
        p.rect_stroke(
            self.bar,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            Stroke::new(metrics::BORDER, t.control_border),
            StrokeKind::Inside,
        );
        if hovering {
            p.rect_stroke(
                drop_rect.expand(2.0),
                CornerRadius::same(metrics::RADIUS_CONTROL),
                Stroke::new(metrics::FOCUS_RING, t.accent),
                StrokeKind::Outside,
            );
        }
        for (i, s) in gradient.stops().iter().enumerate() {
            let key = st.keys.get(i).copied();
            let x = self.marker_x(s.pos);
            let c = Pos2::new(x, self.row.center().y);
            let m = Rect::from_center_size(c, Vec2::splat(MARKER));
            let sel = st.selected.is_some() && st.selected == key;
            let focused = key
                .and_then(|k| responses.iter().find(|r| r.id == self.marker_id(k)))
                .is_some_and(Response::has_focus);
            if tearing.is_some() && tearing == key {
                p.rect(
                    m,
                    CornerRadius::same(2),
                    to_color32(s.color),
                    Stroke::new(2.0, t.error),
                    StrokeKind::Outside,
                );
                continue;
            }
            if sel {
                p.line_segment(
                    [Pos2::new(x, self.bar.bottom()), Pos2::new(x, m.top())],
                    Stroke::new(1.0, t.accent),
                );
            }
            p.rect(
                m,
                CornerRadius::same(2),
                to_color32(s.color),
                if sel {
                    Stroke::new(2.0, t.accent)
                } else {
                    Stroke::new(1.0, t.control_border)
                },
                StrokeKind::Outside,
            );
            if focused {
                p.rect_stroke(
                    m.expand(4.0),
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    Stroke::new(metrics::FOCUS_RING, t.focus),
                    StrokeKind::Outside,
                );
            }
        }
    }

    /// Register the stops (after the edits, with the positions they have now) and the bar.
    fn register_hits(
        &self,
        ui: &Ui,
        label: &str,
        gradient: &Gradient,
        st: &EditorState,
        responses: &[Response],
        bar_resp: &Response,
    ) {
        for (i, s) in gradient.stops().iter().enumerate() {
            let Some(&key) = st.keys.get(i) else { continue };
            let id = self.marker_id(key);
            let r = self.marker_hit_rect(s.pos);
            let lbl = format!("{label} stop {}", i + 1);
            let focused = ui.memory(|m| m.has_focus(id));
            if let Some(resp) = responses.iter().find(|r| r.id == id) {
                resp.widget_info(|| WidgetInfo::slider(true, f64::from(s.pos), &lbl));
            }
            let mut e = HitEntry::new(lbl.as_str(), HitRole::Slider, r)
                .with_id(id)
                .with_value(format!("{:.3}", s.pos))
                .with_selected(st.selected == Some(key));
            e.focused = focused;
            HitRegistry::register(ui.ctx(), e);
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::Pane, bar_resp)
                .with_pane(label)
                .with_value(gradient.len().to_string()),
        );
    }
}

/// What the pointer and the keys did to the markers in one frame.
#[derive(Default)]
struct MarkerEdits {
    /// The stop to delete (double click, Delete, or released below the tear-off line).
    delete: Option<usize>,
    /// The key of the stop dragged below the tear-off line.
    tearing: Option<u64>,
    /// A stop index and its new position.
    moved: Option<(usize, f32)>,
    /// Where to add a stop (Insert key, or a click on the bar).
    insert_at: Option<f32>,
}

/// Select, drag, tear off, double-click and the keys (arrows move, Delete removes, Insert adds
/// after) of each marker.
fn marker_interactions(
    ui: &Ui,
    frame: &EditorFrame,
    responses: &[Response],
    gradient: &Gradient,
    st: &mut EditorState,
) -> MarkerEdits {
    let mut edits = MarkerEdits::default();
    for (i, resp) in responses.iter().enumerate() {
        let key = st.keys[i];
        if resp.drag_started() || resp.clicked() || resp.gained_focus() {
            st.selected = Some(key);
        }
        if resp.drag_started()
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
        {
            st.grab = resp.rect.center().x - p.x;
            resp.request_focus();
        }
        if (resp.dragged() || resp.drag_stopped())
            && let Some(p) = resp.interact_pointer_pos()
        {
            if p.y > frame.tear_y && gradient.len() > 1 {
                edits.tearing = Some(key);
            } else {
                edits.moved = Some((i, pos_at(frame.track, p.x + st.grab)));
            }
        }
        if resp.drag_stopped()
            && let Some(p) = resp.interact_pointer_pos()
            && p.y > frame.tear_y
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
                        ..Default::default()
                    },
                )
            });
            let (dx, _) = crate::widgets::color_well::arrow_steps(ui);
            if dx != 0.0 {
                edits.moved = Some((i, gradient.stops()[i].pos + dx * KEY_STEP));
            }
            let (del, ins) = ui.input(|inp| {
                (
                    inp.key_pressed(Key::Delete) || inp.key_pressed(Key::Backspace),
                    inp.key_pressed(Key::Insert),
                )
            });
            if del {
                edits.delete = Some(i);
            } else if ins {
                edits.insert_at = midpoint_after(gradient, i);
            }
        }
    }
    edits
}

/// Apply a move, then an insert, then a delete; returns whether the gradient changed.
fn apply_marker_edits(
    edits: &MarkerEdits,
    responses: &[Response],
    gradient: &mut Gradient,
    st: &mut EditorState,
) -> bool {
    let mut changed = false;
    if let Some((i, pos)) = edits.moved
        && (gradient.stops()[i].pos - pos.clamp(0.0, 1.0)).abs() > 0.0
        && let Some(j) = move_stop(gradient, i, pos)
    {
        st.moved(i, j);
        changed = true;
    }
    if let Some(pos) = edits.insert_at
        && let Some(j) = add_stop(gradient, pos)
    {
        let k = st.inserted(j);
        st.selected = Some(k);
        st.focus_next = Some(k);
        changed = true;
    }
    if let Some(i) = edits.delete
        && i < st.keys.len()
        && delete_stop(gradient, i)
    {
        let had_focus = responses.get(i).is_some_and(Response::has_focus);
        st.keys.remove(i);
        let n = i.min(st.keys.len() - 1);
        st.selected = Some(st.keys[n]);
        if had_focus {
            st.focus_next = Some(st.keys[n]);
        }
        changed = true;
    }
    changed
}

/// The row of the selected stop: its colour well, its position and a delete button. Returns
/// whether the gradient changed.
fn stop_row_ui(ui: &mut Ui, gradient: &mut Gradient, st: &mut EditorState) -> bool {
    let t = tokens(ui.ctx());
    let mut changed = false;
    let sel = st.index(st.selected).unwrap_or(0).min(gradient.len() - 1);
    let stop = gradient.stops()[sel];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(
            egui::Label::new(
                TextRole::Label
                    .rich(&format!("Stop {}", sel + 1))
                    .color(t.text_secondary),
            )
            .selectable(false),
        );
        let mut c = stop.color;
        if ui.add(ColorWell::new("Stop color", &mut c)).changed()
            && gradient.set(sel, GradientStop::new(stop.pos, c)).is_ok()
        {
            changed = true;
        }
        ui.add(
            egui::Label::new(TextRole::Label.rich("at").color(t.text_secondary)).selectable(false),
        );
        let mut pos = stop.pos;
        let pr = ui
            .add_sized(
                Vec2::new(56.0, metrics::CONTROL_HEIGHT_DENSE),
                DragValue::new(&mut pos)
                    .range(0.0..=1.0)
                    .speed(0.005)
                    .fixed_decimals(2),
            )
            .accessible_name("Stop position");
        if pr.changed()
            && let Some(j) = move_stop(gradient, sel, pos)
        {
            st.moved(sel, j);
            changed = true;
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response("Stop position", HitRole::NumberField, &pr)
                .with_value(format!("{pos:.2}")),
        );
        let del = ui.add_enabled(
            gradient.len() > 1,
            IconButton::new(Icon::Trash, "Delete stop"),
        );
        if del.clicked() && delete_stop(gradient, sel) {
            st.keys.remove(sel);
            let n = sel.min(st.keys.len() - 1);
            st.selected = Some(st.keys[n]);
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bw() -> Gradient {
        Gradient::two(Rgba::BLACK, Rgba::WHITE)
    }

    #[test]
    fn positions() {
        let bar = Rect::from_min_size(Pos2::new(10.0, 0.0), Vec2::new(100.0, 24.0));
        assert_eq!(pos_at(bar, 60.0), 0.5);
        assert_eq!(pos_at(bar, -5.0), 0.0);
        assert_eq!(pos_at(bar, 500.0), 1.0);
        assert_eq!(pos_at(bar, f32::NAN), 0.0);
        assert_eq!(pos_at(Rect::NOTHING, 3.0), 0.0);
    }

    #[test]
    fn add_move_delete() {
        let mut g = bw();
        assert_eq!(add_stop(&mut g, 0.5), Some(1));
        let mid = g.stops()[1].color;
        assert_eq!(mid.to_srgb8(), g.sample(0.5).to_srgb8());
        assert_eq!(add_stop(&mut g, f32::NAN), None);
        // Moving past a neighbour changes the index.
        assert_eq!(move_stop(&mut g, 1, 1.5), Some(2));
        assert_eq!(g.stops()[2].pos, 1.0);
        assert_eq!(move_stop(&mut g, 7, 0.1), None);
        assert_eq!(move_stop(&mut g, 0, f32::NAN), None);
        assert!(delete_stop(&mut g, 2));
        assert!(delete_stop(&mut g, 1));
        assert!(!delete_stop(&mut g, 0));
        assert_eq!(g.len(), 1);
    }

    #[test]
    fn midpoints() {
        let mut g = bw();
        assert_eq!(midpoint_after(&g, 0), Some(0.5));
        assert_eq!(midpoint_after(&g, 1), Some(0.5));
        assert_eq!(midpoint_after(&g, 2), None);
        assert!(delete_stop(&mut g, 1));
        assert_eq!(midpoint_after(&g, 0), Some(0.5));
        let one = Gradient::new(vec![GradientStop::new(0.8, Rgba::WHITE)]).unwrap_or_else(|_| bw());
        assert_eq!(midpoint_after(&one, 0), Some(0.4));
    }

    #[test]
    fn drops() {
        let mut g = bw();
        let red = Rgba::rgb(1.0, 0.0, 0.0);
        assert_eq!(apply_drop(&mut g, &ColorDrop::Color(red), 0.25), Some(1));
        assert_eq!(g.stops()[1], GradientStop::new(0.25, red));
        assert_eq!(
            apply_drop(
                &mut g,
                &ColorDrop::Color(Rgba::new(f32::NAN, 0.0, 0.0, 1.0)),
                0.5
            ),
            None
        );
        let other =
            Gradient::from_colors_even(&[red, Rgba::WHITE, Rgba::BLACK]).unwrap_or_else(|_| bw());
        assert_eq!(
            apply_drop(&mut g, &ColorDrop::Gradient(other.clone()), 0.0),
            Some(0)
        );
        assert_eq!(g, other);
        let ctx = egui::Context::default();
        ColorDrop::Color(red).start_drag(&ctx);
        assert_eq!(
            DragAndDrop::payload::<ColorDrop>(&ctx).as_deref(),
            Some(&ColorDrop::Color(red))
        );
    }

    #[test]
    fn keys_follow_stops() {
        let mut st = EditorState::default();
        st.sync(3);
        assert_eq!(st.keys, vec![0, 1, 2]);
        st.moved(0, 2);
        assert_eq!(st.keys, vec![1, 2, 0]);
        let k = st.inserted(1);
        assert_eq!(st.keys, vec![1, k, 2, 0]);
        assert_eq!(st.index(Some(0)), Some(3));
        assert_eq!(st.index(None), None);
        st.selected = Some(2);
        st.sync(2);
        assert_eq!(st.selected, None);
        assert_eq!(st.keys.len(), 2);
    }

    #[test]
    fn paints() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let g = Gradient::two(Rgba::new(0.0, 0.0, 0.0, 0.5), Rgba::WHITE);
            paint_gradient(
                ui.painter(),
                Rect::from_min_size(Pos2::ZERO, Vec2::new(64.0, 8.0)),
                &g,
            );
        });
        out.textures_delta.clear();
    }
}
