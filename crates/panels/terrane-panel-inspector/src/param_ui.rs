//! One parameter row: the label (right-click: Reset, Copy value, Paste value) and the widget of
//! its kind (plan 4 "Widget per ParamKind"). A row never changes the document itself: it returns
//! a [`Change`] and [`Request`]s that the node tab turns into actions. The Low and High sliders
//! of a range node draw the histogram of the node's input above their track (HL12,
//! [`HistogramStrip`]). Owner: A5.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Align, CornerRadius, DragValue, Layout, Rect, Response, Sense, Stroke, Ui, vec2};
use terrane_app_core::action::{Tool, is_places_table};
use terrane_app_core::edits::Edit;
use terrane_core::data::ResourceId;
use terrane_core::field::Unit;
use terrane_core::graph::{GraphDoc, NodeId};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params, Transform3D};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::region::DRect;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::color_well::ColorWell;
use terrane_ui_kit::widgets::context_menu::context_menu;
use terrane_ui_kit::widgets::curve_editor::CurveEditor;
use terrane_ui_kit::widgets::dial::AngleDial;
use terrane_ui_kit::widgets::gradient_editor::{GradientEditor, paint_gradient};
use terrane_ui_kit::widgets::layer_list::{LayerEvent, LayerList};
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::range_histogram::{Band, Histogram, RangeHistogram};
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::slider_field::{
    LogScale, SliderField, track_width, value_field_width,
};
use terrane_ui_kit::widgets::stepper_field::StepperField;
use terrane_ui_kit::widgets::table_editor::{TableEditor, TableEvent};

use crate::convert::{
    can_paste, color_of, copy_value, decimals_for, gradient_of, gradient_value, next_seed,
    paste_value, rgba_of, slider_step, unit_suffix,
};
use crate::input_histogram::RangeNode;
use crate::model::{
    LayerMap, ListOp, MOST_ROWS_SHOWN, WidgetKind, apply_knot_cells, default_cells,
    effective_params, is_visible, knot_cells, knot_columns, long_table, paths_summary, remap_slots,
    shown_columns, table_cells, table_column, table_rows, widget_for, wired_items,
};

/// A change of one parameter, returned by a row.
#[derive(Clone, Debug)]
pub struct Change {
    pub param: String,
    /// `None` resets to the default.
    pub value: Option<ParamValue>,
    /// Other edits of the same undo step (connections that move with layer items).
    pub extra: Vec<Edit>,
    /// The pointer is down: part of a gesture (one undo step until it is released).
    pub drag: bool,
}

/// Something a row asks the panel to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Open the in-app file browser for a FilePath parameter.
    ChooseFile {
        param: String,
        filters: Vec<String>,
        current: String,
    },
    /// Switch to a viewport tool for this node ("Edit in viewport").
    Tool(Tool),
    /// Put text on the value clipboard.
    Copy(String),
    /// Select a node (a layer's "Show source").
    SelectNode(NodeId),
}

/// A palette the PaletteRef pop-up offers.
#[derive(Clone, Debug)]
pub struct PaletteChoice {
    pub id: String,
    pub name: String,
    pub gradient: terrane_color::Gradient,
}

/// A paint layer summary for the Paint widget.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaintInfo {
    /// Strokes as (points, radius) in world metres.
    pub strokes: Vec<(Vec<[f64; 2]>, f64)>,
    /// The resource could not be read.
    pub damaged: bool,
}

/// The input histogram of a range node, drawn above its Low and High sliders (HL12).
#[derive(Clone, Debug)]
pub struct HistogramStrip {
    pub histogram: Arc<Histogram>,
    pub range: &'static RangeNode,
    /// The chosen band (the node's current Low and High).
    pub band: Band,
}

/// What rows need besides the value.
pub struct Env<'a> {
    pub node: NodeId,
    /// The world rectangle (region default, path and paint previews).
    pub world: DRect,
    pub graph: &'a GraphDoc,
    pub palettes: &'a [PaletteChoice],
    pub paint: &'a dyn Fn(ResourceId) -> Option<PaintInfo>,
    /// The value clipboard.
    pub clipboard: Option<&'a str>,
    /// Row state kept by the panel (selected layer, selected path), by key.
    pub memory: &'a mut HashMap<String, usize>,
    pub requests: Vec<Request>,
    /// The tool of the viewport.
    pub tool: Tool,
    /// The time, to salt the dice.
    pub now: u64,
    /// The input histogram of the node, when it is a range node with preview data.
    pub histogram: Option<HistogramStrip>,
}

impl<'a> Env<'a> {
    /// The stored value of a table that is too long for the list. The panel has only its first row.
    fn long_table(&self, spec: &ParamSpec) -> Option<&'a ParamValue> {
        long_table(spec, &self.graph.nodes.get(&self.node)?.params)
    }

    fn key(&self, param: &str, what: &str) -> String {
        format!("{}/{param}/{what}", self.node.0)
    }
}

/// Height of a label line above a widget.
pub const LABEL_H: f32 = 16.0;

/// The word at the right of a label line when the value is not the default (workspace layout,
/// spec section 7), in accent text: the word, not only the colour, shows the state.
pub const CHANGED: &str = "Changed";

/// The label line of a row: the label, "Mixed" when the selected nodes differ, and "Changed"
/// at the right when the value is not the default. Right-click opens Reset / Copy value / Paste
/// value.
fn label_line(ui: &mut Ui, label: &str, changed: bool, mixed: bool) -> Response {
    let t = tokens(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), LABEL_H), Sense::click());
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), TextRole::Label.font(), t.text_secondary);
    let gw = g.size().x;
    ui.painter().galley(
        egui::pos2(rect.left(), rect.center().y - g.size().y * 0.5),
        g,
        t.text_secondary,
    );
    let x = rect.left() + gw + 6.0;
    if changed {
        let cg =
            ui.painter()
                .layout_no_wrap(CHANGED.into(), TextRole::Caption.font(), t.accent_text);
        ui.painter().galley(
            egui::pos2(
                rect.right() - cg.size().x,
                rect.center().y - cg.size().y * 0.5,
            ),
            cg,
            t.accent_text,
        );
    }
    if mixed {
        let mg = ui
            .painter()
            .layout_no_wrap("Mixed".into(), TextRole::Caption.font(), t.warn);
        ui.painter().galley(
            egui::pos2(x, rect.center().y - mg.size().y * 0.5),
            mg,
            t.warn,
        );
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Label, &resp).with_value(if mixed {
            "mixed"
        } else if changed {
            "changed"
        } else {
            ""
        }),
    );
    resp
}

/// Context menu of a row; returns what was picked.
fn row_menu(
    ui: &Ui,
    resp: &Response,
    spec: &ParamSpec,
    changed: bool,
    env: &Env,
) -> Option<String> {
    let paste_ok = can_paste(spec, env.clipboard);
    context_menu(ui, resp, |m| {
        if changed {
            m.item("Reset", None);
        } else {
            m.disabled("Reset", None);
        }
        m.item("Copy value", None);
        if paste_ok {
            m.item("Paste value", None);
        } else {
            m.disabled("Paste value", None);
        }
    })
}

/// A parameter row. `value` is the effective value; `changed` whether it differs from the
/// default; `mixed` whether the selected nodes differ.
pub fn param_row(
    ui: &mut Ui,
    spec: &ParamSpec,
    value: &ParamValue,
    changed: bool,
    mixed: bool,
    env: &mut Env,
) -> Option<Change> {
    let widget = widget_for(spec)?;
    ui.push_id(("param", spec.id), |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let label = if widget == WidgetKind::Checkbox {
            None
        } else {
            Some(label_line(ui, spec.label, changed, mixed))
        };
        let (new, resp) = widget_ui(ui, spec, widget, value, env);
        let drag = ui.input(|i| i.pointer.any_down());
        let mut out = new.map(|(v, extra)| Change {
            param: spec.id.to_string(),
            value: Some(v),
            extra,
            drag,
        });
        let mut picked = None;
        if let Some(l) = &label {
            picked = row_menu(ui, l, spec, changed, env);
        }
        if let Some(r) = &resp
            && picked.is_none()
        {
            picked = row_menu(ui, r, spec, changed, env);
        }
        match picked.as_deref() {
            Some("Reset") => {
                out = Some(Change {
                    param: spec.id.to_string(),
                    // as in a new node; no stored value is the default
                    value: spec.start.map(ParamValue::from),
                    extra: Vec::new(),
                    drag: false,
                });
            }
            Some("Copy value") => {
                let text = copy_value(env.long_table(spec).unwrap_or(value));
                env.requests.push(Request::Copy(text));
            }
            Some("Paste value") => {
                if let Some(Ok(v)) = env.clipboard.map(|t| paste_value(spec, t)) {
                    out = Some(Change {
                        param: spec.id.to_string(),
                        value: Some(v),
                        extra: Vec::new(),
                        drag: false,
                    });
                }
            }
            _ => {}
        }
        out
    })
    .inner
}

type Out = (Option<(ParamValue, Vec<Edit>)>, Option<Response>);

fn plain(v: Option<ParamValue>, r: Response) -> Out {
    (v.map(|v| (v, Vec::new())), Some(r))
}

/// Integers stay exact in an `f64` below 2^53 (about 9e15); the number fields work in `f64`, so
/// their range is clamped to ±1e15.
const INT_FIELD_LIMIT: f64 = 1e15;
/// Room in points kept right of the seed field for the "Dice" button and its gap.
const DICE_BUTTON_ROOM_PT: f32 = 72.0;
/// Room in points kept right of a file field for the "Choose…" button (icon, text and padding:
/// about 94 pt) and its gap, so that the button ends inside the inspector.
const CHOOSE_BUTTON_ROOM_PT: f32 = 104.0;
/// The narrowest a text field next to a button gets, in points.
const MIN_TEXT_FIELD_PT: f32 = 80.0;

/// The widget of one parameter: dispatches on the kind of the parameter and its value.
fn widget_ui(
    ui: &mut Ui,
    spec: &ParamSpec,
    w: WidgetKind,
    value: &ParamValue,
    env: &mut Env,
) -> Out {
    let label = spec.label;
    match (&spec.kind, value) {
        (
            ParamKind::Float {
                min,
                max,
                soft_min,
                soft_max,
                step,
                unit,
                ..
            },
            ParamValue::Float(x),
        ) => {
            let range = FloatRange {
                min: *min,
                max: *max,
                soft_min: *soft_min,
                soft_max: *soft_max,
                step: *step,
                unit: *unit,
            };
            let strip = env
                .histogram
                .as_ref()
                .filter(|s| s.range.is_range_param(spec.id));
            float_ui(ui, label, w, &range, *x, strip)
        }
        (ParamKind::Int { min, max, .. }, ParamValue::Int(i)) => {
            int_ui(ui, label, w, *min, *max, *i)
        }
        (ParamKind::Bool { .. }, ParamValue::Bool(b)) => {
            let mut v = *b;
            let r = controls::checkbox(ui, &mut v, label);
            plain((v != *b).then_some(ParamValue::Bool(v)), r)
        }
        (ParamKind::Enum { options, .. }, ParamValue::Enum(e)) => enum_ui(ui, label, w, options, e),
        (ParamKind::Seed, ParamValue::Seed(s)) => seed_ui(ui, label, *s, env),
        (ParamKind::Vec2 { .. }, ParamValue::Vec2(a)) => {
            let mut v = *a;
            let r = vec_fields(ui, label, &mut v);
            plain((v != *a).then_some(ParamValue::Vec2(v)), r)
        }
        (ParamKind::Vec3 { .. }, ParamValue::Vec3(a)) => {
            let mut v = *a;
            let r = vec_fields(ui, label, &mut v);
            plain((v != *a).then_some(ParamValue::Vec3(v)), r)
        }
        (ParamKind::Angle { .. }, ParamValue::Angle(a)) => angle_ui(ui, label, w, *a),
        (ParamKind::Color { .. }, ParamValue::Color(c)) => {
            let mut v = rgba_of(*c);
            let r = ui.add(ColorWell::new(label, &mut v));
            let nv = color_of(v);
            plain((nv != *c).then_some(ParamValue::Color(nv)), r)
        }
        (ParamKind::Gradient, ParamValue::Gradient(g)) => match gradient_of(g) {
            Some(mut cg) => {
                let r = ui.add(GradientEditor::new(label, &mut cg));
                let nv = gradient_value(&cg);
                plain((&nv != g).then_some(ParamValue::Gradient(nv)), r)
            }
            None => invalid(ui, spec),
        },
        (ParamKind::Curve1D, ParamValue::Curve1D(c)) => curve_ui(ui, label, c),
        (ParamKind::Text, ParamValue::Text(s)) => {
            let w = ui.available_width();
            let (r, t) = buffered_text(ui, label, s, "Text", spec_multiline(spec), w);
            plain(t.filter(|t| t != s).map(ParamValue::Text), r)
        }
        (ParamKind::FilePath { filters }, ParamValue::FilePath(p)) => {
            file_path_ui(ui, spec, filters, p, env)
        }
        (ParamKind::Transform2D, ParamValue::Transform2D(t)) => {
            let mut v = *t;
            let r = transform_rows(
                ui,
                env,
                label,
                &mut v.translate,
                |ui, name| number_row(ui, name, "Rotate", &mut v.rotate_deg, "°"),
                &mut v.scale,
            );
            plain((v != *t).then_some(ParamValue::Transform2D(v)), r)
        }
        (ParamKind::Transform3D, ParamValue::Transform3D(t)) => {
            let mut v: Transform3D = *t;
            let r = transform_rows(
                ui,
                env,
                label,
                &mut v.translate,
                |ui, name| vec_row(ui, name, "Rotate", &mut v.rotate_deg, "°"),
                &mut v.scale,
            );
            plain((v != *t).then_some(ParamValue::Transform3D(v)), r)
        }
        (ParamKind::Region, ParamValue::Region(reg)) => region_ui(ui, label, reg, env),
        (ParamKind::Paths { per_knot, closed }, ParamValue::Paths(p)) => {
            paths_ui(ui, spec, p, per_knot, *closed, env)
        }
        (ParamKind::Paint { .. }, ParamValue::Paint(rid)) => paint_ui(ui, label, rid, env),
        (ParamKind::PaletteRef, ParamValue::PaletteRef(cur)) => palette_ref_ui(ui, label, cur, env),
        (ParamKind::LayerList { item, inputs }, ParamValue::List(items)) => {
            layer_list_ui(ui, spec, item, inputs, items, env)
        }
        (ParamKind::Table { columns, max_rows }, ParamValue::List(rows)) => {
            table_ui(ui, spec, columns, *max_rows, rows, value, env)
        }
        _ => invalid(ui, spec),
    }
}

/// The range, step and unit of a Float parameter, as the Float widget needs them.
struct FloatRange {
    min: f64,
    max: f64,
    soft_min: f64,
    soft_max: f64,
    step: f64,
    unit: Unit,
}

/// A Float: a drag value, an angle dial or (the default) a slider over the soft range, with the
/// input histogram above the slider's track when `strip` is given.
fn float_ui(
    ui: &mut Ui,
    label: &str,
    w: WidgetKind,
    range: &FloatRange,
    x: f64,
    strip: Option<&HistogramStrip>,
) -> Out {
    let FloatRange {
        min,
        max,
        soft_min,
        soft_max,
        step,
        unit,
    } = range;
    let mut v = x;
    let dec = decimals_for(*step, *soft_min, *soft_max);
    let r = if w == WidgetKind::Drag {
        let r = ui.add_sized(
            vec2(
                ui.available_width().min(120.0),
                metrics::CONTROL_HEIGHT_DENSE,
            ),
            DragValue::new(&mut v)
                .range(*min..=*max)
                .speed(slider_step(*step, *soft_min, *soft_max))
                .fixed_decimals(dec)
                .suffix(unit_suffix(*unit)),
        );
        let r = r.accessible_name(label);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::NumberField, &r)
                .with_value(format!("{v:.dec$}")),
        );
        r
    } else if w == WidgetKind::Dial {
        ui.add(
            AngleDial::new(label, &mut v)
                .range(*min..=*max)
                .show_label(false),
        )
    } else if let Some(scale) = (w == WidgetKind::LogSlider)
        .then(|| LogScale::new(*soft_min, *soft_max, *min == 0.0))
        .flatten()
    {
        ui.add(
            SliderField::new(label, &mut v, *min..=*max)
                .log(scale)
                .suffix(unit_suffix(*unit))
                .show_label(false),
        )
    } else {
        let lo = soft_min.min(v).max(*min);
        let hi = soft_max.max(v).min(*max);
        if let Some(strip) = strip {
            let field_w = value_field_width(ui, v, dec, unit_suffix(*unit));
            histogram_strip(ui, label, strip, lo..=hi, field_w, dec, unit_suffix(*unit));
        }
        ui.add(
            SliderField::new(label, &mut v, lo..=hi)
                .step(slider_step(*step, *soft_min, *soft_max))
                .decimals(dec)
                .suffix(unit_suffix(*unit))
                .show_label(false),
        )
    };
    plain((v != x).then_some(ParamValue::Float(v)), r)
}

/// The histogram strip above the slider of `label`: its value axis is the slider's range `axis`,
/// and it ends where the slider's track ends (left of its value field, `field_w` wide).
fn histogram_strip(
    ui: &mut Ui,
    label: &str,
    strip: &HistogramStrip,
    axis: std::ops::RangeInclusive<f64>,
    field_w: f32,
    decimals: usize,
    suffix: &str,
) {
    let h = &strip.histogram;
    let tooltip = format!(
        "Input values from {:.decimals$}{suffix} to {:.decimals$}{suffix}",
        h.min(),
        h.max()
    );
    ui.add(
        RangeHistogram::new(label, h, axis, strip.band)
            .track_width(track_width(ui.available_width(), field_w))
            .tooltip(tooltip),
    );
}

/// An Int: a slider or (the default) a stepper field.
fn int_ui(ui: &mut Ui, label: &str, w: WidgetKind, min: i64, max: i64, i: i64) -> Out {
    let (lo, hi) = (
        (min as f64).max(-INT_FIELD_LIMIT),
        (max as f64).min(INT_FIELD_LIMIT),
    );
    let mut v = i as f64;
    let r = if w == WidgetKind::Slider {
        ui.add(
            SliderField::new(label, &mut v, lo..=hi)
                .step(1.0)
                .decimals(0)
                .show_label(false),
        )
    } else {
        ui.add(
            StepperField::new(label, &mut v, lo..=hi)
                .step(1.0)
                .decimals(0)
                .show_label(false),
        )
    };
    let nv = v.round() as i64;
    plain((nv != i).then_some(ParamValue::Int(nv)), r)
}

/// An Enum: a segmented control or (the default) a pop-up menu.
fn enum_ui(
    ui: &mut Ui,
    label: &str,
    w: WidgetKind,
    options: &[(&'static str, &'static str)],
    e: &str,
) -> Out {
    let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
    let cur = options.iter().position(|o| o.0 == e).unwrap_or(0);
    let mut idx = cur;
    let r = if w == WidgetKind::Segmented {
        ui.add(Segmented::new(label, &mut idx, &labels))
    } else {
        ui.add(PopupMenu::new(label, &mut idx, &labels).width(ui.available_width().min(200.0)))
    };
    let v = (idx != cur)
        .then(|| options.get(idx).map(|o| ParamValue::Enum(o.0.to_string())))
        .flatten();
    plain(v, r)
}

/// A Seed: a text field and the "Dice" button.
fn seed_ui(ui: &mut Ui, label: &str, s: u64, env: &Env) -> Out {
    let mut nv = None;
    let r = ui
        .horizontal(|ui| {
            let w = (ui.available_width() - DICE_BUTTON_ROOM_PT).max(MIN_TEXT_FIELD_PT);
            let (r, text) = buffered_text(ui, label, &s.to_string(), "Seed", false, w);
            if let Some(t) = text {
                match crate::convert::parse_seed(&t) {
                    Some(v) if v != s => nv = Some(v),
                    _ => {}
                }
            }
            if ui
                .add(Button::new("Dice").icon(Icon::Dice).dense(true))
                .clicked()
            {
                nv = Some(next_seed(s, env.now));
            }
            r
        })
        .inner;
    plain(nv.map(ParamValue::Seed), r)
}

/// An Angle: a slider of -180..180 degrees or (the default) a dial.
fn angle_ui(ui: &mut Ui, label: &str, w: WidgetKind, a: f64) -> Out {
    let mut v = a;
    let r = if w == WidgetKind::Slider {
        ui.add(
            SliderField::new(label, &mut v, -180.0..=180.0)
                .step(1.0)
                .decimals(0)
                .suffix("°")
                .show_label(false),
        )
    } else {
        ui.add(AngleDial::new(label, &mut v).show_label(false))
    };
    plain((v != a).then_some(ParamValue::Angle(v)), r)
}

/// A Curve1D: the curve editor, with a y range that holds every knot and at least 0..1.
fn curve_ui(ui: &mut Ui, label: &str, c: &[[f32; 2]]) -> Out {
    let mut v = c.to_vec();
    let lo = v.iter().map(|p| p[1]).fold(0.0f32, f32::min);
    let hi = v.iter().map(|p| p[1]).fold(1.0f32, f32::max);
    let r = ui.add(
        CurveEditor::new(label, &mut v)
            .y_range(lo..=hi)
            .height(120.0),
    );
    plain((v != c).then_some(ParamValue::Curve1D(v)), r)
}

/// A FilePath: a text field and the "Choose…" button, which asks for the file browser.
fn file_path_ui(
    ui: &mut Ui,
    spec: &ParamSpec,
    filters: &[&'static str],
    p: &str,
    env: &mut Env,
) -> Out {
    let label = spec.label;
    let mut nv = None;
    let r = ui
        .horizontal(|ui| {
            let w = (ui.available_width() - CHOOSE_BUTTON_ROOM_PT).max(MIN_TEXT_FIELD_PT);
            let (r, t) = buffered_text(ui, label, p, "No file chosen", false, w);
            if let Some(t) = t.filter(|t| t != p) {
                nv = Some(ParamValue::FilePath(t));
            }
            let choose = format!("Choose {label}");
            let b = ui
                .add(Button::new("Choose…").icon(Icon::FolderOpen).dense(true))
                .on_hover_text(&choose);
            if b.clicked() {
                env.requests.push(Request::ChooseFile {
                    param: spec.id.to_string(),
                    filters: filters.iter().map(|f| (*f).to_string()).collect(),
                    current: p.to_string(),
                });
            }
            r
        })
        .inner;
    plain(nv, r)
}

/// The Move, Rotate and Scale rows of a transform and its "Edit in viewport" button.
/// `rotate` draws the Rotate row (one number in 2D, three in 3D) under the given name.
fn transform_rows<const N: usize>(
    ui: &mut Ui,
    env: &mut Env,
    label: &str,
    translate: &mut [f64; N],
    rotate: impl FnOnce(&mut Ui, &str) -> Response,
    scale: &mut [f64; N],
) -> Response {
    ui.vertical(|ui| {
        let mut r = vec_row(ui, &format!("{label} move"), "Move", translate, " m");
        r = r.union(rotate(ui, &format!("{label} rotate")));
        r = r.union(vec_row(ui, &format!("{label} scale"), "Scale", scale, ""));
        edit_in_viewport(ui, env, Tool::Move);
        r
    })
    .inner
}

/// A Region: "Whole world" and "Set region", or the min and max corners and "Clear region".
fn region_ui(ui: &mut Ui, label: &str, reg: &Option<DRect>, env: &mut Env) -> Out {
    let mut nv: Option<Option<DRect>> = None;
    let r = ui
        .vertical(|ui| match reg {
            None => {
                let r = controls::label(
                    ui,
                    TextRole::Body
                        .rich("Whole world")
                        .color(tokens(ui.ctx()).text_secondary),
                );
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Set region").dense(true)).clicked() {
                        nv = Some(Some(default_region(&env.world)));
                    }
                    edit_in_viewport(ui, env, Tool::Region);
                });
                r
            }
            Some(rect) => {
                let mut mn = [rect.min.x, rect.min.y];
                let mut mx = [rect.max.x, rect.max.y];
                let mut r = vec_row(ui, &format!("{label} min"), "Min", &mut mn, " m");
                r = r.union(vec_row(ui, &format!("{label} max"), "Max", &mut mx, " m"));
                let changed = mn != [rect.min.x, rect.min.y] || mx != [rect.max.x, rect.max.y];
                if changed {
                    nv = Some(Some(DRect::new(
                        glam::DVec2::new(mn[0], mn[1]),
                        glam::DVec2::new(mx[0], mx[1]),
                    )));
                }
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Clear region").dense(true)).clicked() {
                        nv = Some(None);
                    }
                    edit_in_viewport(ui, env, Tool::Region);
                });
                r
            }
        })
        .inner;
    plain(nv.map(ParamValue::Region), r)
}

/// A Paint layer: a preview of its strokes, a caption and "Edit in viewport" (the strokes are
/// painted in the viewport, never edited here).
fn paint_ui(ui: &mut Ui, label: &str, rid: &Option<ResourceId>, env: &mut Env) -> Out {
    let r = ui
        .vertical(|ui| {
            let info = rid.and_then(|id| (env.paint)(id));
            let (rect, r) =
                ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::click());
            paint_preview(ui, rect, &env.world, info.as_ref());
            let r = r.on_hover_text("Painted strokes");
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(label, HitRole::Thumbnail, &r),
            );
            let text = match (&rid, &info) {
                (None, _) => "No strokes yet".to_string(),
                (Some(_), None) => "Paint layer is missing".to_string(),
                (Some(_), Some(i)) if i.damaged => "Paint layer is damaged".to_string(),
                (Some(_), Some(i)) => match i.strokes.len() {
                    1 => "1 stroke".to_string(),
                    n => format!("{n} strokes"),
                },
            };
            controls::label(
                ui,
                TextRole::Caption
                    .rich(&text)
                    .color(tokens(ui.ctx()).text_secondary),
            );
            edit_in_viewport(ui, env, Tool::Paint);
            r
        })
        .inner;
    (None, Some(r))
}

/// A PaletteRef: a strip of the chosen palette and a pop-up of the palettes with the colours of
/// each palette before its name. A reference to a
/// palette that no longer exists stays in the list under its id.
fn palette_ref_ui(ui: &mut Ui, label: &str, cur: &Option<String>, env: &Env) -> Out {
    let r = ui
        .vertical(|ui| {
            let sel = cur
                .as_ref()
                .and_then(|c| env.palettes.iter().find(|p| &p.id == c));
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            let t = tokens(ui.ctx());
            match sel {
                Some(p) => paint_gradient(ui.painter(), rect, &p.gradient),
                None => {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(metrics::RADIUS_CONTROL),
                        t.field,
                    );
                }
            }
            let mut names: Vec<&str> = vec!["None"];
            names.extend(env.palettes.iter().map(|p| p.name.as_str()));
            if let Some(c) = cur
                && sel.is_none()
            {
                names.push(c.as_str());
            }
            let cur_idx = match (cur, sel) {
                (None, _) => 0,
                (Some(_), Some(p)) => {
                    1 + env.palettes.iter().position(|q| q.id == p.id).unwrap_or(0)
                }
                (Some(_), None) => names.len() - 1,
            };
            let mut idx = cur_idx;
            // None and a palette that no longer exists have no colours to show
            let preview = |i: usize, painter: &egui::Painter, rect: egui::Rect| {
                if let Some(p) = i.checked_sub(1).and_then(|i| env.palettes.get(i)) {
                    paint_gradient(painter, rect, &p.gradient);
                }
            };
            let r = ui.add(
                PopupMenu::new(label, &mut idx, &names)
                    .width(ui.available_width().min(220.0))
                    .preview(&preview),
            );
            let nv = (idx != cur_idx).then(|| {
                if idx == 0 {
                    Some(None)
                } else {
                    env.palettes.get(idx - 1).map(|p| Some(p.id.clone()))
                }
            });
            (r, nv.flatten())
        })
        .inner;
    plain(r.1.map(ParamValue::PaletteRef), r.0)
}

/// The button that starts the tool Places. While the tool is on, the button is selected and a click
/// ends the tool. `name` is for screen readers, because the inspector has the button twice. The
/// result is the tool that the click asks for.
pub(crate) fn edit_places_button(ui: &mut Ui, now: Tool, name: &str) -> Option<Tool> {
    let on = now == Tool::Places;
    // Words: docs/dev/v127/approve.md
    let button = Button::new("Edit settlements")
        .icon(Icon::Pencil)
        .name(name);
    let button = button.selected(on);
    let next = if on { Tool::Navigate } else { Tool::Places };
    ui.add(button).clicked().then_some(next)
}

/// A Table: the table editor in a sideways scroll area.
fn table_ui(
    ui: &mut Ui,
    spec: &ParamSpec,
    columns: &[ParamSpec],
    max_rows: u32,
    rows: &[Params],
    value: &ParamValue,
    env: &mut Env,
) -> Out {
    let t = tokens(ui.ctx());
    if is_places_table(&spec.kind)
        && let Some(tool) = edit_places_button(ui, env.tool, "Edit settlements, My places")
    {
        env.requests.push(Request::Tool(tool));
    }
    if let Some(ParamValue::List(rows)) = env.long_table(spec) {
        // Words: docs/dev/v127/approve.md
        let text = format!(
            "{} rows. The list shows at most {MOST_ROWS_SHOWN}.",
            rows.len()
        );
        let text = TextRole::Caption.rich(&text).color(t.text_secondary);
        return plain(None, controls::label(ui, text));
    }
    if is_places_table(&spec.kind) {
        // Words: docs/dev/v127/approve.md
        let text =
            "A change in this list can also move other settlements. Edit settlements keeps them.";
        controls::label(ui, TextRole::Caption.rich(text).color(t.text_secondary));
    }
    let cols: Vec<_> = shown_columns(columns).map(table_column).collect();
    let mut cells = table_cells(columns, rows);
    // a table with many columns (Habitat Layers has 10) is wider than the inspector:
    // it scrolls sideways instead of widening the panel past the window
    let out = egui::ScrollArea::horizontal()
        .id_salt(("inspector-table", spec.id))
        .show(ui, |ui| {
            TableEditor::new(spec.label, &cols, &mut cells)
                .max_rows(max_rows as usize)
                .show(ui)
        })
        .inner;
    // a new row starts from the columns' declared defaults, not the widget's zeros
    // (Habitat Layers: best temperature 10 °C, not 0; range 6 °C, not the 0.1 minimum)
    let mut old = rows.to_vec();
    for e in &out.events {
        match e {
            TableEvent::RowAdded(n) => {
                if let Some(row) = cells.get_mut(*n) {
                    *row = default_cells(columns);
                }
            }
            // the hidden values of the rows after it move with their rows
            TableEvent::RowRemoved(n) if *n < old.len() => drop(old.remove(*n)),
            _ => {}
        }
    }
    let nv = (!out.events.is_empty()).then(|| ParamValue::List(table_rows(columns, &cells, &old)));
    plain(nv.filter(|v| v != value), out.response)
}

fn spec_multiline(spec: &ParamSpec) -> bool {
    widget_for(spec) == Some(WidgetKind::TextArea)
}

/// A value of the wrong type: a note (the banner offers the reset).
fn invalid(ui: &mut Ui, spec: &ParamSpec) -> Out {
    let t = tokens(ui.ctx());
    let r = controls::label(
        ui,
        TextRole::Body
            .rich(&format!("{}: the stored value is not valid.", spec.label))
            .color(t.status_text(terrane_ui_kit::tokens::Status::Error)),
    );
    (None, Some(r))
}

/// The region "Set region" starts with: the middle half of the world.
pub fn default_region(world: &DRect) -> DRect {
    let c = (world.min + world.max) * 0.5;
    let h = (world.max - world.min) * 0.25;
    DRect::new(c - h, c + h)
}

fn edit_in_viewport(ui: &mut Ui, env: &mut Env, tool: Tool) {
    if ui
        .add(
            Button::new("Edit in viewport")
                .icon(Icon::Pencil)
                .dense(true),
        )
        .clicked()
    {
        env.requests.push(Request::Tool(tool));
    }
}

/// A single-line (or multi-line) text field that commits on Enter or when focus leaves.
/// Returns the response and the committed text. Unlike the ui-kit table editor's
/// `buffered_text`, it takes any text (the caller parses it) and does not select it on focus.
pub fn buffered_text(
    ui: &mut Ui,
    label: &str,
    current: &str,
    hint: &str,
    multiline: bool,
    width: f32,
) -> (Response, Option<String>) {
    let t = tokens(ui.ctx());
    let id = ui.make_persistent_id(("text", label));
    let key = id.with("buffer");
    let mut buf: String = ui
        .data_mut(|d| d.get_temp::<String>(key))
        .unwrap_or_else(|| current.to_owned());
    let edit = if multiline {
        egui::TextEdit::multiline(&mut buf).desired_rows(3)
    } else {
        egui::TextEdit::singleline(&mut buf)
    };
    let r = ui.add_sized(
        vec2(
            width.max(metrics::MIN_TARGET),
            if multiline {
                64.0
            } else {
                metrics::CONTROL_HEIGHT
            },
        ),
        edit.id(id)
            .hint_text(egui::RichText::new(hint).color(t.text_secondary))
            .font(TextRole::Body.font())
            .margin(vec2(8.0, 5.0)),
    );
    let r = r.accessible_name(label);
    let mut out = None;
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(key));
        if buf != current {
            out = Some(buf.clone());
        }
    } else if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, buf.clone()));
    } else {
        ui.data_mut(|d| d.remove::<String>(key));
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::TextField, &r).with_value(buf),
    );
    (r, out)
}

const AXES: [&str; 3] = ["x", "y", "z"];

/// Component fields ("Offset x", "Offset y" ...) in one row.
fn vec_fields<const N: usize>(ui: &mut Ui, label: &str, v: &mut [f64; N]) -> Response {
    ui.horizontal(|ui| components(ui, label, v, "")).inner
}

fn components<const N: usize>(
    ui: &mut Ui,
    label: &str,
    v: &mut [f64; N],
    suffix: &str,
) -> Response {
    ui.spacing_mut().item_spacing.x = 4.0;
    let w = ((ui.available_width() - 4.0 * (N as f32 - 1.0)) / N as f32).max(40.0);
    let mut out: Option<Response> = None;
    for (i, x) in v.iter_mut().enumerate() {
        // a single number (the 2D rotation) has no axis
        let (name, prefix) = if N == 1 {
            (label.to_string(), String::new())
        } else {
            (
                format!("{label} {}", AXES[i]),
                format!("{} ", AXES[i].to_uppercase()),
            )
        };
        if !x.is_finite() {
            *x = 0.0;
        }
        let r = ui.add_sized(
            vec2(w, metrics::CONTROL_HEIGHT_DENSE),
            DragValue::new(x)
                .speed(0.1)
                .max_decimals(3)
                .prefix(prefix)
                .suffix(suffix),
        );
        let r = r.accessible_name(name.as_str());
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(name.as_str(), HitRole::NumberField, &r)
                .with_value(format!("{x}")),
        );
        out = Some(match out {
            Some(o) => o.union(r),
            None => r,
        });
    }
    match out {
        Some(r) => r,
        None => ui.allocate_response(vec2(0.0, 0.0), Sense::hover()),
    }
}

/// A caption ("Move") and component fields.
fn vec_row<const N: usize>(
    ui: &mut Ui,
    label: &str,
    caption: &str,
    v: &mut [f64; N],
    suffix: &str,
) -> Response {
    ui.horizontal(|ui| {
        caption_cell(ui, caption);
        components(ui, label, v, suffix)
    })
    .inner
}

fn number_row(ui: &mut Ui, label: &str, caption: &str, v: &mut f64, suffix: &str) -> Response {
    ui.horizontal(|ui| {
        caption_cell(ui, caption);
        let mut a = [*v];
        let r = components(ui, label, &mut a, suffix);
        *v = a[0];
        r
    })
    .inner
}

fn caption_cell(ui: &mut Ui, caption: &str) {
    let t = tokens(ui.ctx());
    ui.allocate_ui_with_layout(
        vec2(52.0, metrics::CONTROL_HEIGHT_DENSE),
        Layout::left_to_right(Align::Center),
        |ui| {
            controls::label(ui, TextRole::Caption.rich(caption).color(t.text_secondary));
        },
    );
}

/// Map world metres into `rect` (y up in the world is down on screen).
fn to_screen(rect: Rect, world: &DRect, p: [f64; 2]) -> egui::Pos2 {
    let w = (world.max.x - world.min.x).max(1e-9);
    let h = (world.max.y - world.min.y).max(1e-9);
    let s = (rect.width() as f64 / w).min(rect.height() as f64 / h);
    let ox = rect.center().x as f64 - (world.min.x + world.max.x) * 0.5 * s;
    let oy = rect.center().y as f64 + (world.min.y + world.max.y) * 0.5 * s;
    egui::pos2((ox + p[0] * s) as f32, (oy - p[1] * s) as f32)
}

fn preview_frame(ui: &Ui, rect: Rect, world: &DRect) -> Rect {
    let t = tokens(ui.ctx());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), t.canvas);
    let a = to_screen(rect, world, [world.min.x, world.min.y]);
    let b = to_screen(rect, world, [world.max.x, world.max.y]);
    let w = Rect::from_two_pos(a, b);
    ui.painter().rect_stroke(
        w,
        CornerRadius::ZERO,
        Stroke::new(1.0, t.separator),
        egui::StrokeKind::Inside,
    );
    w
}

fn paint_preview(ui: &Ui, rect: Rect, world: &DRect, info: Option<&PaintInfo>) {
    let t = tokens(ui.ctx());
    preview_frame(ui, rect, world);
    let Some(info) = info else { return };
    let s = {
        let a = to_screen(rect, world, [0.0, 0.0]);
        let b = to_screen(rect, world, [1.0, 0.0]);
        (b.x - a.x).abs()
    };
    let c = t.kind_color(terrane_ui_kit::tokens::DataKind::Mask);
    // A stroke outside the world (the image size changed) stays off the rows above and below.
    let painter = ui.painter_at(rect);
    for (pts, radius) in &info.strokes {
        let r = (*radius as f32 * s).max(1.0);
        let sp: Vec<egui::Pos2> = pts.iter().map(|p| to_screen(rect, world, *p)).collect();
        if sp.len() == 1 {
            painter.circle_filled(sp[0], r, c.gamma_multiply(0.6));
        } else {
            painter.add(egui::Shape::line(
                sp,
                Stroke::new(2.0 * r, c.gamma_multiply(0.6)),
            ));
        }
    }
}

fn paths_preview(ui: &Ui, rect: Rect, world: &DRect, p: &PathSet, selected: usize) {
    let t = tokens(ui.ctx());
    preview_frame(ui, rect, world);
    let c = t.kind_color(terrane_ui_kit::tokens::DataKind::Path);
    for (i, curve) in p.paths.iter().enumerate() {
        let mut pts: Vec<egui::Pos2> = curve
            .knots
            .iter()
            .map(|k| to_screen(rect, world, [k.pos.x, k.pos.y]))
            .collect();
        if curve.closed && pts.len() > 2 {
            pts.push(pts[0]);
        }
        let col = if i == selected { t.accent } else { c };
        for q in &pts {
            ui.painter().circle_filled(*q, 2.0, col);
        }
        if pts.len() > 1 {
            ui.painter()
                .add(egui::Shape::line(pts, Stroke::new(1.5, col)));
        }
    }
}

fn paths_ui(
    ui: &mut Ui,
    spec: &ParamSpec,
    p: &PathSet,
    per_knot: &[&str],
    closed: Option<bool>,
    env: &mut Env,
) -> Out {
    let key = env.key(spec.id, "path");
    let mut sel = env
        .memory
        .get(&key)
        .copied()
        .unwrap_or(0)
        .min(p.paths.len().saturating_sub(1));
    let mut nv: Option<PathSet> = None;
    let r = ui
        .vertical(|ui| {
            let t = tokens(ui.ctx());
            let (rect, r) =
                ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::click());
            paths_preview(ui, rect, &env.world, p, sel);
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(spec.label, HitRole::Thumbnail, &r)
                    .with_value(paths_summary(p)),
            );
            controls::label(
                ui,
                TextRole::Caption
                    .rich(&paths_summary(p))
                    .color(t.text_secondary),
            );
            ui.horizontal(|ui| {
                edit_in_viewport(ui, env, Tool::Path);
                if ui
                    .add(Button::new("New path").icon(Icon::Plus).dense(true))
                    .clicked()
                {
                    let mut q = p.clone();
                    let c = (env.world.min + env.world.max) * 0.5;
                    q.paths.push(PathCurve {
                        knots: vec![Knot::at(c)],
                        closed: closed.unwrap_or(false),
                        ..Default::default()
                    });
                    sel = q.paths.len() - 1;
                    nv = Some(q);
                }
            });
            if p.paths.len() > 1 {
                let names: Vec<String> = (1..=p.paths.len()).map(|i| format!("Path {i}")).collect();
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                ui.add(
                    PopupMenu::new(format!("{} path", spec.label), &mut sel, &refs).width(120.0),
                );
            }
            if !p.paths.is_empty() {
                let cols = knot_columns(per_knot);
                let mut cells = knot_cells(p, sel, per_knot);
                let out = TableEditor::new(format!("{} knots", spec.label), &cols, &mut cells)
                    .max_rows(4096)
                    .show(ui);
                if !out.events.is_empty() {
                    let mut q = p.clone();
                    apply_knot_cells(&mut q, sel, &cells);
                    if &q != p {
                        nv = Some(q);
                    }
                }
            }
            r
        })
        .inner;
    env.memory.insert(key, sel);
    plain(nv.map(ParamValue::Paths), r)
}

fn layer_list_ui(
    ui: &mut Ui,
    spec: &ParamSpec,
    item: &'static [ParamSpec],
    inputs: &[&str],
    items: &[Params],
    env: &mut Env,
) -> Out {
    let map = LayerMap::of(item);
    let key = env.key(spec.id, "layer");
    // A wired layer has a row even when the stored list is shorter (it uses the defaults).
    let mut shown = items.to_vec();
    let wired = wired_items(env.graph, env.node, inputs);
    if shown.len() < wired {
        shown.resize_with(wired, || Params::defaults(item));
    }
    let mut selected = env.memory.get(&key).copied().filter(|s| *s < shown.len());
    let mut rows = map.rows(item, &shown);
    let out = LayerList::new(spec.label, &mut rows, &mut selected)
        .blend_modes(&map.blend_labels)
        .show(ui);
    let mut list = shown;
    let mut extra: Vec<Edit> = Vec::new();
    let mut changed = false;
    for ev in &out.events {
        let op = match ev {
            LayerEvent::Added(i) => Some(ListOp::Insert(*i)),
            LayerEvent::Removed(i) => Some(ListOp::Remove(*i)),
            LayerEvent::Moved { from, to } => Some(ListOp::Move {
                from: *from,
                to: *to,
            }),
            LayerEvent::Duplicated { from, to } => {
                let copy = list
                    .get(*from)
                    .cloned()
                    .unwrap_or_else(|| Params::defaults(item));
                ListOp::Insert(*to).apply(&mut list, || copy);
                extra.extend(remap_slots(
                    env.graph,
                    env.node,
                    inputs,
                    ListOp::Insert(*to),
                ));
                changed = true;
                None
            }
            _ => None,
        };
        if let Some(op) = op {
            op.apply(&mut list, || Params::defaults(item));
            extra.extend(remap_slots(env.graph, env.node, inputs, op));
            changed = true;
        }
    }
    for ev in &out.events {
        match ev {
            LayerEvent::Changed(i) => {
                if let (Some(row), Some(p)) = (rows.get(*i), list.get_mut(*i)) {
                    map.write(row, *i, p);
                    changed = true;
                }
            }
            LayerEvent::ShowSource(i) => {
                let src = env.graph.edges.iter().find(|e| {
                    e.to.node == env.node
                        && inputs.first().is_some_and(|p| e.to.port == *p)
                        && e.slot as usize == *i
                });
                if let Some(e) = src {
                    env.requests.push(Request::SelectNode(e.from.node));
                }
            }
            _ => {}
        }
    }
    // the selected item's other parameters
    let rest: Vec<&ParamSpec> = item
        .iter()
        .filter(|p| {
            !map.mapped().contains(&p.id)
                && !matches!(
                    p.kind,
                    ParamKind::LayerList { .. } | ParamKind::Table { .. }
                )
        })
        .collect();
    if let Some(s) = selected
        && s < list.len()
        && !rest.is_empty()
    {
        ui.add_space(4.0);
        let t = tokens(ui.ctx());
        controls::label(
            ui,
            TextRole::Caption
                .rich(&format!("Layer {}", s + 1))
                .color(t.text_secondary),
        );
        let eff = effective_params(item, &list[s]);
        for p in rest {
            if !is_visible(p, &eff) {
                continue;
            }
            let v = eff.get(p.id).cloned().unwrap_or_else(|| p.default_value());
            let changed_item = v != p.default_value();
            let mut sub = Env {
                node: env.node,
                world: env.world,
                graph: env.graph,
                palettes: env.palettes,
                paint: env.paint,
                clipboard: env.clipboard,
                memory: env.memory,
                requests: Vec::new(),
                tool: Tool::Navigate,
                now: env.now,
                histogram: None,
            };
            let c = ui
                .push_id(("item", s), |ui| {
                    param_row(ui, p, &v, changed_item, false, &mut sub)
                })
                .inner;
            let reqs = std::mem::take(&mut sub.requests);
            env.requests.extend(reqs);
            if let Some(c) = c {
                match c.value {
                    Some(v) => list[s].set(p.id, v),
                    None => {
                        list[s].remove(p.id);
                    }
                }
                changed = true;
            }
        }
    }
    env.memory.insert(key, selected.unwrap_or(usize::MAX));
    let nv = changed
        .then_some(ParamValue::List(list))
        .filter(|v| match v {
            ParamValue::List(l) => l.as_slice() != items || !extra.is_empty(),
            _ => true,
        });
    (nv.map(|v| (v, extra)), Some(out.response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_region_is_the_middle_half() {
        let w = DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(100.0));
        let r = default_region(&w);
        assert_eq!(r.min, glam::DVec2::splat(25.0));
        assert_eq!(r.max, glam::DVec2::splat(75.0));
    }

    #[test]
    fn world_to_screen_keeps_the_aspect_and_flips_y() {
        let w = DRect::new(glam::DVec2::ZERO, glam::DVec2::new(100.0, 50.0));
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(200.0, 200.0));
        let a = to_screen(rect, &w, [0.0, 0.0]);
        let b = to_screen(rect, &w, [100.0, 50.0]);
        assert_eq!(a.x, 0.0);
        assert_eq!(b.x, 200.0);
        assert!(a.y > b.y, "y up in the world is up on screen");
        assert_eq!(a.y - b.y, 100.0);
    }
}
