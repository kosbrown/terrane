//! `basic.field_math`: combines two fields pixel by pixel. Pointwise, maskable.

use crate::common::{input_on, map1, map2, metres, number, opt_input_on};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::smooth::{smax, smin};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::spec::{Combine, InputSpec, NodeCost, NodeSpec, OutputSpec};

const OPS: &[(&str, &str)] = &[
    ("add", "Add"),
    ("subtract", "Subtract"),
    ("multiply", "Multiply"),
    ("max", "Max"),
    ("min", "Min"),
    ("smooth_max", "Smooth Max"),
    ("smooth_min", "Smooth Min"),
    ("average", "Average"),
    ("difference", "Difference"),
];

const SMOOTH: Cond = Cond::Any(&[
    Cond::Is {
        param: "operation",
        value: CondValue::Enum("smooth_max"),
    },
    Cond::Is {
        param: "operation",
        value: CondValue::Enum("smooth_min"),
    },
]);

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "operation",
        "Operation",
        ParamKind::Enum {
            options: OPS,
            default: "add",
        },
    )
    .ui(UiHint::Dropdown)
    .help("How A and B are combined. Smooth Max and Smooth Min round the seam where A and B meet. Difference is the size of A minus B."),
    number(
        "b_value",
        "B Value",
        (-16_384.0, 16_384.0),
        (-1000.0, 1000.0),
        0.0,
        Unit::None,
    )
    .help("The value used for B when nothing is connected to B."),
    metres("smoothness", "Smoothness", (0.0, 8192.0), (0.0, 500.0), 100.0)
        .visible_when(SMOOTH)
        .help("Width of the rounded seam, in metres."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Combines two fields point by point: add, subtract, multiply, max, min, smooth max, smooth min, average or difference. Without B it uses the B Value.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height),
        InputSpec::new("b", "B", PortKind::Scalar)
            .optional()
            .combine(Combine::Same),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("a", "height")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 3.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.field_math", "Field Math", "basic")
};

/// One operation of the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Subtract,
    Multiply,
    Max,
    Min,
    SmoothMax,
    SmoothMin,
    Average,
    Difference,
}

impl Op {
    /// The operation of an option id.
    pub fn parse(s: &str) -> Result<Self, NodeError> {
        Ok(match s {
            "add" => Op::Add,
            "subtract" => Op::Subtract,
            "multiply" => Op::Multiply,
            "max" => Op::Max,
            "min" => Op::Min,
            "smooth_max" => Op::SmoothMax,
            "smooth_min" => Op::SmoothMin,
            "average" => Op::Average,
            "difference" => Op::Difference,
            _ => {
                return Err(NodeError::bad_param(
                    "operation",
                    format!("unknown operation `{s}`"),
                ));
            }
        })
    }

    /// The operation on two values with smoothness `k`.
    #[inline]
    pub fn apply(self, a: f32, b: f32, k: f32) -> f32 {
        match self {
            Op::Add => a + b,
            Op::Subtract => a - b,
            Op::Multiply => a * b,
            Op::Max => a.max(b),
            Op::Min => a.min(b),
            Op::SmoothMax => smax(a, b, k),
            Op::SmoothMin => smin(a, b, k),
            Op::Average => (a + b) * 0.5,
            Op::Difference => (a - b).abs(),
        }
    }
}

fn read(p: &Params) -> Result<(Op, f32, f32), NodeError> {
    Ok((
        Op::parse(p.choice("operation")?)?,
        p.float32("b_value")?,
        p.float32("smoothness")?,
    ))
}

/// The Field Math node.
pub struct FieldMath;

impl Node for FieldMath {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let (op, bv, k) = read(ctx.p())?;
        let out = {
            let a = input_on(ctx, "a", &r)?;
            let a = crate::common::channel0(&a);
            match opt_input_on(ctx, "b", &r)? {
                Some(b) => {
                    let b = crate::common::channel0(&b);
                    map2(FieldKind::Height, Unit::Metres, &a, &b, |x, y| {
                        op.apply(x, y, k)
                    })?
                }
                None => map1(FieldKind::Height, Unit::Metres, &a, |x| op.apply(x, bv, k)),
            }
        };
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    #[test]
    fn every_operation_on_values() {
        let cases = [
            ("add", 5.0),
            ("subtract", 1.0),
            ("multiply", 6.0),
            ("max", 3.0),
            ("min", 2.0),
            ("average", 2.5),
            ("difference", 1.0),
        ];
        for (id, e) in cases {
            assert_eq!(Op::parse(id).unwrap().apply(3.0, 2.0, 0.0), e, "{id}");
        }
        assert_eq!(Op::parse("difference").unwrap().apply(2.0, 3.0, 0.0), 1.0);
        // smooth forms: above max / below min near the seam, equal far away
        let smx = Op::parse("smooth_max").unwrap();
        let smn = Op::parse("smooth_min").unwrap();
        assert!(smx.apply(1.0, 1.0, 2.0) > 1.0);
        assert!(smn.apply(1.0, 1.0, 2.0) < 1.0);
        assert_eq!(smx.apply(10.0, 1.0, 2.0), 10.0);
        assert_eq!(smn.apply(10.0, 1.0, 2.0), 1.0);
        assert!(Op::parse("nope").is_err());
    }

    #[test]
    fn uses_b_value_without_b_and_b_with_it() {
        let r = Region::on_grid(2.0, 3, 4, 9, 6);
        let a = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let p = Params::defaults(PARAMS).with("b_value", ParamValue::Float(10.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("a", a.clone());
        b.run(&FieldMath).unwrap();
        let o = b.output_field("height").unwrap();
        assert_eq!(o.get(4, 2, 0), Some(14.0));

        let m = Field::filled(FieldKind::Mask, r.expand_px(1), 0.5);
        let p = p.with("operation", ParamValue::Enum("multiply".into()));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("a", a)
            .input("b", m);
        b.run(&FieldMath).unwrap();
        let o = b.output_field("height").unwrap();
        assert_eq!(o.get(4, 2, 0), Some(2.0));
        assert_eq!(o.region, r);
    }

    #[test]
    fn missing_a_is_an_error() {
        let r = Region::on_grid(2.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, r);
        assert!(b.run(&FieldMath).is_err());
    }
}
