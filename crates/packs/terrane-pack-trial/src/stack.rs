//! `trial.stack`: the layer-stack trial node. A `LayerList` parameter whose items pair up with
//! two parallel variadic inputs, `layers` (Height) and `layer_masks` (Mask): connection `i` of
//! each belongs to item `i`. Starting from `base`, layer `i` is combined by its `mode` (add, max,
//! replace) and blended in by `opacity * mask_i` (mask 1 when slot `i` of `layer_masks` is empty).
//! Missing items use the item defaults.

use crate::common::{input, mix};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::Node;
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

/// How a layer is combined with the stack below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Max,
    Replace,
}

impl Mode {
    pub fn parse(s: &str) -> Result<Mode, NodeError> {
        match s {
            "add" => Ok(Mode::Add),
            "max" => Ok(Mode::Max),
            "replace" => Ok(Mode::Replace),
            o => Err(NodeError::bad_param("mode", format!("unknown mode `{o}`"))),
        }
    }

    pub fn apply(self, below: f32, layer: f32) -> f32 {
        match self {
            Mode::Add => below + layer,
            Mode::Max => below.max(layer),
            Mode::Replace => layer,
        }
    }
}

pub static ITEM: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: &[("add", "Add"), ("max", "Max"), ("replace", "Replace")],
            default: "add",
        },
    ),
    ParamSpec::float("opacity", "Opacity", 0.0, 1.0, 1.0),
];

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "layers",
    "Layers",
    ParamKind::LayerList {
        item: ITEM,
        inputs: &["layers", "layer_masks"],
    },
)];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial layer stack: a layer list with two parallel variadic inputs.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("base", "Base", PortKind::Height),
        InputSpec::new("layers", "Layers", PortKind::Height)
            .optional()
            .variadic(),
        InputSpec::new("layer_masks", "Layer masks", PortKind::Mask)
            .optional()
            .variadic(),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("base", "height")),
    ..NodeSpec::new("trial.stack", "Trial Stack", "trial")
};

/// One layer of the stack: mode, opacity, layer field and optional mask.
pub struct Layer<'a> {
    pub mode: Mode,
    pub opacity: f32,
    pub field: &'a Field,
    pub mask: Option<&'a Field>,
}

/// The item parameters of layer `i` (defaults when the list is shorter).
pub fn item(list: &[Params], i: usize) -> Result<(Mode, f32), NodeError> {
    let p = match list.get(i) {
        Some(raw) => Params::normalize(ITEM, raw)?,
        None => Params::defaults(ITEM),
    };
    Ok((Mode::parse(p.choice("mode")?)?, p.float32("opacity")?))
}

/// Composite `layers` over `base` on `r`. Every field covers `r`.
pub fn composite(base: &Field, layers: &[Layer], r: Region) -> Result<Field, NodeError> {
    let mut out = base.crop(&r)?;
    let crops: Vec<(Mode, f32, Field, Option<Field>)> = layers
        .iter()
        .map(|l| {
            Ok((
                l.mode,
                l.opacity,
                l.field.crop(&r)?,
                l.mask.map(|m| m.crop(&r)).transpose()?,
            ))
        })
        .collect::<Result<_, NodeError>>()?;
    let w = r.w as usize;
    par::for_rows_mut(&mut out, |rows, vals| {
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let i = y as usize * w + x;
                let mut v = vals[j * w + x];
                for (mode, op, f, m) in &crops {
                    let a = op * m.as_ref().map_or(1.0, |m| m.data()[i]);
                    v = mix(v, mode.apply(v, f.data()[i]), a);
                }
                vals[j * w + x] = v;
            }
        }
    });
    Ok(out)
}

/// The layer-stack trial node.
pub struct TrialStack;

impl Node for TrialStack {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let list = ctx.p().list("layers")?;
        let fields: Vec<Arc<Field>> = ctx.fields("layers").to_vec();
        let masks: Vec<Arc<Field>> = ctx.fields("layer_masks").to_vec();
        let mut layers = Vec::with_capacity(fields.len());
        for (i, f) in fields.iter().enumerate() {
            let (mode, opacity) = item(list, i)?;
            layers.push(Layer {
                mode,
                opacity,
                field: f,
                mask: masks.get(i).map(|m| m.as_ref()),
            });
        }
        let out = composite(input(ctx, "base")?, &layers, r)?;
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;

    fn item_params(mode: &str, opacity: f64) -> Params {
        Params::defaults(ITEM)
            .with("mode", ParamValue::Enum(mode.into()))
            .with("opacity", ParamValue::Float(opacity))
    }

    #[test]
    fn modes() {
        assert_eq!(Mode::Add.apply(2.0, 3.0), 5.0);
        assert_eq!(Mode::Max.apply(2.0, 3.0), 3.0);
        assert_eq!(Mode::Replace.apply(2.0, -3.0), -3.0);
        assert!(Mode::parse("nope").is_err());
    }

    #[test]
    fn items_default_when_the_list_is_short() {
        let list = vec![item_params("max", 0.5)];
        assert_eq!(item(&list, 0).unwrap(), (Mode::Max, 0.5));
        assert_eq!(item(&list, 3).unwrap(), (Mode::Add, 1.0));
    }

    #[test]
    fn parallel_variadic_inputs_pair_up_by_slot() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let base = Field::filled(FieldKind::Height, r, 10.0);
        let l0 = Field::filled(FieldKind::Height, r, 5.0);
        let l1 = Field::filled(FieldKind::Height, r, 100.0);
        let m0 = Field::filled(FieldKind::Mask, r, 0.5);
        let list = ParamValue::List(vec![item_params("add", 1.0), item_params("replace", 0.25)]);
        let p = Params::defaults(PARAMS).with("layers", list);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("base", base)
            .input("layers", l0)
            .input("layers", l1)
            .input("layer_masks", m0);
        b.run(&TrialStack).unwrap();
        // layer 0: 10 + (15 - 10) * 0.5 = 12.5; layer 1 (no mask): 12.5 + (100 - 12.5) * 0.25
        let e = 12.5 + (100.0 - 12.5) * 0.25;
        let o = b.output_field("height").unwrap();
        assert!(
            o.data().iter().all(|v| (*v - e).abs() < 1e-4),
            "{:?}",
            o.get(0, 0, 0)
        );
    }
}
