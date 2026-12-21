//! The geometry of a map sheet, shared by the raster node and the SVG export: the settings, the
//! sheet unit, label placement, the grid spacing and the scale bar and north arrow shapes.
//!
//! **Sheet unit.** Sizes (line width, text size, label spacing) are given in pixels of a sheet
//! 1,024 pixels across; one sheet unit is `max(world width, world height) / 1024` metres. So a
//! map looks the same at every resolution: at 4,096 pixels across, lines and text are four
//! pixels for every unit.
//!
//! **Labels** (tile-safe). The world is cut into square label cells of `label_spacing` units,
//! aligned on the world origin. Each cell offers one candidate near its centre (moved by a
//! hash of the cell, at most a quarter cell). From there a few Newton steps along the gradient
//! walk to the nearest index contour of a height sampler. The node samples the whole-world
//! context field (`ctx.coarse("height")`), so every tile places the very same labels. A
//! candidate is dropped when the walk does not converge, leaves its cell, lands where index
//! contours are closer than two label heights, where the label would stick out of the world,
//! or where it would touch the scale bar or the north arrow. The text runs along the contour and always reads left to right.

use crate::glyphs;
use crate::style::Style;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::ops::hash;
use terrane_core::params::Params;
use terrane_core::region::DRect;
use terrane_core::world::WorldInfo;

/// Sheet units across the longer side of the world.
pub const SHEET_UNITS: f64 = 1024.0;
/// Hash salt of the label jitter.
const LABEL_SALT: u32 = 0x1ab3_17c0;
/// The longest label text the culling allows for (characters).
pub const MAX_LABEL_CHARS: f64 = 9.0;
/// Largest move of a label candidate from its cell centre, in cells (a hash of the cell), so
/// labels do not line up in a grid.
const LABEL_JITTER: f64 = 0.25;
/// Newton steps of the walk from a candidate to its index contour.
const LABEL_NEWTON_STEPS: usize = 12;
/// The walk has converged when the height is this close to the level, times the index interval.
const LABEL_LEVEL_TOL: f64 = 1e-3;
/// Largest walk from the candidate, in cells: further, the label belongs to another cell.
const LABEL_MAX_DRIFT: f64 = 0.45;
/// Index contours closer than this many label heights get no label (the text would cover the
/// next line).
const MIN_LABEL_SPACING: f64 = 2.0;
/// Grid line width, times the contour line width (raster and SVG sheets alike).
pub const GRID_WIDTH: f64 = 0.6;
/// Index contour width, times the contour line width: twice as wide, so they stand out.
pub const INDEX_WIDTH: f64 = 2.0;
/// Coastline width, times the contour line width.
pub const COAST_WIDTH: f64 = 1.5;
/// SVG font size, times the text size (cap height): a sans-serif cap is about 0.74 em, so the
/// SVG text matches the size of the raster glyphs.
pub const FONT_EM: f64 = 1.35;

/// The settings of a Map Sheet, read from its parameters.
#[derive(Clone, Debug)]
pub struct Settings {
    pub style: Style,
    /// Contour interval, metres.
    pub interval: f64,
    /// Every n-th contour is an index contour (0: none).
    pub index_every: u32,
    pub contours: bool,
    /// Sheet units.
    pub line_width: f64,
    /// 0..1.
    pub hillshade: f32,
    pub exaggeration: f32,
    /// Degrees clockwise from north.
    pub light_azimuth: f64,
    pub sea: bool,
    pub labels: bool,
    /// Sheet units.
    pub label_size: f64,
    /// Sheet units.
    pub label_spacing: f64,
    pub grid: bool,
    /// Metres; 0 picks a round spacing.
    pub grid_spacing: f64,
    pub scale_bar: bool,
    pub north_arrow: bool,
    /// SVG export: pixels across the longer side.
    pub svg_size: u32,
    /// SVG export: simplification tolerance in SVG pixels.
    pub simplify: f64,
}

impl Settings {
    /// Reads the settings from normalised params.
    pub fn read(p: &Params) -> Result<Settings, NodeError> {
        Ok(Settings {
            style: Style::by_id(p.choice("style")?)?,
            interval: p.float("interval")?,
            index_every: p.int("index_every")?.clamp(0, 1000) as u32,
            contours: p.bool("contours")?,
            line_width: p.float("line_width")?,
            hillshade: p.float32("hillshade")?,
            exaggeration: p.float32("exaggeration")?,
            light_azimuth: p.angle_deg("light_azimuth")?,
            sea: p.bool("sea")?,
            labels: p.bool("labels")?,
            label_size: p.float("label_size")?,
            label_spacing: p.float("label_spacing")?,
            grid: p.bool("grid")?,
            grid_spacing: p.float("grid_spacing")?,
            scale_bar: p.bool("scale_bar")?,
            north_arrow: p.bool("north_arrow")?,
            svg_size: p.int("svg_size")?.clamp(16, 8192) as u32,
            simplify: p.float("simplify")?,
        })
    }

    /// The spacing of index contours (the plain interval when there are none).
    pub fn index_interval(&self) -> f64 {
        self.interval * self.index_every.max(1) as f64
    }
}

/// The sheet: the world rectangle and its unit.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub rect: DRect,
    /// Metres per sheet unit.
    pub unit: f64,
    pub sea_level: f64,
    pub height_range: (f64, f64),
}

impl Sheet {
    pub fn new(w: &WorldInfo) -> Sheet {
        let s = w.rect.size();
        Sheet {
            rect: w.rect,
            unit: s.x.max(s.y).max(1e-9) / SHEET_UNITS,
            sea_level: w.sea_level as f64,
            height_range: (w.height_range.0 as f64, w.height_range.1 as f64),
        }
    }
}

/// Reads a height anywhere in the world (bilinear on pixel centres, clamped at the edge).
pub struct FieldSampler<'a> {
    f: &'a Field,
}

impl<'a> FieldSampler<'a> {
    pub fn new(f: &'a Field) -> Self {
        FieldSampler { f }
    }

    /// Pixel size of the field, metres.
    pub fn step(&self) -> f64 {
        self.f.region.px
    }

    /// The height at world point `p` (metres); `None` for an empty field or a NaN.
    pub fn height(&self, p: [f64; 2]) -> Option<f64> {
        let r = &self.f.region;
        let (w, h) = (r.w as i64, r.h as i64);
        if w == 0 || h == 0 {
            return None;
        }
        let u = (p[0] - r.origin.x) / r.px - 0.5;
        let v = (p[1] - r.origin.y) / r.px - 0.5;
        if !(u.is_finite() && v.is_finite()) {
            return None;
        }
        let u = u.clamp(0.0, (w - 1) as f64);
        let v = v.clamp(0.0, (h - 1) as f64);
        let (x0, y0) = (u.floor() as i64, v.floor() as i64);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (u - x0 as f64, v - y0 as f64);
        let g = |x: i64, y: i64| self.f.get_clamped(x, y, 0) as f64;
        let a = g(x0, y0) + (g(x1, y0) - g(x0, y0)) * fx;
        let b = g(x0, y1) + (g(x1, y1) - g(x0, y1)) * fx;
        let z = a + (b - a) * fy;
        z.is_finite().then_some(z)
    }

    /// The gradient at `p` by central differences of one pixel.
    pub fn gradient(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let e = self.step();
        let hx = self.height([p[0] + e, p[1]])? - self.height([p[0] - e, p[1]])?;
        let hy = self.height([p[0], p[1] + e])? - self.height([p[0], p[1] - e])?;
        Some([hx / (2.0 * e), hy / (2.0 * e)])
    }
}

/// A height label on an index contour.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// Centre of the text, world metres.
    pub pos: [f64; 2],
    /// Unit direction of the text (along the contour, `dir[0] >= 0`).
    pub dir: [f64; 2],
    pub text: String,
    pub level: f64,
    /// Text size (cap height), metres.
    pub size: f64,
}

impl Label {
    /// Half the text length, metres.
    pub fn half_len(&self) -> f64 {
        0.5 * glyphs::width(&self.text) * self.size
    }
}

/// Labels whose text may reach into `area` (world metres).
pub fn place_labels(
    sampler: &FieldSampler,
    s: &Settings,
    sheet: &Sheet,
    seed: u64,
    area: DRect,
) -> Vec<Label> {
    let cell = s.label_spacing * sheet.unit;
    let size = s.label_size * sheet.unit;
    if !(cell > 0.0 && size > 0.0 && s.labels) {
        return Vec::new();
    }
    let reach = cell + MAX_LABEL_CHARS * glyphs::ADVANCE * size;
    let cx0 = ((area.min.x - reach) / cell).floor() as i64;
    let cx1 = ((area.max.x + reach) / cell).floor() as i64;
    let cy0 = ((area.min.y - reach) / cell).floor() as i64;
    let cy1 = ((area.max.y + reach) / cell).floor() as i64;
    // Cells outside the world have no labels.
    let wx0 = (sheet.rect.min.x / cell).floor() as i64;
    let wx1 = (sheet.rect.max.x / cell).floor() as i64;
    let wy0 = (sheet.rect.min.y / cell).floor() as i64;
    let wy1 = (sheet.rect.max.y / cell).floor() as i64;
    // Labels keep clear of the scale bar and the north arrow.
    let keep_out: Vec<DRect> = furniture(s, sheet).iter().map(|f| f.bounds(0.0)).collect();
    let clear = |l: &Label| {
        let r = l.half_len() + 0.5 * size;
        keep_out.iter().all(|b| {
            l.pos[0] + r < b.min.x
                || l.pos[0] - r > b.max.x
                || l.pos[1] + r < b.min.y
                || l.pos[1] - r > b.max.y
        })
    };
    let grid = LabelGrid { cell, size, seed };
    let mut out = Vec::new();
    for cy in cy0.max(wy0)..=cy1.min(wy1) {
        for cx in cx0.max(wx0)..=cx1.min(wx1) {
            if let Some(l) = label_in_cell(sampler, s, sheet, &grid, cx, cy)
                && clear(&l)
            {
                out.push(l);
            }
        }
    }
    out
}

/// The label cells: their size and the label size (metres) and the seed of the jitter.
struct LabelGrid {
    cell: f64,
    size: f64,
    seed: u64,
}

/// The label of cell `(cx, cy)`, if its candidate walks to an index contour (module docs).
fn label_in_cell(
    sampler: &FieldSampler,
    s: &Settings,
    sheet: &Sheet,
    grid: &LabelGrid,
    cx: i64,
    cy: i64,
) -> Option<Label> {
    let (cell, size, seed) = (grid.cell, grid.size, grid.seed);
    let jx = hash::to_signed(hash::hash(seed, LABEL_SALT, cx, cy, 0)) as f64;
    let jy = hash::to_signed(hash::hash(seed, LABEL_SALT, cx, cy, 1)) as f64;
    let c = [
        (cx as f64 + 0.5 + LABEL_JITTER * jx) * cell,
        (cy as f64 + 0.5 + LABEL_JITTER * jy) * cell,
    ];
    let step = s.index_interval();
    let h0 = sampler.height(c)?;
    let level = (h0 / step).round() * step;
    let p = walk_to_level(sampler, c, level, step, LABEL_MAX_DRIFT * cell)?;
    let g = sampler.gradient(p)?;
    let gl = (g[0] * g[0] + g[1] * g[1]).sqrt();
    if gl.is_nan() || gl <= 0.0 || step / gl < MIN_LABEL_SPACING * size {
        return None;
    }
    let mut dir = [-g[1] / gl, g[0] / gl];
    if dir[0] < 0.0 || (dir[0] == 0.0 && dir[1] < 0.0) {
        dir = [-dir[0], -dir[1]];
    }
    let text = glyphs::format_level(level, step);
    let l = Label {
        pos: p,
        dir,
        text,
        level,
        size,
    };
    // The whole label inside the world.
    let r = l.half_len() + size;
    let inside = sheet.rect.min.x + r <= p[0]
        && p[0] <= sheet.rect.max.x - r
        && sheet.rect.min.y + r <= p[1]
        && p[1] <= sheet.rect.max.y - r;
    inside.then_some(l)
}

/// Newton steps along the gradient from `c` to height `level`: the point, or `None` when the
/// walk does not converge or goes further than `max_drift` metres from `c`.
fn walk_to_level(
    sampler: &FieldSampler,
    c: [f64; 2],
    level: f64,
    step: f64,
    max_drift: f64,
) -> Option<[f64; 2]> {
    let mut p = c;
    for _ in 0..LABEL_NEWTON_STEPS {
        let h = sampler.height(p)?;
        let err = h - level;
        if err.abs() <= LABEL_LEVEL_TOL * step {
            return Some(p);
        }
        let g = sampler.gradient(p)?;
        let g2 = g[0] * g[0] + g[1] * g[1];
        if g2.is_nan() || g2 <= 0.0 {
            return None;
        }
        p = [p[0] - err * g[0] / g2, p[1] - err * g[1] / g2];
        let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
        if dx * dx + dy * dy > max_drift * max_drift {
            return None;
        }
    }
    None
}

/// A round number (1, 2 or 5 times a power of ten) at most `x` (at least the smallest one
/// above 1e-6).
pub fn nice_below(x: f64) -> f64 {
    if x.is_nan() || x <= 1e-6 || !x.is_finite() {
        return 1e-6;
    }
    let mut p = 1e-6;
    while p * 10.0 <= x {
        p *= 10.0;
    }
    for m in [5.0, 2.0, 1.0] {
        if p * m <= x {
            return p * m;
        }
    }
    p
}

/// The grid spacing in metres: the setting, or a round number giving about six lines.
pub fn grid_spacing(s: &Settings, sheet: &Sheet) -> f64 {
    if s.grid_spacing > 0.0 {
        s.grid_spacing
    } else {
        nice_below(sheet.unit * SHEET_UNITS / 5.0)
    }
}

/// Which colour a shape takes from the style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Paper,
    Text,
}

impl Ink {
    pub fn rgb(self, s: &Style) -> [f32; 3] {
        match self {
            Ink::Paper => s.paper,
            Ink::Text => s.text,
        }
    }
}

/// A shape of the sheet furniture (scale bar, north arrow), world metres.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A convex polygon.
    Fill {
        poly: Vec<[f64; 2]>,
        ink: Ink,
        alpha: f32,
    },
    /// A polyline of `width` metres.
    Stroke {
        pts: Vec<[f64; 2]>,
        width: f64,
        ink: Ink,
        closed: bool,
    },
    /// Text centred on `pos`.
    Text {
        text: String,
        pos: [f64; 2],
        size: f64,
        ink: Ink,
    },
}

impl Shape {
    /// The bounding box, grown by `m`.
    pub fn bounds(&self, m: f64) -> DRect {
        let pts: Vec<[f64; 2]> = match self {
            Shape::Fill { poly, .. } => poly.clone(),
            Shape::Stroke { pts, width, .. } => {
                let w = 0.5 * width;
                pts.iter()
                    .flat_map(|p| [[p[0] - w, p[1] - w], [p[0] + w, p[1] + w]])
                    .collect()
            }
            Shape::Text {
                text, pos, size, ..
            } => {
                let hw = 0.5 * glyphs::width(text) * size + size;
                vec![[pos[0] - hw, pos[1] - size], [pos[0] + hw, pos[1] + size]]
            }
        };
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in pts {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        DRect::new(glam_v(lo[0] - m, lo[1] - m), glam_v(hi[0] + m, hi[1] + m))
    }
}

fn glam_v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn rect_poly(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// The scale bar (bottom left) and the north arrow (top right), as enabled.
pub fn furniture(s: &Settings, sheet: &Sheet) -> Vec<Shape> {
    let size = s.label_size * sheet.unit;
    let mut out = Vec::new();
    if size.is_nan() || size <= 0.0 {
        return out;
    }
    let margin = 2.0 * size;
    let line = (0.12 * size).max(1e-9);
    if s.scale_bar {
        scale_bar(&mut out, sheet.rect, size, margin, line);
    }
    if s.north_arrow {
        north_arrow(&mut out, sheet.rect, size, margin, line);
    }
    out
}

/// The scale bar: four alternating blocks, a round length near a fifth of the world width,
/// with the length as text above, on a paper panel. Sizes in label sizes (`size`, metres).
fn scale_bar(out: &mut Vec<Shape>, r: DRect, size: f64, margin: f64, line: f64) {
    let len = nice_below(r.size().x * 0.2);
    let (x0, y0) = (r.min.x + margin, r.min.y + margin);
    let bh = 0.45 * size;
    let pad = 0.6 * size;
    let text = glyphs::format_distance(len);
    let ty = y0 + bh + 0.6 * size + 0.5 * size;
    out.push(Shape::Fill {
        poly: rect_poly(x0 - pad, y0 - pad, x0 + len + pad, ty + 0.5 * size + pad),
        ink: Ink::Paper,
        alpha: 0.85,
    });
    for k in 0..4 {
        let a = x0 + len * k as f64 / 4.0;
        let b = x0 + len * (k + 1) as f64 / 4.0;
        out.push(Shape::Fill {
            poly: rect_poly(a, y0, b, y0 + bh),
            ink: if k % 2 == 0 { Ink::Text } else { Ink::Paper },
            alpha: 1.0,
        });
    }
    out.push(Shape::Stroke {
        pts: rect_poly(x0, y0, x0 + len, y0 + bh),
        width: line,
        ink: Ink::Text,
        closed: true,
    });
    out.push(Shape::Text {
        text,
        pos: [x0 + 0.5 * len, ty],
        size,
        ink: Ink::Text,
    });
}

/// The north arrow: a notched arrow head with its left half filled and an "N" above, on a
/// paper panel. Sizes in label sizes (`size`, metres).
fn north_arrow(out: &mut Vec<Shape>, r: DRect, size: f64, margin: f64, line: f64) {
    let a = 1.2 * size;
    let cx = r.max.x - margin - a;
    let cy = r.max.y - margin - 2.6 * a;
    let apex = [cx, cy + 1.4 * a];
    let left = [cx - 0.55 * a, cy - 0.6 * a];
    let notch = [cx, cy - 0.15 * a];
    let right = [cx + 0.55 * a, cy - 0.6 * a];
    let pad = 0.6 * size;
    out.push(Shape::Fill {
        poly: rect_poly(
            cx - 0.55 * a - pad,
            cy - 0.6 * a - pad,
            cx + 0.55 * a + pad,
            apex[1] + 1.5 * size + pad,
        ),
        ink: Ink::Paper,
        alpha: 0.85,
    });
    out.push(Shape::Fill {
        poly: vec![left, notch, apex],
        ink: Ink::Text,
        alpha: 1.0,
    });
    out.push(Shape::Stroke {
        pts: vec![apex, left, notch, right],
        width: line,
        ink: Ink::Text,
        closed: true,
    });
    out.push(Shape::Text {
        text: "N".into(),
        pos: [cx, apex[1] + 0.35 * size + 0.5 * size],
        size,
        ink: Ink::Text,
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn settings() -> Settings {
        let p = Params::defaults(crate::map_sheet::PARAMS);
        Settings::read(&p).unwrap()
    }

    #[test]
    fn nice_numbers() {
        assert_eq!(nice_below(3276.8), 2000.0);
        assert_eq!(nice_below(5000.0), 5000.0);
        assert!((nice_below(0.7) - 0.5).abs() < 1e-12);
        assert_eq!(nice_below(-1.0), 1e-6);
    }

    #[test]
    fn sampler_is_bilinear_on_pixel_centres() {
        let r = Region::on_grid(2.0, 0, 0, 4, 4);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + 10 * y) as f32);
        let s = FieldSampler::new(&f);
        assert_eq!(s.height([1.0, 1.0]), Some(0.0));
        assert_eq!(s.height([2.0, 1.0]), Some(0.5));
        assert_eq!(s.height([-5.0, 1.0]), Some(0.0));
        let g = s.gradient([4.0, 4.0]).unwrap();
        assert!((g[0] - 0.5).abs() < 1e-12 && (g[1] - 5.0).abs() < 1e-12);
    }

    /// Labels on a cone lie on index contours, read left to right and run along the contour.
    #[test]
    fn labels_sit_on_index_contours() {
        let w = WorldInfo::default();
        let sheet = Sheet::new(&w);
        let r = w.grid_region(256);
        let c = 8192.0;
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let d = ((p.x - c) * (p.x - c) + (p.y - c) * (p.y - c)).sqrt();
            (3000.0 - 0.4 * d) as f32
        });
        let s = settings();
        let smp = FieldSampler::new(&f);
        let labels = place_labels(&smp, &s, &sheet, 7, w.rect);
        assert!(labels.len() >= 4, "{}", labels.len());
        let step = s.index_interval();
        for l in &labels {
            let h = smp.height(l.pos).unwrap();
            assert!((h - l.level).abs() <= 1e-3 * step + 1e-9, "{l:?} at {h}");
            assert_eq!((l.level / step).round() * step, l.level);
            assert!(l.dir[0] >= 0.0);
            // Along the contour: perpendicular to the radius.
            let (rx, ry) = (l.pos[0] - c, l.pos[1] - c);
            let dot = (rx * l.dir[0] + ry * l.dir[1]) / (rx * rx + ry * ry).sqrt();
            assert!(dot.abs() < 0.02, "{l:?}");
            assert_eq!(l.text, glyphs::format_level(l.level, step));
        }
        // A sub-area gets the labels that reach into it, the same ones.
        let sub = DRect::new(glam_v(0.0, 0.0), glam_v(8000.0, 8000.0));
        let part = place_labels(&smp, &s, &sheet, 7, sub);
        for l in &part {
            assert!(labels.contains(l));
        }
        // Labels off: none.
        let off = Settings {
            labels: false,
            ..s.clone()
        };
        assert!(place_labels(&smp, &off, &sheet, 7, w.rect).is_empty());
    }

    #[test]
    fn furniture_sits_inside_the_sheet() {
        let w = WorldInfo::default();
        let sheet = Sheet::new(&w);
        let s = settings();
        let f = furniture(&s, &sheet);
        assert!(f.len() >= 6);
        for sh in &f {
            let b = sh.bounds(0.0);
            assert!(b.min.x >= w.rect.min.x && b.max.x <= w.rect.max.x, "{sh:?}");
            assert!(b.min.y >= w.rect.min.y && b.max.y <= w.rect.max.y, "{sh:?}");
        }
        let none = Settings {
            scale_bar: false,
            north_arrow: false,
            ..s
        };
        assert!(furniture(&none, &sheet).is_empty());
    }
}
