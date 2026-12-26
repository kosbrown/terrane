//! What the inspector shows, computed without egui: the widget of each parameter kind, groups
//! and visibility, effective values, resolution choices, multi-selection, the "Paint..." plan,
//! the error banner, and the mappings of layer lists, tables and path knots to the K2 editors.
//! Owner: A5.

use std::collections::BTreeSet;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::{NodeState, NodeStatusInfo};
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params, UiHint};
use terrane_core::paths::PathSet;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec, framework};
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::layer_list::LayerRow;
use terrane_ui_kit::widgets::table_editor::{Cell, TableColumn};

use crate::convert::{coerce, decimals_for};

/// The widget the inspector uses for a parameter (plan 4 "Widget per ParamKind").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WidgetKind {
    /// Float: slider + field.
    Slider,
    /// Float with `UiHint::Drag`: a drag field.
    Drag,
    /// Int: stepper.
    Stepper,
    Checkbox,
    Segmented,
    Dropdown,
    /// Seed field + dice.
    SeedField,
    /// Vec2/Vec3 component fields.
    VecFields,
    /// Angle dial + degrees field.
    Dial,
    ColorWell,
    GradientEditor,
    CurveEditor,
    TextField,
    TextArea,
    /// File path field + in-app browser.
    FileField,
    /// Transform fields + Edit in viewport.
    TransformFields,
    /// Region fields + Edit in viewport.
    RegionFields,
    /// Paths summary + Edit in viewport + knot table.
    PathsEditor,
    /// Paint thumbnail + Edit in viewport.
    PaintEditor,
    /// Palette strip + pop-up.
    PaletteStrip,
    LayerList,
    TableEditor,
}

impl WidgetKind {
    /// Every widget kind.
    pub const ALL: [WidgetKind; 22] = [
        WidgetKind::Slider,
        WidgetKind::Drag,
        WidgetKind::Stepper,
        WidgetKind::Checkbox,
        WidgetKind::Segmented,
        WidgetKind::Dropdown,
        WidgetKind::SeedField,
        WidgetKind::VecFields,
        WidgetKind::Dial,
        WidgetKind::ColorWell,
        WidgetKind::GradientEditor,
        WidgetKind::CurveEditor,
        WidgetKind::TextField,
        WidgetKind::TextArea,
        WidgetKind::FileField,
        WidgetKind::TransformFields,
        WidgetKind::RegionFields,
        WidgetKind::PathsEditor,
        WidgetKind::PaintEditor,
        WidgetKind::PaletteStrip,
        WidgetKind::LayerList,
        WidgetKind::TableEditor,
    ];

    /// Stable name (script probes).
    pub const fn name(self) -> &'static str {
        match self {
            WidgetKind::Slider => "slider",
            WidgetKind::Drag => "drag",
            WidgetKind::Stepper => "stepper",
            WidgetKind::Checkbox => "checkbox",
            WidgetKind::Segmented => "segmented",
            WidgetKind::Dropdown => "dropdown",
            WidgetKind::SeedField => "seed",
            WidgetKind::VecFields => "vec",
            WidgetKind::Dial => "dial",
            WidgetKind::ColorWell => "color_well",
            WidgetKind::GradientEditor => "gradient",
            WidgetKind::CurveEditor => "curve",
            WidgetKind::TextField => "text",
            WidgetKind::TextArea => "text_area",
            WidgetKind::FileField => "file",
            WidgetKind::TransformFields => "transform",
            WidgetKind::RegionFields => "region",
            WidgetKind::PathsEditor => "paths",
            WidgetKind::PaintEditor => "paint",
            WidgetKind::PaletteStrip => "palette",
            WidgetKind::LayerList => "layer_list",
            WidgetKind::TableEditor => "table",
        }
    }
}

/// The name of a parameter kind (`"Float"`, `"LayerList"`), as in `ParamKind`.
pub const fn kind_name(k: &ParamKind) -> &'static str {
    match k {
        ParamKind::Float { .. } => "Float",
        ParamKind::Int { .. } => "Int",
        ParamKind::Bool { .. } => "Bool",
        ParamKind::Enum { .. } => "Enum",
        ParamKind::Seed => "Seed",
        ParamKind::Vec2 { .. } => "Vec2",
        ParamKind::Vec3 { .. } => "Vec3",
        ParamKind::Angle { .. } => "Angle",
        ParamKind::Color { .. } => "Color",
        ParamKind::Gradient => "Gradient",
        ParamKind::Curve1D => "Curve1D",
        ParamKind::Text => "Text",
        ParamKind::FilePath { .. } => "FilePath",
        ParamKind::Transform2D => "Transform2D",
        ParamKind::Transform3D => "Transform3D",
        ParamKind::Region => "Region",
        ParamKind::Paths { .. } => "Paths",
        ParamKind::Paint { .. } => "Paint",
        ParamKind::PaletteRef => "PaletteRef",
        ParamKind::LayerList { .. } => "LayerList",
        ParamKind::Table { .. } => "Table",
    }
}

/// The widget of a parameter, by kind and hint; `None` when the parameter is hidden.
pub fn widget_for(spec: &ParamSpec) -> Option<WidgetKind> {
    use WidgetKind as W;
    if spec.ui == UiHint::Hidden {
        return None;
    }
    Some(match spec.kind {
        ParamKind::Float { .. } => match spec.ui {
            UiHint::Drag => W::Drag,
            UiHint::Dial => W::Dial,
            _ => W::Slider,
        },
        ParamKind::Int { .. } => match spec.ui {
            UiHint::Slider => W::Slider,
            _ => W::Stepper,
        },
        ParamKind::Bool { .. } => W::Checkbox,
        ParamKind::Enum { options, .. } => match spec.ui {
            UiHint::Segmented => W::Segmented,
            UiHint::Dropdown => W::Dropdown,
            _ if options.len() <= 3 => W::Segmented,
            _ => W::Dropdown,
        },
        ParamKind::Seed => W::SeedField,
        ParamKind::Vec2 { .. } | ParamKind::Vec3 { .. } => W::VecFields,
        ParamKind::Angle { .. } => match spec.ui {
            UiHint::Slider => W::Slider,
            _ => W::Dial,
        },
        ParamKind::Color { .. } => W::ColorWell,
        ParamKind::Gradient => W::GradientEditor,
        ParamKind::Curve1D => W::CurveEditor,
        ParamKind::Text => match spec.ui {
            UiHint::Multiline => W::TextArea,
            _ => W::TextField,
        },
        ParamKind::FilePath { .. } => W::FileField,
        ParamKind::Transform2D | ParamKind::Transform3D => W::TransformFields,
        ParamKind::Region => W::RegionFields,
        ParamKind::Paths { .. } => W::PathsEditor,
        ParamKind::Paint { .. } => W::PaintEditor,
        ParamKind::PaletteRef => W::PaletteStrip,
        ParamKind::LayerList { .. } => W::LayerList,
        ParamKind::Table { .. } => W::TableEditor,
    })
}

/// The value the node evaluates with: the stored value checked against the spec, else the
/// default (a stored value of the wrong type shows the default and the banner offers a reset).
pub fn effective_value(spec: &ParamSpec, raw: &Params) -> ParamValue {
    raw.get(spec.id)
        .and_then(|v| spec.check(&coerce(spec, v.clone())).ok())
        .unwrap_or_else(|| spec.default_value())
}

/// [`effective_value`] of every spec.
pub fn effective_params(specs: &[ParamSpec], raw: &Params) -> Params {
    let mut p = Params::new();
    for s in specs {
        p.set(s.id, effective_value(s, raw));
    }
    p
}

/// Whether the parameter differs from its default (Reset is offered, a dot marks the label).
pub fn is_changed(spec: &ParamSpec, raw: &Params) -> bool {
    effective_value(spec, raw) != spec.default_value()
}

/// Whether the parameter is shown for these (effective) values.
pub fn is_visible(spec: &ParamSpec, params: &Params) -> bool {
    spec.ui != UiHint::Hidden && spec.visible_when.is_none_or(|c| c.eval(params))
}

/// A group of parameters (`ParamSpec::group`; `""` is the untitled first group).
#[derive(Clone, Debug, PartialEq)]
pub struct Group<'a> {
    pub name: &'a str,
    pub params: Vec<&'a ParamSpec>,
}

/// Parameters by group, groups in the order of their first parameter; hidden ones left out.
pub fn groups(specs: &[ParamSpec]) -> Vec<Group<'_>> {
    let mut out: Vec<Group<'_>> = Vec::new();
    for s in specs.iter().filter(|s| s.ui != UiHint::Hidden) {
        match out.iter_mut().find(|g| g.name == s.group) {
            Some(g) => g.params.push(s),
            None => out.push(Group {
                name: s.group,
                params: vec![s],
            }),
        }
    }
    out
}

/// What a folded group header shows when the group has no single value to show.
pub const NOT_CONNECTED: &str = "Not connected";

/// The text a folded group header shows at its right (workspace layout, spec section 7):
/// - "Not connected" when the group has the name of an optional input of the node, that input
///   has no wire and the group starts with a number (the numbers act on that input only);
/// - else the value of the first visible parameter of the group (a choice by its label, a
///   number with its unit, an angle in degrees);
/// - else the number of visible parameters (as an open header shows).
pub fn folded_value(
    spec: &NodeSpec,
    params: &[&ParamSpec],
    eff: &Params,
    wired: impl Fn(&str) -> bool,
) -> String {
    let first = params.first();
    let numeric = first.is_some_and(|p| {
        matches!(
            p.kind,
            ParamKind::Float { .. } | ParamKind::Int { .. } | ParamKind::Angle { .. }
        )
    });
    let name = first.map_or("", |p| p.group);
    if numeric
        && spec
            .inputs
            .iter()
            .any(|i| !i.required && i.label == name && !wired(i.id))
    {
        return NOT_CONNECTED.to_string();
    }
    first
        .and_then(|p| value_text(p, eff.get(p.id).unwrap_or(&p.default_value())))
        .unwrap_or_else(|| params.len().to_string())
}

/// A short text of a parameter value for a header: `None` for kinds that have no short text
/// (check boxes, colours, curves, lists ...).
pub fn value_text(spec: &ParamSpec, v: &ParamValue) -> Option<String> {
    match (&spec.kind, v) {
        (ParamKind::Enum { options, .. }, ParamValue::Enum(id)) => options
            .iter()
            .find(|(o, _)| o == id)
            .map(|(_, label)| (*label).to_string()),
        (
            ParamKind::Float {
                soft_min,
                soft_max,
                step,
                unit,
                ..
            },
            ParamValue::Float(x),
        ) => Some(match unit {
            terrane_core::field::Unit::Metres => crate::convert::metres_text(*x),
            u => format!(
                "{:.*}{}",
                decimals_for(*step, *soft_min, *soft_max),
                x,
                crate::convert::unit_suffix(*u)
            ),
        }),
        (ParamKind::Int { .. }, ParamValue::Int(i)) => Some(crate::convert::group_thousands(*i)),
        (ParamKind::Angle { .. }, ParamValue::Angle(a)) => Some(format!("{a:.1}°")),
        _ => None,
    }
}

/// The first `n` sentences of a help text (a sentence ends at ".", "!" or "?" before a space
/// and a capital letter or a digit, so "e.g. a" does not end one). The whole text when it has
/// `n` sentences or fewer.
pub fn lead_sentences(text: &str, n: usize) -> &str {
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        let rest = &text[i + 1..];
        let next = rest.trim_start();
        let spaced = rest.len() > next.len();
        let starts = next
            .chars()
            .next()
            .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit());
        if spaced && starts {
            seen += 1;
            if seen == n {
                return &text[..=i];
            }
        }
    }
    text.trim_end()
}

/// One parameter row, for script probes and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct RowInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kind: &'static str,
    pub widget: Option<WidgetKind>,
    pub visible: bool,
}

/// The rows of a node's parameters.
pub fn rows(spec: &NodeSpec, raw: &Params) -> Vec<RowInfo> {
    let eff = effective_params(spec.params, raw);
    spec.params
        .iter()
        .map(|p| RowInfo {
            id: p.id,
            label: p.label,
            group: p.group,
            kind: kind_name(&p.kind),
            widget: widget_for(p),
            visible: is_visible(p, &eff),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Resolution and preview simulation resolution

/// Resolutions of the Resolution pop-up (plan 2.4: 256 ... 8192).
pub const RES_OPTIONS: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];

/// Choices of the Resolution pop-up: `None` ("No override") and the resolutions; a stored
/// value that is not a power of two is listed too, so the pop-up can show it.
pub fn res_choices(current: Option<u32>) -> Vec<Option<u32>> {
    let mut v: Vec<Option<u32>> = std::iter::once(None)
        .chain(RES_OPTIONS.iter().map(|r| Some(*r)))
        .collect();
    if let Some(c) = current
        && !RES_OPTIONS.contains(&c)
    {
        let at = RES_OPTIONS
            .iter()
            .position(|r| *r > c)
            .map_or(v.len(), |p| p + 1);
        v.insert(at, Some(c));
    }
    v
}

/// Label of a resolution choice.
pub fn res_label(r: Option<u32>) -> String {
    match r {
        None => "No override".into(),
        Some(r) => r.to_string(),
    }
}

/// The preview simulation resolutions of a Global node: `None` ("Preview default") and the
/// powers of two from its base to its maximum resolution (at most 8192). `None` for nodes that
/// are not Global.
pub fn sim_choices(locality: &Locality) -> Option<Vec<Option<u32>>> {
    let Locality::Global {
        base_res, max_res, ..
    } = *locality
    else {
        return None;
    };
    let mut v = vec![None];
    let mut r = base_res.max(1).next_power_of_two();
    let top = max_res.min(8192);
    while r <= top {
        v.push(Some(r));
        r *= 2;
    }
    Some(v)
}

/// Label of a preview simulation choice.
pub fn sim_label(r: Option<u32>) -> String {
    match r {
        None => "Preview default".into(),
        Some(r) => r.to_string(),
    }
}

/// The node's own preview simulation resolution (`fx.preview_sim_res`), if set.
pub fn preview_sim_res(raw: &Params) -> Option<u32> {
    match raw.get(framework::FX_PREVIEW_SIM_RES) {
        Some(ParamValue::Int(i)) if *i > 0 => u32::try_from(*i).ok(),
        _ => None,
    }
}

/// The edit that sets `fx.preview_sim_res` (`None` removes it).
pub fn set_preview_sim_res(node: NodeId, r: Option<u32>) -> Edit {
    Edit::SetParam {
        node,
        param: framework::FX_PREVIEW_SIM_RES.into(),
        value: r.map(|r| ParamValue::Int(i64::from(r))),
    }
}

/// The mask-blend strength of a maskable node (`fx.strength`, 0..1, default 1).
pub fn mask_strength(raw: &Params) -> f64 {
    match raw.get(framework::FX_STRENGTH) {
        Some(ParamValue::Float(x)) if x.is_finite() => x.clamp(0.0, 1.0),
        _ => 1.0,
    }
}

// ---------------------------------------------------------------------------------------------
// Multi-selection

/// The type every node of `ids` has, if they share one.
pub fn common_type<'a>(g: &'a GraphDoc, ids: &[NodeId]) -> Option<&'a str> {
    let mut t: Option<&str> = None;
    for id in ids {
        let n = g.nodes.get(id)?;
        match t {
            None => t = Some(&n.type_id),
            Some(x) if x == n.type_id => {}
            Some(_) => return None,
        }
    }
    t
}

/// Parameters whose effective value differs between the nodes ("Mixed").
pub fn mixed_params(spec: &NodeSpec, nodes: &[&NodeDoc]) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    for p in spec.params {
        let mut vals = nodes.iter().map(|n| effective_value(p, &n.params));
        if let Some(first) = vals.next()
            && vals.any(|v| v != first)
        {
            out.insert(p.id);
        }
    }
    out
}

/// One transaction that sets `param` on every node of `ids` (`None` resets it).
pub fn set_on_all(
    ids: &[NodeId],
    label: &str,
    param: &str,
    value: Option<ParamValue>,
) -> Transaction {
    let mut tx = Transaction::new(label);
    for id in ids {
        tx.push(Edit::SetParam {
            node: *id,
            param: param.to_string(),
            value: value.clone(),
        });
    }
    tx
}

// ---------------------------------------------------------------------------------------------
// Inputs, mask inputs and "Paint..."

/// The mask inputs of a node (`(port, label)`): its own single Mask inputs, then the
/// framework's `fx.mask` of a maskable node.
pub fn mask_inputs(spec: &NodeSpec) -> Vec<(&'static str, &'static str)> {
    let mut v: Vec<(&'static str, &'static str)> = spec
        .inputs
        .iter()
        .filter(|i| i.kind == PortKind::Mask && !i.variadic)
        .map(|i| (i.id, i.label))
        .collect();
    if spec.maskable {
        v.push((framework::FX_MASK, "Mask"));
    }
    v
}

/// Wires into `port` of `node`, by slot.
pub fn wires_into(g: &GraphDoc, node: NodeId, port: &str) -> Vec<Edge> {
    let mut v: Vec<Edge> = g
        .edges
        .iter()
        .filter(|e| e.to.node == node && e.to.port == port)
        .cloned()
        .collect();
    v.sort_by_key(|e| e.slot);
    v
}

/// The type of the paint-mask node (`tag paint-mask`, smallest type id) and its mask output.
pub fn paint_mask_type(reg: &Registry) -> Option<(&'static str, &'static str)> {
    let mut v: Vec<(&'static str, &'static str)> = reg
        .by_tag("paint-mask")
        .filter_map(|n| {
            let s = n.spec();
            s.outputs
                .iter()
                .find(|o| o.kind == PortKind::Mask)
                .map(|o| (s.type_id, o.id))
        })
        .collect();
    v.sort();
    v.first().copied()
}

/// Offset of the node "Paint..." adds, from the node it feeds (canvas units).
pub const PAINT_NODE_OFFSET: [f32; 2] = [-240.0, 140.0];

/// "Paint..." on a mask input: one transaction that adds the paint-mask node left of `node`,
/// wires its mask output into `port` (replacing a wire that was there) and returns the new id.
pub fn paint_mask_plan(
    g: &GraphDoc,
    reg: &Registry,
    node: NodeId,
    port: &str,
) -> Result<(Transaction, NodeId), String> {
    let nd = g
        .nodes
        .get(&node)
        .ok_or_else(|| format!("There is no node {}.", node.0))?;
    let (type_id, out) =
        paint_mask_type(reg).ok_or_else(|| "No paint mask node is installed.".to_string())?;
    let id = NodeId(g.next_id);
    let mut n = NodeDoc::new(type_id);
    n.pos = [
        nd.pos[0] + PAINT_NODE_OFFSET[0],
        nd.pos[1] + PAINT_NODE_OFFSET[1],
    ];
    let mut tx = Transaction::new("Paint mask");
    tx.push(Edit::AddNode { id, node: n });
    for e in wires_into(g, node, port) {
        tx.push(Edit::Disconnect(e));
    }
    tx.push(Edit::Connect(Edge {
        from: PortRef::new(id, out),
        to: PortRef::new(node, port),
        slot: 0,
    }));
    Ok((tx, id))
}

// ---------------------------------------------------------------------------------------------
// Banner

/// What the fix button of the banner does.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    /// Reset the node's parameters (a stored value is invalid).
    ResetParams,
    /// Select the node that failed upstream.
    Select(NodeId),
    /// Run the preview again.
    Retry,
}

/// The error banner of a node.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerInfo {
    pub status: Status,
    pub text: String,
    /// Button label and what it does.
    pub fix: Option<(String, Fix)>,
}

/// The banner for a node: invalid parameters first, then the node's evaluation state, then the
/// first graph issue of the node (a required input that is not connected ...).
pub fn banner_for(
    spec: Option<&NodeSpec>,
    nd: &NodeDoc,
    status: Option<&NodeStatusInfo>,
    issues: &[String],
    label_of: impl Fn(NodeId) -> String,
) -> Option<BannerInfo> {
    let Some(spec) = spec else {
        return Some(BannerInfo {
            status: Status::Error,
            text: format!(
                "The node type `{}` is not installed. The node is kept as it is.",
                nd.type_id
            ),
            fix: None,
        });
    };
    if let Err(e) = Params::normalize(spec.params, &nd.params) {
        return Some(BannerInfo {
            status: Status::Error,
            text: e.to_string(),
            fix: Some(("Reset parameters".into(), Fix::ResetParams)),
        });
    }
    match status.map(|s| &s.state) {
        Some(NodeState::Error(msg)) => {
            // a missing input is fixed in the graph, not by evaluating again
            let retry = !msg.to_ascii_lowercase().contains("missing input");
            return Some(BannerInfo {
                status: Status::Error,
                text: sentence(msg),
                fix: retry.then(|| ("Try again".into(), Fix::Retry)),
            });
        }
        Some(NodeState::Blocked(up)) => {
            let name = label_of(*up);
            return Some(BannerInfo {
                status: Status::Warning,
                text: format!("{name} failed, so this node has no result."),
                fix: Some((format!("Select {name}"), Fix::Select(*up))),
            });
        }
        _ => {}
    }
    issues.first().map(|t| BannerInfo {
        status: Status::Warning,
        text: sentence(t),
        fix: None,
    })
}

/// A message as a sentence: capital first letter, full stop.
pub fn sentence(t: &str) -> String {
    let mut c = t.trim().chars();
    let mut s = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => return String::new(),
    };
    if !s.ends_with(['.', '!', '?']) {
        s.push('.');
    }
    s
}

/// The status word of a node state and its colour (colour is never the only signal).
pub fn state_tag(state: &NodeState) -> (String, Option<Status>) {
    let word = state.word();
    let mut w = word.to_string();
    if let Some(f) = w.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    let st = match state {
        NodeState::Error(_) => Some(Status::Error),
        NodeState::Blocked(_) | NodeState::Cancelled => Some(Status::Warning),
        NodeState::Done | NodeState::Cached => Some(Status::Ok),
        NodeState::Computing | NodeState::Stale => Some(Status::Info),
        NodeState::Idle => None,
    };
    (w, st)
}

/// The tooltip of the backend tag: the backend, and for a node with a GPU kernel that ran on the
/// CPU, why (plan 2.10 "The node inspector shows which backend computed the last result, and
/// why"). `has_kernel`: a GPU kernel is attached for the node's type.
pub fn backend_tooltip(st: &NodeStatusInfo, has_kernel: bool) -> String {
    use terrane_app_core::engine_bridge::Backend;
    let mut t = match st.backend {
        Backend::Gpu => "Computed on the GPU.".to_string(),
        Backend::Cpu => match (&st.cpu_reason, has_kernel) {
            // the engine's reason wins: it knows the kernels even when this UI has no device
            (Some(r), _) => format!("Computed on the CPU: {r}."),
            (None, false) => "Computed on the CPU (this node has no GPU kernel).".to_string(),
            (None, true) => "Computed on the CPU.".to_string(),
        },
    };
    if let Some(f) = &st.fallback {
        t.push_str(&format!(" Last GPU fallback: {f}"));
    }
    t
}

// ---------------------------------------------------------------------------------------------
// Layer lists

/// How the rows of a layer list map to item parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerMap {
    /// Text param shown as the row name.
    pub name: Option<&'static str>,
    /// Bool param of the eye toggle.
    pub visible: Option<&'static str>,
    /// Bool param of the solo toggle.
    pub solo: Option<&'static str>,
    /// Enum param of the blend pop-up and its option ids.
    pub blend: Option<(&'static str, Vec<&'static str>)>,
    /// Blend option labels.
    pub blend_labels: Vec<&'static str>,
    /// Float param of the opacity field (0..1 shown as 0..100 %).
    pub opacity: Option<&'static str>,
}

impl LayerMap {
    /// Find the mapped params by id (`name`; `visible`/`enabled`; `solo`; `mode`/`blend`;
    /// `opacity`).
    pub fn of(item: &[ParamSpec]) -> Self {
        let find = |ids: &[&str], ok: &dyn Fn(&ParamKind) -> bool| {
            item.iter()
                .find(|p| ids.contains(&p.id) && ok(&p.kind))
                .map(|p| p.id)
        };
        let mut m = LayerMap {
            name: find(&["name", "label"], &|k| matches!(k, ParamKind::Text)),
            visible: find(&["visible", "enabled"], &|k| {
                matches!(k, ParamKind::Bool { .. })
            }),
            solo: find(&["solo"], &|k| matches!(k, ParamKind::Bool { .. })),
            opacity: find(&["opacity"], &|k| matches!(k, ParamKind::Float { .. })),
            ..Default::default()
        };
        if let Some(p) = item
            .iter()
            .find(|p| ["mode", "blend"].contains(&p.id) && matches!(p.kind, ParamKind::Enum { .. }))
            && let ParamKind::Enum { options, .. } = p.kind
        {
            m.blend = Some((p.id, options.iter().map(|o| o.0).collect()));
            m.blend_labels = options.iter().map(|o| o.1).collect();
        }
        m
    }

    /// Item params that the row shows (the rest are edited under the list).
    pub fn mapped(&self) -> Vec<&'static str> {
        [
            self.name,
            self.visible,
            self.solo,
            self.blend.as_ref().map(|b| b.0),
            self.opacity,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The rows for `items`.
    pub fn rows(&self, item: &[ParamSpec], items: &[Params]) -> Vec<LayerRow> {
        items
            .iter()
            .enumerate()
            .map(|(i, raw)| {
                let p = effective_params(item, raw);
                let name = self
                    .name
                    .and_then(|id| match p.get(id) {
                        Some(ParamValue::Text(t)) if !t.trim().is_empty() => Some(t.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| format!("Layer {}", i + 1));
                let flag = |id: Option<&str>, d: bool| match id.and_then(|id| p.get(id)) {
                    Some(ParamValue::Bool(b)) => *b,
                    _ => d,
                };
                let blend = match (&self.blend, self.blend.as_ref().and_then(|b| p.get(b.0))) {
                    (Some((_, ids)), Some(ParamValue::Enum(e))) => {
                        ids.iter().position(|x| x == e).unwrap_or(0)
                    }
                    _ => 0,
                };
                let opacity = match self.opacity.and_then(|id| p.get(id)) {
                    Some(ParamValue::Float(x)) => (x * 100.0).clamp(0.0, 100.0),
                    _ => 100.0,
                };
                LayerRow {
                    name,
                    visible: flag(self.visible, true),
                    solo: flag(self.solo, false),
                    blend,
                    opacity,
                }
            })
            .collect()
    }

    /// Write the mapped fields of `row` into `item_params` (the name only when the row name was
    /// edited away from the generated "Layer N").
    pub fn write(&self, row: &LayerRow, index: usize, item_params: &mut Params) {
        if let Some(id) = self.name
            && row.name != format!("Layer {}", index + 1)
        {
            item_params.set(id, ParamValue::Text(row.name.clone()));
        }
        if let Some(id) = self.visible {
            item_params.set(id, ParamValue::Bool(row.visible));
        }
        if let Some(id) = self.solo {
            item_params.set(id, ParamValue::Bool(row.solo));
        }
        if let Some((id, ids)) = &self.blend
            && let Some(e) = ids.get(row.blend)
        {
            item_params.set(*id, ParamValue::Enum((*e).to_string()));
        }
        if let Some(id) = self.opacity {
            item_params.set(id, ParamValue::Float((row.opacity / 100.0).clamp(0.0, 1.0)));
        }
    }
}

/// A change of the order of layer items; also maps the slots of their variadic inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOp {
    /// A new item at this index.
    Insert(usize),
    /// The item at this index is removed.
    Remove(usize),
    /// The item at `from` moves to `to` (remove, then insert).
    Move { from: usize, to: usize },
}

impl ListOp {
    /// Apply to a list; `new` makes the inserted item.
    pub fn apply<T: Clone>(&self, items: &mut Vec<T>, new: impl FnOnce() -> T) {
        match *self {
            ListOp::Insert(i) => items.insert(i.min(items.len()), new()),
            ListOp::Remove(i) => {
                if i < items.len() {
                    items.remove(i);
                }
            }
            ListOp::Move { from, to } => {
                if from < items.len() {
                    let x = items.remove(from);
                    items.insert(to.min(items.len()), x);
                }
            }
        }
    }

    /// Where the connection in slot `s` goes (`None`: it is removed with its item).
    pub fn map_slot(&self, s: u32) -> Option<u32> {
        let s = s as usize;
        let r = match *self {
            ListOp::Insert(i) => Some(if s >= i { s + 1 } else { s }),
            ListOp::Remove(i) => match s.cmp(&i) {
                std::cmp::Ordering::Less => Some(s),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(s - 1),
            },
            ListOp::Move { from, to } => Some(if s == from {
                to
            } else if from < to && s > from && s <= to {
                s - 1
            } else if from > to && s >= to && s < from {
                s + 1
            } else {
                s
            }),
        };
        r.and_then(|x| u32::try_from(x).ok())
    }
}

/// Edits that move the connections of `inputs` of `node` as `op` moves the items: every moved
/// wire is disconnected first, then connected in its new slot (wires of a removed item stay
/// disconnected).
pub fn remap_slots(g: &GraphDoc, node: NodeId, inputs: &[&str], op: ListOp) -> Vec<Edit> {
    let moved: Vec<(Edge, Option<u32>)> = g
        .edges
        .iter()
        .filter(|e| e.to.node == node && inputs.contains(&e.to.port.as_str()))
        .map(|e| (e.clone(), op.map_slot(e.slot)))
        .filter(|(e, s)| *s != Some(e.slot))
        .collect();
    let mut v: Vec<Edit> = moved
        .iter()
        .map(|(e, _)| Edit::Disconnect(e.clone()))
        .collect();
    for (e, s) in moved {
        if let Some(slot) = s {
            v.push(Edit::Connect(Edge { slot, ..e }));
        }
    }
    v
}

/// The number of items that the wires into `inputs` of `node` need: one more than the highest
/// connected slot (0 with no wires). The list shows this many rows even when the stored list is
/// shorter, because a missing item uses the item defaults (node contract `LayerList`).
pub fn wired_items(g: &GraphDoc, node: NodeId, inputs: &[&str]) -> usize {
    g.edges
        .iter()
        .filter(|e| e.to.node == node && inputs.contains(&e.to.port.as_str()))
        .map(|e| e.slot as usize + 1)
        .max()
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Tables

/// The table column of a column spec (kinds a table cell cannot edit become read-only text).
pub fn table_column(spec: &ParamSpec) -> TableColumn {
    match spec.kind {
        ParamKind::Float { min, max, step, .. } => {
            TableColumn::float(spec.label, min, max, decimals_for(step, min, max))
        }
        ParamKind::Int { min, max, .. } => TableColumn::int(spec.label, min, max),
        ParamKind::Bool { .. } => TableColumn::bool(spec.label),
        ParamKind::Enum { options, .. } => {
            let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
            TableColumn::choice(spec.label, &labels)
        }
        ParamKind::Angle { .. } => TableColumn::float(spec.label, -360.0, 360.0, 1),
        _ => TableColumn::text(spec.label),
    }
}

/// The cell of a value in a column.
pub fn table_cell(spec: &ParamSpec, v: &ParamValue) -> Cell {
    match (&spec.kind, v) {
        (_, ParamValue::Float(x) | ParamValue::Angle(x)) => Cell::Float(*x),
        (_, ParamValue::Int(i)) => Cell::Int(*i),
        (_, ParamValue::Bool(b)) => Cell::Bool(*b),
        (ParamKind::Enum { options, .. }, ParamValue::Enum(e)) => {
            Cell::Choice(options.iter().position(|o| o.0 == e).unwrap_or(0))
        }
        (_, ParamValue::Text(t)) => Cell::Text(t.clone()),
        (_, other) => Cell::Text(other.type_name().to_string()),
    }
}

/// The value of a cell for a column, `None` when the cell does not fit (left unchanged).
pub fn cell_value(spec: &ParamSpec, c: &Cell) -> Option<ParamValue> {
    let v = match (&spec.kind, c) {
        (ParamKind::Float { .. }, Cell::Float(x)) => ParamValue::Float(*x),
        (ParamKind::Angle { .. }, Cell::Float(x)) => ParamValue::Angle(*x),
        (ParamKind::Int { .. }, Cell::Int(i)) => ParamValue::Int(*i),
        (ParamKind::Bool { .. }, Cell::Bool(b)) => ParamValue::Bool(*b),
        (ParamKind::Enum { options, .. }, Cell::Choice(i)) => {
            ParamValue::Enum(options.get(*i)?.0.to_string())
        }
        (ParamKind::Text, Cell::Text(t)) => ParamValue::Text(t.clone()),
        _ => return None,
    };
    spec.check(&v).ok()
}

/// Rows of a table value as cells.
pub fn table_cells(columns: &[ParamSpec], rows: &[Params]) -> Vec<Vec<Cell>> {
    rows.iter()
        .map(|r| {
            let p = effective_params(columns, r);
            columns
                .iter()
                .map(|c| {
                    let v = p.get(c.id).cloned().unwrap_or_else(|| c.default_value());
                    table_cell(c, &v)
                })
                .collect()
        })
        .collect()
}

/// The cells of a new row: every column's declared default.
pub fn default_cells(columns: &[ParamSpec]) -> Vec<Cell> {
    columns
        .iter()
        .map(|c| table_cell(c, &c.default_value()))
        .collect()
}

/// Cells back to rows; values of cells that do not fit keep the old row's value.
pub fn table_rows(columns: &[ParamSpec], cells: &[Vec<Cell>], old: &[Params]) -> Vec<Params> {
    cells
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut p = old
                .get(i)
                .map(|o| effective_params(columns, o))
                .unwrap_or_else(|| Params::defaults(columns));
            for (c, cell) in columns.iter().zip(row) {
                if let Some(v) = cell_value(c, cell) {
                    p.set(c.id, v);
                }
            }
            p
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Paths

/// "2 paths · 9 knots" (one path: "Open path · 4 knots" / "Closed path · 4 knots").
pub fn paths_summary(p: &PathSet) -> String {
    let knots: usize = p.paths.iter().map(|c| c.knots.len()).sum();
    let k = if knots == 1 { "knot" } else { "knots" };
    match p.paths.len() {
        0 => "No paths yet".into(),
        1 => {
            let c = if p.paths[0].closed { "Closed" } else { "Open" };
            format!("{c} path · {knots} {k}")
        }
        n => format!("{n} paths · {knots} {k}"),
    }
}

/// Columns of the knot table: X, Y, Width, Strength and the node's per-knot attributes.
pub fn knot_columns(per_knot: &[&str]) -> Vec<TableColumn> {
    let mut v = vec![
        TableColumn::float("X", -1e9, 1e9, 1),
        TableColumn::float("Y", -1e9, 1e9, 1),
        TableColumn::float("Width", 0.0, 1e6, 1),
        TableColumn::float("Strength", 0.0, 1.0, 2),
    ];
    for a in per_knot.iter().take(4) {
        v.push(TableColumn::float(*a, -1e9, 1e9, 2));
    }
    v
}

/// The knots of path `curve` as table cells.
pub fn knot_cells(p: &PathSet, curve: usize, per_knot: &[&str]) -> Vec<Vec<Cell>> {
    let Some(c) = p.paths.get(curve) else {
        return Vec::new();
    };
    c.knots
        .iter()
        .map(|k| {
            let mut r = vec![
                Cell::Float(k.pos.x),
                Cell::Float(k.pos.y),
                Cell::Float(f64::from(k.width)),
                Cell::Float(f64::from(k.strength)),
            ];
            for i in 0..per_knot.len().min(4) {
                r.push(Cell::Float(f64::from(k.attrs[i])));
            }
            r
        })
        .collect()
}

/// Write knot cells back into path `curve` (rows added copy the last knot; removed rows drop
/// knots; values that are not numbers are ignored).
pub fn apply_knot_cells(p: &mut PathSet, curve: usize, cells: &[Vec<Cell>]) {
    use terrane_core::paths::Knot;
    let Some(c) = p.paths.get_mut(curve) else {
        return;
    };
    let num = |r: &[Cell], i: usize| match r.get(i) {
        Some(Cell::Float(x)) if x.is_finite() => Some(*x),
        Some(Cell::Int(x)) => Some(*x as f64),
        _ => None,
    };
    let mut knots = Vec::with_capacity(cells.len());
    for (i, r) in cells.iter().enumerate() {
        let mut k = c
            .knots
            .get(i)
            .or(knots.last())
            .or(c.knots.last())
            .copied()
            .unwrap_or_else(|| Knot::at(glam::DVec2::ZERO));
        if let Some(x) = num(r, 0) {
            k.pos.x = x;
        }
        if let Some(y) = num(r, 1) {
            k.pos.y = y;
        }
        if let Some(w) = num(r, 2) {
            k.width = w as f32;
        }
        if let Some(s) = num(r, 3) {
            k.strength = s as f32;
        }
        for a in 0..4 {
            if let Some(v) = num(r, 4 + a) {
                k.attrs[a] = v as f32;
            }
        }
        knots.push(k);
    }
    c.knots = knots;
}

#[cfg(test)]
mod tests;
