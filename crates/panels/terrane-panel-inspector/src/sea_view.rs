//! The side view under the Sea level field of the document properties: the shown terrain seen
//! from the south, with a line at the sea level that can be dragged. The line says the height and
//! the percentile: the share of the terrain that lies below it.
//!
//! The terrain is the height the preview shows. It is sampled on a coarse grid ([`SAMPLES`]), so
//! a new preview rung costs a few milliseconds at most and an idle frame costs a comparison.

use egui::epaint::Mesh;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, EventFilter, Key, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use serde_json::{Value, json};
use terrane_app_core::engine_bridge::WATER_DEPTH_PORT;
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::field::{Field, FieldKind};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{DataKind, metrics};

use crate::convert::metres_text;

/// The accessible name and the script label of the side view.
pub const LABEL: &str = "Sea level side view";
/// Height of the view in points.
pub const VIEW_HEIGHT: f32 = 112.0;
/// Samples along each edge of the terrain, at most.
pub const SAMPLES: usize = 256;
/// Free room above and below the terrain, as a share of its height span.
const PAD: f64 = 0.15;
/// Smallest height span of the view in metres.
const MIN_SPAN_M: f64 = 1.0;
/// Opacity of the terrain behind the cut, of the cut and of the water.
const SKYLINE_ALPHA: f32 = 0.28;
const CUT_ALPHA: f32 = 0.62;
const WATER_ALPHA: f32 = 0.38;
/// Width of the casing on each side of the line.
const CASING: f32 = 1.5;

/// A terrain seen from the side: columns from west to east.
#[derive(Clone, Debug, PartialEq)]
pub struct SideView {
    /// The highest sample of each column.
    pub skyline: Vec<f32>,
    /// The heights of the row through the middle.
    pub cut: Vec<f32>,
    /// Every finite sample, from low to high.
    sorted: Vec<f32>,
}

impl SideView {
    /// The side view of a height field; `None` without finite values.
    pub fn of(f: &Field) -> Option<Self> {
        let (w, h) = (f.region.w as usize, f.region.h as usize);
        let ch = usize::from(f.channels.max(1));
        let data = f.data();
        if w == 0 || h == 0 || data.len() < w * h * ch {
            return None;
        }
        let (nx, ny) = (w.min(SAMPLES), h.min(SAMPLES));
        // the middle of each of `n` equal parts of `len`
        let at = |i: usize, n: usize, len: usize| (2 * i + 1) * len / (2 * n);
        let value = |x: usize, y: usize| data[(y * w + x) * ch];
        let mut skyline = vec![f32::NAN; nx];
        let mut sorted = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            let y = at(j, ny, h);
            for (i, top) in skyline.iter_mut().enumerate() {
                let v = value(at(i, nx, w), y);
                if v.is_finite() {
                    *top = top.max(v);
                    sorted.push(v);
                }
            }
        }
        if sorted.is_empty() {
            return None;
        }
        sorted.sort_unstable_by(f32::total_cmp);
        let cut = (0..nx).map(|i| value(at(i, nx, w), h / 2)).collect();
        Some(Self {
            skyline,
            cut,
            sorted,
        })
    }

    /// The share of the terrain below `height`, 0 to 1.
    pub fn share_below(&self, height: f64) -> f64 {
        let n = self.sorted.partition_point(|v| f64::from(*v) < height);
        n as f64 / self.sorted.len() as f64
    }

    /// The heights at the bottom and the top of the view.
    pub fn axis(&self) -> (f64, f64) {
        let lo = f64::from(self.sorted[0]);
        let hi = f64::from(self.sorted[self.sorted.len() - 1]);
        let mid = (lo + hi) / 2.0;
        let half = (hi - lo).max(MIN_SPAN_M) * (0.5 + PAD);
        (mid - half, mid + half)
    }
}

/// The percentile text: whole percent, but never 0 % or 100 % when there is a little sea or land.
pub fn percent_text(share: f64) -> String {
    let p = share * 100.0;
    if p > 0.0 && p < 1.0 {
        "<1%".into()
    } else if p > 99.0 && p < 100.0 {
        ">99%".into()
    } else {
        format!("{p:.0}%")
    }
}

/// The step of the line for a view of `span` metres: whole metres, tenths on a low terrain.
fn step_for(span: f64) -> f64 {
    if span >= 100.0 { 1.0 } else { 0.1 }
}

/// `v` on the step grid; exact decimals (`0.3`, not `0.30000000000000004`).
fn snap(v: f64, step: f64) -> f64 {
    let per_metre = (1.0 / step).round();
    (v * per_metre).round() / per_metre
}

/// The side view of the shown terrain, kept until the preview changes, and the state of a drag.
#[derive(Default)]
pub struct SeaView {
    /// What `view` was made from: preview generation, rung and the field's address.
    key: Option<(u64, u32, usize)>,
    view: Option<SideView>,
    /// The axis while the line is dragged: terrain that follows the sea level must not move the
    /// scale under the pointer.
    drag_axis: Option<(f64, f64)>,
}

impl SeaView {
    /// Take the height the preview shows (none when it shows a mask, a color, a water depth or
    /// nothing of this document).
    fn update(&mut self, app: &AppState) {
        let shown = app.document_preview().and_then(|l| match &l.data {
            Data::Field(f) if f.kind == FieldKind::Height && l.target.port != WATER_DEPTH_PORT => {
                Some((l.generation, l.res, f))
            }
            _ => None,
        });
        let key = shown.map(|(g, res, f)| (g, res, std::sync::Arc::as_ptr(f) as usize));
        if key != self.key {
            self.key = key;
            self.view = shown.and_then(|(_, _, f)| SideView::of(f));
        }
    }

    /// Draw the view; `sea` changes when the line is moved. `range` is the height range of the
    /// world, the axis while no height is shown.
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        app: &AppState,
        range: (f32, f32),
        sea: &mut f64,
    ) -> Response {
        self.update(app);
        let (rect, mut resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), VIEW_HEIGHT),
            Sense::click_and_drag(),
        );
        let resting = match &self.view {
            Some(v) => v.axis(),
            None => (
                f64::from(range.0),
                f64::from(range.1).max(f64::from(range.0) + MIN_SPAN_M),
            ),
        };
        // egui counts a press of every button here; only the primary one moves the line
        let held = (resp.is_pointer_button_down_on() || resp.dragged())
            && ui.input(|i| i.pointer.primary_down());
        // the release of a press that already moved the line must not move it again: the axis is
        // free by then, and it would be a second undo step
        let clicked = resp.clicked() && self.drag_axis.is_none();
        let (lo, hi) = match (held, self.drag_axis) {
            (true, Some(a)) => a,
            _ => resting,
        };
        self.drag_axis = held.then_some((lo, hi));
        let plot = rect.shrink2(vec2(1.0, 4.0));
        let step = step_for(hi - lo);
        let before = *sea;
        if (held || clicked)
            && let Some(p) = resp.interact_pointer_pos()
        {
            let up = f64::from((plot.bottom() - p.y) / plot.height()).clamp(0.0, 1.0);
            *sea = snap(lo + (hi - lo) * up, step);
            resp.request_focus();
        } else if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let steps = ui.input(|i| {
                let mul = if i.modifiers.shift { 10.0 } else { 1.0 };
                let key = |k| f64::from(i.key_pressed(k));
                (key(Key::ArrowUp) - key(Key::ArrowDown)) * mul
                    + (key(Key::PageUp) - key(Key::PageDown)) * 10.0
            });
            if steps != 0.0 {
                *sea = snap(*sea + steps * step, step);
            }
        }
        if *sea != before {
            resp.mark_changed();
        }
        let text = self.text(*sea);
        resp.widget_info(|| {
            let mut info = WidgetInfo::slider(ui.is_enabled(), *sea, LABEL);
            info.current_text_value = Some(text.clone());
            info
        });
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(LABEL, HitRole::Slider, &resp).with_value(text.clone()),
        );
        if ui.is_rect_visible(rect) {
            self.paint(ui, rect, plot, (lo, hi), *sea, &text, &resp);
        }
        resp.on_hover_and_drag_cursor(CursorIcon::ResizeVertical)
    }

    /// The text at the line: the height, and the percentile when a terrain is shown.
    fn text(&self, sea: f64) -> String {
        match &self.view {
            Some(v) => format!(
                "{} · {}",
                metres_text(sea),
                percent_text(v.share_below(sea))
            ),
            None => metres_text(sea),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        ui: &Ui,
        rect: Rect,
        plot: Rect,
        (lo, hi): (f64, f64),
        sea: f64,
        text: &str,
        resp: &Response,
    ) {
        let t = tokens(ui.ctx());
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
        p.rect_filled(rect, radius, t.field);
        let y_of = |v: f64| {
            let f = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
            plot.bottom() - plot.height() * f
        };
        let line = y_of(sea);
        let ground = |heights: &[f32], alpha: f32| {
            let color = t.text_secondary.gamma_multiply(alpha);
            Shape::mesh(area_mesh(heights, plot, rect.bottom(), &y_of, color))
        };
        if let Some(v) = &self.view {
            p.add(ground(&v.skyline, SKYLINE_ALPHA));
        }
        let water = t.kind_color(DataKind::Water);
        p.rect_filled(
            Rect::from_x_y_ranges(rect.x_range(), line..=rect.bottom()),
            CornerRadius::ZERO,
            water.gamma_multiply(WATER_ALPHA),
        );
        if let Some(v) = &self.view {
            p.add(ground(&v.cut, CUT_ALPHA));
        }
        let hot = resp.hovered() || resp.dragged();
        let width = if hot { 2.5 } else { 1.5 };
        // a casing in the background colour: the accent alone is hard to see on the terrain
        p.hline(
            rect.x_range(),
            line,
            Stroke::new(width + 2.0 * CASING, t.field),
        );
        p.hline(rect.x_range(), line, Stroke::new(width, t.accent));
        let thumb = if t.dark { t.text } else { t.field };
        p.circle(
            pos2(rect.right() - 12.0, line),
            if hot { 6.0 } else { 5.0 },
            thumb,
            Stroke::new(2.0, t.accent),
        );
        // the text sits above the line, below it near the top; a plate keeps it readable
        let galley = p.layout_no_wrap(text.to_string(), TextRole::Caption.font(), t.text);
        let size = galley.size() + vec2(8.0, 4.0);
        let above = line - 4.0 - size.y >= rect.top();
        let (anchor, y) = if above {
            (Align2::LEFT_BOTTOM, line - 4.0)
        } else {
            (Align2::LEFT_TOP, line + 4.0)
        };
        let plate = anchor.anchor_size(pos2(rect.left() + 6.0, y), size);
        p.rect_filled(plate, radius, t.panel);
        p.galley(plate.min + vec2(4.0, 2.0), galley, t.text);
        let (width, color) = if resp.has_focus() {
            (metrics::FOCUS_RING, t.focus)
        } else {
            (metrics::BORDER, t.control_border)
        };
        p.rect_stroke(rect, radius, Stroke::new(width, color), StrokeKind::Inside);
    }

    /// What the view shows, for the script probes.
    pub(crate) fn probe(&self, sea: f64) -> Value {
        json!({
            "terrain": self.view.is_some(),
            "percent": self.view.as_ref().map(|v| v.share_below(sea) * 100.0),
            "text": self.text(sea),
        })
    }
}

/// The filled area from `floor` up to `heights`, spread over the width of `plot`; columns
/// without a height stay open.
fn area_mesh(
    heights: &[f32],
    plot: Rect,
    floor: f32,
    y_of: &impl Fn(f64) -> f32,
    color: Color32,
) -> Mesh {
    let mut m = Mesh::default();
    let last = heights.len().saturating_sub(1).max(1) as f32;
    for (i, h) in heights.iter().enumerate() {
        let x = plot.left() + plot.width() * i as f32 / last;
        let y = if h.is_finite() {
            y_of(f64::from(*h))
        } else {
            floor
        };
        m.colored_vertex(pos2(x, y), color);
        m.colored_vertex(pos2(x, floor), color);
        if i > 0 && h.is_finite() && heights[i - 1].is_finite() {
            let k = 2 * i as u32;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;
    use terrane_ui_kit::tokens::{ColorPair, Tokens};

    fn field(w: u32, h: u32, f: impl Fn(f64, f64) -> f32) -> Field {
        Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, w, h),
            |x, y, _| f(x.into(), y.into()),
        )
    }

    #[test]
    fn the_percentile_is_the_share_of_samples_below() {
        // a ramp of 0..99 from west to east
        let v = SideView::of(&field(100, 10, |x, _| x.floor() as f32)).expect("view");
        assert_eq!(v.share_below(0.0), 0.0);
        assert_eq!(v.share_below(25.0), 0.25);
        assert_eq!(v.share_below(1000.0), 1.0);
        assert_eq!(v.cut.len(), 100);
        assert_eq!((v.cut[0], v.cut[99]), (0.0, 99.0));
    }

    #[test]
    fn a_large_field_is_sampled_evenly() {
        let v = SideView::of(&field(1024, 1024, |x, _| x as f32)).expect("view");
        assert_eq!(
            (v.skyline.len(), v.sorted.len()),
            (SAMPLES, SAMPLES * SAMPLES)
        );
        assert!((v.share_below(512.0) - 0.5).abs() < 0.005);
    }

    #[test]
    fn the_skyline_is_the_highest_of_each_column() {
        let v = SideView::of(&field(4, 4, |x, y| (x.floor() + 10.0 * y.floor()) as f32));
        assert_eq!(v.expect("view").skyline, vec![30.0, 31.0, 32.0, 33.0]);
    }

    #[test]
    fn a_flat_terrain_has_a_scale_and_no_finite_value_has_no_view() {
        let (lo, hi) = SideView::of(&field(4, 4, |_, _| 7.0)).expect("view").axis();
        assert!(lo < 7.0 && hi > 7.0 && hi - lo >= MIN_SPAN_M);
        assert!(SideView::of(&field(4, 4, |_, _| f32::NAN)).is_none());
        let holes = SideView::of(&field(4, 1, |x, _| if x < 2.0 { f32::NAN } else { 5.0 }));
        assert_eq!(holes.expect("view").share_below(6.0), 1.0);
    }

    #[test]
    fn the_line_stands_out_from_its_casing() {
        for t in [Tokens::dark(), Tokens::light()] {
            let ratio = ColorPair::new("accent", t.accent, "field", t.field).ratio();
            assert!(ratio >= 3.0, "{ratio}");
        }
    }

    #[test]
    fn a_little_sea_or_land_is_never_0_or_100_percent() {
        let all = [0.0, 0.004, 0.351, 0.996, 1.0].map(percent_text);
        assert_eq!(all, ["0%", "<1%", "35%", ">99%", "100%"]);
        assert_eq!(snap(0.3000001, 0.1), 0.3);
        assert_eq!(snap(-12.6, 1.0), -13.0);
    }
}
