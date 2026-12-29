//! `color.lookup_map`: two scalar maps pick a colour from a 256 x 256 lookup (plan 3.17).
//! Pointwise.
//!
//! `u = (x - x_low) / (x_high - x_low)` and `v` the same for `y` (clamped to 0..1; Auto ranges
//! come from the whole-world inputs, `ctx.coarse`, so every tile uses the same range). Without
//! a `y` input `v` is 0. The colour is the bilinear sample of the table at
//! `(u * 255, v * 255)`.
//!
//! The table is either **Two gradients** (row `v` is the Oklab mix of Bottom Colors and Top
//! Colors at `u`: `mix(bottom(u), top(u), v)`) or an **Image file** resized to 256 x 256 (left
//! to right is `u`, bottom to top is `v`; for example a lookup written by Photo Gradient's Make
//! lookup action).

use crate::common::{
    RANGE_OPTIONS, RangeMode, color_field, gradient_param, input_on, manual, number, opt_input_on,
    unit_of, unit01,
};
use crate::image::{Image, load};
use terrane_color::Rgba;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::par;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Side of the lookup table.
pub const TABLE: u32 = 256;

/// File types the Image file source offers.
pub const IMAGE_FILTERS: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "exr", "webp", "svg"];

const GRADIENTS: Cond = Cond::Is {
    param: "source",
    value: CondValue::Enum("gradients"),
};
const IMAGE: Cond = Cond::Is {
    param: "source",
    value: CondValue::Enum("image"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "source",
        "Lookup",
        ParamKind::Enum {
            options: &[("gradients", "Two gradients"), ("image", "Image file")],
            default: "gradients",
        },
    )
    .help("Where the 256 x 256 colour table comes from."),
    ParamSpec::new("bottom", "Bottom Colors", ParamKind::Gradient)
        .help("The colours along X where Y is lowest.")
        .visible_when(GRADIENTS),
    ParamSpec::new("top", "Top Colors", ParamKind::Gradient)
        .help("The colours along X where Y is highest.")
        .visible_when(GRADIENTS),
    ParamSpec::new(
        "file",
        "Image",
        ParamKind::FilePath {
            filters: IMAGE_FILTERS,
        },
    )
    .help("An image used as the table: X runs left to right, Y bottom to top.")
    .visible_when(IMAGE),
    ParamSpec::new(
        "x_range",
        "X Range",
        ParamKind::Enum {
            options: RANGE_OPTIONS,
            default: "auto",
        },
    )
    .group("X")
    .help("Which X values reach the left and right edges of the table."),
    number(
        "x_low",
        "X Low",
        (-1e6, 1e6),
        (0.0, 1000.0),
        0.0,
        Unit::None,
    )
    .group("X")
    .help("The X value at the left edge.")
    .visible_when(manual("x_range")),
    number(
        "x_high",
        "X High",
        (-1e6, 1e6),
        (1.0, 4096.0),
        1.0,
        Unit::None,
    )
    .group("X")
    .help("The X value at the right edge.")
    .visible_when(manual("x_range")),
    ParamSpec::new(
        "y_range",
        "Y Range",
        ParamKind::Enum {
            options: RANGE_OPTIONS,
            default: "auto",
        },
    )
    .group("Y")
    .help("Which Y values reach the bottom and top edges of the table."),
    number(
        "y_low",
        "Y Low",
        (-1e6, 1e6),
        (0.0, 1000.0),
        0.0,
        Unit::None,
    )
    .group("Y")
    .help("The Y value at the bottom edge.")
    .visible_when(manual("y_range")),
    number(
        "y_high",
        "Y High",
        (-1e6, 1e6),
        (1.0, 4096.0),
        1.0,
        Unit::None,
    )
    .group("Y")
    .help("The Y value at the top edge.")
    .visible_when(manual("y_range")),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Colours the terrain from two maps at once, for example height and slope: X picks the \
           column and Y the row of a 256 x 256 colour table.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("x", "X", PortKind::Scalar).combine(Combine::Choose),
        InputSpec::new("y", "Y", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Pointwise,
    context_inputs: &["x", "y"],
    cost: NodeCost {
        ns_per_px: 22.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("color.lookup_map", "Lookup Map", "color")
};

/// A 256 x 256 colour table in linear RGBA; row 0 is `v = 0`.
#[derive(Clone, Debug, PartialEq)]
pub struct LookupTable {
    px: Vec<[f32; 4]>,
}

impl LookupTable {
    /// Rows mixed in Oklab between `bottom(u)` and `top(u)`.
    pub fn from_gradients(bottom: &terrane_color::Gradient, top: &terrane_color::Gradient) -> Self {
        let n = TABLE as usize;
        let last = (n - 1) as f32;
        let b: Vec<(terrane_color::Oklab, f32)> = (0..n)
            .map(|i| {
                let t = i as f32 / last;
                (bottom.sample(t).to_oklab(), bottom.sample(t).a)
            })
            .collect();
        let t: Vec<(terrane_color::Oklab, f32)> = (0..n)
            .map(|i| {
                let s = i as f32 / last;
                (top.sample(s).to_oklab(), top.sample(s).a)
            })
            .collect();
        let mut px = Vec::with_capacity(n * n);
        for row in 0..n {
            let v = row as f32 / last;
            for col in 0..n {
                let lab = b[col].0.lerp(t[col].0, v);
                let a = b[col].1 + (t[col].1 - b[col].1) * v;
                let c = Rgba::from_oklab(lab, a).clamped();
                px.push([c.r, c.g, c.b, c.a]);
            }
        }
        Self { px }
    }

    /// An image resized to the table (its top row becomes `v = 1`).
    pub fn from_image(img: &Image) -> Self {
        let s = img.resized(TABLE, TABLE);
        let n = TABLE as usize;
        let mut px = Vec::with_capacity(n * n);
        for row in 0..n {
            px.extend_from_slice(&s.px[(n - 1 - row) * n..(n - row) * n]);
        }
        Self { px }
    }

    /// Entry at column `u` and row `v` (integers 0..255).
    pub fn entry(&self, u: usize, v: usize) -> [f32; 4] {
        self.px[v * TABLE as usize + u]
    }

    /// Bilinear sample at `u, v` in 0..1 (clamped; NaN is 0).
    #[inline]
    pub fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let n = TABLE as usize;
        let last = (n - 1) as f32;
        let fx = unit01(u) * last;
        let fy = unit01(v) * last;
        let ix = (fx as usize).min(n - 2);
        let iy = (fy as usize).min(n - 2);
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let a = self.px[iy * n + ix];
        let b = self.px[iy * n + ix + 1];
        let c = self.px[(iy + 1) * n + ix];
        let d = self.px[(iy + 1) * n + ix + 1];
        std::array::from_fn(|k| {
            let lo = a[k] + (b[k] - a[k]) * tx;
            let hi = c[k] + (d[k] - c[k]) * tx;
            lo + (hi - lo) * ty
        })
    }
}

/// The table of a Lookup Map with params `p`; an Image source without a file falls back to the
/// gradients (`Ok((table, true))`).
pub fn table_of(p: &Params) -> Result<(LookupTable, bool), NodeError> {
    let grads = || -> Result<LookupTable, NodeError> {
        Ok(LookupTable::from_gradients(
            &gradient_param(p, "bottom")?,
            &gradient_param(p, "top")?,
        ))
    };
    if p.choice("source")? == "image" {
        match load(p.file_path("file")?)? {
            Some(img) => Ok((LookupTable::from_image(&img), false)),
            None => Ok((grads()?, true)),
        }
    } else {
        Ok((grads()?, false))
    }
}

/// The Lookup Map node.
pub struct LookupMap;

impl Node for LookupMap {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let (table, fell_back) = table_of(ctx.p())?;
        if fell_back {
            ctx.warn("no image file chosen: using the two gradients".into());
        }
        let xr = RangeMode::from_params(ctx.p(), "x_range", "x_low", "x_high")?.resolve(ctx, "x");
        let has_y = ctx.field("y").is_some();
        let yr = if has_y {
            RangeMode::from_params(ctx.p(), "y_range", "y_low", "y_high")?.resolve(ctx, "y")
        } else {
            (0.0, 1.0)
        };
        ctx.cancelled()?;
        let mut out = color_field(r);
        let x = input_on(ctx, "x", &r)?;
        let y = opt_input_on(ctx, "y", &r)?;
        let (xs, xc) = (x.data(), x.channels as usize);
        let ys = y.as_ref().map(|f| (f.data(), f.channels as usize));
        let w = r.w as usize;
        par::for_rows_mut(&mut out, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                let i = start + k;
                let u = unit_of(xs[i * xc], xr.0, xr.1);
                let v = ys.map_or(0.0, |(d, c)| unit_of(d[i * c], yr.0, yr.1));
                px.copy_from_slice(&table.sample(u, v));
            }
        });
        ctx.cancelled()?;
        ctx.set("color", out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(if cfg!(debug_assertions) { 200.0 } else { 100.0 }),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use terrane_color::Gradient;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::io::image_out::write_png_rgba8;
    use terrane_core::params::{GradientStop as PStop, GradientValue, ParamValue};
    use terrane_core::region::Region;

    fn grad(a: [f32; 4], b: [f32; 4]) -> ParamValue {
        ParamValue::Gradient(GradientValue {
            stops: vec![PStop { pos: 0.0, color: a }, PStop { pos: 1.0, color: b }],
        })
    }

    fn manual_params() -> Params {
        Params::defaults(PARAMS)
            .with("bottom", grad([0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]))
            .with("top", grad([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]))
            .with("x_range", ParamValue::Enum("manual".into()))
            .with("y_range", ParamValue::Enum("manual".into()))
            .with("x_low", ParamValue::Float(0.0))
            .with("x_high", ParamValue::Float(10.0))
            .with("y_low", ParamValue::Float(0.0))
            .with("y_high", ParamValue::Float(10.0))
    }

    #[test]
    fn gradient_table_corners_and_bilinear_sampling() {
        let b = Gradient::two(Rgba::BLACK, Rgba::rgb(1.0, 0.0, 0.0));
        let t = Gradient::two(Rgba::rgb(0.0, 0.0, 1.0), Rgba::WHITE);
        let tab = LookupTable::from_gradients(&b, &t);
        let near = |a: [f32; 4], c: Rgba| {
            (a[0] - c.r).abs() < 1e-4 && (a[1] - c.g).abs() < 1e-4 && (a[2] - c.b).abs() < 1e-4
        };
        assert!(near(tab.sample(0.0, 0.0), Rgba::BLACK));
        assert!(near(tab.sample(1.0, 0.0), Rgba::rgb(1.0, 0.0, 0.0)));
        assert!(near(tab.sample(0.0, 1.0), Rgba::rgb(0.0, 0.0, 1.0)));
        assert!(near(tab.sample(1.0, 1.0), Rgba::WHITE));
        assert!(near(tab.sample(f32::NAN, -3.0), Rgba::BLACK));
        // halfway between two entries is their mean
        let (e0, e1) = (tab.entry(10, 20), tab.entry(11, 20));
        let m = tab.sample(10.5 / 255.0, 20.0 / 255.0);
        for k in 0..4 {
            assert!((m[k] - 0.5 * (e0[k] + e1[k])).abs() < 1e-5);
        }
        // the middle row is the Oklab mix of the two ends
        let mid = tab.entry(0, 128);
        let want = Rgba::from_oklab(
            Rgba::BLACK
                .to_oklab()
                .lerp(Rgba::rgb(0.0, 0.0, 1.0).to_oklab(), 128.0 / 255.0),
            1.0,
        )
        .clamped();
        assert!((mid[2] - want.b).abs() < 1e-5 && mid[3] == 1.0);
    }

    #[test]
    fn node_maps_x_and_y() {
        let r = Region::on_grid(1.0, 0, 0, 11, 11);
        let x = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32);
        let y = Field::from_fn(FieldKind::Scalar, r, |_, y, _| y as f32);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&manual_params())
            .unwrap()
            .input("x", x.clone())
            .input("y", y);
        b.run(&LookupMap).unwrap();
        let o = b.output_field("color").unwrap();
        assert!((o.get(10, 0, 0).unwrap() - 1.0).abs() < 1e-4); // red bottom-right
        assert!(o.get(10, 0, 2).unwrap().abs() < 1e-4);
        assert!((o.get(0, 10, 2).unwrap() - 1.0).abs() < 1e-4); // blue top-left
        assert!((o.get(10, 10, 1).unwrap() - 1.0).abs() < 1e-4); // white top-right
        // without y: the bottom row
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&manual_params())
            .unwrap()
            .input("x", x);
        b.run(&LookupMap).unwrap();
        let o = b.output_field("color").unwrap();
        assert!((o.get(10, 10, 0).unwrap() - 1.0).abs() < 1e-4);
        assert!(o.get(10, 10, 2).unwrap().abs() < 1e-4);
    }

    #[test]
    fn image_source_reads_a_file_and_falls_back_without_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lut.png");
        // 2 x 2: top row green, bottom row red
        let data = [
            0u8, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ];
        let mut bytes = Vec::new();
        write_png_rgba8(&mut bytes, 2, 2, &data).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let p = manual_params()
            .with("source", ParamValue::Enum("image".into()))
            .with("file", ParamValue::FilePath(path.to_string_lossy().into()));
        let (tab, fb) = table_of(&p).unwrap();
        assert!(!fb);
        assert!((tab.sample(0.5, 0.0)[0] - 1.0).abs() < 1e-5);
        assert!((tab.sample(0.5, 1.0)[1] - 1.0).abs() < 1e-5);
        let none = manual_params().with("source", ParamValue::Enum("image".into()));
        let (_, fb) = table_of(&none).unwrap();
        assert!(fb);
        let bad = none.with("file", ParamValue::FilePath("/nonexistent/q.png".into()));
        assert!(matches!(table_of(&bad), Err(NodeError::Io(_))));
    }
}
