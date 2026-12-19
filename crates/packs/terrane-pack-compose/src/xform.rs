//! Placement of a field by a [`Transform2D`]: the inverse map, edge modes, filters, the source
//! region a Pull node declares and the sampler that reads it.
//!
//! # The map
//!
//! A transform scales, then rotates (counter-clockwise, degrees), then translates (metres), about
//! the world centre `c` (the same convention as the Landform `placement` and the Move tool). A
//! source point `q` lands at `p = c + t + R(a) S (q - c)`. An output pixel centre `p` therefore
//! reads the source at
//!
//! ```text
//! q = c + S^-1 R(-a) (p - c - t)
//! ```
//!
//! computed in f64 from the pixel's integer world index, so every tile computes the same `q`
//! for the same pixel and tiles equal the whole bit for bit (given equal source values).
//!
//! # Reading level
//!
//! A shrunk source (scale below 1) is read on a coarser world-aligned level: level `n` with
//! `2^n <= 1 / min|scale| < 2^(n+1)` ([`lod_for_scale`]), pixel size `px * 2^n`. So one output
//! pixel never covers more than two source pixels per axis (less aliasing) and the read region
//! is never more than twice the output region per axis. Reads that can span the whole world
//! (the edge modes Mirror and Wrap, and the bounding box of the layers of a Layer Stack with a
//! moved layer) are also never finer than the level at which the world is 8192 pixels wide
//! ([`world_lod`]; plan 2.5: above 8K a rotated or scaled source is read at 8K). The level
//! depends on the parameters and the pixel size only, never on the request region, so tiles
//! agree.
//!
//! # Edge modes
//!
//! Where `q` falls outside the world rectangle: `Extend` reads the source there (procedural
//! sources continue), `Clamp` repeats the world's edge pixels, `Mirror` reflects at the world
//! edges, `Wrap` repeats the world, `Cut` leaves the layer out (coverage 0, edge pixels repeat
//! under the anti-aliased border). The modes act on the integer tap indices of the source grid
//! per axis, so the region the taps can reach is known in advance ([`source_region`]).

use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::ops::{fmath, resample};
use terrane_core::params::Transform2D;
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;

/// Smallest absolute scale; smaller scales (and 0) are raised to it, keeping their sign.
pub const MIN_SCALE: f64 = 1e-3;

/// Highest reading level (a scale of `MIN_SCALE` needs level 9).
pub const MAX_LOD: u32 = 12;

/// Extra source pixels declared around the taps of the corner pixels (float noise of interior
/// pixels can cross an integer by one ulp).
const SAFETY_PX: i64 = 1;

/// Largest grid coordinate used for index arithmetic (far beyond any world).
const MAX_GRID: f64 = 4.0e15;

/// What happens where the source position falls outside the world rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeMode {
    Extend,
    Clamp,
    Mirror,
    Wrap,
    Cut,
}

/// Options of the `edge` parameters: `(id, label)`.
pub const EDGE_OPTIONS: &[(&str, &str)] = &[
    ("extend", "Extend"),
    ("clamp", "Clamp"),
    ("mirror", "Mirror"),
    ("wrap", "Wrap"),
    ("cut", "Cut"),
];

impl EdgeMode {
    /// The mode of an option id.
    pub fn parse(id: &str, param: &str) -> Result<EdgeMode, NodeError> {
        Ok(match id {
            "extend" => EdgeMode::Extend,
            "clamp" => EdgeMode::Clamp,
            "mirror" => EdgeMode::Mirror,
            "wrap" => EdgeMode::Wrap,
            "cut" => EdgeMode::Cut,
            o => {
                return Err(NodeError::bad_param(
                    param,
                    format!("unknown edge mode `{o}`"),
                ));
            }
        })
    }
}

/// How the source is interpolated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
    Bicubic,
}

/// Options of the `filter` parameters: `(id, label)`.
pub const FILTER_OPTIONS: &[(&str, &str)] = &[
    ("nearest", "Nearest"),
    ("bilinear", "Bilinear"),
    ("bicubic", "Bicubic"),
];

impl Filter {
    /// The filter of an option id.
    pub fn parse(id: &str, param: &str) -> Result<Filter, NodeError> {
        Ok(match id {
            "nearest" => Filter::Nearest,
            "bilinear" => Filter::Bilinear,
            "bicubic" => Filter::Bicubic,
            o => return Err(NodeError::bad_param(param, format!("unknown filter `{o}`"))),
        })
    }
}

/// The inverse placement map of one transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform {
    centre: DVec2,
    translate: DVec2,
    /// `cos(-a)`, `sin(-a)`.
    cos: f64,
    sin: f64,
    /// `1 / scale` per axis.
    inv: DVec2,
    /// `min(|scale x|, |scale y|)` after the [`MIN_SCALE`] limit.
    min_scale: f64,
}

/// `s` with `|s| >= MIN_SCALE`, keeping the sign (0 becomes `+MIN_SCALE`).
fn limit_scale(s: f64) -> f64 {
    if s.abs() >= MIN_SCALE {
        s
    } else if s < 0.0 {
        -MIN_SCALE
    } else {
        MIN_SCALE
    }
}

impl Xform {
    /// The map of `t` about the centre of `w`. `param` names the parameter in errors.
    pub fn new(t: &Transform2D, w: &WorldInfo, param: &str) -> Result<Xform, NodeError> {
        let finite = t
            .translate
            .iter()
            .chain(&t.scale)
            .chain(std::iter::once(&t.rotate_deg))
            .all(|v| v.is_finite());
        if !finite {
            return Err(NodeError::bad_param(param, "transform is not finite"));
        }
        let (sin, cos) = fmath::sin_cos64(-fmath::to_radians64(t.rotate_deg));
        let sx = limit_scale(t.scale[0]);
        let sy = limit_scale(t.scale[1]);
        Ok(Xform {
            centre: w.rect.center(),
            translate: DVec2::new(t.translate[0], t.translate[1]),
            cos,
            sin,
            inv: DVec2::new(1.0 / sx, 1.0 / sy),
            min_scale: sx.abs().min(sy.abs()),
        })
    }

    /// The identity map of `w`.
    pub fn identity(w: &WorldInfo) -> Xform {
        Xform {
            centre: w.rect.center(),
            translate: DVec2::ZERO,
            cos: 1.0,
            sin: 0.0,
            inv: DVec2::ONE,
            min_scale: 1.0,
        }
    }

    /// The source position read by the output position `p` (world metres).
    #[inline]
    pub fn source(&self, p: DVec2) -> DVec2 {
        let d = p - self.centre - self.translate;
        let r = DVec2::new(
            self.cos * d.x - self.sin * d.y,
            self.sin * d.x + self.cos * d.y,
        );
        self.centre + r * self.inv
    }

    /// The smallest absolute scale of the two axes.
    pub fn min_scale(&self) -> f64 {
        self.min_scale
    }

    /// True when the map is the identity (every output pixel reads its own position).
    pub fn is_identity(&self) -> bool {
        self.translate == DVec2::ZERO
            && self.cos == 1.0
            && self.sin == 0.0
            && self.inv == DVec2::ONE
    }
}

/// Largest world width or height in source pixels for reads that can span the world (plan
/// 2.5: "above 8K a rotated or scaled source is read at 8K").
pub const WORLD_READ_MAX_PX: f64 = 8192.0;

/// The smallest level `n` at which the world of `w` is at most [`WORLD_READ_MAX_PX`] pixels of
/// `px * 2^n` wide and high, at most [`MAX_LOD`].
pub fn world_lod(w: &WorldInfo, px: f64) -> u32 {
    let side = w.rect.size().x.max(w.rect.size().y);
    if !(side.is_finite() && px > 0.0) {
        return 0;
    }
    let mut n = 0u32;
    while n < MAX_LOD && side / (px * f64::from(1u32 << n)) > WORLD_READ_MAX_PX * (1.0 + 1e-9) {
        n += 1;
    }
    n
}

/// The reading level for a smallest scale `s`: the largest `n` with `2^n <= 1 / s` (0 for
/// `s >= 1`), at most [`MAX_LOD`].
pub fn lod_for_scale(s: f64) -> u32 {
    if !(s.is_finite() && s > 0.0) {
        return 0;
    }
    let mut n = 0u32;
    while n < MAX_LOD && s * f64::from(1u32 << (n + 1)) <= 1.0 {
        n += 1;
    }
    n
}

/// The world pixel index range `lo..=hi` of one axis of the world on the source grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub lo: i64,
    pub hi: i64,
}

impl Axis {
    /// The pixels of pixel size `px` that overlap `min..max` (float noise below 1e-9 px
    /// ignored), at least one.
    pub fn of(min: f64, max: f64, px: f64) -> Axis {
        const EPS: f64 = 1e-9;
        let lo = (min / px + EPS).floor().clamp(-MAX_GRID, MAX_GRID) as i64;
        let hi = ((max / px - EPS).ceil().clamp(-MAX_GRID, MAX_GRID) as i64 - 1).max(lo);
        Axis { lo, hi }
    }

    fn n(&self) -> i64 {
        self.hi - self.lo + 1
    }

    /// The index tap `i` reads under `mode`.
    #[inline]
    pub fn remap(&self, mode: EdgeMode, i: i64) -> i64 {
        match mode {
            EdgeMode::Extend => i,
            EdgeMode::Clamp | EdgeMode::Cut => i.clamp(self.lo, self.hi),
            EdgeMode::Wrap => self.lo + (i - self.lo).rem_euclid(self.n()),
            EdgeMode::Mirror => {
                let n = self.n();
                let m = (i - self.lo).rem_euclid(2 * n);
                if m < n {
                    self.lo + m
                } else {
                    self.lo + (2 * n - 1 - m)
                }
            }
        }
    }

    /// The smallest index range that holds `remap(i)` for every `i` in `a..=b`.
    pub fn remap_range(&self, mode: EdgeMode, a: i64, b: i64) -> (i64, i64) {
        let n = self.n();
        match mode {
            EdgeMode::Extend => (a, b),
            EdgeMode::Clamp | EdgeMode::Cut => (self.remap(mode, a), self.remap(mode, b)),
            EdgeMode::Wrap => {
                if (a - self.lo).div_euclid(n) == (b - self.lo).div_euclid(n) {
                    (self.remap(mode, a), self.remap(mode, b))
                } else {
                    (self.lo, self.hi)
                }
            }
            EdgeMode::Mirror => {
                if (a - self.lo).div_euclid(n) == (b - self.lo).div_euclid(n) {
                    let (x, y) = (self.remap(mode, a), self.remap(mode, b));
                    (x.min(y), x.max(y))
                } else {
                    (self.lo, self.hi)
                }
            }
        }
    }
}

/// The source grid: pixel size and the world's index range on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub px: f64,
    pub x: Axis,
    pub y: Axis,
    pub world: DRect,
}

impl Grid {
    /// The grid of pixel size `px` for world `w`.
    pub fn new(w: &WorldInfo, px: f64) -> Grid {
        Grid {
            px,
            x: Axis::of(w.rect.min.x, w.rect.max.x, px),
            y: Axis::of(w.rect.min.y, w.rect.max.y, px),
            world: w.rect,
        }
    }

    /// Anti-aliased coverage of the world rectangle at source position `q` (`Cut` only;
    /// 1 for every other mode).
    #[inline]
    pub fn coverage(&self, mode: EdgeMode, q: DVec2) -> f32 {
        if mode != EdgeMode::Cut {
            return 1.0;
        }
        let dx = (q.x - self.world.min.x).min(self.world.max.x - q.x) / self.px + 0.5;
        let dy = (q.y - self.world.min.y).min(self.world.max.y - q.y) / self.px + 0.5;
        (dx.clamp(0.0, 1.0) * dy.clamp(0.0, 1.0)) as f32
    }
}

/// Grid coordinate `q / px - 0.5` of one axis, limited to a safe range.
#[inline]
fn grid_coord(q: f64, px: f64) -> f64 {
    (q / px - 0.5).clamp(-MAX_GRID, MAX_GRID)
}

/// The source region (on `grid`) that every tap of every output pixel of `out` reads under
/// `x` and `mode`. Covers bicubic taps of all filters.
pub fn source_region(x: &Xform, out: Region, grid: &Grid, mode: EdgeMode) -> Region {
    let [ox, oy] = out.world_px();
    let corners = [
        (ox, oy),
        (ox + i64::from(out.w.max(1)) - 1, oy),
        (ox, oy + i64::from(out.h.max(1)) - 1),
        (
            ox + i64::from(out.w.max(1)) - 1,
            oy + i64::from(out.h.max(1)) - 1,
        ),
    ];
    let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
    for (ix, iy) in corners {
        let q = x.source(pixel_centre(ix, iy, out.px));
        let g = DVec2::new(grid_coord(q.x, grid.px), grid_coord(q.y, grid.px));
        lo = lo.min(g);
        hi = hi.max(g);
    }
    let x0 = lo.x.floor() as i64 - 1 - SAFETY_PX;
    let x1 = hi.x.floor() as i64 + 2 + SAFETY_PX;
    let y0 = lo.y.floor() as i64 - 1 - SAFETY_PX;
    let y1 = hi.y.floor() as i64 + 2 + SAFETY_PX;
    let (x0, x1) = grid.x.remap_range(mode, x0, x1);
    let (y0, y1) = grid.y.remap_range(mode, y0, y1);
    let w = (x1 - x0 + 1).clamp(1, i64::from(u32::MAX)) as u32;
    let h = (y1 - y0 + 1).clamp(1, i64::from(u32::MAX)) as u32;
    Region::on_grid(grid.px, x0, y0, w, h)
}

/// The smallest region on the grid of `a` holding `a` and `b` (same pixel size).
pub fn union(a: &Region, b: &Region) -> Region {
    let [ax, ay] = a.world_px();
    let [bx, by] = b.world_px();
    let x0 = ax.min(bx);
    let y0 = ay.min(by);
    let x1 = (ax + i64::from(a.w)).max(bx + i64::from(b.w));
    let y1 = (ay + i64::from(a.h)).max(by + i64::from(b.h));
    Region::on_grid(
        a.px,
        x0,
        y0,
        (x1 - x0).clamp(1, i64::from(u32::MAX)) as u32,
        (y1 - y0).clamp(1, i64::from(u32::MAX)) as u32,
    )
}

/// World position of the centre of world pixel `(ix, iy)` at pixel size `px`.
#[inline]
pub fn pixel_centre(ix: i64, iy: i64, px: f64) -> DVec2 {
    DVec2::new((ix as f64 + 0.5) * px, (iy as f64 + 0.5) * px)
}

/// The source pixels (offsets into the field data) and weights one position reads: `n` x `n`
/// taps (1 nearest, 2 bilinear, 4 bicubic), summed row by row in a fixed order in f64.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taps {
    n: usize,
    xs: [usize; 4],
    ys: [usize; 4],
    wx: [f64; 4],
    wy: [f64; 4],
}

/// Reads a source field at source positions under an edge mode and a filter.
#[derive(Clone, Copy, Debug)]
pub struct Sampler<'a> {
    field: &'a Field,
    origin: [i64; 2],
    grid: Grid,
    mode: EdgeMode,
    filter: Filter,
}

impl<'a> Sampler<'a> {
    /// A sampler of `field` (on `grid`'s pixel size). Errors if the grids differ.
    pub fn new(
        field: &'a Field,
        grid: Grid,
        mode: EdgeMode,
        filter: Filter,
    ) -> Result<Self, NodeError> {
        if (field.region.px - grid.px).abs() > grid.px * 1e-9 {
            return Err(NodeError::Contract(format!(
                "compose: source on pixel size {} where {} was declared",
                field.region.px, grid.px
            )));
        }
        Ok(Sampler {
            field,
            origin: field.region.world_px(),
            grid,
            mode,
            filter,
        })
    }

    /// The channel count of the source.
    pub fn channels(&self) -> u8 {
        self.field.channels
    }

    /// The local index of world column `ix` (remapped by the edge mode, clamped to the field).
    #[inline]
    fn col(&self, ix: i64) -> usize {
        let x = self.grid.x.remap(self.mode, ix) - self.origin[0];
        x.clamp(0, i64::from(self.field.region.w.max(1)) - 1) as usize
    }

    /// The local index of world row `iy` (remapped by the edge mode, clamped to the field).
    #[inline]
    fn row(&self, iy: i64) -> usize {
        let y = self.grid.y.remap(self.mode, iy) - self.origin[1];
        y.clamp(0, i64::from(self.field.region.h.max(1)) - 1) as usize
    }

    /// The taps and weights of source position `q` (world metres). They depend only on the
    /// field's region, the grid, the edge mode and the filter, so samplers with the same layout
    /// ([`Sampler::same_layout`]) can share them.
    #[inline]
    pub fn taps(&self, q: DVec2) -> Taps {
        let px = self.grid.px;
        let ch = self.field.channels as usize;
        let stride = self.field.region.w as usize * ch;
        let mut t = Taps {
            n: 1,
            xs: [0; 4],
            ys: [0; 4],
            wx: [1.0, 0.0, 0.0, 0.0],
            wy: [1.0, 0.0, 0.0, 0.0],
        };
        let (ix, iy) = match self.filter {
            Filter::Nearest => {
                let ix = (q.x / px).floor().clamp(-MAX_GRID, MAX_GRID) as i64;
                let iy = (q.y / px).floor().clamp(-MAX_GRID, MAX_GRID) as i64;
                (ix, iy)
            }
            Filter::Bilinear => {
                let gx = grid_coord(q.x, px);
                let gy = grid_coord(q.y, px);
                let (fx, fy) = (gx.floor(), gy.floor());
                let (tx, ty) = (gx - fx, gy - fy);
                t.n = 2;
                t.wx = [1.0 - tx, tx, 0.0, 0.0];
                t.wy = [1.0 - ty, ty, 0.0, 0.0];
                (fx as i64, fy as i64)
            }
            Filter::Bicubic => {
                let gx = grid_coord(q.x, px);
                let gy = grid_coord(q.y, px);
                let (fx, fy) = (gx.floor(), gy.floor());
                t.n = 4;
                t.wx = resample::catmull_rom_weights(gx - fx);
                t.wy = resample::catmull_rom_weights(gy - fy);
                (fx as i64 - 1, fy as i64 - 1)
            }
        };
        for k in 0..t.n {
            t.xs[k] = self.col(ix + k as i64) * ch;
            t.ys[k] = self.row(iy + k as i64) * stride;
        }
        t
    }

    /// Channel `c` at the taps `t` (from [`Sampler::taps`] of a sampler with the same layout).
    #[inline]
    pub fn read(&self, t: &Taps, c: u8) -> f32 {
        let d = self.field.data();
        if d.is_empty() {
            return 0.0;
        }
        let c = c.min(self.field.channels.saturating_sub(1)) as usize;
        let mut acc = 0.0f64;
        for j in 0..t.n {
            let base = t.ys[j] + c;
            let mut row = 0.0f64;
            for i in 0..t.n {
                row += t.wx[i] * f64::from(d[base + t.xs[i]]);
            }
            acc += t.wy[j] * row;
        }
        acc as f32
    }

    /// Channel `c` at source position `q` (world metres).
    #[inline]
    pub fn sample(&self, q: DVec2, c: u8) -> f32 {
        self.read(&self.taps(q), c)
    }

    /// True when `o` reads the same taps for every position (same region, channel count, grid,
    /// edge mode and filter).
    pub fn same_layout(&self, o: &Sampler) -> bool {
        self.field.region == o.field.region
            && self.field.channels == o.field.channels
            && self.grid == o.grid
            && self.mode == o.mode
            && self.filter == o.filter
    }

    /// Coverage at `q` (see [`Grid::coverage`]).
    #[inline]
    pub fn coverage(&self, q: DVec2) -> f32 {
        self.grid.coverage(self.mode, q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;

    fn t2(t: [f64; 2], deg: f64, s: [f64; 2]) -> Transform2D {
        Transform2D {
            translate: t,
            rotate_deg: deg,
            scale: s,
        }
    }

    #[test]
    fn options_parse() {
        for (id, _) in EDGE_OPTIONS {
            assert!(EdgeMode::parse(id, "edge").is_ok());
        }
        for (id, _) in FILTER_OPTIONS {
            assert!(Filter::parse(id, "filter").is_ok());
        }
        assert!(EdgeMode::parse("nope", "edge").is_err());
        assert!(Filter::parse("nope", "filter").is_err());
    }

    #[test]
    fn inverse_map_undoes_the_forward_map() {
        let w = WorldInfo::default();
        let c = w.rect.center();
        let x = Xform::new(&t2([300.0, -120.0], 45.0, [2.0, 0.5]), &w, "t").unwrap();
        // forward: p = c + t + R(a) S (q - c)
        let q = c + DVec2::new(100.0, 40.0);
        let s = DVec2::new(200.0, 20.0);
        let (sn, cs) = (0.5f64.sqrt(), 0.5f64.sqrt());
        let p =
            c + DVec2::new(300.0, -120.0) + DVec2::new(cs * s.x - sn * s.y, sn * s.x + cs * s.y);
        assert!((x.source(p) - q).length() < 1e-9);
        assert_eq!(x.min_scale(), 0.5);
        assert!(Xform::new(&t2([f64::NAN, 0.0], 0.0, [1.0, 1.0]), &w, "t").is_err());
        let id = Xform::identity(&w);
        assert_eq!(id.source(p), p);
        assert_eq!(id, Xform::new(&Transform2D::default(), &w, "t").unwrap());
    }

    #[test]
    fn zero_scale_is_limited() {
        let w = WorldInfo::default();
        let x = Xform::new(&t2([0.0; 2], 0.0, [0.0, -0.0]), &w, "t").unwrap();
        assert_eq!(x.min_scale(), MIN_SCALE);
        let q = x.source(w.rect.center() + DVec2::new(1.0, 1.0));
        assert!(q.is_finite());
    }

    #[test]
    fn levels_for_scales() {
        assert_eq!(lod_for_scale(1.0), 0);
        assert_eq!(lod_for_scale(4.0), 0);
        assert_eq!(lod_for_scale(0.6), 0);
        assert_eq!(lod_for_scale(0.5), 1);
        assert_eq!(lod_for_scale(0.3), 1);
        assert_eq!(lod_for_scale(0.25), 2);
        assert_eq!(lod_for_scale(MIN_SCALE), 9);
        assert_eq!(lod_for_scale(0.0), 0);
        assert_eq!(lod_for_scale(f64::NAN), 0);
        assert_eq!(lod_for_scale(1e-30), MAX_LOD);
    }

    #[test]
    fn world_levels() {
        let w = WorldInfo::default(); // 16,384 m
        assert_eq!(world_lod(&w, 2.0), 0);
        assert_eq!(world_lod(&w, 1.0), 1);
        assert_eq!(world_lod(&w, 16_384.0 / 262_144.0), 5);
        assert_eq!(world_lod(&w, 0.0), 0);
        assert!(Xform::identity(&w).is_identity());
        let t = Transform2D {
            rotate_deg: 1.0,
            ..Transform2D::default()
        };
        assert!(!Xform::new(&t, &w, "t").unwrap().is_identity());
        assert!(
            Xform::new(&Transform2D::default(), &w, "t")
                .unwrap()
                .is_identity()
        );
    }

    #[test]
    fn axis_remaps() {
        let a = Axis { lo: 0, hi: 3 };
        let m = |mode, i| a.remap(mode, i);
        assert_eq!(m(EdgeMode::Extend, -5), -5);
        assert_eq!(m(EdgeMode::Clamp, -5), 0);
        assert_eq!(m(EdgeMode::Cut, 9), 3);
        assert_eq!(
            (-2..6).map(|i| m(EdgeMode::Wrap, i)).collect::<Vec<_>>(),
            [2, 3, 0, 1, 2, 3, 0, 1]
        );
        assert_eq!(
            (-2..10).map(|i| m(EdgeMode::Mirror, i)).collect::<Vec<_>>(),
            [1, 0, 0, 1, 2, 3, 3, 2, 1, 0, 0, 1]
        );
    }

    #[test]
    fn remap_ranges_hold_every_remapped_index() {
        let a = Axis { lo: -3, hi: 7 };
        for mode in [
            EdgeMode::Extend,
            EdgeMode::Clamp,
            EdgeMode::Mirror,
            EdgeMode::Wrap,
            EdgeMode::Cut,
        ] {
            for s in -30..30 {
                for len in 0..25 {
                    let (lo, hi) = a.remap_range(mode, s, s + len);
                    assert!(lo <= hi);
                    for i in s..=s + len {
                        let r = a.remap(mode, i);
                        assert!((lo..=hi).contains(&r), "{mode:?} {s} {len} {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn world_axis() {
        assert_eq!(Axis::of(0.0, 16.0, 1.0), Axis { lo: 0, hi: 15 });
        assert_eq!(Axis::of(-4.0, 4.0, 2.0), Axis { lo: -2, hi: 1 });
        assert_eq!(Axis::of(0.0, 0.1, 1.0), Axis { lo: 0, hi: 0 });
    }

    #[test]
    fn coverage_of_cut() {
        let w = WorldInfo::default();
        let g = Grid::new(&w, 16.0);
        assert_eq!(g.coverage(EdgeMode::Extend, DVec2::splat(-1e6)), 1.0);
        assert_eq!(g.coverage(EdgeMode::Cut, DVec2::splat(100.0)), 1.0);
        assert_eq!(g.coverage(EdgeMode::Cut, DVec2::new(-100.0, 100.0)), 0.0);
        assert_eq!(g.coverage(EdgeMode::Cut, DVec2::new(0.0, 100.0)), 0.5);
    }

    fn plane(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (3.0 * p.x - 2.0 * p.y) as f32
        })
    }

    #[test]
    fn filters_reproduce_a_plane() {
        let w = WorldInfo::default();
        let g = Grid::new(&w, 4.0);
        let f = plane(Region::on_grid(4.0, 10, 10, 40, 40));
        let q = DVec2::new(101.3, 97.9);
        let want = (3.0 * q.x - 2.0 * q.y) as f32;
        for filt in [Filter::Bilinear, Filter::Bicubic] {
            let s = Sampler::new(&f, g, EdgeMode::Extend, filt).unwrap();
            assert!((s.sample(q, 0) - want).abs() < 1e-3, "{filt:?}");
        }
        let s = Sampler::new(&f, g, EdgeMode::Extend, Filter::Nearest).unwrap();
        let c = DVec2::new(102.0, 98.0); // centre of pixel (25, 24)
        assert_eq!(s.sample(q, 0), (3.0 * c.x - 2.0 * c.y) as f32);
        assert_eq!(s.channels(), 1);
        let rgba = Field::from_fn(
            FieldKind::Color,
            Region::on_grid(4.0, 10, 10, 40, 40),
            |x, _, c| x as f32 + 100.0 * f32::from(c),
        );
        let s4 = Sampler::new(&rgba, g, EdgeMode::Clamp, Filter::Bilinear).unwrap();
        let t = s4.taps(q);
        assert!((s4.read(&t, 2) - s4.read(&t, 0) - 200.0).abs() < 1e-3);
        assert!(!s4.same_layout(&s));
        assert!(s4.same_layout(&s4));
        let bad = Field::new(FieldKind::Height, Region::on_grid(2.0, 0, 0, 4, 4));
        assert!(Sampler::new(&bad, g, EdgeMode::Extend, Filter::Nearest).is_err());
    }

    #[test]
    fn declared_region_holds_every_tap() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 37, -11, 45, 30);
        for (t, mode) in [
            (t2([123.0, 45.0], 45.0, [1.0, 1.0]), EdgeMode::Extend),
            (t2([-9000.0, 45.0], 30.0, [0.7, 1.3]), EdgeMode::Clamp),
            (t2([7000.0, 300.0], 200.0, [1.0, -0.4]), EdgeMode::Wrap),
            (t2([7000.0, 300.0], 10.0, [0.3, 2.0]), EdgeMode::Mirror),
            (t2([-8100.0, 0.0], 0.0, [1.0, 1.0]), EdgeMode::Cut),
        ] {
            let x = Xform::new(&t, &w, "t").unwrap();
            let lod = lod_for_scale(x.min_scale());
            let g = Grid::new(&w, out.px * f64::from(1u32 << lod));
            let r = source_region(&x, out, &g, mode);
            let [rx, ry] = r.world_px();
            let [ox, oy] = out.world_px();
            for y in 0..out.h as i64 {
                for xx in 0..out.w as i64 {
                    let q = x.source(pixel_centre(ox + xx, oy + y, out.px));
                    let gx = grid_coord(q.x, g.px).floor() as i64;
                    let gy = grid_coord(q.y, g.px).floor() as i64;
                    for d in -1..=2 {
                        let ix = g.x.remap(mode, gx + d);
                        let iy = g.y.remap(mode, gy + d);
                        assert!(ix >= rx && ix < rx + r.w as i64, "{mode:?} x {ix}");
                        assert!(iy >= ry && iy < ry + r.h as i64, "{mode:?} y {iy}");
                    }
                }
            }
        }
    }

    #[test]
    fn union_holds_both() {
        let a = Region::on_grid(2.0, 0, 0, 4, 4);
        let b = Region::on_grid(2.0, 10, -3, 2, 2);
        let u = union(&a, &b);
        assert!(u.contains_region(&a) && u.contains_region(&b));
        assert_eq!((u.w, u.h), (12, 7));
    }
}
