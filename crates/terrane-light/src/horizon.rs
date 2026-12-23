//! Horizon scan: ambient occlusion, sky visibility, bent normal and horizon angles (plan 2.6).
//!
//! Owner: L1. The WGSL kernel of GP5 (`terrane_gpu_kernels::horizon`) builds its tables from
//! the public items of this file ([`STEPS`], [`steps_upto`], [`direction_tables`],
//! [`coarse_levels`], [`coarse_factor`], [`BLUR_TAPS`], [`DEPTH_SIGMA_SAMPLES`]); the method is
//! described here once.
//!
//! # Method
//!
//! For every sample point and azimuth the scan marches outwards with growing steps and keeps the
//! largest slope `(h - h0) / d` (negative slopes count as 0, a horizon below the horizontal). The
//! sky visibility of one direction with horizon elevation `e` is `cos^2 e = 1 / (1 + s^2)`; `ao`
//! is the mean over the directions, computed without any trigonometry.
//!
//! # Step pattern ([`STEPS`], distances in base pixels)
//!
//! | octave | distances | step | pyramid level (cell size) |
//! |---|---|---|---|
//! | 0 | 1, 2, ... 16 | 1 | 0 (1 px) |
//! | k = 1 ... 12 | `16 * 2^(k-1) + j * 2^k`, j = 1 ... 8 | `2^k` | `k - 1` (half the step) |
//!
//! So octave 1 is 18 ... 32 (level 0), octave 2 is 36 ... 64 (level 1), octave 4 is 144 ... 256
//! (level 3) and the last step is 65,536 px. With the offset `o = d * (cos a, sin a)` (one f32
//! product) from the centre of world pixel `(wx, wy)`:
//!
//! - **level 0**: the height is bilinear between the four pixel centres around the point
//!   (`x0 = wx + floor(o.x)`, weight `o.x - floor(o.x)`, the same in y), and the slope distance is
//!   `d` itself;
//! - **level >= 1**: the step reads the maximum of the world-aligned max-pyramid cell
//!   ([`crate::pyramid::MaxPyramid`]) that contains pixel `wx + floor(0.5 + o.x)`,
//!   `wy + floor(0.5 + o.y)` (that pixel shifted right by `level`), so thin ridges between steps
//!   are not missed; the slope distance is [`cell_dist`] (centre of the cell plus half a cell).
//!
//! All indices are integer arithmetic on world pixel indices, so a tile and the whole image read
//! the same values.
//!
//! # Directions
//!
//! Near field (`d <= 64` px, [`NEAR_RADIUS_PX`]): `near_dirs` azimuths (8 draft, 16 preview and
//! final, 32 high). Far field (`d > 64` px): always [`FAR_DIRS`] = 8 azimuths. Azimuth `i` of a
//! set of `n` is `a = (i + r) * 2 pi / n`, counter-clockwise from east (+x), where the rotation
//! `r = (ROTATION_4X4[(gy & 3) * 4 + (gx & 3)] + 0.5) / 16` interleaves 16 rotations over a 4 x 4
//! block of sample points (`gx, gy` = world sample indices). The 5 x 5 depth-aware blur (weights
//! `[0.5, 1, 1, 1, 0.5] / 4` per axis, which averages the 4 x 4 pattern exactly) removes the
//! pattern. Each near direction takes the larger of its own horizon and the far horizon of the
//! nearest far azimuth.
//!
//! # Resolution, tiles and the far field
//!
//! With `half_res` the scan runs on every second world pixel (even `wx` and `wy`), then blurs and
//! upsamples with depth-aware bilinear weights `w_bilinear / (1 + (dh / sigma)^2)`,
//! `sigma = 2 * sample spacing` in metres. Full resolution is the `Quality::Final` setting.
//! The full-resolution march stops at `fine_radius_px`; farther steps (and steps whose cell is not
//! fully inside the fine field) read the coarse world field (`ctx.coarse`, the context resolution
//! G): its max pyramid when the step's cell is at least one coarse pixel, else a bilinear sample of
//! the coarse heights. A step with no data ends the ray. In a tile the fine field is the tile plus
//! a halo of [`HorizonParams::halo_px`] pixels (256 in builds, with `fine_radius_px` from
//! [`HorizonParams::with_halo`]); the direct reference at the same context resolution uses the
//! same `fine_radius_px` and the same coarse field, so both read the same cells.
//!
//! Parallel loops: `ops::par::for_rows_mut_n` over sample rows, blur rows and output rows. Every
//! value comes from a fixed set of inputs, so the bits do not depend on the thread count.

use std::sync::atomic::AtomicBool;

use terrane_core::ctx::Quality;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{fmath, par};
use terrane_core::region::Region;

use crate::cancelled;
use crate::pyramid::MaxPyramid;

/// Near-field radius in base pixels; beyond it the scan uses [`FAR_DIRS`] directions.
pub const NEAR_RADIUS_PX: f32 = 64.0;
/// Number of far-field directions.
pub const FAR_DIRS: usize = 8;
/// Largest number of near directions.
pub const MAX_NEAR_DIRS: u32 = 64;
/// Halo of a build tile (plan 2.6): the full-resolution march stays inside it.
pub const BUILD_HALO_PX: u32 = 256;
/// Number of entries of [`STEPS`].
pub const STEP_COUNT: usize = 16 + 12 * 8;

/// One step of the march: distance in base pixels and the pyramid level read there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub dist_px: f32,
    pub level: u8,
}

/// The step pattern (see the module documentation for the table).
pub const STEPS: [Step; STEP_COUNT] = build_steps();

const fn build_steps() -> [Step; STEP_COUNT] {
    let mut s = [Step {
        dist_px: 0.0,
        level: 0,
    }; STEP_COUNT];
    let mut i = 0;
    while i < 16 {
        s[i] = Step {
            dist_px: (i + 1) as f32,
            level: 0,
        };
        i += 1;
    }
    let mut k = 1u32;
    while k <= 12 {
        let mut j = 1u32;
        while j <= 8 {
            s[i] = Step {
                dist_px: (16 * (1 << (k - 1)) + j * (1 << k)) as f32,
                level: (k - 1) as u8,
            };
            i += 1;
            j += 1;
        }
        k += 1;
    }
    s
}

/// The 4 x 4 interleaved rotation (an ordered-dither matrix): entry `(gy & 3) * 4 + (gx & 3)`
/// gives the rotation index 0 ... 15 of sample `(gx, gy)`.
pub const ROTATION_4X4: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// Rotation fraction `r` in (0, 1) of world sample `(gx, gy)`.
pub fn rotation_fraction(gx: i64, gy: i64) -> f32 {
    (ROTATION_4X4[rotation_index(gx, gy)] as f32 + 0.5) / 16.0
}

/// Unit vector `(cos a, sin a)` of direction `i` of `n` with rotation fraction `r`:
/// `a = (i + r) * 2 pi / n`, counter-clockwise from east.
pub fn direction(i: usize, n: usize, r: f32) -> [f32; 2] {
    let a = (i as f32 + r) * (std::f32::consts::TAU / n.max(1) as f32);
    let (s, c) = fmath::sin_cos(a);
    [c, s]
}

/// Settings of one scan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HorizonParams {
    /// Largest scan distance in metres.
    pub radius_m: f64,
    /// Near-field directions: a multiple of 8, at most [`MAX_NEAR_DIRS`].
    pub near_dirs: u32,
    /// Scan every second pixel and upsample (the default below `Quality::Final`).
    pub half_res: bool,
    /// Full-resolution march limit in base pixels; farther steps use the coarse field.
    pub fine_radius_px: u32,
    /// The 5 x 5 depth-aware blur that removes the rotation pattern.
    pub blur: bool,
    /// Also compute the bent normal (3 channels).
    pub bent_normal: bool,
    /// Also return the 8 far-direction horizon elevations (radians).
    pub horizon_angles: bool,
}

impl HorizonParams {
    /// Settings for a quality level: Draft 8 directions at half resolution, Preview 16 at half
    /// resolution, Final 16 at full resolution. `fine_radius_px` is unlimited (whole-image use);
    /// tiles call [`HorizonParams::with_halo`].
    pub fn for_quality(q: Quality, radius_m: f64) -> Self {
        let (near_dirs, half_res) = match q {
            Quality::Draft => (8, true),
            Quality::Preview => (16, true),
            Quality::Final => (16, false),
        };
        HorizonParams {
            radius_m,
            near_dirs,
            half_res,
            fine_radius_px: u32::MAX,
            blur: true,
            bent_normal: false,
            horizon_angles: false,
        }
    }

    /// The "high" setting: 32 near directions.
    pub fn high(mut self) -> Self {
        self.near_dirs = 32;
        self
    }

    /// Sample spacing in base pixels (2 at half resolution).
    pub fn stride(&self) -> u32 {
        if self.half_res { 2 } else { 1 }
    }

    /// Margin in base pixels that the blur and the upsampling read around the output.
    pub fn margin_px(&self) -> u32 {
        let s = self.stride();
        let blur = if self.blur { 2 } else { 0 };
        (blur + 1) * s + s
    }

    /// Pyramid level of the last full-resolution step (cell size `2^level`).
    pub fn fine_level(&self) -> u8 {
        STEPS
            .iter()
            .filter(|st| st.dist_px <= self.fine_radius_px as f32)
            .map(|st| st.level)
            .max()
            .unwrap_or(0)
    }

    /// The halo in base pixels a tile's fine field needs around the output region so that every
    /// full-resolution step reads a cell fully inside it (then the tile equals the direct result
    /// at the same context resolution).
    pub fn halo_px(&self) -> u32 {
        let cell = 1u32 << self.fine_level();
        self.fine_radius_px
            .saturating_add(cell)
            .saturating_add(1)
            .saturating_add(self.margin_px())
    }

    /// The largest `fine_radius_px` whose [`HorizonParams::halo_px`] fits in `halo` (0 if none).
    pub fn with_halo(mut self, halo: u32) -> Self {
        let mut r = halo;
        loop {
            self.fine_radius_px = r;
            if self.halo_px() <= halo || r == 0 {
                return self;
            }
            r -= 1;
        }
    }

    /// Checks the settings.
    pub fn validate(&self) -> Result<(), NodeError> {
        if !(self.radius_m.is_finite() && self.radius_m > 0.0) {
            return Err(NodeError::bad_param(
                "radius",
                "must be a positive distance",
            ));
        }
        if self.near_dirs == 0 || !self.near_dirs.is_multiple_of(8) || self.near_dirs > 64 {
            return Err(NodeError::bad_param(
                "directions",
                "must be 8, 16, 24 ... 64",
            ));
        }
        Ok(())
    }
}

/// Results of a scan, all on the output region.
#[derive(Clone, Debug)]
pub struct HorizonOutput {
    /// Sky visibility `mean(cos^2 e)`, 0 ... 1 (1 on open ground).
    pub ao: Field,
    /// Unit bent normal (x east, y north, z up), 3 channels, if requested.
    pub bent_normal: Option<Field>,
    /// Horizon elevation in radians (>= 0) of the 8 far directions, if requested. Direction `j`
    /// points at azimuth `(j + r) * 45` degrees with the pixel's rotation fraction `r`.
    pub horizon: Option<Field>,
}

/// The coarse world field of the scan (`ctx.coarse`, context resolution): heights and their max
/// pyramid. Build it once per request (in `prepare`) and share it between tiles.
#[derive(Clone, Debug)]
pub struct CoarseHeights {
    heights: Field,
    pyramid: MaxPyramid,
}

impl CoarseHeights {
    /// Wraps a coarse height field (channel 0). Errors on an empty field.
    pub fn new(heights: &Field) -> Result<Self, NodeError> {
        Ok(CoarseHeights {
            pyramid: MaxPyramid::build(heights, 0)?,
            heights: heights.clone(),
        })
    }

    /// The coarse heights.
    pub fn heights(&self) -> &Field {
        &self.heights
    }

    /// Their max pyramid.
    pub fn pyramid(&self) -> &MaxPyramid {
        &self.pyramid
    }
}

/// One pyramid level prepared for the inner loop: data, origin, size and the range of cells
/// that are fully inside the base region.
struct Lv<'a> {
    data: &'a [f32],
    x0: i64,
    y0: i64,
    w: i64,
    /// Fully covered cells: `cx in full[0]..=full[1]`, `cy in full[2]..=full[3]`.
    full: [i64; 4],
}

impl<'a> Lv<'a> {
    fn levels(p: &'a MaxPyramid) -> Vec<Lv<'a>> {
        let b = p.base();
        let [bx, by] = b.world_px();
        (0..p.len())
            .filter_map(|l| {
                let f = p.level(l)?;
                let s = 1i64 << l;
                let [x0, y0] = f.region.world_px();
                Some(Lv {
                    data: f.data(),
                    x0,
                    y0,
                    w: f.region.w as i64,
                    full: [
                        -((-bx).div_euclid(s)),
                        (bx + b.w as i64).div_euclid(s) - 1,
                        -((-by).div_euclid(s)),
                        (by + b.h as i64).div_euclid(s) - 1,
                    ],
                })
            })
            .collect()
    }

    /// The value of cell `(cx, cy)` if it is fully covered (see [`MaxPyramid::full_cell`]).
    #[inline]
    fn full(&self, cx: i64, cy: i64) -> Option<f32> {
        if cx < self.full[0] || cx > self.full[1] || cy < self.full[2] || cy > self.full[3] {
            return None;
        }
        Some(self.data[((cy - self.y0) * self.w + (cx - self.x0)) as usize])
    }
}

/// Level 0 of the fine field: heights and their world origin and size.
struct BaseLevel<'a> {
    data: &'a [f32],
    x0: i64,
    y0: i64,
    w: i64,
    h: i64,
}

struct Scanner<'a> {
    fine: Vec<Lv<'a>>,
    base: BaseLevel<'a>,
    coarse: Option<(&'a CoarseHeights, i64)>,
    coarse_lv: Vec<Lv<'a>>,
    /// Coarse pyramid level for each fine step level (`None`: bilinear on coarse level 0).
    coarse_level: [Option<usize>; 16],
    coarse_origin: [i64; 2],
    px_m: f32,
    fine_radius: f32,
    near_steps: usize,
    far_steps: std::ops::Range<usize>,
    near_n: usize,
    /// `[rotation][dir]`
    near_dirs: Vec<Vec<[f32; 2]>>,
    far_dirs: Vec<[[f32; 2]; FAR_DIRS]>,
    near_to_far: Vec<Vec<u8>>,
}

impl<'a> Scanner<'a> {
    /// Prepares the direction tables, the step ranges and the pyramid levels of one scan.
    /// `coarse` is the coarse field with its pixel size as a multiple of `px`.
    fn new(
        fine: &'a MaxPyramid,
        coarse: Option<(&'a CoarseHeights, i64)>,
        p: &HorizonParams,
        px: f64,
    ) -> Result<Self, NodeError> {
        let radius_px = (p.radius_m / px) as f32;
        let near_r = radius_px.min(NEAR_RADIUS_PX);
        let near_steps = steps_upto(near_r);
        let far_start = near_steps.max(steps_upto(NEAR_RADIUS_PX));
        let far_steps = far_start..steps_upto(radius_px).max(far_start);
        let near_n = p.near_dirs as usize;
        let (near_dirs, far_dirs, near_to_far) = direction_tables(near_n);
        let l0 = fine
            .level(0)
            .ok_or_else(|| NodeError::Contract("empty pyramid".into()))?;
        let [base_x0, base_y0] = l0.region.world_px();
        Ok(Scanner {
            fine: Lv::levels(fine),
            base: BaseLevel {
                data: l0.data(),
                x0: base_x0,
                y0: base_y0,
                w: l0.region.w as i64,
                h: l0.region.h as i64,
            },
            coarse,
            coarse_lv: coarse
                .map(|(c, _)| Lv::levels(&c.pyramid))
                .unwrap_or_default(),
            coarse_level: coarse_levels(coarse.map(|(_, f)| f)),
            coarse_origin: coarse
                .map(|(c, _)| c.heights.region.world_px())
                .unwrap_or([0, 0]),
            px_m: px as f32,
            fine_radius: p.fine_radius_px as f32,
            near_steps,
            far_steps,
            near_n,
            near_dirs,
            far_dirs,
            near_to_far,
        })
    }

    /// Height and slope distance (base pixels) of one step, `None` where there is no data.
    /// Inside the fine radius the fine field is read first; where it has no full cell, and
    /// beyond the fine radius, the coarse field.
    fn sample(&self, wx: i64, wy: i64, st: &Step, dir: [f32; 2]) -> Option<(f32, f32)> {
        let ox = st.dist_px * dir[0];
        let oy = st.dist_px * dir[1];
        let sx = wx + ifloor(0.5 + ox);
        let sy = wy + ifloor(0.5 + oy);
        if st.dist_px <= self.fine_radius {
            let fine = if st.level == 0 {
                self.fine_bilinear(wx, wy, ox, oy, st.dist_px)
            } else {
                self.fine_pyramid(wx, wy, sx, sy, st.level)
            };
            if fine.is_some() {
                return fine;
            }
        }
        let (_, factor) = self.coarse?;
        match self.coarse_level[st.level as usize] {
            Some(m) => self.coarse_pyramid(wx, wy, sx, sy, factor, m),
            None => self.coarse_bilinear(wx, wy, ox, oy, st.dist_px),
        }
    }

    /// Bilinear fine height at offset `(ox, oy)` from pixel `(wx, wy)` (pixel centres at
    /// integers); the slope distance is `dist` itself.
    fn fine_bilinear(&self, wx: i64, wy: i64, ox: f32, oy: f32, dist: f32) -> Option<(f32, f32)> {
        let (ix, iy) = (ifloor(ox), ifloor(oy));
        let (fx, fy) = (ix as f32, iy as f32);
        let (x0, y0) = (wx + ix, wy + iy);
        let b = &self.base;
        let (lx, ly) = (x0 - b.x0, y0 - b.y0);
        if !(lx >= 0 && ly >= 0 && lx + 1 < b.w && ly + 1 < b.h) {
            return None;
        }
        let w = b.w as usize;
        let d = b.data;
        let i = ly as usize * w + lx as usize;
        let (tx, ty) = (ox - fx, oy - fy);
        let v = fmath::lerp(
            fmath::lerp(d[i], d[i + 1], tx),
            fmath::lerp(d[i + w], d[i + w + 1], tx),
            ty,
        );
        v.is_finite().then_some((v, dist))
    }

    /// The fine max-pyramid cell of `level` that holds pixel `(sx, sy)`, if fully covered.
    fn fine_pyramid(&self, wx: i64, wy: i64, sx: i64, sy: i64, level: u8) -> Option<(f32, f32)> {
        let (cx, cy) = (sx >> level, sy >> level);
        let v = self.fine.get(level as usize)?.full(cx, cy)?;
        Some((v, cell_dist(wx, wy, cx, cy, 1i64 << level)))
    }

    /// The coarse max-pyramid cell of level `m` that holds pixel `(sx, sy)`; `factor` is the
    /// coarse pixel size in fine pixels.
    fn coarse_pyramid(
        &self,
        wx: i64,
        wy: i64,
        sx: i64,
        sy: i64,
        factor: i64,
        m: usize,
    ) -> Option<(f32, f32)> {
        let (cx, cy) = (sx.div_euclid(factor) >> m, sy.div_euclid(factor) >> m);
        let v = self.coarse_lv.get(m)?.full(cx, cy)?;
        Some((v, cell_dist(wx, wy, cx, cy, factor << m)))
    }

    /// Bilinear coarse height (in f64 positions) at offset `(ox, oy)` from fine pixel
    /// `(wx, wy)`; the slope distance is `dist` itself.
    fn coarse_bilinear(&self, wx: i64, wy: i64, ox: f32, oy: f32, dist: f32) -> Option<(f32, f32)> {
        let (c, f) = self.coarse?;
        let h = &c.heights;
        let [cx0, cy0] = self.coarse_origin;
        let fx = (wx as f64 + 0.5 + ox as f64) / f as f64 - 0.5 - cx0 as f64;
        let fy = (wy as f64 + 0.5 + oy as f64) / f as f64 - 0.5 - cy0 as f64;
        let x0 = fx.floor();
        let y0 = fy.floor();
        if x0 < 0.0 || y0 < 0.0 || x0 + 1.0 >= h.region.w as f64 || y0 + 1.0 >= h.region.h as f64 {
            return None;
        }
        let tx = (fx - x0) as f32;
        let ty = (fy - y0) as f32;
        let (xi, yi) = (x0 as u32, y0 as u32);
        let a = h.get(xi, yi, 0)?;
        let b = h.get(xi + 1, yi, 0)?;
        let cc = h.get(xi, yi + 1, 0)?;
        let d = h.get(xi + 1, yi + 1, 0)?;
        let v = fmath::lerp(fmath::lerp(a, b, tx), fmath::lerp(cc, d, tx), ty);
        v.is_finite().then_some((v, dist))
    }

    fn march(
        &self,
        wx: i64,
        wy: i64,
        h0: f32,
        dir: [f32; 2],
        steps: std::ops::Range<usize>,
    ) -> f32 {
        let mut smax = 0.0f32;
        for st in &STEPS[steps] {
            match self.sample(wx, wy, st, dir) {
                Some((v, dist)) => {
                    let s = (v - h0) / (dist * self.px_m);
                    if s > smax {
                        smax = s;
                    }
                }
                None => break,
            }
        }
        smax
    }

    /// Slopes of the near directions (combined with the far field) and of the far directions.
    /// `rot` is the sample's index into [`ROTATION_4X4`].
    fn scan_point(
        &self,
        (wx, wy): (i64, i64),
        rot: usize,
        h0: f32,
        near: &mut [f32],
        far: &mut [f32; FAR_DIRS],
    ) {
        for (j, d) in self.far_dirs[rot].iter().enumerate() {
            far[j] = self.march(wx, wy, h0, *d, self.far_steps.clone());
        }
        for (i, d) in self.near_dirs[rot].iter().enumerate() {
            let s = self.march(wx, wy, h0, *d, 0..self.near_steps);
            near[i] = s.max(far[self.near_to_far[rot][i] as usize]);
        }
    }
}

/// Near directions, far directions and the nearest far direction of each near one, for each of
/// the 16 rotations of [`ROTATION_4X4`].
#[allow(clippy::type_complexity)]
pub fn direction_tables(
    near_n: usize,
) -> (Vec<Vec<[f32; 2]>>, Vec<[[f32; 2]; FAR_DIRS]>, Vec<Vec<u8>>) {
    let mut near_dirs = Vec::with_capacity(16);
    let mut far_dirs = Vec::with_capacity(16);
    let mut near_to_far = Vec::with_capacity(16);
    for &rk in &ROTATION_4X4 {
        let r = (rk as f32 + 0.5) / 16.0;
        near_dirs.push(
            (0..near_n)
                .map(|i| direction(i, near_n, r))
                .collect::<Vec<_>>(),
        );
        let mut fd = [[0.0f32; 2]; FAR_DIRS];
        for (j, d) in fd.iter_mut().enumerate() {
            *d = direction(j, FAR_DIRS, r);
        }
        far_dirs.push(fd);
        // Both sets share r, so the nearest far azimuth of near direction i is
        // round((i + r) * 8 / n - r) mod 8.
        near_to_far.push(
            (0..near_n)
                .map(|i| {
                    let t = (i as f32 + r) * FAR_DIRS as f32 / near_n as f32 - r;
                    (t.round() as i64).rem_euclid(FAR_DIRS as i64) as u8
                })
                .collect::<Vec<_>>(),
        );
    }
    (near_dirs, far_dirs, near_to_far)
}

/// The coarse pyramid level read by each fine step level: the largest level `m` whose cell
/// (`factor << m` fine pixels) still fits in the step's cell; `None` (bilinear on coarse level 0)
/// where the step's cell is smaller than one coarse pixel, or without a coarse field.
pub fn coarse_levels(factor: Option<i64>) -> [Option<usize>; 16] {
    let mut coarse_level = [None; 16];
    if let Some(f) = factor {
        for (l, cl) in coarse_level.iter_mut().enumerate() {
            let cell = 1i64 << l;
            if cell >= f {
                let mut m = 0usize;
                while (f << (m + 1)) <= cell {
                    m += 1;
                }
                *cl = Some(m);
            }
        }
    }
    coarse_level
}

/// The distance (base pixels) a cell's slope is measured over: from the centre of pixel
/// `(wx, wy)` to the centre of cell `(cx, cy)` of size `c` base pixels, plus `(c - 1) / 2`. For
/// a single pixel this is the exact distance; for a larger cell the maximum lies on average about
/// half a cell beyond its centre on rising ground, which the second term accounts for.
pub fn cell_dist(wx: i64, wy: i64, cx: i64, cy: i64, c: i64) -> f32 {
    let half = (c - 1) as f32 * 0.5;
    let dx = (cx * c - wx) as f32 + half;
    let dy = (cy * c - wy) as f32 + half;
    (dx * dx + dy * dy).sqrt() + half
}

/// `floor(x)` as an integer, exact for finite `|x| < 2^62` (no libm call in the inner loop).
#[inline]
fn ifloor(x: f32) -> i64 {
    let t = x as i64;
    if (t as f32) > x { t - 1 } else { t }
}

/// The number of [`STEPS`] whose distance is at most `r` base pixels.
pub fn steps_upto(r: f32) -> usize {
    STEPS.iter().take_while(|s| s.dist_px <= r).count()
}

/// Relative tolerance of the check that the coarse pixel size is a whole multiple of the fine one.
const RATIO_TOL: f64 = 1e-9;
/// Depth sigma of the depth-aware blur and upsampling, in sample spacings: the weight of a
/// neighbour falls to 1/2 at a height step of this many sample spacings (in metres).
pub const DEPTH_SIGMA_SAMPLES: f64 = 2.0;
/// Per-axis weights of the 5 x 5 blur: a 5-tap tent with half weight at the rim, which averages
/// the 4 x 4 rotation pattern exactly.
pub const BLUR_TAPS: [f32; 5] = [0.5, 1.0, 1.0, 1.0, 0.5];
/// Half width of the blur in samples.
pub const BLUR_RADIUS: i64 = 2;
/// A bent normal shorter than this has no direction; the output is straight up.
const MIN_NORMAL_LEN: f32 = 1e-12;

/// Channels of a raw (and blurred) sample: sky visibility.
const RAW_AO: usize = 0;
/// 1 where the sample has a height, 0 where it has none.
const RAW_VALID: usize = 1;
/// The sample's height (metres), for the depth-aware weights.
const RAW_HEIGHT: usize = 2;
/// First of the 3 bent-normal channels (unnormalised), if requested.
const RAW_BENT: usize = 3;

/// The channels of a raw sample: [`RAW_AO`], [`RAW_VALID`], [`RAW_HEIGHT`], then the bent normal
/// (3, if requested) and the [`FAR_DIRS`] horizon angles (if requested).
#[derive(Clone, Copy)]
struct RawLayout {
    channels: usize,
    bent: bool,
    horizon: bool,
    /// First horizon-angle channel.
    horizon_channel: usize,
}

impl RawLayout {
    fn new(p: &HorizonParams) -> Self {
        let horizon_channel = RAW_BENT + if p.bent_normal { 3 } else { 0 };
        RawLayout {
            channels: horizon_channel + if p.horizon_angles { FAR_DIRS } else { 0 },
            bent: p.bent_normal,
            horizon: p.horizon_angles,
            horizon_channel,
        }
    }

    /// Writes the value of open ground (sky visibility 1, normal straight up, no horizon).
    fn write_open_sky(&self, o: &mut [f32]) {
        o.fill(0.0);
        o[RAW_AO] = 1.0;
        if self.bent {
            o[RAW_BENT + 2] = 1.0;
        }
    }
}

/// The sample grid of one scan in world sample indices: sample `(gx, gy)` sits on world pixel
/// `(gx * stride, gy * stride)`; `min ..= max` covers the output region.
struct SampleGrid {
    stride: i64,
    min: [i64; 2],
    max: [i64; 2],
    /// Sample spacing in metres.
    spacing_m: f64,
}

impl SampleGrid {
    fn new(out: Region, p: &HorizonParams, px: f64) -> Self {
        let s = p.stride() as i64;
        let [ox, oy] = out.world_px();
        let up = if s > 1 { 1 } else { 0 };
        SampleGrid {
            stride: s,
            min: [ox.div_euclid(s), oy.div_euclid(s)],
            max: [
                (ox + out.w as i64 - 1).div_euclid(s) + up,
                (oy + out.h as i64 - 1).div_euclid(s) + up,
            ],
            spacing_m: px * s as f64,
        }
    }

    /// The grid region grown by `margin` samples on every side.
    fn region(&self, margin: i64) -> Region {
        grid_region(
            self.spacing_m,
            [self.min[0] - margin, self.min[1] - margin],
            [self.max[0] + margin, self.max[1] + margin],
        )
    }
}

/// Finite fine heights by world pixel.
struct HeightLookup<'a> {
    data: &'a [f32],
    x0: i64,
    y0: i64,
    w: i64,
    h: i64,
    channels: usize,
}

impl<'a> HeightLookup<'a> {
    fn new(height: &'a Field) -> Self {
        let [x0, y0] = height.region.world_px();
        HeightLookup {
            data: height.data(),
            x0,
            y0,
            w: height.region.w as i64,
            h: height.region.h as i64,
            channels: height.channels as usize,
        }
    }

    fn at(&self, wx: i64, wy: i64) -> Option<f32> {
        let (x, y) = (wx - self.x0, wy - self.y0);
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        let v = self.data[(y * self.w + x) as usize * self.channels];
        v.is_finite().then_some(v)
    }
}

/// Index of sample `(gx, gy)` into [`ROTATION_4X4`].
#[inline]
fn rotation_index(gx: i64, gy: i64) -> usize {
    (gy & 3) as usize * 4 + (gx & 3) as usize
}

/// Runs the horizon scan on `out`.
///
/// `height` is the fine field (the tile plus [`HorizonParams::halo_px`] in tiles; the whole image
/// in direct mode) and must cover `out` on the same grid. `coarse` is the coarse world field (its
/// pixel size an integer multiple of the fine one, on the same world lattice). Without `coarse`
/// the scan reaches at most `fine_radius_px`. Errors: bad settings, mismatched grids, cancel.
pub fn horizon_scan(
    height: &Field,
    out: Region,
    coarse: Option<&CoarseHeights>,
    p: &HorizonParams,
    cancel: Option<&AtomicBool>,
) -> Result<HorizonOutput, NodeError> {
    p.validate()?;
    if !height.region.same_grid(&out) || out.is_empty() {
        return Err(NodeError::Contract(
            "horizon scan: output region not on the height field's grid".into(),
        ));
    }
    let px = height.region.px;
    let coarse = coarse_factor(coarse, px)?;
    let fine = MaxPyramid::build_levels(height, 0, p.fine_level() as u32)?;
    let scanner = Scanner::new(&fine, coarse, p, px)?;
    let grid = SampleGrid::new(out, p, px);
    let layout = RawLayout::new(p);
    let heights = HeightLookup::new(height);

    let blur_margin = if p.blur { BLUR_RADIUS } else { 0 };
    let raw = scan_raw(&scanner, &grid, blur_margin, layout, &heights, cancel);
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    let sigma = (DEPTH_SIGMA_SAMPLES * px * grid.stride as f64) as f32;
    let blurred = if p.blur {
        blur_raw(&raw, &grid, layout, sigma, cancel)
    } else {
        raw
    };
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    Ok(upsample(&blurred, out, &grid, layout, &heights, sigma))
}

/// The coarse field with its pixel size as a whole multiple of the fine pixel size `px`.
pub fn coarse_factor(
    coarse: Option<&CoarseHeights>,
    px: f64,
) -> Result<Option<(&CoarseHeights, i64)>, NodeError> {
    let Some(c) = coarse else {
        return Ok(None);
    };
    let ratio = c.heights.region.px / px;
    let f = ratio.round();
    if !(f >= 1.0 && (ratio - f).abs() < RATIO_TOL * f) {
        return Err(NodeError::Contract(format!(
            "horizon scan: coarse pixel size {} is not a whole multiple of {px}",
            c.heights.region.px
        )));
    }
    Ok(Some((c, f as i64)))
}

/// Scans every sample of the grid grown by `margin` samples (see [`RawLayout`] for the
/// channels).
fn scan_raw(
    scanner: &Scanner,
    grid: &SampleGrid,
    margin: i64,
    layout: RawLayout,
    heights: &HeightLookup,
    cancel: Option<&AtomicBool>,
) -> Field {
    let raw_region = grid.region(margin);
    let raw_channels = layout.channels;
    let mut raw = Field::with_channels(FieldKind::Scalar, raw_region, raw_channels as u8);
    let rw = raw_region.w as usize;
    let [rx0, ry0] = raw_region.world_px();
    let s = grid.stride;
    par::for_rows_mut(&mut raw, |rows, band| {
        if cancelled(cancel) {
            return;
        }
        let mut near = vec![0.0f32; scanner.near_n];
        let mut far = [0.0f32; FAR_DIRS];
        for (r, y) in rows.enumerate() {
            let gy = ry0 + y as i64;
            for x in 0..rw {
                let gx = rx0 + x as i64;
                let i = r * rw + x;
                let o = &mut band[i * raw_channels..(i + 1) * raw_channels];
                let (wx, wy) = (gx * s, gy * s);
                let Some(h0) = heights.at(wx, wy) else {
                    layout.write_open_sky(o);
                    continue;
                };
                let rot = rotation_index(gx, gy);
                scanner.scan_point((wx, wy), rot, h0, &mut near, &mut far);
                write_raw_sample(scanner, layout, o, rot, h0, &near, &far);
            }
        }
    });
    raw
}

/// Writes the raw channels of one sample from its near and far slopes.
fn write_raw_sample(
    scanner: &Scanner,
    layout: RawLayout,
    o: &mut [f32],
    rot: usize,
    h0: f32,
    near: &[f32],
    far: &[f32; FAR_DIRS],
) {
    o[RAW_VALID] = 1.0;
    o[RAW_HEIGHT] = h0;
    let mut ao = 0.0f32;
    for sl in near.iter() {
        ao += 1.0 / (1.0 + sl * sl);
    }
    o[RAW_AO] = ao / scanner.near_n as f32;
    if layout.bent {
        let mut v = [0.0f32; 3];
        for (i, sl) in near.iter().enumerate() {
            let e = fmath::atan(*sl);
            let w = 1.0 / (1.0 + sl * sl);
            let tb = 0.5 * (e + std::f32::consts::FRAC_PI_2);
            let (sb, cb) = fmath::sin_cos(tb);
            let d = scanner.near_dirs[rot][i];
            v[0] += w * cb * d[0];
            v[1] += w * cb * d[1];
            v[2] += w * sb;
        }
        o[RAW_BENT..RAW_BENT + 3].copy_from_slice(&v);
    }
    if layout.horizon {
        let mut best = *far;
        for (i, sl) in near.iter().enumerate() {
            let j = scanner.near_to_far[rot][i] as usize;
            best[j] = best[j].max(*sl);
        }
        for (j, b) in best.iter().enumerate() {
            o[layout.horizon_channel + j] = fmath::atan(*b);
        }
    }
}

/// The depth-aware 5 x 5 blur of the sky visibility and the bent normal on the sample grid.
fn blur_raw(
    raw: &Field,
    grid: &SampleGrid,
    layout: RawLayout,
    sigma: f32,
    cancel: Option<&AtomicBool>,
) -> Field {
    let raw_channels = layout.channels;
    let br = grid.region(0);
    let mut b = Field::with_channels(FieldKind::Scalar, br, raw_channels as u8);
    let bw = br.w as usize;
    let [bx0, by0] = br.world_px();
    let raw_view = GridRef::new(raw);
    par::for_rows_mut(&mut b, |rows, band| {
        if cancelled(cancel) {
            return;
        }
        let mut acc = vec![0.0f32; raw_channels];
        for (r, y) in rows.enumerate() {
            let gy = by0 + y as i64;
            for x in 0..bw {
                let gx = bx0 + x as i64;
                let i = r * bw + x;
                let o = &mut band[i * raw_channels..(i + 1) * raw_channels];
                let c = raw_view.at(gx, gy);
                if c[RAW_VALID] == 0.0 {
                    o.copy_from_slice(c);
                    continue;
                }
                let hc = c[RAW_HEIGHT];
                acc.fill(0.0);
                let mut wsum = 0.0f32;
                for (j, wy) in BLUR_TAPS.iter().enumerate() {
                    for (i, wx) in BLUR_TAPS.iter().enumerate() {
                        let n =
                            raw_view.at(gx + i as i64 - BLUR_RADIUS, gy + j as i64 - BLUR_RADIUS);
                        if n[RAW_VALID] == 0.0 {
                            continue;
                        }
                        let dh = (n[RAW_HEIGHT] - hc) / sigma;
                        let w = wx * wy / (1.0 + dh * dh);
                        wsum += w;
                        acc[RAW_AO] += w * n[RAW_AO];
                        if layout.bent {
                            for k in RAW_BENT..RAW_BENT + 3 {
                                acc[k] += w * n[k];
                            }
                        }
                    }
                }
                o.copy_from_slice(c);
                o[RAW_AO] = acc[RAW_AO] / wsum;
                if layout.bent {
                    for k in RAW_BENT..RAW_BENT + 3 {
                        o[k] = acc[k] / wsum;
                    }
                }
            }
        }
    });
    b
}

/// Depth-aware bilinear upsampling of the sample grid onto the output region.
fn upsample(
    blurred: &Field,
    out: Region,
    grid: &SampleGrid,
    layout: RawLayout,
    heights: &HeightLookup,
    sigma: f32,
) -> HorizonOutput {
    let mut ao = Field::new(FieldKind::Mask, out);
    ao.unit = Unit::Ratio;
    let mut bent = layout
        .bent
        .then(|| Field::with_channels(FieldKind::Scalar, out, 3));
    let mut hor = layout.horizon.then(|| {
        let mut f = Field::with_channels(FieldKind::Scalar, out, FAR_DIRS as u8);
        f.unit = Unit::Radians;
        f
    });
    let mut outs: Vec<&mut Field> = vec![&mut ao];
    if let Some(b) = bent.as_mut() {
        outs.push(b);
    }
    if let Some(h) = hor.as_mut() {
        outs.push(h);
    }
    let [ox, oy] = out.world_px();
    let ow = out.w as usize;
    let s = grid.stride;
    let blurred_view = GridRef::new(blurred);
    par::for_rows_mut_n(&mut outs, |rows, bands| {
        let mut acc = vec![0.0f32; layout.channels];
        for (r, y) in rows.enumerate() {
            let wy = oy + y as i64;
            for x in 0..ow {
                let wx = ox + x as i64;
                let pixel_height = heights.at(wx, wy).unwrap_or(0.0);
                let gx0 = wx.div_euclid(s);
                let gy0 = wy.div_euclid(s);
                let tx = wx.rem_euclid(s) as f32 / s as f32;
                let ty = wy.rem_euclid(s) as f32 / s as f32;
                acc.fill(0.0);
                let mut wsum = 0.0f32;
                for (j, wyb) in [1.0 - ty, ty].into_iter().enumerate() {
                    for (i, wxb) in [1.0 - tx, tx].into_iter().enumerate() {
                        let wb = wxb * wyb;
                        if wb == 0.0 {
                            continue;
                        }
                        let n = blurred_view.at(gx0 + i as i64, gy0 + j as i64);
                        if n[RAW_VALID] == 0.0 {
                            continue;
                        }
                        let dh = (n[RAW_HEIGHT] - pixel_height) / sigma;
                        let w = wb / (1.0 + dh * dh);
                        wsum += w;
                        for (a, v) in acc.iter_mut().zip(n) {
                            *a += w * v;
                        }
                    }
                }
                if wsum > 0.0 {
                    for a in acc.iter_mut() {
                        *a /= wsum;
                    }
                } else {
                    layout.write_open_sky(&mut acc);
                }
                write_output_pixel(&acc, layout, r * ow + x, bands);
            }
        }
    });
    HorizonOutput {
        ao,
        bent_normal: bent,
        horizon: hor,
    }
}

/// Writes output pixel `i` from its upsampled raw channels `acc`: the clamped sky visibility,
/// the normalised bent normal and the horizon angles, each into its own band.
fn write_output_pixel(acc: &[f32], layout: RawLayout, i: usize, bands: &mut [&mut [f32]]) {
    bands[0][i] = acc[RAW_AO].clamp(0.0, 1.0);
    let mut k = 1;
    if layout.bent {
        let v = [acc[RAW_BENT], acc[RAW_BENT + 1], acc[RAW_BENT + 2]];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let n = if l > MIN_NORMAL_LEN {
            [v[0] / l, v[1] / l, v[2] / l]
        } else {
            [0.0, 0.0, 1.0]
        };
        bands[k][i * 3..i * 3 + 3].copy_from_slice(&n);
        k += 1;
    }
    if layout.horizon {
        let c = layout.horizon_channel;
        bands[k][i * FAR_DIRS..(i + 1) * FAR_DIRS].copy_from_slice(&acc[c..c + FAR_DIRS]);
    }
}

fn grid_region(px: f64, a: [i64; 2], b: [i64; 2]) -> Region {
    Region::on_grid(
        px,
        a[0],
        a[1],
        (b[0] - a[0] + 1) as u32,
        (b[1] - a[1] + 1) as u32,
    )
}

/// A sample grid with its origin cached for the inner loops.
struct GridRef<'a> {
    data: &'a [f32],
    x0: i64,
    y0: i64,
    w: usize,
    ch: usize,
}

impl<'a> GridRef<'a> {
    fn new(f: &'a Field) -> Self {
        let [x0, y0] = f.region.world_px();
        GridRef {
            data: f.data(),
            x0,
            y0,
            w: f.region.w as usize,
            ch: f.channels as usize,
        }
    }

    /// The channels of grid sample `(gx, gy)` (world sample indices); the grid always covers it.
    #[inline]
    fn at(&self, gx: i64, gy: i64) -> &'a [f32] {
        let i = ((gy - self.y0) as usize * self.w + (gx - self.x0) as usize) * self.ch;
        &self.data[i..i + self.ch]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deg(d: f32) -> f32 {
        fmath::to_radians(d)
    }

    #[test]
    fn tables_are_consistent() {
        assert_eq!(
            STEPS[0],
            Step {
                dist_px: 1.0,
                level: 0
            }
        );
        assert_eq!(STEPS[15].dist_px, 16.0);
        assert_eq!(
            STEPS[16],
            Step {
                dist_px: 18.0,
                level: 0
            }
        );
        assert_eq!(STEPS[23].dist_px, 32.0);
        assert_eq!(
            STEPS[24],
            Step {
                dist_px: 36.0,
                level: 1
            }
        );
        assert_eq!(
            STEPS[STEP_COUNT - 1],
            Step {
                dist_px: 65536.0,
                level: 11
            }
        );
        assert!(
            STEPS
                .windows(2)
                .all(|w| w[1].dist_px > w[0].dist_px && w[1].level >= w[0].level)
        );
        // Cells never reach back over the pixel itself, and never exceed half the step.
        for w in STEPS.windows(2) {
            let cell = (1u32 << w[1].level) as f32;
            assert!(cell <= (w[1].dist_px - w[0].dist_px).max(1.0));
        }
        let mut seen = [false; 16];
        for r in ROTATION_4X4 {
            seen[r as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
        let r = rotation_fraction(-3, 6);
        assert!(r > 0.0 && r < 1.0);
        assert_eq!(rotation_fraction(1, 2), rotation_fraction(5, -2));
        for n in [8usize, 16, 32] {
            for i in 0..n {
                let d = direction(i, n, 0.25);
                assert!((d[0] * d[0] + d[1] * d[1] - 1.0).abs() < 1e-6);
            }
        }
        let d = direction(2, 8, 0.0);
        assert!(d[0].abs() < 1e-6 && (d[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn params_halo_and_validation() {
        let p = HorizonParams::for_quality(Quality::Preview, 500.0);
        assert_eq!((p.near_dirs, p.half_res), (16, true));
        assert_eq!(p.stride(), 2);
        assert_eq!(HorizonParams::for_quality(Quality::Draft, 1.0).near_dirs, 8);
        let f = HorizonParams::for_quality(Quality::Final, 1.0);
        assert!(!f.half_res);
        assert_eq!(f.high().near_dirs, 32);
        for q in [Quality::Draft, Quality::Preview, Quality::Final] {
            for halo in [32u32, 64, 256] {
                let t = HorizonParams::for_quality(q, 500.0).with_halo(halo);
                assert!(t.halo_px() <= halo, "{q:?} {halo}");
                assert!(
                    t.fine_radius_px > halo / 2,
                    "{q:?} {halo}: {}",
                    t.fine_radius_px
                );
            }
        }
        assert_eq!(
            HorizonParams::for_quality(Quality::Final, 1.0)
                .with_halo(0)
                .fine_radius_px,
            0
        );
        let mut bad = p;
        bad.radius_m = -1.0;
        assert!(bad.validate().is_err());
        bad.radius_m = 10.0;
        bad.near_dirs = 12;
        assert!(bad.validate().is_err());
        bad.near_dirs = 72;
        assert!(bad.validate().is_err());
        assert!(p.validate().is_ok());
    }

    fn all_params() -> Vec<HorizonParams> {
        let mut v = Vec::new();
        for q in [Quality::Draft, Quality::Preview, Quality::Final] {
            let mut p = HorizonParams::for_quality(q, 300.0);
            p.bent_normal = true;
            p.horizon_angles = true;
            v.push(p);
        }
        v
    }

    #[test]
    fn flat_plane_gives_ao_one() {
        let r = Region::on_grid(3.0, -17, 9, 70, 50);
        let h = Field::filled(FieldKind::Height, r, 250.0);
        let out = Region::on_grid(3.0, -10, 15, 40, 30);
        for p in all_params() {
            let o = horizon_scan(&h, out, None, &p, None).unwrap();
            assert_eq!(o.ao.region, out);
            assert!(o.ao.data().iter().all(|&v| v == 1.0), "{p:?}");
            let b = o.bent_normal.unwrap();
            for px in b.data().chunks(3) {
                assert!(px[0].abs() < 1e-6 && px[1].abs() < 1e-6 && (px[2] - 1.0).abs() < 1e-6);
            }
            assert!(o.horizon.unwrap().data().iter().all(|&v| v == 0.0));
        }
    }

    fn v_valley(r: Region, alpha: f32, xc: i64) -> Field {
        let t = fmath::tan(deg(alpha));
        Field::from_fn(FieldKind::Height, r, |x, _, _| {
            ((r.world_px()[0] + x as i64 - xc).abs() as f32) * r.px as f32 * t
        })
    }

    #[test]
    fn v_valley_sky_visibility_within_3_percent() {
        // Infinite V: ao = mean over azimuths of 1 / (1 + cos^2(phi) tan^2(a)) = cos(a).
        let px = 2.0;
        let r = Region::on_grid(px, -300, -40, 600, 80);
        for alpha in [20.0f32, 35.0, 50.0] {
            let h = v_valley(r, alpha, 0);
            let expect = fmath::cos(deg(alpha));
            let out = Region::on_grid(px, -2, -2, 4, 4);
            for p in all_params() {
                let mut p = p;
                p.radius_m = 250.0 * px;
                let o = horizon_scan(&h, out, None, &p, None).unwrap();
                let got = o.ao.get(2, 2, 0).unwrap();
                let err = (got - expect).abs() / expect;
                assert!(
                    err <= 0.03,
                    "alpha {alpha} {p:?}: {got} vs {expect} ({err})"
                );
                // The horizon angles across the valley are the wall slope.
                let hz = o.horizon.unwrap();
                let max = (0..8)
                    .map(|c| hz.get(2, 2, c).unwrap())
                    .fold(0.0f32, f32::max);
                assert!((max - deg(alpha)).abs() < deg(3.0), "{max} vs {alpha}");
                // Bent normal straight up at the bottom (symmetric valley).
                let b = o.bent_normal.unwrap();
                assert!(b.get(2, 2, 2).unwrap() > 0.99);
            }
        }
    }

    #[test]
    fn cone_pit_sky_visibility_within_3_percent() {
        // Centre of a conical pit of slope a: horizon a in every direction, ao = cos^2(a).
        let px = 1.0;
        let r = Region::on_grid(px, -160, -160, 320, 320);
        for alpha in [15.0f32, 30.0, 45.0] {
            let t = fmath::tan(deg(alpha));
            let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                let dx = (x as f32 - 160.0) * px as f32;
                let dy = (y as f32 - 160.0) * px as f32;
                (dx * dx + dy * dy).sqrt().min(120.0) * t
            });
            let expect = 1.0 / (1.0 + t * t);
            let out = Region::on_grid(px, -2, -2, 4, 4);
            for mut p in all_params() {
                p.radius_m = 150.0;
                let o = horizon_scan(&h, out, None, &p, None).unwrap();
                let got = o.ao.get(2, 2, 0).unwrap();
                let err = (got - expect).abs() / expect;
                assert!(
                    err <= 0.03,
                    "alpha {alpha} {p:?}: {got} vs {expect} ({err})"
                );
            }
        }
    }

    #[test]
    fn slope_bends_the_normal_downhill() {
        let r = Region::on_grid(1.0, 0, 0, 200, 200);
        let h = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 0.5);
        let mut p = HorizonParams::for_quality(Quality::Final, 80.0);
        p.bent_normal = true;
        let out = Region::on_grid(1.0, 98, 98, 4, 4);
        let o = horizon_scan(&h, out, None, &p, None).unwrap();
        let b = o.bent_normal.unwrap();
        assert!(b.get(1, 1, 0).unwrap() < -0.1, "{:?}", b.get(1, 1, 0));
        assert!(b.get(1, 1, 1).unwrap().abs() < 0.05);
        assert!(o.ao.get(1, 1, 0).unwrap() < 1.0);
    }

    fn hills(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let wx = (r.world_px()[0] + x as i64) as f32;
            let wy = (r.world_px()[1] + y as i64) as f32;
            60.0 * fmath::sin(wx * 0.043) * fmath::cos(wy * 0.031)
                + 30.0 * fmath::sin(wx * 0.013 + wy * 0.021)
                + 8.0 * fmath::sin(wx * 0.31) * fmath::sin(wy * 0.27)
        })
    }

    fn coarse_of(h: &Field, factor: u32) -> CoarseHeights {
        let r = h.region.align_to(factor);
        let [bx, by] = h.region.world_px();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let lx = (r.world_px()[0] + x as i64 - bx).clamp(0, h.region.w as i64 - 1);
            let ly = (r.world_px()[1] + y as i64 - by).clamp(0, h.region.h as i64 - 1);
            h.get(lx as u32, ly as u32, 0).unwrap()
        });
        let c = terrane_core::ops::pyramid::downsample(&f, factor).unwrap();
        CoarseHeights::new(&c).unwrap()
    }

    fn diff(a: &Field, b: &Field) -> (f32, f64) {
        let mut m = 0.0f32;
        let mut s = 0.0f64;
        for (x, y) in a.data().iter().zip(b.data()) {
            m = m.max((x - y).abs());
            s += ((x - y) as f64) * ((x - y) as f64);
        }
        (m, (s / a.data().len() as f64).sqrt())
    }

    #[test]
    fn tiled_equals_direct_at_the_same_context_resolution() {
        // Rule 3b set-up: 3 x 3 tiles at an odd offset, halo cap 32, context /4 and /16; plus the
        // build halo of 256 with context /4.
        let px = 1.0;
        let world = Region::on_grid(px, -61, 37, 288, 288);
        let big = world.expand_px(300);
        let h = hills(big);
        for (factor, halo) in [(4u32, 32u32), (16, 32), (4, 256)] {
            let coarse = coarse_of(&h, factor);
            for q in [Quality::Preview, Quality::Final] {
                let mut p = HorizonParams::for_quality(q, 400.0).with_halo(halo);
                p.bent_normal = true;
                let direct_in = h.crop(&world.expand_px(p.halo_px())).unwrap();
                let direct = horizon_scan(&direct_in, world, Some(&coarse), &p, None).unwrap();
                let tw = world.w / 3;
                let mut max = 0.0f32;
                for ty in 0..3 {
                    for tx in 0..3 {
                        let [wx, wy] = world.world_px();
                        let t = Region::on_grid(
                            px,
                            wx + (tx * tw) as i64,
                            wy + (ty * tw) as i64,
                            tw,
                            tw,
                        );
                        let input = h.crop(&t.expand_px(p.halo_px())).unwrap();
                        let o = horizon_scan(&input, t, Some(&coarse), &p, None).unwrap();
                        max = max.max(diff(&o.ao, &direct.ao.crop(&t).unwrap()).0);
                        let bt = o.bent_normal.unwrap();
                        let bd = direct.bent_normal.as_ref().unwrap().crop(&t).unwrap();
                        max = max.max(diff(&bt, &bd).0);
                    }
                }
                println!(
                    "horizon tile vs direct: context /{factor}, halo {halo}, {q:?}: max {max:e}"
                );
                assert!(
                    max <= 4.0 / 255.0,
                    "factor {factor} halo {halo} {q:?}: {max}"
                );
                // Accuracy against the full-resolution whole image (reported, not gated).
                let mut full_p = p;
                full_p.fine_radius_px = u32::MAX;
                let full = horizon_scan(&h, world, None, &full_p, None).unwrap();
                let (m, rms) = diff(&direct.ao, &full.ao);
                println!(
                    "horizon accuracy (reported): context /{factor}, halo {halo}, {q:?}: max {m:.4}, rms {rms:.5} against full resolution"
                );
            }
        }
    }

    #[test]
    fn bits_equal_for_every_thread_count() {
        let r = Region::on_grid(1.0, 7, -5, 120, 90);
        let h = hills(r);
        let mut p = HorizonParams::for_quality(Quality::Preview, 60.0);
        p.bent_normal = true;
        p.horizon_angles = true;
        let out = Region::on_grid(1.0, 17, 5, 100, 70);
        let base = horizon_scan(&h, out, None, &p, None).unwrap();
        for t in [2, 3, 4, 7] {
            let pool = terrane_core::eval::threads::EvalPool::new("terrane-eval", t, 0).unwrap();
            let o = pool.install(|| horizon_scan(&h, out, None, &p, None).unwrap());
            assert!(o.ao.bits_eq(&base.ao), "{t}");
            assert!(
                o.bent_normal
                    .unwrap()
                    .bits_eq(base.bent_normal.as_ref().unwrap())
            );
            assert!(o.horizon.unwrap().bits_eq(base.horizon.as_ref().unwrap()));
        }
    }

    #[test]
    fn errors_cancel_and_edges() {
        let r = Region::on_grid(1.0, 0, 0, 32, 32);
        let h = Field::filled(FieldKind::Height, r, 0.0);
        let p = HorizonParams::for_quality(Quality::Draft, 20.0);
        let other = Region::on_grid(2.0, 0, 0, 8, 8);
        assert!(horizon_scan(&h, other, None, &p, None).is_err());
        let bad_c = CoarseHeights::new(&Field::filled(
            FieldKind::Height,
            Region::on_grid(1.5, 0, 0, 8, 8),
            0.0,
        ))
        .unwrap();
        assert!(horizon_scan(&h, r, Some(&bad_c), &p, None).is_err());
        assert_eq!(bad_c.heights().region.w, 8);
        assert!(bad_c.pyramid().len() > 1);
        let stop = AtomicBool::new(true);
        assert!(matches!(
            horizon_scan(&h, r, None, &p, Some(&stop)),
            Err(NodeError::Cancelled)
        ));
        // An output partly outside the height field is filled with open sky, no panic.
        let out = Region::on_grid(1.0, -8, -8, 48, 48);
        let o = horizon_scan(&h, out, None, &p, None).unwrap();
        assert!(o.ao.data().iter().all(|&v| v == 1.0));
        // Non-finite heights do not poison the result.
        let mut n = h.clone();
        n.set(10, 10, 0, f32::NAN);
        let o = horizon_scan(&n, r, None, &p, None).unwrap();
        assert!(o.ao.all_finite());
    }

    #[test]
    fn cell_distance_and_margins() {
        // A single pixel: the exact distance between centres.
        assert_eq!(cell_dist(0, 0, 3, 4, 1), 5.0);
        // A 4 x 4 cell (pixels 4..8 by 0..4): centre (5.5, 1.5) away, plus half a cell (1.5).
        let d = cell_dist(0, 0, 1, 0, 4);
        assert!((d - ((5.5f32 * 5.5 + 1.5 * 1.5).sqrt() + 1.5)).abs() < 1e-6);
        let p = HorizonParams::for_quality(Quality::Preview, 100.0).with_halo(256);
        assert_eq!(p.margin_px(), 8);
        assert_eq!(p.fine_level(), 3);
        let mut f = HorizonParams::for_quality(Quality::Final, 100.0);
        f.blur = false;
        assert_eq!(f.margin_px(), 2);
        f.fine_radius_px = 10;
        assert_eq!(f.fine_level(), 0);
        assert_eq!(f.halo_px(), 10 + 1 + 1 + 2);
    }
}
