//! `basic.convert` (tag `convert`): turns a field of one kind into another. Pointwise.
//!
//! The canvas inserts it when a wire joins two kinds that do not connect (plan 2.2); it
//! connects the input of the source kind and takes the output of the target kind. When several
//! inputs are connected, the first one in the order height, mask, scalar, color is used.
//!
//! With `lo..hi` the height range (the world's, or the custom one) and `span = hi - lo`:
//!
//! | from \ to | height | mask | scalar | color |
//! |---|---|---|---|---|
//! | height `h` | `h` | `(h - lo) / span` clamped | `h` | grey of the mask |
//! | mask `m` | `lo + m * span` | `m` | `m` | grey `m` |
//! | scalar `s` | `s` | `s` clamped to `0..1` | `s` | grey of the mask |
//! | color `c` | `lo + Y * span` | `Y` clamped | `Y` | `c` |
//!
//! `Y` is the Rec.709 luminance of the linear colour; a grey colour is `(g, g, g, 1)`.
//! Without any input every output is zero and the node says so in a notice.

use crate::common::{luminance, number, unit01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::par;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const RANGE: &[(&str, &str)] = &[("world", "World height range"), ("custom", "Custom")];
const CUSTOM: Cond = Cond::Is {
    param: "range",
    value: CondValue::Enum("custom"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "range",
        "Height Range",
        ParamKind::Enum {
            options: RANGE,
            default: "world",
        },
    )
    .ui(UiHint::Segmented)
    .help("The heights that mask values 0 and 1 stand for."),
    number(
        "low",
        "Low",
        (-16_384.0, 16_384.0),
        (0.0, 4096.0),
        0.0,
        Unit::Metres,
    )
    .visible_when(CUSTOM)
    .help("The height of mask value 0."),
    number(
        "high",
        "High",
        (-16_384.0, 16_384.0),
        (0.0, 4096.0),
        4096.0,
        Unit::Metres,
    )
    .visible_when(CUSTOM)
    .help("The height of mask value 1."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Turns one kind of field into another: height, mask, scalar or colour. The graph adds it for you when you connect two kinds that do not fit.",
    tags: &["convert"],
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
        InputSpec::new("scalar", "Scalar", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("scalar", "Scalar", PortKind::Scalar),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 26.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.convert", "Convert", "basic")
};

/// The kind of the input that is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Height,
    Mask,
    Scalar,
    Color,
}

/// The height range `(lo, span)` of the node.
pub fn range(p: &Params, w: &WorldInfo) -> Result<(f32, f32), NodeError> {
    match p.choice("range")? {
        "world" => Ok((w.height_range.0, w.height_span())),
        "custom" => {
            let (lo, hi) = (p.float32("low")?, p.float32("high")?);
            Ok((lo, hi - lo))
        }
        r => Err(NodeError::bad_param("range", format!("unknown `{r}`"))),
    }
}

/// One pixel of the source: its kind and channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Px<'a> {
    pub from: From,
    pub v: &'a [f32],
}

impl Px<'_> {
    /// The value as a height.
    #[inline]
    pub fn height(&self, lo: f32, span: f32) -> f32 {
        match self.from {
            From::Height | From::Scalar => self.v[0],
            From::Mask => lo + self.v[0] * span,
            From::Color => lo + luminance(self.v[0], self.v[1], self.v[2]) * span,
        }
    }

    /// The value as a mask (0..1).
    #[inline]
    pub fn mask(&self, lo: f32, span: f32) -> f32 {
        match self.from {
            From::Height => {
                if span != 0.0 {
                    unit01((self.v[0] - lo) / span)
                } else if self.v[0] >= lo {
                    1.0
                } else {
                    0.0
                }
            }
            From::Mask | From::Scalar => unit01(self.v[0]),
            From::Color => unit01(luminance(self.v[0], self.v[1], self.v[2])),
        }
    }

    /// The value as a scalar.
    #[inline]
    pub fn scalar(&self) -> f32 {
        match self.from {
            From::Color => luminance(self.v[0], self.v[1], self.v[2]),
            _ => self.v[0],
        }
    }

    /// The value as a linear RGBA colour.
    #[inline]
    pub fn color(&self, lo: f32, span: f32) -> [f32; 4] {
        match self.from {
            From::Color => [
                self.v[0],
                self.v[1],
                self.v[2],
                self.v.get(3).copied().unwrap_or(1.0),
            ],
            _ => {
                let g = self.mask(lo, span);
                [g, g, g, 1.0]
            }
        }
    }
}

/// Convert `src` (of kind `from`, on `out`'s region) into a field of `to` (Height, Mask, Scalar
/// or Color).
pub fn convert(src: &Field, from: From, to: FieldKind, lo: f32, span: f32) -> Field {
    let r: Region = src.region;
    let mut o = match to {
        FieldKind::Height => Field::new(FieldKind::Height, r).with_unit(Unit::Metres),
        FieldKind::Color => Field::new(FieldKind::Color, r),
        k => Field::new(k, r),
    };
    let sc = src.channels as usize;
    let oc = o.channels as usize;
    let w = r.w as usize;
    let data = src.data();
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        for (i, d) in band.chunks_exact_mut(oc).enumerate() {
            let k = (start + i) * sc;
            let p = Px {
                from,
                v: &data[k..k + sc],
            };
            match to {
                FieldKind::Height => d[0] = p.height(lo, span),
                FieldKind::Mask => d[0] = p.mask(lo, span),
                FieldKind::Color => d.copy_from_slice(&p.color(lo, span)[..oc.min(4)]),
                _ => d[0] = p.scalar(),
            }
        }
    });
    o
}

/// The Convert node.
pub struct Convert;

const OUTS: [(&str, FieldKind); 4] = [
    ("height", FieldKind::Height),
    ("mask", FieldKind::Mask),
    ("scalar", FieldKind::Scalar),
    ("color", FieldKind::Color),
];

impl Node for Convert {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let (lo, span) = range(ctx.p(), ctx.world())?;
        let src = [
            ("height", From::Height),
            ("mask", From::Mask),
            ("scalar", From::Scalar),
            ("color", From::Color),
        ]
        .into_iter()
        .find_map(|(id, f)| ctx.field(id).map(|x| (x, f)));
        let has_src = src.is_some();
        let mut outs: Vec<(&str, Field)> = Vec::new();
        match src {
            Some((field, from)) => {
                let need = if from == From::Color { 3 } else { 1 };
                if (field.channels as usize) < need {
                    return Err(NodeError::Contract(format!(
                        "basic.convert: the input has {} channels, needs {need}",
                        field.channels
                    )));
                }
                let field = crate::common::on_region(field, &r)?;
                for (id, kind) in OUTS {
                    if ctx.wants(id) {
                        outs.push((id, convert(&field, from, kind, lo, span)));
                    }
                }
            }
            None => {
                for (id, kind) in OUTS {
                    if ctx.wants(id) {
                        outs.push((id, Field::new(kind, r)));
                    }
                }
            }
        }
        ctx.cancelled()?;
        if !has_src {
            ctx.warn("Convert has no input: connect a field to convert.".into());
        }
        for (id, f) in outs {
            ctx.set(id, f);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    fn px(from: From, v: &[f32]) -> Px<'_> {
        Px { from, v }
    }

    #[test]
    fn table_of_conversions() {
        let (lo, span) = (100.0, 1000.0);
        let h = px(From::Height, &[600.0]);
        assert_eq!(h.height(lo, span), 600.0);
        assert_eq!(h.mask(lo, span), 0.5);
        assert_eq!(h.scalar(), 600.0);
        assert_eq!(h.color(lo, span), [0.5, 0.5, 0.5, 1.0]);
        let m = px(From::Mask, &[0.25]);
        assert_eq!(m.height(lo, span), 350.0);
        assert_eq!(m.mask(lo, span), 0.25);
        let s = px(From::Scalar, &[3.0]);
        assert_eq!(s.mask(lo, span), 1.0);
        assert_eq!(s.height(lo, span), 3.0);
        let c = px(From::Color, &[1.0, 1.0, 1.0, 0.5]);
        assert!((c.height(lo, span) - 1100.0).abs() < 1e-3);
        assert!((c.mask(lo, span) - 1.0).abs() < 1e-6);
        assert_eq!(c.color(lo, span), [1.0, 1.0, 1.0, 0.5]);
        let flat = px(From::Height, &[100.0]);
        assert_eq!(flat.mask(100.0, 0.0), 1.0);
        assert_eq!(px(From::Height, &[99.0]).mask(100.0, 0.0), 0.0);
    }

    #[test]
    fn range_from_world_or_custom() {
        let w = WorldInfo::default();
        let p = Params::defaults(PARAMS);
        assert_eq!(range(&p, &w).unwrap(), (0.0, 4096.0));
        let p = p
            .with("range", ParamValue::Enum("custom".into()))
            .with("low", ParamValue::Float(-100.0))
            .with("high", ParamValue::Float(300.0));
        assert_eq!(range(&p, &w).unwrap(), (-100.0, 400.0));
    }

    #[test]
    fn mask_input_gives_every_output_kind() {
        let r = Region::on_grid(8.0, 2, 3, 6, 5);
        let m = Field::from_fn(FieldKind::Mask, r, |x, _, _| x as f32 / 5.0);
        let mut b = MemBackend::new(&SPEC, r).input("mask", m);
        b.run(&Convert).unwrap();
        let h = b.output_field("height").unwrap();
        assert_eq!(h.kind, FieldKind::Height);
        assert_eq!(h.get(5, 0, 0), Some(4096.0));
        let c = b.output_field("color").unwrap();
        assert_eq!(c.channels, 4);
        assert_eq!(c.get(5, 1, 3), Some(1.0));
        assert_eq!(c.get(5, 1, 0), Some(1.0));
        assert_eq!(b.output_field("scalar").unwrap().kind, FieldKind::Scalar);
    }

    #[test]
    fn no_input_gives_zeros_and_a_notice() {
        let r = Region::on_grid(8.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&Convert).unwrap();
        assert!(
            b.output_field("height")
                .unwrap()
                .data()
                .iter()
                .all(|&v| v == 0.0)
        );
        assert_eq!(b.warnings().len(), 1);
    }

    #[test]
    fn height_wins_over_later_inputs() {
        let r = Region::on_grid(8.0, 0, 0, 4, 4);
        let h = Field::filled(FieldKind::Height, r, 2048.0);
        let m = Field::filled(FieldKind::Mask, r, 0.0);
        let mut b = MemBackend::new(&SPEC, r)
            .input("height", h)
            .input("mask", m);
        b.run(&Convert).unwrap();
        assert_eq!(b.output_field("mask").unwrap().get(1, 1, 0), Some(0.5));
    }
}
