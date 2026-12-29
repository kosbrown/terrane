//! `carto.value_lines`: Value Lines, a mask of lines (map styles, part B.1).
//!
//! Two sources:
//!
//! - **Value**: iso-lines of the `value` input (contours of a height, depth lines, isotherms).
//!   The distance in pixels from a pixel to the nearest line is the value difference divided by
//!   the value's slope per pixel (Horn gradient, one pixel of halo), as the raster contours of
//!   Map Sheet. Lines fade out where they come closer than three line widths.
//! - **Mask edge**: lines at fixed distances from the edge of the shape: coastlines, outlines
//!   and ripple lines. The shape is the union (the maximum) of every `mask` input at or above
//!   0.5; without a mask it is where `value` is at or above Edge Level (for example Water
//!   Bodies' water type at 1.5: the lakes and the sea, not the streams). The signed
//!   distance to the edge is the exact Euclidean distance of `ops::distance`, then a 3 x 3 mean
//!   (one more pixel of halo) so that the pixel steps of the edge do not show in the lines.
//!   The halo is the reach of the last line, at most [`MAX_EDGE_HALO_PX`] pixels; lines past
//!   that reach are not drawn (the same in every tile).
//!
//! With Source Value, a connected `mask` limits the lines to where it is white.
//!
//! Sizes (Width, Softness, and Interval and First of Mask edge) are "detail" sizes: pixels of a
//! map 1,024 pixels across (the sheet unit of Map Sheet), so lines do not average away when
//! the resolution halves and keep their size relative to the world. The node is exempt from
//! the resolution coherence rule like Map Sheet; the tile and thread rules apply in full.
//!
//! Line profile: coverage `clamp((w / 2 - d) / (1 + s) + 1 / 2, 0, 1)` for a line of width `w`
//! and softness `s` at distance `d` (pixels); with `s = 0` this is the one-pixel soft edge of
//! Map Sheet's lines. Width never goes below [`crate::render::MIN_LINE_PX`].

use crate::render::MIN_LINE_PX;
use crate::sheet::Sheet;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, InputRequest, Node};
use terrane_core::ops::{distance, fmath, gradient, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Largest halo of Source Mask edge, in pixels.
pub const MAX_EDGE_HALO_PX: u32 = 256;
/// Most lines of Source Mask edge.
pub const MAX_EDGE_LINES: i64 = 16;
/// Mask value at the edge of the shape.
pub const EDGE_LEVEL: f32 = 0.5;

/// Options of Source.
pub const SOURCE_OPTIONS: &[(&str, &str)] = &[("value", "Value"), ("mask_edge", "Mask edge")];
/// Options of Side.
pub const SIDE_OPTIONS: &[(&str, &str)] = &[
    ("both", "Both"),
    ("outside", "Outside"),
    ("inside", "Inside"),
];

const MASK_EDGE: Cond = Cond::Is {
    param: "source",
    value: CondValue::Enum("mask_edge"),
};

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

pub static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "source",
        "Source",
        ParamKind::Enum {
            options: SOURCE_OPTIONS,
            default: "value",
        },
    )
    .ui(UiHint::Segmented)
    .help("Value draws lines where the Value input has the same value, like contours. Mask edge draws lines at set distances from the edge of the Mask input, like a coastline and ripple lines."),
    ParamSpec::new(
        "side",
        "Side",
        ParamKind::Enum {
            options: SIDE_OPTIONS,
            default: "both",
        },
    )
    .ui(UiHint::Segmented)
    .visible_when(MASK_EDGE)
    .help("Which side of the mask edge gets lines: Both, Outside (where the mask is black) or Inside (where it is white)."),
    num("interval", "Interval", (0.001, 1e6), (1.0, 200.0), 50.0, Unit::None)
        .help("The distance between two lines. Value: in the unit of the value, for example metres of height. Mask edge: in pixels of a 1024 px map."),
    num("first", "First", (-1e6, 1e6), (0.0, 100.0), 0.0, Unit::None)
        .help("Where the first line is. Value: lines are at First plus a number of intervals. Mask edge: the distance of the first line from the edge, in pixels of a 1024 px map (0 is on the edge)."),
    ParamSpec::new("count", "Count", ParamKind::Int { min: 0, max: 64, default: 0 })
        .help("How many lines, from First on. 0 means no limit for Value and one line for Mask edge. Mask edge draws at most 16 lines."),
    num("width", "Width", (0.1, 32.0), (0.5, 4.0), 1.0, Unit::Pixels)
        .help("Width of the lines, in pixels of a 1024 px map. Bigger maps get wider lines."),
    num("softness", "Softness", (0.0, 32.0), (0.0, 4.0), 0.0, Unit::Pixels)
        .help("Makes the sides of the lines soft over this distance, in pixels of a 1024 px map. 0 gives a crisp line."),
    num("edge_level", "Edge Level", (-1e6, 1e6), (0.0, 4.0), 0.5, Unit::None)
        .visible_when(MASK_EDGE)
        .help("Mask edge without a Mask input: the shape is where the Value input is at or above this level."),
    num("fade", "Fade", (0.0, 1.0), (0.0, 1.0), 0.0, Unit::None)
        .help("Makes each further line fainter. 0 keeps all lines the same; 1 makes the last line disappear. Needs a Count above 1."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Draws lines as a mask: lines of equal value (contours of a height, depth lines) or lines at set distances from the edge of a mask (coastlines, outlines, ripple lines). Use the mask as the mask of a colour layer.",
    tags: &[],
    params: PARAMS,
    inputs: &[
        InputSpec::new("value", "Value", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("mask", "Mask", PortKind::Mask).variadic(),
    ],
    outputs: &[OutputSpec::new("lines", "Lines", PortKind::Mask)],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 4,
    },
    detail: true,
    ..NodeSpec::new("carto.value_lines", "Value Lines", "carto")
};

/// Source of the lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Value,
    MaskEdge,
}

/// Side of the mask edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Both,
    Outside,
    Inside,
}

/// The settings of one evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub source: Source,
    pub side: Side,
    pub interval: f64,
    pub first: f64,
    pub count: i64,
    pub width: f64,
    pub softness: f64,
    pub fade: f64,
    pub edge_level: f64,
}

impl Settings {
    pub fn read(p: &Params) -> Result<Settings, NodeError> {
        let source = match p.choice("source")? {
            "mask_edge" => Source::MaskEdge,
            _ => Source::Value,
        };
        let side = match p.choice("side")? {
            "outside" => Side::Outside,
            "inside" => Side::Inside,
            _ => Side::Both,
        };
        Ok(Settings {
            source,
            side,
            interval: p.float("interval")?.max(1e-3),
            first: p.float("first")?,
            count: p.int("count")?.max(0),
            width: p.float("width")?,
            softness: p.float("softness")?.max(0.0),
            fade: p.float("fade")?.clamp(0.0, 1.0),
            edge_level: p.float("edge_level")?,
        })
    }

    /// The number of lines of Mask edge (0 counts as one).
    pub fn edge_lines(&self) -> i64 {
        self.count.clamp(1, MAX_EDGE_LINES)
    }

    /// Halo in pixels of Mask edge at `px_per_unit` pixels per sheet unit: the reach of the last
    /// line plus its half width and softness, two more pixels, at most [`MAX_EDGE_HALO_PX`].
    pub fn edge_halo_px(&self, px_per_unit: f64) -> u32 {
        let n = self.edge_lines() as f64;
        let reach = self.first.abs() + (n - 1.0) * self.interval + 0.5 * self.width + self.softness;
        let px = reach * px_per_unit + 2.0;
        if px.is_finite() {
            (px.ceil().max(2.0) as u32).min(MAX_EDGE_HALO_PX)
        } else {
            MAX_EDGE_HALO_PX
        }
    }
}

/// Pixels per sheet unit for pixel size `px` in world `w`.
pub fn px_per_unit(w: &WorldInfo, px: f64) -> f64 {
    Sheet::new(w).unit / px
}

/// Coverage of a line of width `w` and softness `s` at distance `d`, all in pixels.
#[inline]
pub fn line_cov(d: f32, w: f32, s: f32) -> f32 {
    ((0.5 * w - d) / (1.0 + s) + 0.5).clamp(0.0, 1.0)
}

/// Strength of line `k` of `n` with `fade` (1 for the first line).
#[inline]
pub fn line_alpha(k: i64, n: i64, fade: f32) -> f32 {
    if n > 1 {
        1.0 - fade * k as f32 / (n - 1) as f32
    } else {
        1.0
    }
}

/// The nearest line to `t` among `first + k * interval` (`k` in `0..n`, or any `k` when `n` is
/// 0): `(k, distance)`, in the unit of `t`.
#[inline]
pub fn nearest_line(t: f64, first: f64, interval: f64, n: i64) -> (i64, f64) {
    let mut k = ((t - first) / interval).round();
    if n > 0 {
        k = k.clamp(0.0, (n - 1) as f64);
    }
    let level = first + k * interval;
    (k as i64, (t - level).abs())
}

/// The Value Lines node.
pub struct ValueLines;

impl Node for ValueLines {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        match input {
            "value" => gradient::HALO_PX as f64 * px,
            _ => 0.0,
        }
    }

    /// Value: one pixel on `value`, none on `mask`. Mask edge: none on `value`, the reach of
    /// the lines (in sheet units, so it needs the world) plus two pixels on `mask`.
    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        let s = match Settings::read(p) {
            Ok(s) => s,
            Err(_) => return InputPlan::FromHalo,
        };
        let (value_halo, mask_halo) = match s.source {
            Source::Value => (gradient::HALO_PX, 0),
            Source::MaskEdge => {
                let h = s.edge_halo_px(px_per_unit(w, out.px)) + 2;
                (h, h)
            }
        };
        InputPlan::Explicit(vec![
            InputRequest {
                input: "value",
                region: out.expand_px(value_halo),
                lod: 0,
            },
            InputRequest {
                input: "mask",
                region: out.expand_px(mask_halo),
                lod: 0,
            },
        ])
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
        let ppu = px_per_unit(ctx.world(), r.px);
        let masks: Vec<Field> = ctx.fields("mask").iter().map(|f| single(f)).collect();
        let shape = union(&masks)?;
        let out = match s.source {
            Source::Value => match ctx.field("value") {
                Some(v) => value_lines(r, &s, ppu, &single(v), shape.as_ref())?,
                None => {
                    ctx.warn(
                        "Value Lines: connect a Value input, or set Source to Mask edge.".into(),
                    );
                    Field::new(FieldKind::Mask, r)
                }
            },
            Source::MaskEdge => match (&shape, ctx.field("value")) {
                (Some(m), _) => edge_lines(r, &s, ppu, m, EDGE_LEVEL)?,
                (None, Some(v)) => edge_lines(r, &s, ppu, &single(v), s.edge_level as f32)?,
                (None, None) => {
                    ctx.warn(
                        "Value Lines: connect a Mask or a Value input for Source Mask edge.".into(),
                    );
                    Field::new(FieldKind::Mask, r)
                }
            },
        };
        ctx.cancelled()?;
        ctx.set("lines", out.with_unit(Unit::None));
        Ok(())
    }
}

/// Channel 0 of `f`.
fn single(f: &Field) -> Field {
    if f.channels <= 1 {
        return f.clone();
    }
    let ch = f.channels as usize;
    let mut o = Field::new(f.kind, f.region);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(ch)) {
        *d = s[0];
    }
    o
}

/// The maximum of `masks` (all on the same region), or `None` without any.
fn union(masks: &[Field]) -> Result<Option<Field>, NodeError> {
    let Some(first) = masks.first() else {
        return Ok(None);
    };
    let mut u = first.clone();
    for m in &masks[1..] {
        let m = if m.region == u.region {
            m.clone()
        } else {
            m.crop(&u.region)?
        };
        for (a, b) in u.data_mut().iter_mut().zip(m.data()) {
            *a = a.max(*b);
        }
    }
    Ok(Some(u))
}

/// The value of `f` (on `r` or more) at pixel `(x, y)` of `r`.
#[inline]
fn at(f: &Field, r: &Region, x: u32, y: u32) -> f32 {
    let [fx, fy] = f.region.world_px();
    let [rx, ry] = r.world_px();
    let ix = (rx + x as i64 - fx) as u32;
    let iy = (ry + y as i64 - fy) as u32;
    f.data()[f.index(ix, iy)]
}

/// Source Value on `r`.
pub fn value_lines(
    r: Region,
    s: &Settings,
    ppu: f64,
    value: &Field,
    limit: Option<&Field>,
) -> Result<Field, NodeError> {
    let grad = gradient::gradient(value, r)?;
    let lw = (s.width * ppu).max(MIN_LINE_PX) as f32;
    let soft = (s.softness * ppu) as f32;
    let (first, interval, n, fade) = (s.first, s.interval, s.count, s.fade as f32);
    let w = r.w as usize;
    let mut out = Field::new(FieldKind::Mask, r);
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, o) in band.iter_mut().enumerate() {
            let i = rows.start as usize * w + k;
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            let v = at(value, &r, x, y);
            let (gx, gy) = (grad.data()[2 * i], grad.data()[2 * i + 1]);
            // Value change per pixel.
            let gl = (gx * gx + gy * gy).sqrt() * r.px as f32;
            if !(v.is_finite() && gl.is_finite() && gl > 0.0) {
                continue;
            }
            let (kk, dv) = nearest_line(v as f64, first, interval, n);
            let d = (dv as f32) / gl;
            // Lines closer than three widths fade out (no solid fill on steep ground).
            let crowd = fmath::smoothstep(1.5 * lw, 3.0 * lw, interval as f32 / gl);
            let lim = limit.map_or(1.0, |m| at(m, &r, x, y).clamp(0.0, 1.0));
            *o = line_cov(d, lw, soft) * line_alpha(kk, n, fade) * crowd * lim;
        }
    });
    Ok(out)
}

/// Source Mask edge on `r`: the shape is where `shape` is at or above `level`; `shape` covers
/// `r` grown by the edge halo plus two pixels.
pub fn edge_lines(
    r: Region,
    s: &Settings,
    ppu: f64,
    shape: &Field,
    level: f32,
) -> Result<Field, NodeError> {
    let halo = s.edge_halo_px(ppu);
    let band_m = halo as f64 * r.px;
    let grown = r.expand_px(1);
    let sd = distance::signed_edt_banded(shape, grown, level, band_m)?;
    let lw = (s.width * ppu).max(MIN_LINE_PX) as f32;
    let soft = (s.softness * ppu) as f32;
    let n = s.edge_lines();
    let fade = s.fade as f32;
    let (first, interval) = (s.first, s.interval);
    let side = s.side;
    let px = r.px as f32;
    // Past this distance (pixels) the distance is clamped: no line there.
    let far = halo as f32 - 1.5;
    let w = r.w as usize;
    let gw = grown.w as usize;
    let sdd = sd.data();
    let mut out = Field::new(FieldKind::Mask, r);
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, o) in band.iter_mut().enumerate() {
            let i = rows.start as usize * w + k;
            let (x, y) = (i % w, i / w);
            // Pixel (x, y) of r is (x + 1, y + 1) of grown.
            let c = sdd[(y + 1) * gw + x + 1] / px;
            if c.abs() >= far {
                continue;
            }
            let mut sum = 0.0f32;
            for dy in 0..3 {
                for dx in 0..3 {
                    sum += sdd[(y + dy) * gw + x + dx];
                }
            }
            // Signed distance in pixels, positive outside the shape.
            let sp = sum / 9.0 / px;
            let t = match side {
                Side::Both => sp.abs(),
                Side::Outside => sp,
                Side::Inside => -sp,
            };
            let (kk, du) = nearest_line(t as f64 / ppu, first, interval, n);
            let d = (du * ppu) as f32;
            *o = line_cov(d, lw, soft) * line_alpha(kk, n, fade);
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    fn params(set: &[(&str, ParamValue)]) -> Params {
        let mut p = Params::defaults(PARAMS);
        for (k, v) in set {
            p.set(*k, v.clone());
        }
        p
    }

    fn edge(set: &[(&str, ParamValue)]) -> Params {
        let mut all = vec![("source", ParamValue::Enum("mask_edge".into()))];
        all.extend(set.iter().cloned());
        params(&all)
    }

    /// The world of the tests: 1,024 m on a side, so one sheet unit is one metre; at 1 m pixels
    /// one pixel is one unit.
    fn world() -> WorldInfo {
        WorldInfo {
            rect: terrane_core::region::DRect::new(
                glam::DVec2::new(0.0, 0.0),
                glam::DVec2::new(1024.0, 1024.0),
            ),
            ..WorldInfo::default()
        }
    }

    /// A half plane: white where x < 0.5 * (world width), as a mask with soft-free edge between
    /// columns 511 and 512 (on 1 m pixels).
    fn half_plane(r: Region) -> Field {
        Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            if p.x < 512.0 { 1.0 } else { 0.0 }
        })
    }

    fn run_with(p: &Params, r: Region, value: Option<Field>, masks: &[Field]) -> Field {
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(world())
            .with_params(p)
            .unwrap();
        if let Some(v) = value {
            b = b.input("value", v);
        }
        for m in masks {
            b = b.input("mask", m.clone());
        }
        b.run(&ValueLines).unwrap();
        b.output_field("lines").unwrap().as_ref().clone()
    }

    fn region(x: i64, y: i64, w: u32, h: u32) -> Region {
        Region::on_grid(1.0, x, y, w, h)
    }

    fn edge_run(p: &Params, r: Region, mask: fn(Region) -> Field) -> Field {
        let s = Settings::read(&Params::normalize(PARAMS, p).unwrap()).unwrap();
        let halo = s.edge_halo_px(1.0) + 2;
        run_with(p, r, None, &[mask(r.expand_px(halo))])
    }

    /// Row profile at row 0 of `f`, from column `x0`.
    fn row(f: &Field, x0: u32, n: u32) -> Vec<f32> {
        (x0..x0 + n).map(|x| f.get(x, 0, 0).unwrap()).collect()
    }

    #[test]
    fn line_profile_matches_map_sheet_without_softness() {
        assert_eq!(line_cov(0.0, 1.0, 0.0), 1.0);
        assert_eq!(line_cov(1.0, 1.0, 0.0), 0.0);
        assert!((line_cov(0.5, 1.0, 0.0) - 0.5).abs() < 1e-6);
        assert_eq!(line_cov(1.0, 4.0, 0.0), 1.0);
        // Softness widens the ramp around the same half-width point.
        assert!((line_cov(2.0, 4.0, 3.0) - 0.5).abs() < 1e-6);
        assert!(line_cov(3.0, 4.0, 3.0) > 0.0 && line_cov(3.0, 4.0, 3.0) < 0.5);
    }

    #[test]
    fn nearest_line_and_alpha() {
        assert_eq!(nearest_line(12.0, 0.0, 5.0, 0), (2, 2.0));
        assert_eq!(nearest_line(-12.0, 0.0, 5.0, 0), (-2, 2.0));
        // With a count the levels are first .. first + (n - 1) * interval.
        assert_eq!(nearest_line(100.0, 1.0, 2.0, 3), (2, 95.0));
        assert_eq!(nearest_line(-4.0, 1.0, 2.0, 3), (0, 5.0));
        assert_eq!(line_alpha(0, 4, 1.0), 1.0);
        assert_eq!(line_alpha(3, 4, 1.0), 0.0);
        assert!((line_alpha(1, 3, 0.5) - 0.75).abs() < 1e-6);
        assert_eq!(line_alpha(0, 1, 1.0), 1.0);
    }

    /// A straight edge: one line on the edge (Both, First 0) is centred between the white and
    /// the black column; Outside lines at First and First + Interval lie on the black side.
    #[test]
    fn straight_edge_gives_lines_at_the_asked_distances() {
        let r = region(490, 0, 44, 1);
        // Both, one line of 2 px on the edge (between x = 511 and 512): columns 511 and 512 full.
        let p = edge(&[("width", ParamValue::Float(2.0))]);
        let f = edge_run(&p, r, half_plane);
        let prof = row(&f, 0, 44);
        assert_eq!(prof[21], 1.0, "{prof:?}");
        assert_eq!(prof[22], 1.0, "{prof:?}");
        assert_eq!(prof[19], 0.0, "{prof:?}");
        assert_eq!(prof[24], 0.0, "{prof:?}");
        // Outside: lines at 6 and 12 px from the edge, on the black side (x >= 512).
        let p = edge(&[
            ("side", ParamValue::Enum("outside".into())),
            ("first", ParamValue::Float(6.0)),
            ("interval", ParamValue::Float(6.0)),
            ("count", ParamValue::Int(2)),
            ("width", ParamValue::Float(1.0)),
        ]);
        let f = edge_run(&p, r, half_plane);
        let prof = row(&f, 0, 44);
        // Pixel centre of column 512 + j is j + 0.5 px from the edge.
        let col = |dist: f32| (22.0 + dist - 0.5) as usize;
        assert!(prof[col(6.0)] > 0.4 && prof[col(6.0) + 1] > 0.4, "{prof:?}");
        assert!(
            prof[col(12.0)] > 0.4 && prof[col(12.0) + 1] > 0.4,
            "{prof:?}"
        );
        assert_eq!(prof[col(9.0)], 0.0, "{prof:?}");
        // Nothing on the white side.
        assert!(prof[..21].iter().all(|&v| v == 0.0), "{prof:?}");
        // Inside mirrors it.
        let p = edge(&[
            ("side", ParamValue::Enum("inside".into())),
            ("first", ParamValue::Float(6.0)),
            ("width", ParamValue::Float(1.0)),
        ]);
        let f = edge_run(&p, r, half_plane);
        let prof = row(&f, 0, 44);
        assert!(prof[22..].iter().all(|&v| v == 0.0), "{prof:?}");
        assert!(prof[15] > 0.4 && prof[16] > 0.4, "{prof:?}");
    }

    #[test]
    fn count_and_fade_on_the_edge() {
        let r = region(500, 0, 40, 1);
        let p = edge(&[
            ("side", ParamValue::Enum("outside".into())),
            ("first", ParamValue::Float(4.0)),
            ("interval", ParamValue::Float(6.0)),
            ("count", ParamValue::Int(3)),
            ("width", ParamValue::Float(2.0)),
            ("fade", ParamValue::Float(1.0)),
        ]);
        let f = edge_run(&p, r, half_plane);
        let peak = |dist: f64| {
            let c = (12.0 + dist) as u32;
            f.get(c - 1, 0, 0).unwrap().max(f.get(c, 0, 0).unwrap())
        };
        assert!((peak(4.0) - 1.0).abs() < 1e-6, "{}", peak(4.0));
        assert!((peak(10.0) - 0.5).abs() < 1e-6, "{}", peak(10.0));
        assert_eq!(peak(16.0), 0.0);
        // No fourth line.
        assert!(row(&f, 12 + 20, 8).iter().all(|&v| v == 0.0));
    }

    /// Two masks are joined: the edge is the edge of the union.
    #[test]
    fn several_masks_are_one_shape() {
        let r = region(490, 0, 44, 1);
        let p = edge(&[("width", ParamValue::Float(2.0))]);
        let halo = Settings::read(&Params::normalize(PARAMS, &p).unwrap())
            .unwrap()
            .edge_halo_px(1.0)
            + 2;
        let rr = r.expand_px(halo);
        let empty = Field::new(FieldKind::Mask, rr);
        let one = run_with(&p, r, None, &[half_plane(rr)]);
        let both = run_with(&p, r, None, &[empty, half_plane(rr)]);
        assert_eq!(one.data(), both.data());
    }

    /// A ramp of 1 m per pixel along x: contours every 10 m are 10 px apart, one per level.
    #[test]
    fn a_ramp_gives_evenly_spaced_contours() {
        let r = region(0, 0, 64, 1);
        let ramp = |rr: Region| {
            Field::from_fn(FieldKind::Height, rr, |x, _, _| {
                rr.pixel_center(x as i64, 0).x as f32
            })
        };
        let p = params(&[
            ("interval", ParamValue::Float(10.0)),
            ("width", ParamValue::Float(1.0)),
        ]);
        let f = run_with(&p, r, Some(ramp(r.expand_px(1))), &[]);
        let prof = row(&f, 0, 64);
        // Levels 10, 20, ... sit on the edge between columns 9 and 10, 19 and 20, ...: each
        // gets half coverage on both columns.
        for lvl in [10usize, 20, 30, 40, 50, 60] {
            assert!((prof[lvl - 1] - 0.5).abs() < 1e-5, "{lvl}: {prof:?}");
            assert!((prof[lvl] - 0.5).abs() < 1e-5, "{lvl}: {prof:?}");
        }
        assert_eq!(prof[5], 0.0);
        // Count 2 from First 20: only 20 and 30.
        let p = params(&[
            ("interval", ParamValue::Float(10.0)),
            ("first", ParamValue::Float(20.0)),
            ("count", ParamValue::Int(2)),
        ]);
        let f = run_with(&p, r, Some(ramp(r.expand_px(1))), &[]);
        let prof = row(&f, 0, 64);
        assert_eq!(prof[9], 0.0);
        assert!(prof[19] > 0.4 && prof[29] > 0.4);
        assert_eq!(prof[39], 0.0);
        // A mask limits the lines.
        let p = params(&[("interval", ParamValue::Float(10.0))]);
        let half = |rr: Region| {
            Field::from_fn(FieldKind::Mask, rr, |x, _, _| {
                if rr.pixel_center(x as i64, 0).x < 32.0 {
                    1.0
                } else {
                    0.0
                }
            })
        };
        let f = run_with(&p, r, Some(ramp(r.expand_px(1))), &[half(r)]);
        let prof = row(&f, 0, 64);
        assert!(prof[19] > 0.4);
        assert!(prof[32..].iter().all(|&v| v == 0.0));
    }

    /// Without a mask the shape is where Value is at or above Edge Level: a step of 0 / 3 at
    /// level 1.5 gives the same lines as the half plane; at level 5 there is no shape.
    #[test]
    fn a_value_at_the_edge_level_is_the_shape() {
        let r = region(490, 0, 44, 1);
        let p = edge(&[
            ("width", ParamValue::Float(2.0)),
            ("edge_level", ParamValue::Float(1.5)),
        ]);
        let s = Settings::read(&Params::normalize(PARAMS, &p).unwrap()).unwrap();
        let rr = r.expand_px(s.edge_halo_px(1.0) + 2);
        let step = Field::from_fn(FieldKind::Scalar, rr, |x, y, _| {
            if rr.pixel_center(x as i64, y as i64).x < 512.0 {
                3.0
            } else {
                0.0
            }
        });
        let by_value = run_with(&p, r, Some(step.clone()), &[]);
        let by_mask = run_with(&p, r, None, &[half_plane(rr)]);
        assert_eq!(by_value.data(), by_mask.data());
        let p = edge(&[("edge_level", ParamValue::Float(5.0))]);
        let none = run_with(&p, r, Some(step), &[]);
        assert!(none.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn missing_inputs_give_an_empty_mask_and_a_notice() {
        let r = region(0, 0, 16, 16);
        for p in [params(&[]), edge(&[])] {
            let mut b = MemBackend::new(&SPEC, r)
                .with_world(world())
                .with_params(&p)
                .unwrap();
            b.run(&ValueLines).unwrap();
            let f = b.output_field("lines").unwrap();
            assert!(f.data().iter().all(|&v| v == 0.0));
            assert_eq!(b.warnings().len(), 1);
        }
    }

    /// Tiles equal the whole (Mask edge with a far reach), including the halo plan.
    #[test]
    fn mask_edge_tiles_equal_the_whole() {
        let disc = |rr: Region| {
            Field::from_fn(FieldKind::Mask, rr, |x, y, _| {
                let p = rr.pixel_center(x as i64, y as i64);
                let (dx, dy) = (p.x - 300.0, p.y - 280.0);
                if dx * dx + 0.6 * dy * dy < 90.0 * 90.0 {
                    1.0
                } else {
                    0.0
                }
            })
        };
        let p = edge(&[
            ("first", ParamValue::Float(3.0)),
            ("interval", ParamValue::Float(7.0)),
            ("count", ParamValue::Int(5)),
            ("width", ParamValue::Float(1.5)),
            ("softness", ParamValue::Float(1.0)),
            ("fade", ParamValue::Float(0.5)),
        ]);
        let pn = Params::normalize(PARAMS, &p).unwrap();
        let plan = |r: Region| match ValueLines.input_regions(&pn, r, &world()) {
            InputPlan::Explicit(v) => v[1].region,
            InputPlan::FromHalo => panic!("explicit plan expected"),
        };
        let whole_r = region(150, 140, 300, 280);
        let whole = run_with(&p, whole_r, None, &[disc(plan(whole_r))]);
        assert!(whole.data().iter().any(|&v| v > 0.8));
        let (xs, ys) = ([0u32, 97, 211, 300], [0u32, 61, 190, 280]);
        for j in 0..3 {
            for i in 0..3 {
                let t = region(
                    150 + xs[i] as i64,
                    140 + ys[j] as i64,
                    xs[i + 1] - xs[i],
                    ys[j + 1] - ys[j],
                );
                let f = run_with(&p, t, None, &[disc(plan(t))]);
                let want = whole.crop(&t).unwrap();
                assert_eq!(f.data(), want.data(), "tile {i} {j}");
            }
        }
    }

    #[test]
    fn halo_is_capped() {
        let s = Settings::read(
            &Params::normalize(
                PARAMS,
                &edge(&[
                    ("interval", ParamValue::Float(1000.0)),
                    ("count", ParamValue::Int(16)),
                ]),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(s.edge_halo_px(1.0), MAX_EDGE_HALO_PX);
        assert_eq!(s.edge_lines(), 16);
        let s0 = Settings::read(&Params::normalize(PARAMS, &edge(&[])).unwrap()).unwrap();
        assert_eq!(s0.edge_lines(), 1);
        // Width 1 at one pixel per unit: 0.5 + 2 = 2.5, ceil 3.
        assert_eq!(s0.edge_halo_px(1.0), 3);
    }
}
