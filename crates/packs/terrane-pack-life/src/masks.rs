//! `life.mask_collector` (Mask Set Merge) and `life.mask_split` (Mask Set Split), plan 3.15.
//!
//! Mask Set Merge merges up to [`COLLECT_INPUTS`] mask sets into one (six optional inputs: the
//! frozen contract delivers only one set per Masks input, so the input is not variadic): for
//! every key, masks take the maximum and depths (keys ending in `_depth`, or open keys whose last part is `depth`) take
//! the sum. The merge does not depend on the order of the inputs.
//!
//! Mask Set Split makes one field output per fixed key, plus `depth` (the sum of every depth in
//! the set) and `selected` (the key named by the *Key* setting, for open `user.*` keys). A key
//! that is not in the set gives zeros.

use crate::common::{crop, is_depth_key, merge_into, retag};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::{FIXED_KEYS, MaskSet, key_problem};
use terrane_core::node::Node;
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, NodeCost, NodeSpec, OutputSpec};

/// Number of mask set inputs of Mask Set Merge.
pub const COLLECT_INPUTS: usize = 6;

/// The input ids of Mask Set Merge, in merge order.
pub const COLLECT_IDS: [&str; COLLECT_INPUTS] = [
    "masks", "masks_2", "masks_3", "masks_4", "masks_5", "masks_6",
];

/// Mask Set Merge.
pub static COLLECTOR_SPEC: NodeSpec = NodeSpec {
    help: "Merges several mask sets into one. Masks with the same key take the largest value; \
           depths are added.",
    inputs: &[
        InputSpec::new("masks", "Mask set 1", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("masks_2", "Mask set 2", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("masks_3", "Mask set 3", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("masks_4", "Mask set 4", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("masks_5", "Mask set 5", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("masks_6", "Mask set 6", PortKind::Masks)
            .optional()
            .combine(Combine::Own),
    ],
    outputs: &[OutputSpec::new("masks", "Mask set", PortKind::Masks)],
    primary: Some(("masks", "masks")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 8.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    mask_maps: 31,
    ..NodeSpec::new("life.mask_collector", "Mask Set Merge", "life")
};

/// Merges mask sets on region `r` by the mask rule (max, sum for depths), in key order.
pub fn collect(sets: &[&MaskSet], r: &Region) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    for s in sets {
        for (k, f) in &s.maps {
            merge_into(&mut out, k, crop(f, r)?)?;
        }
    }
    Ok(out)
}

/// The Mask Set Merge node.
pub struct MaskCollector;

impl Node for MaskCollector {
    fn spec(&self) -> &'static NodeSpec {
        &COLLECTOR_SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let refs: Vec<&MaskSet> = COLLECT_IDS.iter().filter_map(|id| ctx.masks(id)).collect();
        let out = collect(&refs, &r)?;
        ctx.set("masks", out);
        Ok(())
    }
}

static SPLIT_PARAMS: &[ParamSpec] = &[ParamSpec::new("key", "Key", ParamKind::Text)
    .help("The key to take out of the set: a standard key, or user. and a name, for example user.species.oak.")];

macro_rules! outs {
    ($($id:literal, $label:literal, $kind:ident;)*) => {
        &[$(OutputSpec::new($id, $label, PortKind::$kind),)*]
    };
}

/// Mask Set Split.
pub static SPLIT_SPEC: NodeSpec = NodeSpec {
    help: "Takes the masks out of a mask set: one output per standard key, the total depth, \
           and one extra key of your choice.",
    params: SPLIT_PARAMS,
    inputs: &[InputSpec::new("masks", "Mask set", PortKind::Masks)],
    outputs: outs![
        "snow", "Snow", Mask;
        "snow_depth", "Snow depth", Scalar;
        "water", "Water", Mask;
        "water_depth", "Water depth", Scalar;
        "fresh_water", "Fresh water", Mask;
        "salt_water", "Salt water", Mask;
        "sea", "Sea", Mask;
        "sand", "Sand", Mask;
        "sand_depth", "Sand depth", Scalar;
        "ice", "Ice", Mask;
        "ice_depth", "Ice depth", Scalar;
        "debris", "Debris", Mask;
        "debris_depth", "Debris depth", Scalar;
        "trees", "Trees", Mask;
        "vegetation", "Vegetation", Mask;
        "wear", "Wear", Scalar;
        "deposit", "Deposit", Scalar;
        "flow", "Flow", Scalar;
        "depth", "Depth", Scalar;
        "selected", "Selected", Scalar;
    ],
    cost: NodeCost {
        ns_per_px: 17.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 20,
    },
    ..NodeSpec::new("life.mask_split", "Mask Set Split", "life")
};

/// The kind and unit of the output of fixed key `key`.
pub fn kind_of(key: &str) -> (FieldKind, Unit) {
    if is_depth_key(key) || key == "wear" || key == "deposit" {
        (FieldKind::Scalar, Unit::Metres)
    } else if key == "flow" {
        (FieldKind::Scalar, Unit::None)
    } else {
        (FieldKind::Mask, Unit::Ratio)
    }
}

/// The sum of every depth key of `set` on `r`.
pub fn total_depth(set: &MaskSet, r: &Region) -> Result<Field, NodeError> {
    let mut out = Field::new(FieldKind::Scalar, *r).with_unit(Unit::Metres);
    for (k, f) in &set.maps {
        if is_depth_key(k) {
            let c = crop(f, r)?;
            let src = c.data();
            let w = r.w as usize;
            par::for_rows_mut(&mut out, |rows, o| {
                for (j, y) in rows.enumerate() {
                    let row = &src[y as usize * w..(y as usize + 1) * w];
                    for (d, s) in o[j * w..(j + 1) * w].iter_mut().zip(row) {
                        *d += *s;
                    }
                }
            });
        }
    }
    Ok(out)
}

/// The Mask Set Split node.
pub struct MaskSplit;

impl Node for MaskSplit {
    fn spec(&self) -> &'static NodeSpec {
        &SPLIT_SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let key = ctx.p().text("key")?.trim().to_string();
        if !key.is_empty() && key_problem(&key).is_some() {
            // A name that is only half typed is no reason to stop the graph: no mask has it, so
            // Selected is empty. A build does not come here: its plan refuses the key.
            ctx.warn(format!("No mask has the name {key}. Selected is empty."));
        }
        let empty = MaskSet::default();
        let set = Arc::new(ctx.masks("masks").cloned().unwrap_or(empty));
        for k in FIXED_KEYS {
            ctx.cancelled()?;
            let (kind, unit) = kind_of(k);
            let f = match set.get(k) {
                Some(f) => retag(&crop(f, &r)?, kind, unit)?,
                None => Field::new(kind, r).with_unit(unit),
            };
            ctx.set(k, f);
        }
        ctx.cancelled()?;
        ctx.set("depth", total_depth(&set, &r)?);
        ctx.cancelled()?;
        let sel = match set.get(&key) {
            Some(f) if !key.is_empty() => retag(&crop(f, &r)?, FieldKind::Scalar, f.unit)?,
            _ => Field::new(FieldKind::Scalar, r),
        };
        ctx.set("selected", sel);
        Ok(())
    }
}
