//! `carto.map_sheet`: Map Sheet, cartography in one node (plan 3.19).
//!
//! Inputs: `height` (required), `tint` (a colour that replaces the style's elevation tint) and
//! `water` (a mask shown as water). Output: `color`. The raster sheet is described in
//! [`crate::render`], the label placement and the sheet unit in [`crate::sheet`], the styles in
//! [`crate::style`]. Halo: one pixel on `height` and `water`; the labels read the whole-world
//! context field of `height` (`context_inputs`), so tiles equal the whole bit for bit.
//!
//! Action **Export SVG** (`export_svg`): evaluates the inputs at [`SVG_INPUT_RES`] pixels
//! across and writes `map-sheet.svg` into the chosen folder ([`crate::svg`]); also
//! `terrane eval <project> --action <node>:export_svg --out DIR`.
//!
//! Sizes are "detail" (pixels of a 1,024 px sheet, so thin lines and text do not average
//! away): the node is exempt from the resolution coherence rule.

use crate::render::{self, Inputs};
use crate::sheet::{FieldSampler, Settings, Sheet, furniture, place_labels};
use crate::style::STYLE_OPTIONS;
use crate::svg::{SVG_FILE, export_svg};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::node::{ActionResult, ConformanceCfg, Node};
use terrane_core::ops::gradient;
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::spec::{
    ActionNeeds, ActionSpec, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};

/// Resolution (pixels across the world) of the inputs of the SVG export.
pub const SVG_INPUT_RES: u32 = 2048;
/// Id of the SVG action.
pub const EXPORT_SVG: &str = "export_svg";

const fn num(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

const fn flag(id: &'static str, label: &'static str, default: bool) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Bool { default })
}

pub static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "style",
        "Style",
        ParamKind::Enum {
            options: STYLE_OPTIONS,
            default: "topographic",
        },
    )
    .ui(UiHint::Dropdown)
    .group("Style")
    .help("The look of the map: Topographic (soft tints, brown contours), Hypsometric (bands of colour by height), Ink (black on white), Nautical (sea depths), Blueprint (white on blue)."),
    num("interval", "Contour Interval", (0.1, 10_000.0), (10.0, 200.0), 50.0, Unit::Metres)
        .group("Contours")
        .help("Height between two contour lines, in metres."),
    ParamSpec::new("index_every", "Index Every", ParamKind::Int { min: 0, max: 20, default: 5 })
        .group("Contours")
        .help("Every n-th contour is a thicker index contour with height labels. 0 means no index contours."),
    flag("contours", "Contours", true)
        .group("Contours")
        .help("Draws contour lines."),
    num("line_width", "Line Width", (0.1, 8.0), (0.5, 2.0), 1.0, Unit::Pixels)
        .group("Contours")
        .help("Width of contour lines, in pixels of a 1024 px map. Bigger maps get wider lines."),
    num("hillshade", "Hillshade", (0.0, 1.0), (0.0, 1.0), 0.6, Unit::None)
        .group("Relief")
        .help("How strongly slopes are shaded. 0 is a flat map."),
    num("exaggeration", "Exaggeration", (0.1, 20.0), (0.5, 5.0), 2.0, Unit::None)
        .group("Relief")
        .help("Makes slopes look steeper in the shading."),
    ParamSpec::new("light_azimuth", "Light From", ParamKind::Angle { default: 315.0 })
        .group("Relief")
        .help("Direction the main light comes from, in degrees clockwise from north. Two softer lights come from 60 degrees to each side."),
    flag("sea", "Sea", true)
        .group("Water")
        .help("Ground below sea level is sea, coloured by depth, with a coastline."),
    flag("labels", "Labels", true)
        .group("Labels")
        .help("Writes heights on the index contours."),
    num("label_size", "Text Size", (2.0, 64.0), (6.0, 20.0), 11.0, Unit::Pixels)
        .group("Labels")
        .help("Height of the text, in pixels of a 1024 px map."),
    num("label_spacing", "Label Spacing", (40.0, 2048.0), (120.0, 500.0), 220.0, Unit::Pixels)
        .group("Labels")
        .help("About how far apart labels are, in pixels of a 1024 px map. At most one label per square of this size."),
    flag("grid", "Grid", false)
        .group("Sheet")
        .help("Draws grid lines."),
    num("grid_spacing", "Grid Spacing", (0.0, 1e7), (0.0, 5000.0), 0.0, Unit::Metres)
        .group("Sheet")
        .help("Distance between grid lines, in metres. 0 picks a round number."),
    flag("scale_bar", "Scale Bar", true)
        .group("Sheet")
        .help("Draws a scale bar in the lower left corner."),
    flag("north_arrow", "North Arrow", true)
        .group("Sheet")
        .help("Draws a north arrow in the upper right corner."),
    ParamSpec::new("svg_size", "SVG Size", ParamKind::Int { min: 256, max: 8192, default: 2048 })
        .group("Export")
        .help("Size of the longer side of the exported SVG, in pixels."),
    num("simplify", "Simplify", (0.0, 4.0), (0.0, 2.0), 0.5, Unit::Pixels)
        .group("Export")
        .help("Lines in the SVG may leave out points that are closer than this to the line, in SVG pixels. Smaller files; 0 keeps every point."),
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: EXPORT_SVG,
    label: "Export SVG",
    help: "Writes the map as an SVG file (vector contours, labels, scale bar) into a folder you choose.",
    needs: ActionNeeds {
        inputs_res: Some(SVG_INPUT_RES),
        viewport: false,
        out_dir: true,
    },
}];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Turns a height map into a finished map: elevation colours, hillshade, contour lines with height labels, water, grid, scale bar and north arrow. Pick one of five styles. Export SVG writes the map as vector lines.",
    tags: &[],
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("tint", "Colour", PortKind::Color).optional(),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    actions: ACTIONS,
    locality: Locality::Halo,
    primary: Some(("tint", "color")),
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 90.0,
        mem_layers: 6,
    },
    detail: true,
    ..NodeSpec::new("carto.map_sheet", "Map Sheet", "carto")
};

/// The Map Sheet node.
pub struct MapSheet;

/// The request's cancel flag as a closure.
fn cancel_fn(flag: Option<Arc<AtomicBool>>) -> impl Fn() -> bool + Sync {
    move || flag.as_ref().is_some_and(|f| f.load(Ordering::Relaxed))
}

impl Node for MapSheet {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        match input {
            "height" | "water" => gradient::HALO_PX as f64 * px,
            _ => 0.0,
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(400.0),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::read(ctx.p())?;
        let sheet = Sheet::new(ctx.world());
        let height = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        // Labels from the whole-world field (the same in every tile); without one, from the
        // input itself.
        let area = r.rect();
        let labels = match ctx.coarse("height") {
            Some(c) => place_labels(&FieldSampler::new(c), &s, &sheet, ctx.seed(), area),
            None => place_labels(&FieldSampler::new(height), &s, &sheet, ctx.seed(), area),
        };
        let furn = furniture(&s, &sheet);
        let cancel = cancel_fn(ctx.cancel_handle());
        let inputs = Inputs {
            height,
            tint: ctx.field("tint"),
            water: ctx.field("water"),
        };
        let out = render::render(r, &s, &sheet, &inputs, &labels, &furn, &cancel)?;
        ctx.cancelled()?;
        ctx.stat("labels", labels.len() as f64);
        ctx.set("color", out);
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        ctx.cancelled()?;
        if id != EXPORT_SVG {
            return Err(NodeError::Contract(format!("unknown action `{id}`")));
        }
        let dir = ctx
            .out_dir
            .clone()
            .ok_or_else(|| NodeError::Failed("no output folder chosen".into()))?;
        let s = Settings::read(ctx.p())?;
        let sheet = Sheet::new(ctx.world());
        let height: Field = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?
            .clone();
        let water = ctx.field("water").cloned();
        let cancel = cancel_fn(ctx.cancel_handle());
        let (text, stats) = export_svg(&height, water.as_ref(), &s, &sheet, ctx.seed(), &cancel)?;
        ctx.cancelled()?;
        ctx.stat("contours", stats.contours as f64);
        ctx.stat("labels", stats.labels as f64);
        let path = dir.join(SVG_FILE);
        std::fs::write(&path, text)
            .map_err(|e| NodeError::Io(format!("{}: {e}", path.display())))?;
        Ok(ActionResult::FileWritten(path))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;
    use terrane_core::world::WorldInfo;

    /// A cone on the default world (16,384 m): 3,000 m at the centre, falling 0.4 m per metre.
    pub fn cone(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let (dx, dy) = (p.x - 8192.0, p.y - 8192.0);
            (3000.0 - 0.4 * (dx * dx + dy * dy).sqrt()) as f32
        })
    }

    fn params(set: &[(&str, ParamValue)]) -> Params {
        let mut p = Params::defaults(PARAMS);
        for (k, v) in set {
            p.set(*k, v.clone());
        }
        p
    }

    fn run(p: &Params, r: Region, coarse: Option<Field>) -> Field {
        let h = cone(r.expand_px(1));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        if let Some(c) = coarse {
            b = b.coarse_input("height", c);
        }
        b.run(&MapSheet).unwrap();
        b.output_field("color").unwrap().as_ref().clone()
    }

    #[test]
    fn every_style_renders_finite_colour() {
        let w = WorldInfo::default();
        let r = w.grid_region(128);
        for (id, _) in STYLE_OPTIONS {
            let out = run(
                &params(&[("style", ParamValue::Enum((*id).into()))]),
                r,
                None,
            );
            assert!(out.all_finite());
            assert_eq!(out.channels, 4);
            for c in 0..4 {
                let (lo, hi) = out.min_max(c).unwrap();
                assert!(lo >= 0.0 && hi <= 1.0, "{id} {c}: {lo}..{hi}");
            }
            // Not flat: contours and shading vary the colour.
            let (lo, hi) = out.min_max(1).unwrap();
            assert!(hi - lo > 0.1, "{id}: {lo}..{hi}");
        }
    }

    /// Raster contours are tile-invariant: 3 x 3 tiles at odd offsets equal the whole, with the
    /// labels from the same context field.
    #[test]
    fn raster_contours_and_labels_are_tile_invariant() {
        let w = WorldInfo::default();
        let g = w.grid_region(512);
        let coarse = cone(g);
        let [gx, gy] = g.world_px();
        let whole_r = Region::on_grid(g.px, gx + 101, gy + 77, 300, 260);
        let p = params(&[("grid", ParamValue::Bool(true))]);
        let whole = run(&p, whole_r, Some(coarse.clone()));
        let mut tiled = Field::with_channels(FieldKind::Color, whole_r, 4);
        let (xs, ys) = ([0u32, 97, 211, 300], [0u32, 61, 190, 260]);
        for j in 0..3 {
            for i in 0..3 {
                let t = Region::on_grid(
                    g.px,
                    gx + 101 + xs[i] as i64,
                    gy + 77 + ys[j] as i64,
                    xs[i + 1] - xs[i],
                    ys[j + 1] - ys[j],
                );
                tiled.paste(&run(&p, t, Some(coarse.clone()))).unwrap();
            }
        }
        assert!(whole.bits_eq(&tiled), "tiles differ from the whole");
    }

    #[test]
    fn contours_darken_pixels_on_the_level() {
        // Ink style, no shading: a pixel on the 2,000 m contour is dark, one between is white.
        let w = WorldInfo::default();
        let r = w.grid_region(1024);
        let p = params(&[
            ("style", ParamValue::Enum("ink".into())),
            ("hillshade", ParamValue::Float(0.0)),
            ("labels", ParamValue::Bool(false)),
            ("scale_bar", ParamValue::Bool(false)),
            ("north_arrow", ParamValue::Bool(false)),
        ]);
        let out = run(&p, r, None);
        // Pixel size 16 m; the 2,000 m contour is at r = 2,500 m from the centre (8192, 8192).
        let y = 512u32;
        let col = |x: u32| out.get(x, y, 0).unwrap();
        // Find the darkest pixel along the row east of the centre between r 2,400 and 2,600.
        let (mut best, mut bx) = (1.0f32, 0);
        for x in 512 + 150..512 + 163 {
            if col(x) < best {
                best = col(x);
                bx = x;
            }
        }
        let rpx = r.pixel_center(bx as i64, y as i64).x - 8192.0;
        assert!(best < 0.2, "contour pixel {best} at r {rpx}");
        assert!((rpx - 2500.0).abs() < 24.0, "{rpx}");
        // Halfway between two contours (r = 2,562.5 m: 1,975 m) is paper.
        let mid = ((8192.0 + 2562.5) / 16.0) as u32;
        assert!(col(mid) > 0.95, "{}", col(mid));
    }

    #[test]
    fn wired_colour_and_water_change_the_map() {
        let w = WorldInfo::default();
        let r = w.grid_region(64);
        let p = params(&[
            ("hillshade", ParamValue::Float(0.0)),
            ("contours", ParamValue::Bool(false)),
            ("labels", ParamValue::Bool(false)),
            ("sea", ParamValue::Bool(false)),
        ]);
        let h = cone(r.expand_px(1));
        let red = Field::from_fn(FieldKind::Color, r, |_, _, c| {
            if c == 0 || c == 3 { 1.0 } else { 0.0 }
        });
        let water = Field::filled(FieldKind::Mask, r.expand_px(1), 1.0);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h.clone())
            .input("tint", red);
        b.run(&MapSheet).unwrap();
        let o = b.output_field("color").unwrap();
        let i = o.index(32, 32);
        assert_eq!(&o.data()[i..i + 4], &[1.0, 0.0, 0.0, 1.0]);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h)
            .input("water", water);
        b.run(&MapSheet).unwrap();
        let o = b.output_field("color").unwrap();
        let st = crate::style::Style::by_id("topographic").unwrap();
        let i = o.index(32, 32);
        for k in 0..3 {
            assert!((o.data()[i + k] - st.water[k]).abs() < 1e-6);
        }
    }

    #[test]
    fn sea_below_sea_level() {
        let w = WorldInfo {
            height_range: (-1000.0, 3000.0),
            ..WorldInfo::default()
        };
        let r = w.grid_region(64);
        let h = Field::filled(FieldKind::Height, r.expand_px(1), -500.0);
        let p = params(&[("style", ParamValue::Enum("nautical".into()))]);
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w)
            .with_params(&p)
            .unwrap()
            .input("height", h);
        b.run(&MapSheet).unwrap();
        let o = b.output_field("color").unwrap();
        let st = crate::style::Style::by_id("nautical").unwrap();
        let want = st.sea.sample(0.5);
        let i = o.index(32, 32);
        assert!((o.data()[i] - want.r).abs() < 1e-5 && (o.data()[i + 2] - want.b).abs() < 1e-5);
    }

    /// Definition of done: the action writes a well-formed SVG with closed cone contours.
    #[test]
    fn export_svg_writes_a_well_formed_file() {
        let w = WorldInfo::default();
        let r = w.grid_region(512);
        let dir = tempfile::tempdir().unwrap();
        let p = params(&[
            ("grid", ParamValue::Bool(true)),
            ("svg_size", ParamValue::Int(1024)),
        ]);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", cone(r));
        let res = b
            .run_action(
                &MapSheet,
                EXPORT_SVG,
                ViewInfo::default(),
                Some(dir.path().to_path_buf()),
            )
            .unwrap();
        let ActionResult::FileWritten(path) = res else {
            panic!("not FileWritten")
        };
        assert_eq!(path, dir.path().join(SVG_FILE));
        let text = std::fs::read_to_string(&path).unwrap();
        let names = crate::svg::tests::check_xml(&text).unwrap();
        assert_eq!(names[0], "svg");
        assert!(text.contains(r#"width="1024" height="1024""#));
        // The cone reaches 3,000 m at the centre and -1,634 m in the corners; the 65 rings
        // above -277 m (the height at the middle of the edges) are inside the world and closed.
        let paths = text.matches("<path d=").count();
        assert!(paths >= 50, "{paths}");
        let closed = text.matches("Z\"/>").count();
        assert!(closed >= 40, "{closed}");
        assert!(text.contains("<g id=\"labels\""));
        assert!(text.contains(">2000</text>") || text.contains(">1500</text>"));
        assert!(text.contains("<g id=\"furniture\">"));
        assert!(text.contains("2 km") || text.contains("3 km") || text.contains("1 km"));
        // No folder: a clear error, no file.
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", cone(r));
        assert!(
            b.run_action(&MapSheet, EXPORT_SVG, ViewInfo::default(), None)
                .is_err()
        );
        assert!(
            b.run_action(
                &MapSheet,
                "nope",
                ViewInfo::default(),
                Some(dir.path().to_path_buf())
            )
            .is_err()
        );
    }
}
