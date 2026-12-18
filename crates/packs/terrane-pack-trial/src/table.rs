//! `trial.table`: the table-shaped trial node. Each row of the `bands` table (`key`, `low`,
//! `high`, `soft`) makes one mask with the open key `user.<key>`: 1 inside the height band, with
//! soft edges of `soft` metres. An empty table makes the one band `user.lowland` (0 to 1000 m).
//! The fixed layer outputs `snow` (above `snow_line`) and `sand` (below `sand_level`) are always
//! made.

use crate::common::input;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::{MaskSet, is_valid_key};
use terrane_core::node::Node;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

use crate::common::metres;

pub static COLUMNS: &[ParamSpec] = &[
    ParamSpec::new("key", "Key", ParamKind::Text),
    metres("low", "Low", (-10_000.0, 10_000.0), (0.0, 2000.0), 0.0),
    metres(
        "high",
        "High",
        (-10_000.0, 10_000.0),
        (500.0, 4000.0),
        1000.0,
    ),
    metres("soft", "Soft edge", (0.0, 2000.0), (10.0, 300.0), 100.0),
];

/// Most rows.
pub const MAX_ROWS: u32 = 16;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "bands",
        "Bands",
        ParamKind::Table {
            columns: COLUMNS,
            max_rows: MAX_ROWS,
        },
    ),
    metres(
        "snow_line",
        "Snow line",
        (-1000.0, 10_000.0),
        (1500.0, 3500.0),
        2500.0,
    ),
    metres(
        "sand_level",
        "Sand level",
        (-1000.0, 10_000.0),
        (0.0, 500.0),
        150.0,
    ),
    metres("soft", "Soft edge", (1.0, 2000.0), (20.0, 300.0), 100.0),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial table node: rows make open mask keys; snow and sand are fixed outputs.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("masks", "Bands", PortKind::Masks),
        OutputSpec::new("snow", "Snow", PortKind::Mask),
        OutputSpec::new("sand", "Sand", PortKind::Mask),
    ],
    ..NodeSpec::new("trial.table", "Trial Table", "trial")
};

/// One band of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// The full mask key, `user.<key>`.
    pub key: String,
    pub low: f32,
    pub high: f32,
    pub soft: f32,
}

/// The bands of the table rows (the default band when there are none).
pub fn bands(rows: &[Params]) -> Result<Vec<Band>, NodeError> {
    if rows.len() > MAX_ROWS as usize {
        return Err(NodeError::bad_param(
            "bands",
            format!("{} rows (at most {MAX_ROWS})", rows.len()),
        ));
    }
    if rows.is_empty() {
        return Ok(vec![Band {
            key: "user.lowland".into(),
            low: 0.0,
            high: 1000.0,
            soft: 100.0,
        }]);
    }
    let mut out: Vec<Band> = Vec::with_capacity(rows.len());
    for raw in rows {
        let p = Params::normalize(COLUMNS, raw)?;
        let key = format!("user.{}", p.text("key")?);
        if !is_valid_key(&key) {
            return Err(NodeError::bad_param(
                "bands",
                format!("`{key}` is not a mask key (a-z 0-9 _ - and dots)"),
            ));
        }
        if out.iter().any(|b| b.key == key) {
            return Err(NodeError::bad_param("bands", format!("`{key}` twice")));
        }
        out.push(Band {
            key,
            low: p.float32("low")?,
            high: p.float32("high")?,
            soft: p.float32("soft")?,
        });
    }
    Ok(out)
}

/// A table row (for documents and tests).
pub fn row(key: &str, low: f64, high: f64, soft: f64) -> Params {
    Params::defaults(COLUMNS)
        .with("key", ParamValue::Text(key.into()))
        .with("low", ParamValue::Float(low))
        .with("high", ParamValue::Float(high))
        .with("soft", ParamValue::Float(soft))
}

/// `1` above `edge`, `0` below `edge - soft`, smooth between.
fn above(v: f32, edge: f32, soft: f32) -> f32 {
    if soft <= 0.0 {
        return if v >= edge { 1.0 } else { 0.0 };
    }
    fmath::smoothstep(edge - soft, edge, v)
}

/// The mask of `f(height)` on the height field's region.
fn mask_of(h: &Field, f: impl Fn(f32) -> f32 + Sync) -> Field {
    let mut m = Field::new(FieldKind::Mask, h.region);
    let hv = h.data();
    let w = h.w() as usize;
    par::for_rows_mut(&mut m, |rows, vals| {
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                vals[j * w + x] = f(hv[y as usize * w + x]);
            }
        }
    });
    m
}

/// The table-shaped trial node.
pub struct TrialTable;

impl Node for TrialTable {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let h = input(ctx, "height")?.crop(&r)?;
        let p = ctx.p();
        let bands = bands(p.list("bands")?)?;
        let (snow, sand, soft) = (
            p.float32("snow_line")?,
            p.float32("sand_level")?,
            p.float32("soft")?,
        );
        if ctx.wants("masks") {
            let mut set = MaskSet::default();
            for b in &bands {
                ctx.cancelled()?;
                let m = mask_of(&h, |v| {
                    above(v, b.low, b.soft) * (1.0 - above(v, b.high + b.soft, b.soft))
                });
                set.insert(b.key.clone(), Arc::new(m))?;
            }
            ctx.set("masks", set);
        }
        if ctx.wants("snow") {
            ctx.set("snow", mask_of(&h, |v| above(v, snow, soft)));
        }
        if ctx.wants("sand") {
            ctx.set("sand", mask_of(&h, |v| 1.0 - above(v, sand + soft, soft)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::region::Region;

    #[test]
    fn bands_from_rows_and_the_default() {
        let d = bands(&[]).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].key, "user.lowland");
        let b = bands(&[
            row("meadow", 0.0, 800.0, 50.0),
            row("rock_2", 800.0, 3000.0, 0.0),
        ])
        .unwrap();
        assert_eq!(b[0].key, "user.meadow");
        assert_eq!(b[1].high, 3000.0);
        assert!(bands(&[row("Bad Key", 0.0, 1.0, 0.0)]).is_err());
        assert!(bands(&[row("a", 0.0, 1.0, 0.0), row("a", 0.0, 1.0, 0.0)]).is_err());
        let many: Vec<Params> = (0..17)
            .map(|i| row(&format!("b{i}"), 0.0, 1.0, 0.0))
            .collect();
        assert!(bands(&many).is_err());
    }

    #[test]
    fn edges() {
        assert_eq!(above(10.0, 5.0, 0.0), 1.0);
        assert_eq!(above(4.0, 5.0, 0.0), 0.0);
        assert_eq!(above(5.0, 5.0, 2.0), 1.0);
        assert_eq!(above(3.0, 5.0, 2.0), 0.0);
        assert!((above(4.0, 5.0, 2.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn open_keys_and_fixed_outputs() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let h = Field::from_vec(FieldKind::Height, r, 1, &[100.0, 1500.0, 3000.0]).unwrap();
        let p = Params::defaults(PARAMS).with(
            "bands",
            ParamValue::List(vec![
                row("low", 0.0, 1000.0, 0.0),
                row("high", 1000.0, 5000.0, 0.0),
            ]),
        );
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h);
        b.run(&TrialTable).unwrap();
        let m = b.outputs().get("masks").and_then(|d| d.as_masks()).unwrap();
        assert_eq!(m.get("user.low").unwrap().data(), &[1.0, 0.0, 0.0]);
        assert_eq!(m.get("user.high").unwrap().data(), &[0.0, 1.0, 1.0]);
        assert_eq!(b.output_field("snow").unwrap().data(), &[0.0, 0.0, 1.0]);
        assert_eq!(b.output_field("sand").unwrap().data(), &[1.0, 0.0, 0.0]);
    }
}
