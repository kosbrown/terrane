//! Paint tool (plan 4 "Viewport tools": Paint, Erase, Raise, Ridge, Carve, Flatten; plan 3.5).
//! Owner: A8.
//!
//! The tool paints into the paint layer of the **selected** node (its first `Paint` parameter),
//! whatever the viewport shows. Each pointer position is ray-cast onto the displayed terrain
//! (a pick through the backend) and stored in world metres, so painting on a pinned downstream
//! result edits the upstream layer and the stroke lands where the pointer was.
//!
//! A stroke is one undo step: while the button is down the layer is re-committed with the growing
//! stroke under one coalescing key (the preview follows), and the release ends the gesture. A
//! click without a drag paints a single dab. A node without a layer yet gets a new resource in
//! the same step.
//!
//! Mode to stroke (values in metres for height layers, 0..1 for masks):
//!
//! | Mode | Height layer | Mask layer |
//! |---|---|---|
//! | Paint | `Add` amount | `Paint` 1 |
//! | Erase | `Erase` | `Erase` |
//! | Raise | `Add` amount | `Add` 0.25 |
//! | Ridge | `MaxWith` ground at the start + amount | `MaxWith` 1 |
//! | Carve | `Subtract` amount | `Subtract` 0.25 |
//! | Flatten | `FlattenTo` ground at the start | `FlattenTo` 0.5 |
//!
//! Strength is the stroke's opacity, Size its radius, Hardness its full-coverage core.

use egui::{PointerButton, Pos2, Stroke as LineStroke, Ui, vec2};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::state::AppState;
use terrane_core::data::ResourceId;
use terrane_core::field::FieldKind;
use terrane_core::graph::NodeId;
use terrane_core::paint::{MAX_STROKE_POINTS, PaintLayer, PaintOp, Stroke};
use terrane_core::params::{ParamKind, ParamValue};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::slider_field::SliderField;

use crate::options_bar::ToolOptions;
use crate::tools::transform::{ToolCx, draw_polyline, draw_tag, find_target, fmt_m};

/// The paint modes, in bar order (names.md "Paint modes").
pub const MODES: [&str; 6] = ["Paint", "Erase", "Raise", "Ridge", "Carve", "Flatten"];

/// Points of the brush circle.
const BRUSH_SEGMENTS: usize = 48;

/// A paint mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Paint,
    Erase,
    Raise,
    Ridge,
    Carve,
    Flatten,
}

impl Mode {
    pub const ALL: [Mode; 6] = [
        Mode::Paint,
        Mode::Erase,
        Mode::Raise,
        Mode::Ridge,
        Mode::Carve,
        Mode::Flatten,
    ];

    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub fn label(self) -> &'static str {
        MODES[self.index()]
    }

    /// One line under the modes.
    pub fn hint(self, mask: bool) -> &'static str {
        match (self, mask) {
            (Mode::Paint, true) => "Adds to the mask.",
            (Mode::Paint, false) | (Mode::Raise, false) => "Raises the ground.",
            (Mode::Erase, _) => "Takes earlier strokes away.",
            (Mode::Raise, true) => "Adds a little to the mask.",
            (Mode::Ridge, false) => "Builds a crest above where you start.",
            (Mode::Ridge, true) => "Fills the mask fully.",
            (Mode::Carve, false) => "Cuts into the ground.",
            (Mode::Carve, true) => "Takes a little from the mask.",
            (Mode::Flatten, false) => "Levels the ground to where you start.",
            (Mode::Flatten, true) => "Moves the mask towards one half.",
        }
    }

    /// The stroke op and value. `mask`: a 0..1 layer; `amount` metres; `ground` the real
    /// terrain height where the stroke starts.
    pub fn op(self, mask: bool, amount: f64, ground: f64) -> (PaintOp, f32) {
        let a = amount as f32;
        if mask {
            match self {
                Mode::Paint => (PaintOp::Paint, 1.0),
                Mode::Erase => (PaintOp::Erase, 0.0),
                Mode::Raise => (PaintOp::Add, 0.25),
                Mode::Ridge => (PaintOp::MaxWith, 1.0),
                Mode::Carve => (PaintOp::Subtract, 0.25),
                Mode::Flatten => (PaintOp::FlattenTo, 0.5),
            }
        } else {
            match self {
                Mode::Paint | Mode::Raise => (PaintOp::Add, a),
                Mode::Erase => (PaintOp::Erase, 0.0),
                Mode::Ridge => (PaintOp::MaxWith, (ground + amount) as f32),
                Mode::Carve => (PaintOp::Subtract, a),
                Mode::Flatten => (PaintOp::FlattenTo, ground as f32),
            }
        }
    }
}

/// Distance between stroke points: a fifth of the radius, at least two screen points.
pub fn spacing(radius: f64, metres_per_point: f64) -> f64 {
    (radius * 0.2).max(metres_per_point * 2.0).max(1e-3)
}

/// A fresh resource id for `app`'s document.
pub fn fresh_resource(app: &AppState) -> ResourceId {
    let next = app
        .doc
        .project
        .resources
        .ids()
        .iter()
        .map(|r| r.0)
        .max()
        .map_or(1, |m| m + 1);
    ResourceId(next)
}

/// The transaction that stores `layer` under `rid` (and points the parameter at it when the
/// resource is new).
pub fn layer_tx(
    node: NodeId,
    param: &str,
    rid: ResourceId,
    name: &str,
    layer: &PaintLayer,
    new_resource: bool,
) -> Result<Transaction, String> {
    let r = layer.to_resource().map_err(|e| e.to_string())?;
    let mut tx = Transaction::new("Paint stroke").with(Edit::SetResource {
        id: rid,
        value: Some((name.to_string(), r)),
    });
    if new_resource {
        tx.push(Edit::SetParam {
            node,
            param: param.to_string(),
            value: Some(ParamValue::Paint(Some(rid))),
        });
    }
    Ok(tx)
}

#[derive(Clone, Debug)]
struct Painting {
    node: NodeId,
    param: &'static str,
    rid: ResourceId,
    name: String,
    new_resource: bool,
    base: PaintLayer,
    stroke: Stroke,
    last: DVec2,
    commits: usize,
}

/// The Paint tool.
#[derive(Debug)]
pub struct PaintTool {
    pub mode: Mode,
    /// Brush radius in metres.
    pub size: f64,
    /// Opacity, 0..1.
    pub strength: f64,
    /// Full-coverage core, 0..1.
    pub hardness: f64,
    /// Height of Raise, Carve and Ridge in metres.
    pub amount: f64,
    painting: Option<Painting>,
    mask: bool,
    message: Option<String>,
    shown: Value,
    brush: Option<DVec3>,
}

impl Default for PaintTool {
    fn default() -> Self {
        Self {
            mode: Mode::Paint,
            size: 320.0,
            strength: 0.45,
            hardness: 0.6,
            amount: 200.0,
            painting: None,
            mask: true,
            message: None,
            shown: Value::Null,
            brush: None,
        }
    }
}

impl PaintTool {
    /// Forget a running stroke (tool switched).
    pub fn reset(&mut self) {
        self.painting = None;
    }

    fn start(&mut self, cx: &mut ToolCx<'_>, at: DVec3) -> Result<(), String> {
        let t = find_target(cx.app, Tool::Paint)?;
        let mask = matches!(
            t.spec.kind,
            ParamKind::Paint {
                kind: FieldKind::Mask
            }
        );
        let (rid, base, new_resource) = match t.value {
            ParamValue::Paint(Some(rid)) => match cx.app.doc.project.resources.get(rid) {
                Some(r) => {
                    let layer = PaintLayer::from_resource(&r)
                        .map_err(|e| format!("Paint: the layer cannot be read ({e})."))?;
                    (rid, layer, false)
                }
                None => (rid, PaintLayer::new(), true),
            },
            _ => (fresh_resource(cx.app), PaintLayer::new(), true),
        };
        let ground = cx.real_height(at.truncate()).unwrap_or(0.0);
        let (op, value) = self.mode.op(mask, self.amount, ground);
        let stroke = Stroke::new(op, vec![at.truncate().to_array()], self.size.max(0.01))
            .hardness(self.hardness.clamp(0.0, 1.0) as f32)
            .opacity(self.strength.clamp(0.0, 1.0) as f32)
            .value(value);
        self.painting = Some(Painting {
            node: t.node,
            param: t.spec.id,
            rid,
            name: format!("{} strokes", t.label),
            new_resource,
            base,
            stroke,
            last: at.truncate(),
            commits: 0,
        });
        Ok(())
    }

    fn commit(&mut self, cx: &mut ToolCx<'_>) {
        let Some(p) = self.painting.as_mut() else {
            return;
        };
        let mut layer = p.base.clone();
        if let Err(e) = layer.push(p.stroke.clone()) {
            cx.app.toast(Status::Warning, format!("Paint: {e}"));
            return;
        }
        // the parameter is set by the first commit of the stroke only
        let new = p.new_resource && p.commits == 0;
        match layer_tx(p.node, p.param, p.rid, &p.name, &layer, new) {
            Ok(tx) => {
                cx.commit(tx, Some(format!("paint/{}/{}", p.node.0, p.param)));
                p.commits += 1;
            }
            Err(e) => cx.app.toast(Status::Warning, format!("Paint: {e}")),
        }
    }

    /// One frame: input, then the brush and the stroke.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        let target = find_target(cx.app, Tool::Paint);
        let (node, label, rid) = match &target {
            Ok(t) => {
                self.mask = matches!(
                    t.spec.kind,
                    ParamKind::Paint {
                        kind: FieldKind::Mask
                    }
                );
                self.message = None;
                let rid = match t.value {
                    ParamValue::Paint(r) => r,
                    _ => None,
                };
                (Some(t.node), t.label.clone(), rid)
            }
            Err(e) => {
                self.message = Some(e.clone());
                self.painting = None;
                (None, String::new(), None)
            }
        };
        let r = cx.response;
        let alt = cx.mods().alt;
        self.brush = cx.hover().and_then(|p| cx.ground(p));
        if node.is_some() && !alt {
            if r.clicked_by(PointerButton::Primary)
                && let Some(at) = self.brush
            {
                match self.start(cx, at) {
                    Ok(()) => {
                        self.commit(cx);
                        cx.app.queue(Action::EndGesture);
                    }
                    Err(e) => cx.app.toast(Status::Warning, e),
                }
                self.painting = None;
            } else if r.drag_started_by(PointerButton::Primary) {
                let start = cx.press_origin().and_then(|p| cx.ground(p)).or(self.brush);
                if let Some(at) = start
                    && let Err(e) = self.start(cx, at)
                {
                    cx.app.toast(Status::Warning, e);
                }
                if self.painting.is_some() {
                    self.commit(cx);
                }
            }
        }
        if self.painting.is_some() {
            if r.dragged_by(PointerButton::Primary)
                && let Some(pos) = r.interact_pointer_pos()
                && let Some(at) = cx.ground(pos)
            {
                let mpp = cx.map.metres_per_point(at);
                let added = self.painting.as_mut().is_some_and(|p| {
                    let step = spacing(p.stroke.radius, mpp);
                    if at.truncate().distance(p.last) >= step
                        && p.stroke.points.len() < MAX_STROKE_POINTS
                    {
                        p.stroke.points.push(at.truncate().to_array());
                        p.last = at.truncate();
                        true
                    } else {
                        false
                    }
                });
                if added {
                    self.commit(cx);
                }
            }
            if r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down()) {
                self.painting = None;
                cx.app.queue(Action::EndGesture);
            }
        }
        let layer = rid
            .and_then(|id| cx.app.doc.project.resources.get(id))
            .and_then(|r| PaintLayer::from_resource(&r).ok());
        let strokes = layer.as_ref().map_or(0, |l| l.len());
        self.shown = json!({
            "node": node.map(|n| n.0),
            "resource": rid.map(|r| r.0),
            "strokes": strokes,
            "mode": self.mode.label(),
            "size": self.size,
            "strength": self.strength,
            "hardness": self.hardness,
            "mask": self.mask,
            "painting": self.painting.is_some(),
            "message": self.message,
        });
        if let Some(l) = &layer {
            draw_strokes(cx, l.strokes());
        }
        self.draw(cx, &label);
    }

    fn draw(&mut self, cx: &mut ToolCx<'_>, label: &str) {
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        if !label.is_empty() {
            draw_tag(
                cx.ui,
                &painter,
                cx.map.rect.min + vec2(12.0, 40.0),
                &format!("Painting: {label}"),
                t.accent,
            );
        }
        if let Some(p) = &self.painting {
            let pts: Vec<DVec2> = p
                .stroke
                .points
                .iter()
                .map(|q| DVec2::from_array(*q))
                .collect();
            let line: Vec<Option<Pos2>> = pts.iter().map(|q| cx.screen_of(*q)).collect();
            draw_polyline(&painter, &line, LineStroke::new(1.5, t.accent));
        }
        if let Some(b) = self.brush {
            let c = b.truncate();
            let ring = |cx: &mut ToolCx<'_>, r: f64| -> Vec<Option<Pos2>> {
                (0..=BRUSH_SEGMENTS)
                    .map(|i| {
                        let a = i as f64 / BRUSH_SEGMENTS as f64 * std::f64::consts::TAU;
                        cx.screen_of(c + DVec2::new(a.cos(), a.sin()) * r)
                    })
                    .collect()
            };
            let outer = ring(cx, self.size);
            draw_polyline(&painter, &outer, LineStroke::new(1.5, t.text));
            let inner = ring(cx, self.size * self.hardness.clamp(0.0, 1.0));
            draw_polyline(
                &painter,
                &inner,
                LineStroke::new(1.0, t.text.gamma_multiply(0.5)),
            );
            if let Some(s) = cx.map.project(b) {
                painter.circle_filled(s, 2.0, t.text);
                draw_tag(
                    cx.ui,
                    &painter,
                    s + vec2(14.0, 14.0),
                    &format!(
                        "Brush {} m \u{b7} hard {:.2}",
                        fmt_m(self.size),
                        self.hardness
                    ),
                    t.text,
                );
            }
        }
    }

    /// Nothing to apply after the bar (the bar edits the brush directly).
    pub fn after_bar(&mut self, _app: &mut AppState) {}

    pub fn probe(&self) -> Value {
        self.shown.clone()
    }
}

/// At most this many committed strokes are drawn (the newest), and each with at most this many
/// points, so a long painting session keeps the overlay cheap.
const DRAWN_STROKES: usize = 96;
const DRAWN_POINTS: usize = 64;

/// Indices of at most `max` points spread evenly over `n`, first and last included.
pub fn decimate(n: usize, max: usize) -> Vec<usize> {
    match max {
        0 => Vec::new(),
        _ if n <= max => (0..n).collect(),
        1 => vec![0],
        _ => (0..max).map(|i| i * (n - 1) / (max - 1)).collect(),
    }
}

/// The painted strokes of the layer as a translucent overlay draped on the terrain: paint-like
/// strokes in the accent colour, erase strokes as a faint outline. Viewport only.
fn draw_strokes(cx: &mut ToolCx<'_>, strokes: &[Stroke]) {
    let t = tokens(cx.ui.ctx());
    let painter = cx.painter();
    let start = strokes.len().saturating_sub(DRAWN_STROKES);
    for s in &strokes[start..] {
        let idx = decimate(s.points.len(), DRAWN_POINTS);
        let pts: Vec<Option<Pos2>> = idx
            .iter()
            .filter_map(|&i| s.points.get(i))
            .map(|q| cx.screen_of(DVec2::from_array(*q)))
            .collect();
        let Some(first) = s.points.first().map(|q| cx.drape(DVec2::from_array(*q))) else {
            continue;
        };
        let mpp = cx.map.metres_per_point(first).max(1e-6);
        let w = ((2.0 * s.radius / mpp) as f32).clamp(1.0, 4000.0);
        let erase = s.op == PaintOp::Erase;
        let colour = if erase {
            t.text.gamma_multiply(0.18)
        } else {
            t.accent.gamma_multiply(0.28 * s.opacity.clamp(0.2, 1.0))
        };
        let line = LineStroke::new(w, colour);
        draw_polyline(&painter, &pts, line);
        for p in [pts.first(), pts.last()].into_iter().flatten().flatten() {
            painter.circle_filled(*p, w / 2.0, colour);
            if pts.len() == 1 {
                break;
            }
        }
    }
}

fn slider(ui: &mut Ui, label: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, w: f32) {
    controls::label(
        ui,
        TextRole::Caption
            .rich(label)
            .color(tokens(ui.ctx()).text_secondary),
    );
    ui.allocate_ui(vec2(w, 26.0), |ui| {
        ui.add(
            SliderField::new(label, v, range)
                .show_label(false)
                .decimals(2),
        );
    });
}

impl ToolOptions for PaintTool {
    fn title(&self) -> &str {
        "Paint"
    }
    fn ui(&mut self, ui: &mut Ui) {
        if let Some(m) = &self.message {
            controls::label(ui, TextRole::Body.rich(m));
            return;
        }
        let mut i = self.mode.index();
        if ui
            .add(Segmented::new("Paint mode", &mut i, &MODES))
            .changed()
        {
            self.mode = Mode::ALL[i.min(5)];
        }
        ui.add_space(6.0);
        ui.allocate_ui(vec2(150.0, 26.0), |ui| {
            ui.horizontal(|ui| {
                controls::label(
                    ui,
                    TextRole::Caption
                        .rich("Size")
                        .color(tokens(ui.ctx()).text_secondary),
                );
                ui.add(
                    SliderField::new("Size", &mut self.size, 5.0..=2000.0)
                        .show_label(false)
                        .step(5.0)
                        .decimals(0)
                        .suffix(" m"),
                );
            });
        });
        slider(ui, "Strength", &mut self.strength, 0.0..=1.0, 90.0);
        slider(ui, "Hardness", &mut self.hardness, 0.0..=1.0, 90.0);
        if !self.mask
            && matches!(
                self.mode,
                Mode::Paint | Mode::Raise | Mode::Ridge | Mode::Carve
            )
        {
            ui.allocate_ui(vec2(130.0, 26.0), |ui| {
                ui.horizontal(|ui| {
                    controls::label(
                        ui,
                        TextRole::Caption
                            .rich("Height")
                            .color(tokens(ui.ctx()).text_secondary),
                    );
                    ui.add(
                        SliderField::new("Height", &mut self.amount, 1.0..=2000.0)
                            .show_label(false)
                            .decimals(0)
                            .suffix(" m"),
                    );
                });
            });
        }
        let _ = self.mode.hint(self.mask);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn decimation_keeps_the_ends() {
        assert_eq!(decimate(5, 64), vec![0, 1, 2, 3, 4]);
        assert_eq!(decimate(10, 0), Vec::<usize>::new());
        assert_eq!(decimate(10, 1), vec![0]);
        let d = decimate(1000, 64);
        assert_eq!(d.len(), 64);
        assert_eq!((d[0], d[63]), (0, 999));
        assert!(d.windows(2).all(|w| w[0] < w[1]));
    }

    use super::*;

    #[test]
    fn modes_map_to_stroke_ops() {
        assert_eq!(Mode::Paint.op(true, 50.0, 10.0), (PaintOp::Paint, 1.0));
        assert_eq!(Mode::Erase.op(true, 50.0, 10.0).0, PaintOp::Erase);
        assert_eq!(Mode::Raise.op(false, 50.0, 10.0), (PaintOp::Add, 50.0));
        assert_eq!(Mode::Ridge.op(false, 50.0, 10.0), (PaintOp::MaxWith, 60.0));
        assert_eq!(Mode::Carve.op(false, 50.0, 10.0), (PaintOp::Subtract, 50.0));
        assert_eq!(
            Mode::Flatten.op(false, 50.0, 10.0),
            (PaintOp::FlattenTo, 10.0)
        );
        assert_eq!(
            Mode::Flatten.op(true, 50.0, 10.0),
            (PaintOp::FlattenTo, 0.5)
        );
        for (m, l) in Mode::ALL.iter().zip(MODES) {
            assert_eq!(m.label(), l);
            assert!(!m.hint(true).is_empty() && !m.hint(false).is_empty());
        }
        assert_eq!(spacing(100.0, 1.0), 20.0);
        assert_eq!(spacing(1.0, 1.0), 2.0);
    }

    #[test]
    fn a_layer_commit_creates_the_resource_once() {
        let mut layer = PaintLayer::new();
        layer
            .push(Stroke::dab(PaintOp::Paint, [10.0, 20.0], 5.0))
            .expect("stroke");
        let tx = layer_tx(
            NodeId(3),
            "strokes",
            ResourceId(7),
            "A strokes",
            &layer,
            true,
        )
        .expect("tx");
        assert_eq!(tx.edits.len(), 2);
        assert_eq!(tx.label, "Paint stroke");
        let tx = layer_tx(
            NodeId(3),
            "strokes",
            ResourceId(7),
            "A strokes",
            &layer,
            false,
        )
        .expect("tx");
        assert_eq!(tx.edits.len(), 1);
        let app = AppState::default();
        assert_eq!(fresh_resource(&app), ResourceId(1));
    }
}
