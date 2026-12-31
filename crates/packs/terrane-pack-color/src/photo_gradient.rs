//! `color.photo_gradient`: a photo or bitmap to a gradient and a lookup (plan 3.17). Pointwise.
//!
//! The colours come from the `image` input when it is connected (read whole-world at the
//! context resolution, `ctx.coarse`, so every tile extracts the same colours; it is averaged to
//! a 128 x 128 grid first, so the colours do not depend on the request resolution), else from
//! the Image file. At most [`MAX_SAMPLES`] pixels are used (a fixed stride over the image), and
//! pixels with alpha below 0.5 are skipped. Method **Clusters** is k-means++ in Oklab (seeded,
//! deterministic); **Lightness steps** takes the mean colour of equal-count lightness bands.
//! The colours, darkest first, make a gradient (terrane-color `extract_palette`).
//!
//! The output maps `value` through that gradient like Palette Map's Gradient mode (the same
//! 1024-entry table and range options). Without an image the gradient is black to white, with a
//! notice.
//!
//! Actions: **Make palette** returns the extracted palette; **Make lookup** writes the image
//! resized to 256 x 256 as `photo-lookup.png` into the chosen folder, ready for Lookup Map's
//! Image file.

use crate::common::{
    FRESH_WATER, RANGE_OPTIONS, RangeMode, SALT_WATER, WATER_DEPTH, color_field, fresh_water_color,
    full_depth, input_on, manual, number, paint_water, salt_water_color, unit_of,
};
use crate::image::{Image, load};
use crate::lookup_map::{IMAGE_FILTERS, TABLE};
use crate::lut::ColorLut;
use terrane_color::kmeans::{ExtractMethod, KMeansOpts, extract_palette};
use terrane_color::oklab::{linear_to_oklab, srgb_encode};
use terrane_color::{Gradient, Oklab, Palette, Rgba};
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::io::common::write_file_atomic;
use terrane_core::io::image_out::write_png_rgba8;
use terrane_core::node::{ActionResult, ConformanceCfg, Node};
use terrane_core::ops::par;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::{
    ActionNeeds, ActionSpec, Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};

/// Most pixels the extraction reads.
pub const MAX_SAMPLES: usize = 16_384;
/// Lloyd iterations of the clusters.
pub const ITERATIONS: u32 = 24;
/// File name of Make lookup.
pub const LOOKUP_FILE: &str = "photo-lookup.png";

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("file", "Image", ParamKind::FilePath { filters: IMAGE_FILTERS })
        .help("A photo or bitmap to take the colours from. A connected Image input is used instead."),
    ParamSpec::new(
        "method",
        "Method",
        ParamKind::Enum {
            options: &[("kmeans", "Clusters"), ("quantiles", "Lightness steps")],
            default: "kmeans",
        },
    )
    .help("Clusters finds the main colours. Lightness steps averages bands from dark to light."),
    ParamSpec::new(
        "count",
        "Colors",
        ParamKind::Int {
            min: 2,
            max: 16,
            default: 6,
        },
    )
    .help("How many colours the gradient gets."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .help("Change it for another start of the clusters.")
        .visible_when(Cond::Is {
            param: "method",
            value: CondValue::Enum("kmeans"),
        }),
    ParamSpec::new(
        "range",
        "Range",
        ParamKind::Enum {
            options: RANGE_OPTIONS,
            default: "auto",
        },
    )
    .help("Which values map to the two ends of the gradient. Auto uses the lowest and highest value of the whole world."),
    number("low", "Low", (-1e6, 1e6), (0.0, 1000.0), 0.0, Unit::None)
        .help("The value at the dark end.")
        .visible_when(manual("range")),
    number("high", "High", (-1e6, 1e6), (1000.0, 4096.0), 4096.0, Unit::None)
        .help("The value at the light end.")
        .visible_when(manual("range")),
    salt_water_color(),
    fresh_water_color(),
    full_depth("Full depth").group("Water").help(
        "At this depth the water has its darkest color. It works when Water depth has a wire.",
    ),
];

const INPUTS_512: ActionNeeds = ActionNeeds {
    inputs_res: Some(512),
    viewport: false,
    out_dir: false,
};

static ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        id: "make_palette",
        label: "Make palette",
        help: "Save the colours taken from the image as a new palette.",
        needs: INPUTS_512,
    },
    ActionSpec {
        id: "make_lookup",
        label: "Make lookup",
        help: "Write the image as a 256 x 256 lookup for Lookup Map.",
        needs: ActionNeeds {
            inputs_res: Some(512),
            viewport: false,
            out_dir: true,
        },
    },
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Takes the main colours of a photo or bitmap, from dark to light, and uses them as a \
           gradient to colour a map.",
    params: PARAMS,
    actions: ACTIONS,
    inputs: &[
        InputSpec::new("value", "Value", PortKind::Scalar).combine(Combine::Choose),
        InputSpec::new("image", "Image", PortKind::Color)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new(SALT_WATER, "Salt water", PortKind::Mask).optional(),
        InputSpec::new(FRESH_WATER, "Fresh water", PortKind::Mask).optional(),
        InputSpec::new(WATER_DEPTH, "Water depth", PortKind::Scalar)
            .optional()
            .combine(Combine::Max),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Pointwise,
    primary: Some(("image", "color")),
    context_inputs: &["value", "image"],
    cost: NodeCost {
        ns_per_px: 31.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("color.photo_gradient", "Photo Gradient", "color")
};

/// The extraction settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extract {
    pub method: ExtractMethod,
}

impl Extract {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let k = p.int("count")?.clamp(2, 16) as usize;
        let method = match p.choice("method")? {
            "quantiles" => ExtractMethod::Quantiles(k),
            _ => ExtractMethod::KMeans(KMeansOpts {
                k,
                seed: p.seed("seed")?,
                max_iter: ITERATIONS,
                max_samples: MAX_SAMPLES,
            }),
        };
        Ok(Self { method })
    }

    /// The palette of `samples` (`None` when there are none).
    pub fn palette(&self, samples: &[Oklab]) -> Result<Option<Palette>, NodeError> {
        if samples.is_empty() {
            return Ok(None);
        }
        extract_palette(
            "user.photo-gradient",
            "Photo Gradient",
            samples,
            self.method,
        )
        .map(Some)
        .map_err(|e| NodeError::Failed(e.to_string()))
    }
}

/// Oklab samples of RGBA pixels: a fixed stride to at most [`MAX_SAMPLES`], alpha >= 0.5,
/// finite only.
pub fn samples_of<'a>(px: impl ExactSizeIterator<Item = &'a [f32]>) -> Vec<Oklab> {
    let n = px.len();
    let step = n.div_ceil(MAX_SAMPLES).max(1);
    px.step_by(step)
        .filter(|p| p.len() >= 4 && p[3] >= 0.5 && p[..3].iter().all(|v| v.is_finite()))
        .map(|p| linear_to_oklab([p[0].max(0.0), p[1].max(0.0), p[2].max(0.0)]))
        .collect()
}

/// Side of the grid a connected image is averaged to before the colours are taken, so the
/// colours do not depend on the request resolution (128 x 128 = [`MAX_SAMPLES`]).
pub const SAMPLE_GRID: u32 = 128;

/// Samples of a colour field: the field averaged to [`SAMPLE_GRID`] x [`SAMPLE_GRID`] first.
pub fn field_samples(f: &Field) -> Vec<Oklab> {
    if f.channels < 4 || f.region.w == 0 || f.region.h == 0 {
        return Vec::new();
    }
    image_samples(&field_image(f).resized(SAMPLE_GRID, SAMPLE_GRID))
}

/// Samples of an image.
pub fn image_samples(img: &Image) -> Vec<Oklab> {
    samples_of(img.px.iter().map(|p| p.as_slice()))
}

/// A colour field as an image (north row first).
pub fn field_image(f: &Field) -> Image {
    let ch = f.channels as usize;
    Image::from_fn(f.region.w, f.region.h, |x, y| {
        let i = f.index(x, f.region.h - 1 - y);
        let s = &f.data()[i..i + ch];
        if ch >= 4 {
            [s[0], s[1], s[2], s[3]]
        } else {
            [s[0], s[0], s[0], 1.0]
        }
    })
}

/// PNG bytes (8-bit sRGB RGBA) of the 256 x 256 lookup of `img`.
pub fn lookup_png(img: &Image) -> Result<Vec<u8>, NodeError> {
    let s = img.resized(TABLE, TABLE);
    let q = |v: f32| (srgb_encode(v.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
    let data: Vec<u8> =
        s.px.iter()
            .flat_map(|p| {
                [
                    q(p[0]),
                    q(p[1]),
                    q(p[2]),
                    (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                ]
            })
            .collect();
    let mut bytes = Vec::new();
    write_png_rgba8(&mut bytes, TABLE, TABLE, &data)?;
    Ok(bytes)
}

/// The Photo Gradient node.
pub struct PhotoGradient;

impl PhotoGradient {
    /// The source image of an action: the evaluated `image` input, else the file.
    fn action_image(ctx: &ActionCtx) -> Result<Option<Image>, NodeError> {
        match ctx.field("image") {
            Some(f) => Ok(Some(field_image(f))),
            None => load(ctx.p().file_path("file")?),
        }
    }
}

impl Node for PhotoGradient {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let ex = Extract::from_params(ctx.p())?;
        let samples = if ctx.field("image").is_some() {
            match ctx.coarse("image") {
                Some(c) => field_samples(c),
                None => {
                    ctx.warn("no whole-world image: colours taken from this region only".into());
                    ctx.field("image").map(field_samples).unwrap_or_default()
                }
            }
        } else {
            match load(ctx.p().file_path("file")?)? {
                Some(img) => image_samples(&img),
                None => Vec::new(),
            }
        };
        ctx.cancelled()?;
        let grad = match ex.palette(&samples)? {
            Some(p) => p.gradient,
            None => {
                ctx.warn("no image (or no opaque pixels): using black to white".into());
                Gradient::two(Rgba::BLACK, Rgba::WHITE)
            }
        };
        ctx.cancelled()?;
        let (lo, hi) =
            RangeMode::from_params(ctx.p(), "range", "low", "high")?.resolve(ctx, "value");
        let lut = ColorLut::new(&grad);
        let mut out = color_field(r);
        let v = input_on(ctx, "value", &r)?;
        let (src, ch) = (v.data(), v.channels as usize);
        let w = r.w as usize;
        par::for_rows_mut(&mut out, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                px.copy_from_slice(&lut.sample(unit_of(src[(start + k) * ch], lo, hi)));
            }
        });
        ctx.cancelled()?;
        paint_water(ctx, &r, &mut out)?;
        ctx.set("color", out);
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            "make_palette" => {
                let ex = Extract::from_params(ctx.p())?;
                let img = Self::action_image(ctx)?
                    .ok_or_else(|| NodeError::bad_param("file", "choose an image first"))?;
                let pal = ex
                    .palette(&image_samples(&img))?
                    .ok_or_else(|| NodeError::Failed("the image has no opaque pixels".into()))?;
                Ok(ActionResult::Palette(pal))
            }
            "make_lookup" => {
                let dir = ctx
                    .out_dir
                    .clone()
                    .ok_or_else(|| NodeError::Contract("Make lookup needs a folder".into()))?;
                let img = Self::action_image(ctx)?
                    .ok_or_else(|| NodeError::bad_param("file", "choose an image first"))?;
                let path = dir.join(LOOKUP_FILE);
                write_file_atomic(&path, &lookup_png(&img)?)?;
                Ok(ActionResult::FileWritten(path))
            }
            other => Err(NodeError::Contract(format!("unknown action `{other}`"))),
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // the extraction (up to 16,384 samples, 24 iterations) runs per tile
            max_ns_per_px: Some(if cfg!(debug_assertions) { 250.0 } else { 100.0 }),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use crate::lookup_map::table_of;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    /// A striped image: dark green, mid brown, light grey bands.
    fn stripes(r: Region) -> Field {
        Field::from_fn(FieldKind::Color, r, |x, _, c| {
            let band = [
                [0.02, 0.08, 0.02, 1.0],
                [0.2, 0.1, 0.04, 1.0],
                [0.7, 0.7, 0.72, 1.0],
            ];
            band[(x as usize * 3 / r.w as usize).min(2)][c as usize]
        })
    }

    fn params(method: &str) -> Params {
        Params::defaults(PARAMS)
            .with("method", ParamValue::Enum(method.into()))
            .with("count", ParamValue::Int(3))
            .with("range", ParamValue::Enum("manual".into()))
            .with("low", ParamValue::Float(0.0))
            .with("high", ParamValue::Float(1.0))
    }

    fn run(p: &Params, coarse_image: Field, r: Region) -> MemBackend {
        let v = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32 / (r.w - 1) as f32);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("value", v)
            .input(
                "image",
                coarse_image
                    .crop(&r)
                    .unwrap_or_else(|_| coarse_image.clone()),
            )
            .coarse_input("image", coarse_image);
        b.run(&PhotoGradient).unwrap();
        b
    }

    #[test]
    fn extraction_finds_the_bands_darkest_first_and_is_deterministic() {
        // DoD: Photo Gradient deterministic.
        let world = Region::on_grid(8.0, 0, 0, 96, 32);
        let img = stripes(world);
        for m in ["kmeans", "quantiles"] {
            let p = params(m);
            let a = run(&p, img.clone(), world);
            let b = run(&p, img.clone(), world);
            let (oa, ob) = (
                a.output_field("color").unwrap(),
                b.output_field("color").unwrap(),
            );
            assert!(oa.bits_eq(ob), "{m}");
            // dark green at the left, light grey at the right
            assert!(
                (oa.get(0, 0, 1).unwrap() - 0.08).abs() < 0.01,
                "{m}: {:?}",
                oa.get(0, 0, 1)
            );
            assert!((oa.get(95, 0, 0).unwrap() - 0.7).abs() < 0.01, "{m}");
            assert!(a.warnings().is_empty());
        }
    }

    #[test]
    fn every_tile_uses_the_whole_world_colours() {
        let world = Region::on_grid(8.0, 0, 0, 96, 32);
        let img = stripes(world);
        let p = params("kmeans");
        let v = Field::from_fn(FieldKind::Scalar, world, |x, _, _| x as f32 / 95.0);
        let whole = run(&p, img.clone(), world)
            .output_field("color")
            .unwrap()
            .clone();
        let t = Region::on_grid(8.0, 5, 3, 20, 11);
        let mut b = MemBackend::new(&SPEC, t)
            .with_params(&p)
            .unwrap()
            .input("value", v.crop(&t).unwrap())
            .input("image", img.crop(&t).unwrap())
            .coarse_input("image", img);
        b.run(&PhotoGradient).unwrap();
        assert!(
            b.output_field("color")
                .unwrap()
                .bits_eq(&whole.crop(&t).unwrap())
        );
    }

    #[test]
    fn no_image_is_black_to_white_with_a_notice() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let v = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32 / 2.0);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params("kmeans"))
            .unwrap()
            .input("value", v);
        b.run(&PhotoGradient).unwrap();
        let o = b.output_field("color").unwrap();
        assert_eq!(o.get(0, 0, 0), Some(0.0));
        assert!((o.get(2, 0, 0).unwrap() - 1.0).abs() < 1e-4);
        assert_eq!(b.warnings().len(), 1);
        let bad = params("kmeans").with("file", ParamValue::FilePath("/nonexistent/p.jpg".into()));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&bad)
            .unwrap()
            .input("value", Field::new(FieldKind::Scalar, r));
        assert!(matches!(b.run(&PhotoGradient), Err(NodeError::Io(_))));
    }

    #[test]
    fn samples_are_strided_and_skip_transparent_pixels() {
        let px: Vec<[f32; 4]> = (0..40_000)
            .map(|i| [0.5, 0.5, 0.5, if i % 2 == 0 { 1.0 } else { 0.0 }])
            .collect();
        let s = samples_of(px.iter().map(|p| p.as_slice()));
        // stride 3 over 40,000 pixels: 13,334 visited, every other one opaque
        assert_eq!(s.len(), 6667);
        assert!(
            field_samples(&Field::new(
                FieldKind::Height,
                Region::on_grid(1.0, 0, 0, 2, 2)
            ))
            .is_empty()
        );
    }

    #[test]
    fn actions_make_a_palette_and_a_lookup_file() {
        let world = Region::on_grid(8.0, 0, 0, 96, 32);
        let img = stripes(world);
        let p = params("kmeans");
        let mut b = MemBackend::new(&SPEC, world)
            .with_params(&p)
            .unwrap()
            .input("image", img.clone());
        let pal = match b
            .run_action(&PhotoGradient, "make_palette", ViewInfo::default(), None)
            .unwrap()
        {
            ActionResult::Palette(p) => p,
            o => panic!("{o:?}"),
        };
        assert_eq!(pal.swatches.len(), 3);
        let dir = tempfile::tempdir().unwrap();
        let path = match b
            .run_action(
                &PhotoGradient,
                "make_lookup",
                ViewInfo::default(),
                Some(dir.path().into()),
            )
            .unwrap()
        {
            ActionResult::FileWritten(p) => p,
            o => panic!("{o:?}"),
        };
        assert_eq!(path, dir.path().join(LOOKUP_FILE));
        // Lookup Map reads it back: left is dark green, right light grey
        let lp = Params::defaults(crate::lookup_map::SPEC.params)
            .with("source", ParamValue::Enum("image".into()))
            .with("file", ParamValue::FilePath(path.to_string_lossy().into()));
        let (tab, _) = table_of(&lp).unwrap();
        assert!((tab.sample(0.0, 0.5)[1] - 0.08).abs() < 0.01);
        assert!((tab.sample(1.0, 0.5)[0] - 0.7).abs() < 0.01);
        // no folder, no image
        assert!(
            b.run_action(&PhotoGradient, "make_lookup", ViewInfo::default(), None)
                .is_err()
        );
        let mut none = MemBackend::new(&SPEC, world).with_params(&p).unwrap();
        assert!(
            none.run_action(&PhotoGradient, "make_palette", ViewInfo::default(), None)
                .is_err()
        );
    }
}
