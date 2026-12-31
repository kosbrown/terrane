//! Parameters: kinds, specs, values and the per-node parameter map (plan 2.3).
//!
//! Owner: E0b.
//!
//! A node declares its parameters as `&'static [ParamSpec]`. A document stores a [`Params`] map
//! (id to [`ParamValue`]). [`Params::normalize`] fills defaults, clamps numbers and rejects wrong
//! types, so `eval` sees a complete, valid map. Params round-trip through JSON bit-exactly
//! (conformance rule 9); [`Params::canonical_bytes`] is the form hashed into cache keys.

use crate::data::ResourceId;
use crate::error::NodeError;
use crate::field::{FieldKind, Unit};
use crate::paths::PathSet;
use crate::region::DRect;
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The kind of a parameter, with its range and default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamKind {
    /// A number. `min..max` is the hard range (values are clamped), `soft_min..soft_max` the
    /// slider range and the range variations jitter in. `log` asks for a logarithmic slider.
    Float {
        min: f64,
        max: f64,
        soft_min: f64,
        soft_max: f64,
        default: f64,
        step: f64,
        unit: Unit,
        log: bool,
    },
    Int {
        min: i64,
        max: i64,
        default: i64,
    },
    Bool {
        default: bool,
    },
    /// One of `options` = `(id, label)`; `default` is an option id.
    Enum {
        options: &'static [(&'static str, &'static str)],
        default: &'static str,
    },
    /// A node seed (u64), default 0. Variations replace it.
    Seed,
    Vec2 {
        default: [f64; 2],
    },
    Vec3 {
        default: [f64; 3],
    },
    /// Degrees.
    Angle {
        default: f64,
    },
    /// Linear Rec.709 RGBA.
    Color {
        default: [f32; 4],
    },
    Gradient,
    Curve1D,
    Text,
    FilePath {
        filters: &'static [&'static str],
    },
    Transform2D,
    Transform3D,
    /// A world rectangle, or none.
    Region,
    /// Curves edited in the viewport. `closed: Some(b)` forces every curve open or closed;
    /// `per_knot` names the per-knot attributes the node reads (`attrs[0..4]`).
    Paths {
        closed: Option<bool>,
        per_knot: &'static [&'static str],
    },
    /// Painted strokes stored as a resource; `kind` is the field kind the paint produces.
    Paint {
        kind: FieldKind,
    },
    /// Id of a palette in the colour library.
    PaletteRef,
    /// A list of items, each a parameter map of `item`. The node also has one variadic input per
    /// name in `inputs`; connection `i` of each belongs to item `i` (for example
    /// `["layers", "layer_masks"]`).
    LayerList {
        item: &'static [ParamSpec],
        inputs: &'static [&'static str],
    },
    /// Rows of `columns`, at most `max_rows`.
    Table {
        columns: &'static [ParamSpec],
        max_rows: u32,
    },
}

/// How the inspector shows a parameter. `Auto` picks by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiHint {
    #[default]
    Auto,
    Slider,
    /// A Float slider with equal steps for equal factors (1, 10, 100): for a value of a very wide
    /// range. When the hard minimum is 0, the left end of the slider is 0.
    LogSlider,
    Drag,
    Dial,
    Dropdown,
    Segmented,
    Multiline,
    /// Not shown in the inspector (set by actions or tools).
    Hidden,
}

/// A constant compared by [`Cond`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CondValue {
    Bool(bool),
    Int(i64),
    Enum(&'static str),
}

/// When a parameter is visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cond {
    Is {
        param: &'static str,
        value: CondValue,
    },
    IsNot {
        param: &'static str,
        value: CondValue,
    },
    /// Float, Int or Angle parameter greater than `value`.
    Greater {
        param: &'static str,
        value: f64,
    },
    Less {
        param: &'static str,
        value: f64,
    },
    All(&'static [Cond]),
    Any(&'static [Cond]),
}

impl Cond {
    /// Evaluate against a parameter map. A missing parameter makes `Is`, `Greater` and `Less` false.
    pub fn eval(&self, p: &Params) -> bool {
        match self {
            Cond::Is { param, value } => p.get(param).is_some_and(|v| cond_eq(v, value)),
            Cond::IsNot { param, value } => !p.get(param).is_some_and(|v| cond_eq(v, value)),
            Cond::Greater { param, value } => p
                .get(param)
                .and_then(ParamValue::as_number)
                .is_some_and(|x| x > *value),
            Cond::Less { param, value } => p
                .get(param)
                .and_then(ParamValue::as_number)
                .is_some_and(|x| x < *value),
            Cond::All(cs) => cs.iter().all(|c| c.eval(p)),
            Cond::Any(cs) => cs.iter().any(|c| c.eval(p)),
        }
    }
}

fn cond_eq(v: &ParamValue, c: &CondValue) -> bool {
    match (v, c) {
        (ParamValue::Bool(a), CondValue::Bool(b)) => a == b,
        (ParamValue::Int(a), CondValue::Int(b)) => a == b,
        (ParamValue::Enum(a), CondValue::Enum(b)) => a == b,
        _ => false,
    }
}

/// One declared parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kind: ParamKind,
    pub ui: UiHint,
    pub help: &'static str,
    pub visible_when: Option<Cond>,
    /// Relative jitter for variations (fraction of the soft range); `None` = never mutated.
    pub mutation: Option<f32>,
    /// The value of a new node when it is not the default. A file without the value means the
    /// default, so an old project keeps its result while a new node starts with the better value.
    pub start: Option<StartValue>,
}

/// A value that a new node gets (see [`ParamSpec::start`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StartValue {
    Float(f64),
    Int(i64),
    Enum(&'static str),
}

impl From<StartValue> for ParamValue {
    fn from(v: StartValue) -> Self {
        match v {
            StartValue::Float(v) => Self::Float(v),
            StartValue::Int(v) => Self::Int(v),
            StartValue::Enum(v) => Self::Enum(v.to_string()),
        }
    }
}

impl ParamSpec {
    /// A spec with empty group and help, `UiHint::Auto`, always visible, no mutation.
    pub const fn new(id: &'static str, label: &'static str, kind: ParamKind) -> Self {
        Self {
            id,
            label,
            group: "",
            kind,
            ui: UiHint::Auto,
            help: "",
            visible_when: None,
            mutation: None,
            start: None,
        }
    }
    pub const fn group(mut self, g: &'static str) -> Self {
        self.group = g;
        self
    }
    pub const fn help(mut self, h: &'static str) -> Self {
        self.help = h;
        self
    }
    pub const fn ui(mut self, u: UiHint) -> Self {
        self.ui = u;
        self
    }
    pub const fn visible_when(mut self, c: Cond) -> Self {
        self.visible_when = Some(c);
        self
    }
    pub const fn mutation(mut self, m: f32) -> Self {
        self.mutation = Some(m);
        self
    }
    /// A new node starts with `v`; a file without the value still means the default.
    pub const fn start(mut self, v: StartValue) -> Self {
        self.start = Some(v);
        self
    }

    /// A float spec: hard range = soft range = `min..max`, step 0 (free), no unit, linear.
    pub const fn float(
        id: &'static str,
        label: &'static str,
        min: f64,
        max: f64,
        default: f64,
    ) -> Self {
        Self::new(
            id,
            label,
            ParamKind::Float {
                min,
                max,
                soft_min: min,
                soft_max: max,
                default,
                step: 0.0,
                unit: Unit::None,
                log: false,
            },
        )
    }

    /// The value of a new node: [`Self::start`], or the default.
    pub fn new_value(&self) -> ParamValue {
        self.start
            .map_or_else(|| self.default_value(), ParamValue::from)
    }

    /// The default value of this parameter: what a file without the value means.
    pub fn default_value(&self) -> ParamValue {
        match self.kind {
            ParamKind::Float { default, .. } => ParamValue::Float(default),
            ParamKind::Int { default, .. } => ParamValue::Int(default),
            ParamKind::Bool { default } => ParamValue::Bool(default),
            ParamKind::Enum { default, .. } => ParamValue::Enum(default.to_string()),
            ParamKind::Seed => ParamValue::Seed(0),
            ParamKind::Vec2 { default } => ParamValue::Vec2(default),
            ParamKind::Vec3 { default } => ParamValue::Vec3(default),
            ParamKind::Angle { default } => ParamValue::Angle(default),
            ParamKind::Color { default } => ParamValue::Color(default),
            ParamKind::Gradient => ParamValue::Gradient(GradientValue::default()),
            ParamKind::Curve1D => ParamValue::Curve1D(vec![[0.0, 0.0], [1.0, 1.0]]),
            ParamKind::Text => ParamValue::Text(String::new()),
            ParamKind::FilePath { .. } => ParamValue::FilePath(String::new()),
            ParamKind::Transform2D => ParamValue::Transform2D(Transform2D::default()),
            ParamKind::Transform3D => ParamValue::Transform3D(Transform3D::default()),
            ParamKind::Region => ParamValue::Region(None),
            ParamKind::Paths { .. } => ParamValue::Paths(PathSet::default()),
            ParamKind::Paint { .. } => ParamValue::Paint(None),
            ParamKind::PaletteRef => ParamValue::PaletteRef(None),
            ParamKind::LayerList { .. } | ParamKind::Table { .. } => ParamValue::List(Vec::new()),
        }
    }

    /// Check a value against this spec and return its normal form (numbers clamped, gradient
    /// stops and curve points sorted, path closure forced). Errors on a wrong type or a
    /// non-finite number.
    pub fn check(&self, v: &ParamValue) -> Result<ParamValue, NodeError> {
        let bad = |m: &str| NodeError::bad_param(self.id, m);
        let fin = |x: f64| {
            if x.is_finite() {
                Ok(x)
            } else {
                Err(bad("not a finite number"))
            }
        };
        Ok(match (&self.kind, v) {
            (ParamKind::Float { min, max, .. }, ParamValue::Float(x)) => {
                ParamValue::Float(fin(*x)?.clamp(*min, *max))
            }
            (ParamKind::Float { min, max, .. }, ParamValue::Int(x)) => {
                ParamValue::Float((*x as f64).clamp(*min, *max))
            }
            (ParamKind::Int { min, max, .. }, ParamValue::Int(x)) => {
                ParamValue::Int((*x).clamp(*min, *max))
            }
            (ParamKind::Bool { .. }, ParamValue::Bool(b)) => ParamValue::Bool(*b),
            (ParamKind::Enum { options, .. }, ParamValue::Enum(s)) => {
                if options.iter().any(|(id, _)| id == s) {
                    ParamValue::Enum(s.clone())
                } else {
                    return Err(bad(&format!("unknown option `{s}`")));
                }
            }
            (ParamKind::Seed, ParamValue::Seed(s)) => ParamValue::Seed(*s),
            (ParamKind::Vec2 { .. }, ParamValue::Vec2(a)) => {
                ParamValue::Vec2([fin(a[0])?, fin(a[1])?])
            }
            (ParamKind::Vec3 { .. }, ParamValue::Vec3(a)) => {
                ParamValue::Vec3([fin(a[0])?, fin(a[1])?, fin(a[2])?])
            }
            (ParamKind::Angle { .. }, ParamValue::Angle(a)) => ParamValue::Angle(fin(*a)?),
            (ParamKind::Color { .. }, ParamValue::Color(c)) => {
                if c.iter().all(|x| x.is_finite()) {
                    ParamValue::Color(*c)
                } else {
                    return Err(bad("colour is not finite"));
                }
            }
            (ParamKind::Gradient, ParamValue::Gradient(g)) => {
                ParamValue::Gradient(g.normalized().ok_or_else(|| bad("bad gradient"))?)
            }
            (ParamKind::Curve1D, ParamValue::Curve1D(c)) => {
                ParamValue::Curve1D(normalize_curve(c).ok_or_else(|| bad("bad curve"))?)
            }
            (ParamKind::Text, ParamValue::Text(s)) => ParamValue::Text(s.clone()),
            (ParamKind::FilePath { .. }, ParamValue::FilePath(s)) => {
                ParamValue::FilePath(s.clone())
            }
            (ParamKind::Transform2D, ParamValue::Transform2D(t)) => {
                let ok = t
                    .translate
                    .iter()
                    .chain(&t.scale)
                    .chain(std::iter::once(&t.rotate_deg))
                    .all(|x| x.is_finite());
                if !ok {
                    return Err(bad("transform is not finite"));
                }
                ParamValue::Transform2D(*t)
            }
            (ParamKind::Transform3D, ParamValue::Transform3D(t)) => {
                let ok = t
                    .translate
                    .iter()
                    .chain(&t.scale)
                    .chain(&t.rotate_deg)
                    .all(|x| x.is_finite());
                if !ok {
                    return Err(bad("transform is not finite"));
                }
                ParamValue::Transform3D(*t)
            }
            (ParamKind::Region, ParamValue::Region(r)) => {
                if r.is_some_and(|r| !(r.min.is_finite() && r.max.is_finite())) {
                    return Err(bad("region is not finite"));
                }
                ParamValue::Region(r.map(|r| DRect::new(r.min, r.max)))
            }
            (ParamKind::Paths { closed, .. }, ParamValue::Paths(p)) => {
                let finite = p.paths.iter().flat_map(|c| &c.knots).all(|k| {
                    k.pos.is_finite()
                        && k.handle_in.is_finite()
                        && k.handle_out.is_finite()
                        && k.elevation.is_none_or(f32::is_finite)
                        && k.width.is_finite()
                        && k.strength.is_finite()
                        && k.attrs.iter().all(|a| a.is_finite())
                });
                if !finite {
                    return Err(bad("a path knot is not finite"));
                }
                let mut p = p.clone();
                if let Some(c) = closed {
                    p.paths.iter_mut().for_each(|k| k.closed = *c);
                }
                ParamValue::Paths(p)
            }
            (ParamKind::Paint { .. }, ParamValue::Paint(r)) => ParamValue::Paint(*r),
            (ParamKind::PaletteRef, ParamValue::PaletteRef(r)) => ParamValue::PaletteRef(r.clone()),
            (ParamKind::LayerList { item, .. }, ParamValue::List(items)) => ParamValue::List(
                items
                    .iter()
                    .map(|i| Params::normalize(item, i))
                    .collect::<Result<_, _>>()?,
            ),
            (ParamKind::Table { columns, max_rows }, ParamValue::List(rows)) => {
                if rows.len() > *max_rows as usize {
                    return Err(bad(&format!("{} rows, at most {max_rows}", rows.len())));
                }
                ParamValue::List(
                    rows.iter()
                        .map(|r| Params::normalize(columns, r))
                        .collect::<Result<_, _>>()?,
                )
            }
            _ => return Err(bad(&format!("wrong value type {}", v.type_name()))),
        })
    }
}

/// A gradient stop: position 0..1 and linear RGBA.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: [f32; 4],
}

/// A gradient value (interpolation in Oklab happens in terrane-color).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientValue {
    pub stops: Vec<GradientStop>,
}

impl Default for GradientValue {
    /// Black to white.
    fn default() -> Self {
        Self {
            stops: vec![
                GradientStop {
                    pos: 0.0,
                    color: [0.0, 0.0, 0.0, 1.0],
                },
                GradientStop {
                    pos: 1.0,
                    color: [1.0, 1.0, 1.0, 1.0],
                },
            ],
        }
    }
}

impl GradientValue {
    /// Stops sorted by position (stable), positions clamped to 0..1; `None` if empty or not finite.
    pub fn normalized(&self) -> Option<GradientValue> {
        if self.stops.is_empty()
            || !self
                .stops
                .iter()
                .all(|s| s.pos.is_finite() && s.color.iter().all(|c| c.is_finite()))
        {
            return None;
        }
        let mut stops: Vec<_> = self
            .stops
            .iter()
            .map(|s| GradientStop {
                pos: s.pos.clamp(0.0, 1.0),
                color: s.color,
            })
            .collect();
        stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        Some(GradientValue { stops })
    }
}

impl GradientValue {
    /// The gradient as a terrane-color [`terrane_color::Gradient`] (Oklab interpolation).
    pub fn to_color_gradient(&self) -> Result<terrane_color::Gradient, NodeError> {
        let stops = self
            .stops
            .iter()
            .map(|s| terrane_color::GradientStop {
                pos: s.pos,
                color: terrane_color::Rgba::new(s.color[0], s.color[1], s.color[2], s.color[3]),
            })
            .collect();
        terrane_color::Gradient::new(stops)
            .map_err(|e| NodeError::bad_param("gradient", e.to_string()))
    }
}

fn normalize_curve(c: &[[f32; 2]]) -> Option<Vec<[f32; 2]>> {
    if c.len() < 2 || !c.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
        return None;
    }
    let mut v: Vec<[f32; 2]> = c.iter().map(|p| [p[0].clamp(0.0, 1.0), p[1]]).collect();
    v.sort_by(|a, b| a[0].total_cmp(&b[0]));
    Some(v)
}

/// 2D transform: scale, then rotate (degrees, counter-clockwise), then translate (metres).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform2D {
    pub translate: [f64; 2],
    pub rotate_deg: f64,
    pub scale: [f64; 2],
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            translate: [0.0; 2],
            rotate_deg: 0.0,
            scale: [1.0; 2],
        }
    }
}

/// 3D transform: scale, then rotate (degrees about X, Y, Z), then translate (metres).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform3D {
    pub translate: [f64; 3],
    pub rotate_deg: [f64; 3],
    pub scale: [f64; 3],
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            translate: [0.0; 3],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

/// A stored parameter value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v")]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Enum(String),
    Seed(u64),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    Angle(f64),
    Color([f32; 4]),
    Gradient(GradientValue),
    Curve1D(Vec<[f32; 2]>),
    Text(String),
    FilePath(String),
    Transform2D(Transform2D),
    Transform3D(Transform3D),
    Region(Option<DRect>),
    Paths(PathSet),
    Paint(Option<ResourceId>),
    PaletteRef(Option<String>),
    /// Items of a LayerList or rows of a Table.
    List(Vec<Params>),
}

impl ParamValue {
    /// Name of the variant, for messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            ParamValue::Float(_) => "Float",
            ParamValue::Int(_) => "Int",
            ParamValue::Bool(_) => "Bool",
            ParamValue::Enum(_) => "Enum",
            ParamValue::Seed(_) => "Seed",
            ParamValue::Vec2(_) => "Vec2",
            ParamValue::Vec3(_) => "Vec3",
            ParamValue::Angle(_) => "Angle",
            ParamValue::Color(_) => "Color",
            ParamValue::Gradient(_) => "Gradient",
            ParamValue::Curve1D(_) => "Curve1D",
            ParamValue::Text(_) => "Text",
            ParamValue::FilePath(_) => "FilePath",
            ParamValue::Transform2D(_) => "Transform2D",
            ParamValue::Transform3D(_) => "Transform3D",
            ParamValue::Region(_) => "Region",
            ParamValue::Paths(_) => "Paths",
            ParamValue::Paint(_) => "Paint",
            ParamValue::PaletteRef(_) => "PaletteRef",
            ParamValue::List(_) => "List",
        }
    }

    /// Float, Int or Angle as f64.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            ParamValue::Float(x) | ParamValue::Angle(x) => Some(*x),
            ParamValue::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
}

/// Parameter values of one node, ordered by id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Params {
    values: BTreeMap<String, ParamValue>,
}

macro_rules! getter {
    ($(#[$m:meta])* $name:ident, $variant:ident, $ty:ty, |$v:ident| $conv:expr) => {
        $(#[$m])*
        pub fn $name(&self, id: &str) -> Result<$ty, NodeError> {
            match self.values.get(id) {
                Some(ParamValue::$variant($v)) => Ok($conv),
                Some(other) => Err(NodeError::bad_param(id, format!("is {}, not {}", other.type_name(), stringify!($variant)))),
                None => Err(NodeError::bad_param(id, "missing")),
            }
        }
    };
}

impl Params {
    pub fn new() -> Self {
        Self::default()
    }

    /// Defaults of all specs.
    pub fn defaults(specs: &[ParamSpec]) -> Self {
        Self {
            values: specs
                .iter()
                .map(|s| (s.id.to_string(), s.default_value()))
                .collect(),
        }
    }

    /// The complete, valid map for `specs`: values of `raw` checked by [`ParamSpec::check`],
    /// missing ids filled with defaults, unknown ids dropped.
    pub fn normalize(specs: &[ParamSpec], raw: &Params) -> Result<Self, NodeError> {
        let mut values = BTreeMap::new();
        for s in specs {
            let v = match raw.values.get(s.id) {
                Some(v) => s.check(v)?,
                None => s.default_value(),
            };
            values.insert(s.id.to_string(), v);
        }
        Ok(Self { values })
    }

    pub fn get(&self, id: &str) -> Option<&ParamValue> {
        self.values.get(id)
    }

    /// Set a value (unchecked; run [`Params::normalize`] before evaluation).
    pub fn set(&mut self, id: impl Into<String>, v: ParamValue) {
        self.values.insert(id.into(), v);
    }

    /// Builder form of [`Params::set`].
    pub fn with(mut self, id: impl Into<String>, v: ParamValue) -> Self {
        self.set(id, v);
        self
    }

    pub fn remove(&mut self, id: &str) -> Option<ParamValue> {
        self.values.remove(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &ParamValue)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Canonical bytes for cache keys: JSON with keys in order (bit-exact floats).
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// JSON text.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Parse JSON text.
    pub fn from_json(s: &str) -> Result<Self, NodeError> {
        serde_json::from_str(s).map_err(|e| NodeError::Io(format!("params json: {e}")))
    }

    getter!(/// Float parameter.
        float, Float, f64, |v| *v);
    /// Float parameter as f32.
    pub fn float32(&self, id: &str) -> Result<f32, NodeError> {
        self.float(id).map(|v| v as f32)
    }
    getter!(/// Int parameter.
        int, Int, i64, |v| *v);
    getter!(/// Bool parameter.
        bool, Bool, bool, |v| *v);
    getter!(/// Enum parameter: the option id.
        choice, Enum, &str, |v| v.as_str());
    getter!(/// Seed parameter.
        seed, Seed, u64, |v| *v);
    getter!(/// Vec2 parameter.
        vec2, Vec2, DVec2, |v| DVec2::new(v[0], v[1]));
    getter!(/// Vec3 parameter.
        vec3, Vec3, [f64; 3], |v| *v);
    getter!(/// Angle parameter in degrees.
        angle_deg, Angle, f64, |v| *v);
    getter!(/// Colour parameter, linear RGBA.
        color, Color, [f32; 4], |v| *v);
    getter!(/// Gradient parameter.
        gradient, Gradient, &GradientValue, |v| v);
    getter!(/// Curve parameter: sorted points (x 0..1, y).
        curve, Curve1D, &[[f32; 2]], |v| v.as_slice());
    getter!(/// Text parameter.
        text, Text, &str, |v| v.as_str());
    getter!(/// File path parameter.
        file_path, FilePath, &str, |v| v.as_str());
    getter!(/// 2D transform parameter.
        transform2d, Transform2D, Transform2D, |v| *v);
    getter!(/// 3D transform parameter.
        transform3d, Transform3D, Transform3D, |v| *v);
    getter!(/// Region parameter.
        region, Region, Option<DRect>, |v| *v);
    getter!(/// Paths parameter.
        paths, Paths, &PathSet, |v| v);
    getter!(/// Paint parameter: the stroke resource.
        paint, Paint, Option<ResourceId>, |v| *v);
    getter!(/// Palette reference.
        palette_ref, PaletteRef, Option<&str>, |v| v.as_deref());
    getter!(/// LayerList items or Table rows.
        list, List, &[Params], |v| v.as_slice());
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ITEM: &[ParamSpec] = &[ParamSpec::float("opacity", "Opacity", 0.0, 1.0, 1.0)];
    const MODES: &[(&str, &str)] = &[("add", "Add"), ("max", "Max")];
    const SPECS: &[ParamSpec] = &[
        ParamSpec::float("scale", "Scale", 1.0, 1000.0, 100.0).mutation(0.2),
        ParamSpec::new(
            "octaves",
            "Octaves",
            ParamKind::Int {
                min: 1,
                max: 12,
                default: 6,
            },
        ),
        ParamSpec::new("ridged", "Ridged", ParamKind::Bool { default: false }),
        ParamSpec::new(
            "mode",
            "Mode",
            ParamKind::Enum {
                options: MODES,
                default: "add",
            },
        ),
        ParamSpec::new("seed", "Seed", ParamKind::Seed),
        ParamSpec::new("sharp", "Sharpness", ParamKind::Angle { default: 0.0 }).visible_when(
            Cond::Is {
                param: "ridged",
                value: CondValue::Bool(true),
            },
        ),
        ParamSpec::new(
            "layers",
            "Layers",
            ParamKind::LayerList {
                item: ITEM,
                inputs: &["layers", "layer_masks"],
            },
        ),
        ParamSpec::new(
            "rows",
            "Rows",
            ParamKind::Table {
                columns: ITEM,
                max_rows: 2,
            },
        ),
        ParamSpec::new("grad", "Gradient", ParamKind::Gradient),
        ParamSpec::new("curve", "Curve", ParamKind::Curve1D),
        ParamSpec::new(
            "paths",
            "Paths",
            ParamKind::Paths {
                closed: Some(true),
                per_knot: &[],
            },
        ),
        ParamSpec::new("t2", "T2", ParamKind::Transform2D),
        ParamSpec::new("t3", "T3", ParamKind::Transform3D),
        ParamSpec::new(
            "color",
            "Colour",
            ParamKind::Color {
                default: [1.0, 0.0, 0.0, 1.0],
            },
        ),
        ParamSpec::new(
            "v2",
            "V2",
            ParamKind::Vec2 {
                default: [1.0, 2.0],
            },
        ),
        ParamSpec::new(
            "v3",
            "V3",
            ParamKind::Vec3 {
                default: [1.0, 2.0, 3.0],
            },
        ),
        ParamSpec::new("text", "Text", ParamKind::Text),
        ParamSpec::new("file", "File", ParamKind::FilePath { filters: &["png"] }),
        ParamSpec::new("rect", "Rect", ParamKind::Region),
        ParamSpec::new(
            "paint",
            "Paint",
            ParamKind::Paint {
                kind: FieldKind::Mask,
            },
        ),
        ParamSpec::new("pal", "Palette", ParamKind::PaletteRef),
    ];

    #[test]
    fn defaults_and_getters() {
        let p = Params::defaults(SPECS);
        assert_eq!(p.len(), SPECS.len());
        assert_eq!(p.float("scale").unwrap(), 100.0);
        assert_eq!(p.float32("scale").unwrap(), 100.0);
        assert_eq!(p.int("octaves").unwrap(), 6);
        assert!(!p.bool("ridged").unwrap());
        assert_eq!(p.choice("mode").unwrap(), "add");
        assert_eq!(p.seed("seed").unwrap(), 0);
        assert_eq!(p.angle_deg("sharp").unwrap(), 0.0);
        assert!(p.list("layers").unwrap().is_empty());
        assert_eq!(p.gradient("grad").unwrap().stops.len(), 2);
        assert_eq!(p.curve("curve").unwrap(), &[[0.0, 0.0], [1.0, 1.0]]);
        assert!(p.paths("paths").unwrap().is_empty());
        assert_eq!(p.transform2d("t2").unwrap().scale, [1.0, 1.0]);
        assert_eq!(p.transform3d("t3").unwrap().scale, [1.0; 3]);
        assert_eq!(p.color("color").unwrap(), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(p.vec2("v2").unwrap(), DVec2::new(1.0, 2.0));
        assert_eq!(p.vec3("v3").unwrap(), [1.0, 2.0, 3.0]);
        assert_eq!(p.text("text").unwrap(), "");
        assert_eq!(p.file_path("file").unwrap(), "");
        assert_eq!(p.region("rect").unwrap(), None);
        assert_eq!(p.paint("paint").unwrap(), None);
        assert_eq!(p.palette_ref("pal").unwrap(), None);
        assert!(matches!(
            p.float("octaves"),
            Err(NodeError::BadParam { .. })
        ));
        assert!(matches!(p.float("nope"), Err(NodeError::BadParam { .. })));
    }

    #[test]
    fn normalize_clamps_fills_and_rejects() {
        let raw = Params::new()
            .with("scale", ParamValue::Float(5000.0))
            .with("octaves", ParamValue::Int(-3))
            .with("unknown", ParamValue::Bool(true))
            .with(
                "layers",
                ParamValue::List(vec![Params::new().with("opacity", ParamValue::Float(2.0))]),
            )
            .with(
                "paths",
                ParamValue::Paths(PathSet {
                    paths: vec![crate::paths::PathCurve::default()],
                }),
            );
        let p = Params::normalize(SPECS, &raw).unwrap();
        assert_eq!(p.float("scale").unwrap(), 1000.0);
        assert_eq!(p.int("octaves").unwrap(), 1);
        assert!(p.get("unknown").is_none());
        assert_eq!(p.list("layers").unwrap()[0].float("opacity").unwrap(), 1.0);
        assert!(p.paths("paths").unwrap().paths[0].closed);
        assert_eq!(p.choice("mode").unwrap(), "add");

        let bad =
            |id: &str, v: ParamValue| Params::normalize(SPECS, &Params::new().with(id, v)).is_err();
        assert!(bad("scale", ParamValue::Float(f64::NAN)));
        assert!(bad("scale", ParamValue::Bool(true)));
        assert!(bad("mode", ParamValue::Enum("sub".into())));
        assert!(bad("rows", ParamValue::List(vec![Params::new(); 3])));
        assert!(bad("curve", ParamValue::Curve1D(vec![[0.0, 0.0]])));
        assert!(bad(
            "grad",
            ParamValue::Gradient(GradientValue { stops: vec![] })
        ));
        assert!(bad("color", ParamValue::Color([f32::NAN, 0.0, 0.0, 1.0])));
        assert!(bad(
            "rect",
            ParamValue::Region(Some(DRect {
                min: glam::DVec2::ZERO,
                max: glam::DVec2::new(f64::INFINITY, 1.0),
            }))
        ));
        let mut k = crate::paths::Knot::at(glam::DVec2::ZERO);
        k.width = f32::NAN;
        assert!(bad(
            "paths",
            ParamValue::Paths(PathSet {
                paths: vec![crate::paths::PathCurve {
                    knots: vec![k],
                    ..Default::default()
                }],
            })
        ));
        assert!(!bad("rect", ParamValue::Region(None)));
        assert!(!bad("scale", ParamValue::Int(3)));
    }

    #[test]
    fn gradient_and_curve_sorted() {
        let g = GradientValue {
            stops: vec![
                GradientStop {
                    pos: 2.0,
                    color: [1.0; 4],
                },
                GradientStop {
                    pos: 0.25,
                    color: [0.0; 4],
                },
            ],
        };
        let n = g.normalized().unwrap();
        assert_eq!(n.stops[0].pos, 0.25);
        assert_eq!(n.stops[1].pos, 1.0);
        let cg = n.to_color_gradient().unwrap();
        assert_eq!(cg.stops().len(), 2);
        assert_eq!(cg.sample(1.0).r, 1.0);
        let nan = GradientValue {
            stops: vec![GradientStop {
                pos: f32::NAN,
                color: [0.0; 4],
            }],
        };
        assert!(nan.to_color_gradient().is_err());
        assert_eq!(
            normalize_curve(&[[1.0, 0.0], [0.0, 1.0]]).unwrap()[0],
            [0.0, 1.0]
        );
    }

    #[test]
    fn conditions() {
        let mut p = Params::defaults(SPECS);
        let c = SPECS[5].visible_when.unwrap();
        assert!(!c.eval(&p));
        p.set("ridged", ParamValue::Bool(true));
        assert!(c.eval(&p));
        let g = Cond::Greater {
            param: "scale",
            value: 50.0,
        };
        let l = Cond::Less {
            param: "octaves",
            value: 3.0,
        };
        assert!(g.eval(&p));
        assert!(!l.eval(&p));
        assert!(
            Cond::Any(&[
                Cond::Less {
                    param: "octaves",
                    value: 3.0
                },
                Cond::Greater {
                    param: "scale",
                    value: 50.0
                }
            ])
            .eval(&p)
        );
        assert!(
            !Cond::All(&[
                Cond::Less {
                    param: "octaves",
                    value: 3.0
                },
                Cond::Greater {
                    param: "scale",
                    value: 50.0
                }
            ])
            .eval(&p)
        );
        assert!(
            Cond::IsNot {
                param: "mode",
                value: CondValue::Enum("max")
            }
            .eval(&p)
        );
        assert!(
            Cond::Is {
                param: "octaves",
                value: CondValue::Int(6)
            }
            .eval(&p)
        );
        assert!(
            !Cond::Is {
                param: "missing",
                value: CondValue::Int(6)
            }
            .eval(&p)
        );
    }

    #[test]
    fn spec_builders() {
        let s = ParamSpec::float("a", "A", 0.0, 1.0, 0.5)
            .group("G")
            .help("H")
            .ui(UiHint::Slider)
            .mutation(0.1);
        assert_eq!(
            (s.group, s.help, s.ui, s.mutation),
            ("G", "H", UiHint::Slider, Some(0.1))
        );
        assert_eq!(ParamValue::Int(2).as_number(), Some(2.0));
        assert_eq!(ParamValue::Text(String::new()).as_number(), None);
        assert_eq!(ParamValue::List(vec![]).type_name(), "List");
    }

    #[test]
    fn remove_iter_canonical() {
        let mut p = Params::defaults(SPECS);
        assert!(p.remove("scale").is_some());
        assert!(!p.is_empty());
        assert!(p.iter().all(|(k, _)| k != "scale"));
        let a = Params::new()
            .with("b", ParamValue::Int(1))
            .with("a", ParamValue::Int(2));
        let b = Params::new()
            .with("a", ParamValue::Int(2))
            .with("b", ParamValue::Int(1));
        assert_eq!(a.canonical_bytes(), b.canonical_bytes());
        assert!(Params::from_json("{nope").is_err());
    }

    proptest! {
        #[test]
        fn json_round_trip_is_bit_exact(x in any::<f64>().prop_filter("finite", |v| v.is_finite()),
                                        s in any::<u64>(), i in any::<i64>(), c in any::<f32>().prop_filter("finite", |v| v.is_finite())) {
            let p = Params::defaults(SPECS)
                .with("scale", ParamValue::Float(x))
                .with("seed", ParamValue::Seed(s))
                .with("octaves", ParamValue::Int(i))
                .with("color", ParamValue::Color([c, -c, 0.5, 1.0]))
                .with("rect", ParamValue::Region(Some(DRect::new(DVec2::new(x, 0.0), DVec2::new(1.0, x)))));
            let q = Params::from_json(&p.to_json()).unwrap();
            prop_assert_eq!(q.float("scale").unwrap().to_bits(), x.to_bits());
            prop_assert_eq!(q.color("color").unwrap()[0].to_bits(), c.to_bits());
            prop_assert_eq!(&q, &p);
            prop_assert_eq!(q.canonical_bytes(), p.canonical_bytes());
        }
    }
}
