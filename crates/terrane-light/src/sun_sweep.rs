//! Sun sweep: soft sun shadows from a running maximum along the sun azimuth (plan 2.6).
//!
//! Owner: L1.
//!
//! # Method
//!
//! The height field is resampled (bilinear) into a **sun-aligned grid**, so sweep lines are rows:
//! sample `(i, j)` sits at world pixel coordinates `i * a + j * b` relative to the centre of world
//! pixel (0, 0), where `a` is the horizontal unit vector away from the sun (down-sun) and `b` is
//! `a` turned 90 degrees anticlockwise. The lattice is anchored to the world, so a tile and the
//! whole image resample the same points with the same arithmetic.
//!
//! Along a row the shadow height at sample `i` is
//! `S(i) = max over k < i of h(k) - (i - k) * px * tan(e)`, computed as a running (or windowed)
//! maximum of `g(k) = h(k) + k * px * tan(e)` in f64. Two limb heights give a soft shadow: the
//! upper limb `e + r` and the lower limb `e - r` (`r` = angular radius of the sun disc). With
//! `du = h - S_upper` and `dl = h - S_lower`, the lit fraction is 1 if `dl >= 0`, 0 if `du <= 0`,
//! else `(tan(e + r) - T) / (tan(e + r) - tan(e - r))`, where `T` is the larger elevation tangent
//! `(h(k) - h) / ((i - k) * px)` of the two limbs' dominant occluders `k` (the windowed maxima),
//! i.e. the visible part of the disc above the horizon. Where the coarse seed dominates the lower
//! limb (occluder distance unknown) it is `du / (du - dl)`. The lit fraction is resampled back
//! onto the output grid (bilinear).
//!
//! # Tiles and the coarse sweep
//!
//! The full-resolution sweep only looks `window_px` pixels up-sun (a sliding-window maximum).
//! Beyond the window the shadow height comes from the coarse sweep: [`CoarseShadow::compute`]
//! runs the unwindowed sweep on the coarse world field (context resolution, in `prepare`) and
//! stores both limbs' shadow heights on the coarse grid; sample `i` takes
//! `S_coarse(sample i - W) - W * px * tan(e)` as the start height of its window. Since every
//! output pixel then depends only on its own window and the coarse field, a tile with a halo of
//! [`SunShadowParams::halo_px`] equals the direct result at the same context resolution
//! (rule 3b). `window_px = u32::MAX` without a coarse field is the full-resolution whole-image
//! sweep whose difference is reported.
//!
//! Parallel loops: `ops::par::map_chunks` over sweep rows (8 rows per chunk) and
//! `ops::par::for_rows_mut` for the resampling back; every value has a fixed set of inputs, so
//! the bits do not depend on the thread count.
//!
//! Memory: the sun-aligned grid holds up to twice the pixels of the fine field (at 45 degrees),
//! one f32 per sample (three for the coarse sweep).

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{fmath, par};
use terrane_core::region::Region;

use crate::cancelled;
use crate::sun_pos::SunDir;

/// Angular radius of the sun disc in degrees.
pub const SUN_DISC_RADIUS_DEG: f64 = 0.267;
/// Shadow height used where nothing casts a shadow (far below any terrain), metres.
pub const NO_SHADOW_M: f32 = -1.0e9;
/// Rows of the sun-aligned grid per parallel chunk.
const ROWS_PER_CHUNK: usize = 8;

/// Settings of a shadow pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunShadowParams {
    pub sun: SunDir,
    /// Angular radius of the sun disc in degrees (soft-shadow width). 0 gives hard shadows.
    pub disc_radius_deg: f64,
    /// Full-resolution look-up-sun distance in pixels; `u32::MAX` = unlimited.
    pub window_px: u32,
}

impl SunShadowParams {
    /// Whole-image settings (unlimited window) with the real sun disc.
    pub fn new(sun: SunDir) -> Self {
        SunShadowParams {
            sun,
            disc_radius_deg: SUN_DISC_RADIUS_DEG,
            window_px: u32::MAX,
        }
    }

    /// The halo in pixels a tile's fine field needs around the output region.
    pub fn halo_px(&self) -> u32 {
        self.window_px.saturating_add(4)
    }

    /// Sets the window so that [`SunShadowParams::halo_px`] equals `halo` (at least 1 px window).
    pub fn with_halo(mut self, halo: u32) -> Self {
        self.window_px = halo.saturating_sub(4).max(1);
        self
    }

    /// Checks the settings.
    pub fn validate(&self) -> Result<(), NodeError> {
        if !(self.disc_radius_deg.is_finite() && (0.0..=10.0).contains(&self.disc_radius_deg)) {
            return Err(NodeError::bad_param(
                "softness",
                "sun disc radius must be 0 ... 10 degrees",
            ));
        }
        if !(self.sun.azimuth_deg.is_finite() && self.sun.elevation_deg.is_finite()) {
            return Err(NodeError::bad_param("sun", "sun direction must be finite"));
        }
        if self.window_px == 0 {
            return Err(NodeError::bad_param("window", "must be at least 1 px"));
        }
        Ok(())
    }

    fn limb_tans(&self) -> [f64; 2] {
        let e = self.sun.elevation_deg;
        let r = self.disc_radius_deg;
        let t = |deg: f64| fmath::tan64(fmath::to_radians64(deg.clamp(-89.999, 89.999)));
        [t(e + r), t(e - r)]
    }
}

/// The coarse sweep: both limbs' shadow heights (metres, channels 0 upper, 1 lower) on the coarse
/// world grid. Compute it once per request (in `prepare`) and share it between tiles.
#[derive(Clone, Debug)]
pub struct CoarseShadow {
    heights: Field,
    sun: SunDir,
    disc_radius_deg: f64,
}

impl CoarseShadow {
    /// Runs the unwindowed sweep on `coarse` (channel 0, metres).
    pub fn compute(
        coarse: &Field,
        sun: SunDir,
        disc_radius_deg: f64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Self, NodeError> {
        let p = SunShadowParams {
            sun,
            disc_radius_deg,
            window_px: u32::MAX,
        };
        p.validate()?;
        let g = sweep(coarse, &p, None, SweepOutput::WithShadowHeights, cancel)?;
        let mut out = Field::with_channels(FieldKind::Scalar, coarse.region, 2);
        out.unit = Unit::Metres;
        resample_back(&g, &mut out, &[S_UPPER, S_LOWER], NO_SHADOW_M);
        Ok(CoarseShadow {
            heights: out,
            sun,
            disc_radius_deg,
        })
    }

    /// The shadow heights (2 channels).
    pub fn field(&self) -> &Field {
        &self.heights
    }

    /// The sun it was computed for.
    pub fn sun(&self) -> SunDir {
        self.sun
    }

    fn seed(&self, wx_px: f64, wy_px: f64, fine_px: f64) -> [f64; 2] {
        // (wx_px, wy_px): position in fine world pixel units relative to the centre of pixel 0.
        let f = &self.heights;
        let r = fine_px / f.region.px;
        let [cx0, cy0] = f.region.world_px();
        let fx = (wx_px + 0.5) * r - 0.5 - cx0 as f64;
        let fy = (wy_px + 0.5) * r - 0.5 - cy0 as f64;
        let x0 = fx.floor();
        let y0 = fy.floor();
        if x0 < 0.0 || y0 < 0.0 || x0 + 1.0 >= f.region.w as f64 || y0 + 1.0 >= f.region.h as f64 {
            return [NO_SHADOW_M as f64; 2];
        }
        let tx = fx - x0;
        let ty = fy - y0;
        let (xi, yi) = (x0 as u32, y0 as u32);
        let mut o = [0.0f64; 2];
        for (c, v) in o.iter_mut().enumerate() {
            let g = |x, y| f.get(x, y, c as u8).unwrap_or(NO_SHADOW_M) as f64;
            let top = g(xi, yi) * (1.0 - tx) + g(xi + 1, yi) * tx;
            let bot = g(xi, yi + 1) * (1.0 - tx) + g(xi + 1, yi + 1) * tx;
            *v = top * (1.0 - ty) + bot * ty;
        }
        o
    }
}

/// The sun-aligned grid of one sweep.
struct RotGrid {
    a: [f64; 2],
    b: [f64; 2],
    i0: i64,
    j0: i64,
    ni: usize,
    nj: usize,
    /// Channels per sample: [`LIT`] (NaN = no sample), then optionally [`S_UPPER`], [`S_LOWER`].
    ch: usize,
    data: Vec<f32>,
}

fn frame(sun: &SunDir) -> ([f64; 2], [f64; 2]) {
    let [sx, sy] = sun.horizontal();
    let a = [-sx, -sy];
    let b = [-a[1], a[0]];
    (a, b)
}

/// Grid channel of the lit fraction (NaN where the grid has no sample).
const LIT: usize = 0;
/// Grid channel of the upper limb's shadow height (metres), with
/// [`SweepOutput::WithShadowHeights`].
const S_UPPER: usize = 1;
/// Grid channel of the lower limb's shadow height (metres), with
/// [`SweepOutput::WithShadowHeights`].
const S_LOWER: usize = 2;

/// What a sweep stores per sample.
#[derive(Clone, Copy, PartialEq)]
enum SweepOutput {
    /// The lit fraction only ([`LIT`]).
    LitOnly,
    /// The lit fraction and both limbs' shadow heights ([`S_UPPER`], [`S_LOWER`]).
    WithShadowHeights,
}

impl SweepOutput {
    fn channels(self) -> usize {
        match self {
            SweepOutput::LitOnly => 1,
            SweepOutput::WithShadowHeights => 3,
        }
    }
}

/// Bilinear heights (f64) of a field's channel 0 at world pixel positions.
struct HeightSampler<'a> {
    data: &'a [f32],
    field_x0: i64,
    field_y0: i64,
    w: i64,
    h: i64,
    channels: usize,
}

impl<'a> HeightSampler<'a> {
    fn new(height: &'a Field) -> Self {
        let [field_x0, field_y0] = height.region.world_px();
        HeightSampler {
            data: height.data(),
            field_x0,
            field_y0,
            w: height.region.w as i64,
            h: height.region.h as i64,
            channels: height.channels as usize,
        }
    }

    /// The bilinear height at world pixel position `(x, y)` (pixel centres at integers), `None`
    /// outside the field or where a corner has no height.
    fn bilinear_height(&self, x: f64, y: f64) -> Option<f64> {
        let xf = x.floor();
        let yf = y.floor();
        let xi = xf as i64 - self.field_x0;
        let yi = yf as i64 - self.field_y0;
        if xi < 0 || yi < 0 || xi + 1 >= self.w || yi + 1 >= self.h {
            return None;
        }
        let tx = x - xf;
        let ty = y - yf;
        let at = |x: i64, y: i64| self.data[(y * self.w + x) as usize * self.channels] as f64;
        let v = (at(xi, yi) * (1.0 - tx) + at(xi + 1, yi) * tx) * (1.0 - ty)
            + (at(xi, yi + 1) * (1.0 - tx) + at(xi + 1, yi + 1) * tx) * ty;
        v.is_finite().then_some(v)
    }
}

/// Bounds of the sun-aligned lattice that covers the pixel centres of `region`: first indices
/// `(i0, j0)` and counts `(ni, nj)`, with one sample of margin on every side.
fn lattice_bounds(region: Region, a: [f64; 2], b: [f64; 2]) -> (i64, i64, usize, usize) {
    let [fx0, fy0] = region.world_px();
    let fw = region.w as i64;
    let fh = region.h as i64;
    let corners = [
        [fx0 as f64, fy0 as f64],
        [(fx0 + fw - 1) as f64, fy0 as f64],
        [fx0 as f64, (fy0 + fh - 1) as f64],
        [(fx0 + fw - 1) as f64, (fy0 + fh - 1) as f64],
    ];
    let proj = |v: [f64; 2], d: [f64; 2]| v[0] * d[0] + v[1] * d[1];
    let mut imin = f64::INFINITY;
    let mut imax = f64::NEG_INFINITY;
    let mut jmin = f64::INFINITY;
    let mut jmax = f64::NEG_INFINITY;
    for c in corners {
        imin = imin.min(proj(c, a));
        imax = imax.max(proj(c, a));
        jmin = jmin.min(proj(c, b));
        jmax = jmax.max(proj(c, b));
    }
    let i0 = imin.floor() as i64 - 1;
    let j0 = jmin.floor() as i64 - 1;
    let ni = (imax.ceil() as i64 + 1 - i0 + 1) as usize;
    let nj = (jmax.ceil() as i64 + 1 - j0 + 1) as usize;
    (i0, j0, ni, nj)
}

/// The windowed running maximum of `g(k) = h(k) + k * step` of one limb along a sweep row
/// (a monotonic deque of `(k, g(k))`).
struct LimbWindow {
    deque: VecDeque<(i64, f64)>,
    /// `px * tan(limb elevation)`: the drop of the shadow height per sample.
    step: f64,
}

impl LimbWindow {
    fn new(step: f64) -> Self {
        LimbWindow {
            deque: VecDeque::new(),
            step,
        }
    }

    fn clear(&mut self) {
        self.deque.clear();
    }

    /// Shadow height at sample `i` with height `h` (from the last `window` samples and the
    /// coarse `seed`), and the tangent of the elevation of the dominant occluder (`None` where
    /// the seed dominates or nothing casts a shadow). Then adds sample `i` to the window.
    fn push_and_shadow(
        &mut self,
        i: i64,
        h: f64,
        window: i64,
        seed: Option<f64>,
        px: f64,
    ) -> (f64, Option<f64>) {
        let q = &mut self.deque;
        while q.front().is_some_and(|&(ki, _)| ki < i - window) {
            q.pop_front();
        }
        let front = q.front().copied();
        let win = front
            .map(|(_, g)| g - i as f64 * self.step)
            .unwrap_or(f64::NEG_INFINITY);
        let s = match seed {
            Some(sd) => win.max(sd),
            None => win,
        };
        let mut occ = None;
        if let Some((ki, g)) = front
            && win >= s
        {
            let hk = g - ki as f64 * self.step;
            occ = Some((hk - h) / ((i - ki) as f64 * px));
        }
        let g = h + i as f64 * self.step;
        while q.back().is_some_and(|&(_, gb)| gb <= g) {
            q.pop_back();
        }
        q.push_back((i, g));
        (s, occ)
    }
}

/// The fixed inputs of one sweep, shared by all rows.
struct Sweeper<'a> {
    heights: HeightSampler<'a>,
    a: [f64; 2],
    b: [f64; 2],
    i0: i64,
    px: f64,
    /// Tangents of the upper and lower limb elevations.
    tans: [f64; 2],
    window: i64,
    /// The coarse sweep that seeds each window (finite windows only).
    seed: Option<&'a CoarseShadow>,
    output: SweepOutput,
}

impl Sweeper<'_> {
    /// Resamples row `j` of the lattice into `row_heights`.
    fn resample_row(&self, j: i64, row_heights: &mut [Option<f64>]) {
        let (a, b) = (self.a, self.b);
        for (k, h) in row_heights.iter_mut().enumerate() {
            let i = (self.i0 + k as i64) as f64;
            let jf = j as f64;
            *h = self
                .heights
                .bilinear_height(i * a[0] + jf * b[0], i * a[1] + jf * b[1]);
        }
    }

    /// Both limbs' start heights from the coarse sweep for the window of sample `(i, j)`.
    fn coarse_seed(&self, i: i64, j: i64) -> Option<[f64; 2]> {
        let c = self.seed?;
        let (a, b) = (self.a, self.b);
        let step = [self.px * self.tans[0], self.px * self.tans[1]];
        let ii = (i - self.window) as f64;
        let jf = j as f64;
        let sd = c.seed(ii * a[0] + jf * b[0], ii * a[1] + jf * b[1], self.px);
        Some([
            sd[0] - self.window as f64 * step[0],
            sd[1] - self.window as f64 * step[1],
        ])
    }

    /// Sweeps row `j` and writes its samples into `out` (`ni` samples of
    /// [`SweepOutput::channels`] each; samples without a height stay NaN).
    fn sweep_row(
        &self,
        j: i64,
        row_heights: &mut [Option<f64>],
        limbs: &mut [LimbWindow; 2],
        out: &mut [f32],
    ) {
        let ch = self.output.channels();
        self.resample_row(j, row_heights);
        limbs[0].clear();
        limbs[1].clear();
        for (k, h) in row_heights.iter().enumerate() {
            let i = self.i0 + k as i64;
            let Some(h) = *h else { continue };
            let mut s = [0.0f64; 2];
            // Tangent of the elevation of each limb's dominant occluder (None: the coarse
            // seed dominates, so its distance is unknown).
            let mut occluder_tan: [Option<f64>; 2] = [None, None];
            let seed = self.coarse_seed(i, j);
            for (l, limb) in limbs.iter_mut().enumerate() {
                (s[l], occluder_tan[l]) =
                    limb.push_and_shadow(i, h, self.window, seed.map(|sd| sd[l]), self.px);
            }
            let o = k * ch;
            out[o + LIT] = lit_fraction(h - s[0], h - s[1], occluder_tan, self.tans) as f32;
            if self.output == SweepOutput::WithShadowHeights {
                out[o + S_UPPER] = s[0].max(NO_SHADOW_M as f64) as f32;
                out[o + S_LOWER] = s[1].max(NO_SHADOW_M as f64) as f32;
            }
        }
    }
}

fn sweep(
    height: &Field,
    p: &SunShadowParams,
    coarse: Option<&CoarseShadow>,
    output: SweepOutput,
    cancel: Option<&AtomicBool>,
) -> Result<RotGrid, NodeError> {
    if height.region.is_empty() {
        return Err(NodeError::Contract("sun sweep: empty height field".into()));
    }
    let (a, b) = frame(&p.sun);
    let (i0, j0, ni, nj) = lattice_bounds(height.region, a, b);
    let ch = output.channels();
    let use_seed = coarse.is_some() && p.window_px != u32::MAX;
    let sweeper = Sweeper {
        heights: HeightSampler::new(height),
        a,
        b,
        i0,
        px: height.region.px,
        tans: p.limb_tans(),
        window: p.window_px as i64,
        seed: if use_seed { coarse } else { None },
        output,
    };
    let step = [sweeper.px * sweeper.tans[0], sweeper.px * sweeper.tans[1]];
    let chunks = par::map_chunks(nj, ROWS_PER_CHUNK, |rows| {
        let mut out = vec![f32::NAN; rows.len() * ni * ch];
        if cancelled(cancel) {
            return out;
        }
        let mut row_heights: Vec<Option<f64>> = vec![None; ni];
        let mut limb_windows = [LimbWindow::new(step[0]), LimbWindow::new(step[1])];
        for (r, jr) in rows.enumerate() {
            let row_out = &mut out[r * ni * ch..(r + 1) * ni * ch];
            sweeper.sweep_row(j0 + jr as i64, &mut row_heights, &mut limb_windows, row_out);
        }
        out
    });
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    let mut data = Vec::with_capacity(ni * nj * ch);
    for c in chunks {
        data.extend_from_slice(&c);
    }
    Ok(RotGrid {
        a,
        b,
        i0,
        j0,
        ni,
        nj,
        ch,
        data,
    })
}

/// Lit fraction of a sample from `du = h - S_upper` and `dl = h - S_lower`: 1 above the lower
/// limb's shadow, 0 below the upper limb's, else [`partial_lit`].
fn lit_fraction(du: f64, dl: f64, occ: [Option<f64>; 2], tans: [f64; 2]) -> f64 {
    if dl >= 0.0 {
        1.0
    } else if du <= 0.0 {
        0.0
    } else {
        partial_lit(du, dl, occ, tans)
    }
}

/// Lit fraction of a partly shadowed sample (`du > 0 > dl`): the visible part of the sun disc
/// above the horizon, linear in the tangent of the elevation between the lower and the upper
/// limb. The horizon is the higher of the two limbs' dominant occluders (`occ`, tangents of their
/// elevations). The occluders matter: the upper limb's running maximum is usually the ground just
/// up-sun, so interpolating the two shadow heights alone (`du / (du - dl)`) darkens most of the
/// penumbra. Where the coarse seed dominates the lower limb (occluder distance unknown) the
/// height interpolation is kept.
fn partial_lit(du: f64, dl: f64, occ: [Option<f64>; 2], tans: [f64; 2]) -> f64 {
    let [tan_u, tan_l] = tans;
    match occ[1] {
        Some(t_l) if tan_u > tan_l => {
            let t = occ[0].map_or(t_l, |t_u| t_u.max(t_l));
            ((tan_u - t) / (tan_u - tan_l)).clamp(0.0, 1.0)
        }
        _ => du / (du - dl),
    }
}

/// Bilinear resampling of grid channels `chans` back onto `out` (one output channel each).
/// Samples without a value are skipped; with none, `empty` is written.
fn resample_back(g: &RotGrid, out: &mut Field, chans: &[usize], empty: f32) {
    let [ox, oy] = out.region.world_px();
    let w = out.region.w as usize;
    let nc = chans.len();
    par::for_rows_mut(out, |rows, band| {
        let mut acc = vec![0.0f64; nc];
        for (r, y) in rows.enumerate() {
            let wy = (oy + y as i64) as f64;
            for x in 0..w {
                let wx = (ox + x as i64) as f64;
                let fi = wx * g.a[0] + wy * g.a[1];
                let fj = wx * g.b[0] + wy * g.b[1];
                let i0 = fi.floor();
                let j0 = fj.floor();
                let ti = fi - i0;
                let tj = fj - j0;
                acc.fill(0.0);
                let mut wsum = 0.0f64;
                for (dj, wj) in [(0i64, 1.0 - tj), (1, tj)] {
                    for (di, wi) in [(0i64, 1.0 - ti), (1, ti)] {
                        let wgt = wi * wj;
                        if wgt <= 0.0 {
                            continue;
                        }
                        let ii = i0 as i64 + di - g.i0;
                        let jj = j0 as i64 + dj - g.j0;
                        if ii < 0 || jj < 0 || ii >= g.ni as i64 || jj >= g.nj as i64 {
                            continue;
                        }
                        let base = (jj as usize * g.ni + ii as usize) * g.ch;
                        if g.data[base + LIT].is_nan() {
                            continue;
                        }
                        wsum += wgt;
                        for (a, &c) in acc.iter_mut().zip(chans) {
                            *a += wgt * g.data[base + c] as f64;
                        }
                    }
                }
                for (k, a) in acc.iter().enumerate() {
                    band[(r * w + x) * nc + k] = if wsum > 0.0 { (a / wsum) as f32 } else { empty };
                }
            }
        }
    });
}

/// Lit fraction (0 shadow ... 1 full sun) on `out`.
///
/// `height` is the fine field (in tiles the tile plus [`SunShadowParams::halo_px`]) and must
/// cover `out` on the same grid. `coarse` is the coarse sweep of the same sun; it is used only
/// with a finite window. Errors: bad settings, mismatched grids, cancel.
pub fn sun_shadow(
    height: &Field,
    out: Region,
    coarse: Option<&CoarseShadow>,
    p: &SunShadowParams,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    p.validate()?;
    if !height.region.same_grid(&out) || out.is_empty() {
        return Err(NodeError::Contract(
            "sun shadow: output region not on the height field's grid".into(),
        ));
    }
    if let Some(c) = coarse
        && (c.sun != p.sun || c.disc_radius_deg != p.disc_radius_deg)
    {
        return Err(NodeError::Contract(
            "sun shadow: the coarse sweep was computed for another sun".into(),
        ));
    }
    let mut lit = Field::new(FieldKind::Mask, out);
    lit.unit = Unit::Ratio;
    if p.sun.elevation_deg + p.disc_radius_deg <= 0.0 {
        return Ok(lit);
    }
    let g = sweep(height, p, coarse, SweepOutput::LitOnly, cancel)?;
    resample_back(&g, &mut lit, &[LIT], 1.0);
    Ok(lit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(r: Region) -> Field {
        Field::filled(FieldKind::Height, r, 100.0)
    }

    #[test]
    fn flat_plane_is_lit() {
        let r = Region::on_grid(5.0, -7, 3, 64, 48);
        for az in [0.0, 33.0, 90.0, 135.0, 271.0] {
            let p = SunShadowParams::new(SunDir::new(az, 20.0));
            let lit = sun_shadow(&flat(r), r.expand_px(0), None, &p, None).unwrap();
            assert!(lit.data().iter().all(|&v| v == 1.0), "az {az}");
        }
        // Sun below the horizon: everything is in shadow.
        let p = SunShadowParams::new(SunDir::new(90.0, -5.0));
        let lit = sun_shadow(&flat(r), r, None, &p, None).unwrap();
        assert!(lit.data().iter().all(|&v| v == 0.0));
    }

    fn wall_field(r: Region, x0: u32, x1: u32, h: f32) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, _, _| {
            if (x0..x1).contains(&x) { h } else { 0.0 }
        })
    }

    #[test]
    fn wall_shadow_length_within_one_pixel() {
        let px = 2.0;
        let r = Region::on_grid(px, 11, -5, 200, 40);
        let wall_h = 30.0f32;
        let f = wall_field(r, 20, 24, wall_h);
        for el in [10.0f64, 20.0, 35.0, 60.0] {
            // Sun in the west: shadows fall east (+x).
            let p = SunShadowParams::new(SunDir::new(270.0, el));
            let lit = sun_shadow(&f, r, None, &p, None).unwrap();
            let expect = wall_h as f64 / (fmath::tan64(fmath::to_radians64(el)) * px);
            for y in 2..38 {
                let mut n = 0;
                for x in 24..200 {
                    if lit.get(x, y, 0).unwrap() < 0.5 {
                        n += 1;
                    } else {
                        break;
                    }
                }
                assert!(
                    (n as f64 - expect).abs() <= 1.0,
                    "el {el}: {n} px, expected {expect}"
                );
            }
            // The sunny side of the wall and its top are lit.
            assert_eq!(lit.get(10, 20, 0), Some(1.0));
            assert_eq!(lit.get(22, 20, 0), Some(1.0));
        }
    }

    #[test]
    fn penumbra_follows_the_visible_part_of_the_disc() {
        // A thin wall of height H with a wide sun disc: at distance d down-sun the wall top sits
        // at elevation atan(H / d) and the lit fraction is the part of the disc above it,
        // (tan(e + r) - H / d) / (tan(e + r) - tan(e - r)). The ground just up-sun must not
        // darken the penumbra.
        let r = Region::on_grid(1.0, 0, 0, 400, 10);
        let wall_x = 11u32;
        let wall_h = 100.0f64;
        let f = Field::from_fn(FieldKind::Height, r, |x, _, _| {
            if x == wall_x { wall_h as f32 } else { 0.0 }
        });
        let (el, rad) = (30.0f64, 2.0f64);
        let mut p = SunShadowParams::new(SunDir::new(270.0, el));
        p.disc_radius_deg = rad;
        let lit = sun_shadow(&f, r, None, &p, None).unwrap();
        let t = |deg: f64| fmath::tan64(fmath::to_radians64(deg));
        let (tu, tl) = (t(el + rad), t(el - rad));
        let mut checked = 0;
        for x in (wall_x + 1)..400 {
            let d = f64::from(x - wall_x);
            let expect = ((tu - wall_h / d) / (tu - tl)).clamp(0.0, 1.0);
            let got = f64::from(lit.get(x, 5, 0).unwrap());
            assert!((got - expect).abs() < 0.02, "x {x}: {got} vs {expect}");
            if expect > 0.1 && expect < 0.9 {
                checked += 1;
            }
        }
        assert!(checked > 15, "{checked} penumbra pixels");
    }

    #[test]
    fn diagonal_wall_shadow_length_within_one_pixel() {
        // A wall along the anti-diagonal and the sun in the south-west: shadow along the diagonal.
        let px = 1.0;
        let r = Region::on_grid(px, 0, 0, 160, 160);
        let wall_h = 12.0f32;
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            if (60..63).contains(&(x + y)) {
                wall_h
            } else {
                0.0
            }
        });
        let el = 25.0f64;
        let p = SunShadowParams::new(SunDir::new(225.0, el));
        let lit = sun_shadow(&f, r, None, &p, None).unwrap();
        let expect = wall_h as f64 / fmath::tan64(fmath::to_radians64(el)); // in metres = px
        // Walk along the diagonal from the wall's down-sun edge.
        for start in [(31i64, 31i64), (40, 22), (22, 40)] {
            let (mut x, mut y) = start;
            while x + y < 63 {
                x += 1;
                y += 1;
            }
            let x_edge = x as f64;
            let mut last = x;
            while lit.get(x as u32, y as u32, 0).unwrap() < 0.5 {
                last = x;
                x += 1;
                y += 1;
            }
            let len = (last as f64 + 1.0 - x_edge) * std::f64::consts::SQRT_2;
            assert!(
                (len - expect).abs() <= 1.0 * std::f64::consts::SQRT_2 + 0.5,
                "{len} vs {expect}"
            );
        }
    }

    #[test]
    fn soft_edge_is_monotone_and_hard_without_disc() {
        let r = Region::on_grid(1.0, 0, 0, 300, 8);
        let f = wall_field(r, 10, 12, 50.0);
        let mut p = SunShadowParams::new(SunDir::new(270.0, 15.0));
        p.disc_radius_deg = 2.0;
        let lit = sun_shadow(&f, r, None, &p, None).unwrap();
        let row: Vec<f32> = (12..300).map(|x| lit.get(x, 4, 0).unwrap()).collect();
        assert!(row.windows(2).all(|w| w[1] >= w[0] - 1e-6));
        assert!(
            row.iter().any(|&v| v > 0.05 && v < 0.95),
            "penumbra expected"
        );
        p.disc_radius_deg = 0.0;
        let hard = sun_shadow(&f, r, None, &p, None).unwrap();
        assert!(hard.data().iter().all(|&v| v == 0.0 || v == 1.0));
    }

    fn hills(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (wx, wy) = (
                (r.world_px()[0] + x as i64) as f32,
                (r.world_px()[1] + y as i64) as f32,
            );
            40.0 * fmath::sin(wx * 0.05) * fmath::cos(wy * 0.037)
                + 25.0 * fmath::sin(wx * 0.011 + wy * 0.017)
                + if (wx - 140.0).abs() < 3.0 && (wy - 120.0).abs() < 20.0 {
                    90.0
                } else {
                    0.0
                }
        })
    }

    #[test]
    fn tiled_equals_direct_at_the_same_context_resolution() {
        // Rule 3b set-up: odd offset, 3 x 3 tiles, halo cap 32, context at /4 and /16.
        let px = 1.0;
        let world = Region::on_grid(px, -61, 37, 384, 384);
        let pad = 300u32;
        let big = world.expand_px(pad);
        let h = hills(big);
        for (factor, halo) in [(4u32, 32u32), (16, 32), (4, 256)] {
            let ctx_r = big.align_to(factor).coarsen(factor);
            let fine_for_ctx =
                Field::from_fn(FieldKind::Height, ctx_r.refine(factor), |x, y, _| {
                    let r = ctx_r.refine(factor);
                    let (wx, wy) = (r.world_px()[0] + x as i64, r.world_px()[1] + y as i64);
                    let big_r = big;
                    let lx = (wx - big_r.world_px()[0]).clamp(0, big_r.w as i64 - 1);
                    let ly = (wy - big_r.world_px()[1]).clamp(0, big_r.h as i64 - 1);
                    h.get(lx as u32, ly as u32, 0).unwrap()
                });
            let coarse_h = terrane_core::ops::pyramid::downsample(&fine_for_ctx, factor).unwrap();
            for az in [200.0, 300.0, 45.0] {
                let sun = SunDir::new(az, 12.0);
                let coarse =
                    CoarseShadow::compute(&coarse_h, sun, SUN_DISC_RADIUS_DEG, None).unwrap();
                let p = SunShadowParams::new(sun).with_halo(halo);
                let direct_in = h.crop(&world.expand_px(p.halo_px())).unwrap();
                let direct = sun_shadow(&direct_in, world, Some(&coarse), &p, None).unwrap();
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
                        let lit = sun_shadow(&input, t, Some(&coarse), &p, None).unwrap();
                        let d = direct.crop(&t).unwrap();
                        for (a, b) in lit.data().iter().zip(d.data()) {
                            max = max.max((a - b).abs());
                        }
                    }
                }
                println!(
                    "sun shadow tile vs direct: context /{factor}, halo {halo}, az {az}: max {max:e}"
                );
                assert!(max <= 4.0 / 255.0, "factor {factor} az {az}: max {max}");
                // The coarse path is really used: without it the result changes.
                let alone = sun_shadow(&direct_in, world, None, &p, None).unwrap();
                let full = sun_shadow(&h, world, None, &SunShadowParams::new(sun), None).unwrap();
                let diff = |x: &Field, y: &Field| {
                    let n = x.data().len() as f64;
                    let mut m = 0.0f32;
                    let mut s = 0.0f64;
                    for (a, b) in x.data().iter().zip(y.data()) {
                        m = m.max((a - b).abs());
                        s += ((a - b) as f64) * ((a - b) as f64);
                    }
                    (m, (s / n).sqrt())
                };
                let (m_alone, _) = diff(&alone, &full);
                let (m_full, rms_full) = diff(&direct, &full);
                if halo == 32 {
                    assert!(m_alone > 0.5, "the window alone misses the long shadows");
                }
                println!(
                    "sun shadow accuracy (reported): context /{factor}, halo {halo}, az {az}: max {m_full:.3}, rms {rms_full:.4} against the full-resolution sweep"
                );
            }
        }
    }

    #[test]
    fn bits_equal_for_every_thread_count() {
        let r = Region::on_grid(1.0, 5, -3, 150, 130);
        let h = hills(r);
        let p = SunShadowParams::new(SunDir::new(123.0, 14.0));
        let base = sun_shadow(&h, r.expand_px(0).intersect(&r).unwrap(), None, &p, None).unwrap();
        for t in [2, 3, 4, 7] {
            let pool = terrane_core::eval::threads::EvalPool::new("terrane-eval", t, 0).unwrap();
            let lit = pool.install(|| sun_shadow(&h, r, None, &p, None).unwrap());
            assert!(lit.bits_eq(&base), "{t} threads");
        }
    }

    #[test]
    fn errors_and_cancel() {
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        let h = flat(r);
        let mut p = SunShadowParams::new(SunDir::new(0.0, 30.0));
        p.disc_radius_deg = f64::NAN;
        assert!(sun_shadow(&h, r, None, &p, None).is_err());
        p.disc_radius_deg = 0.2;
        p.window_px = 0;
        assert!(p.validate().is_err());
        p.window_px = u32::MAX;
        let other = Region::on_grid(2.0, 0, 0, 8, 8);
        assert!(sun_shadow(&h, other, None, &p, None).is_err());
        let stop = AtomicBool::new(true);
        assert_eq!(
            sun_shadow(&h, r, None, &p, Some(&stop)),
            Err(NodeError::Cancelled)
        );
        let c = CoarseShadow::compute(&h, SunDir::new(10.0, 30.0), 0.2, None).unwrap();
        assert_eq!(c.sun(), SunDir::new(10.0, 30.0));
        assert_eq!(c.field().channels, 2);
        p.window_px = 8;
        assert!(sun_shadow(&h, r, Some(&c), &p, None).is_err(), "other sun");
        assert_eq!(
            SunShadowParams::new(SunDir::new(0.0, 1.0))
                .with_halo(32)
                .halo_px(),
            32
        );
    }
}
