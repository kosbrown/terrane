//! Water pass (plan 2.7): the water surface as a second CDLOD pass. Owner: V2.
//!
//! The renderer draws the terrain's CDLOD nodes a second time, with the height of each vertex
//! taken from a **water surface image** ([`WaterMap`], `set_water`), and shades the surface with
//! Beer-Lambert transmittance through the column, a Schlick Fresnel reflection of the sky,
//! procedural ripples and a sun glint ([`WaterStyle`]); see `shaders/water.wgsl`.
//!
//! **One level per body.** The image holds the surface height (ground plus depth), not the
//! depth, so a sea or a flooded lake is one constant value and its water is exactly flat at every
//! LOD: the vertex height does not depend on the LOD-simplified terrain mesh, and the bilinear
//! interpolation of a constant is that constant. [`WaterMap::new`] computes the surface on the
//! CPU from the depth and the ground under it at the depth's pixels; a texel of a downsampled
//! image takes the mean surface of its wet pixels only, so a coast texel keeps the body's level.
//! Dry texels take the surface of the nearest wet texel (a two-pass chamfer propagation), so a
//! triangle that crosses the coast stays at the body's level too.
//!
//! **Sloping water.** A wet texel whose surface differs from that of a wet neighbour by more than
//! a few f32 steps ([`STANDING_TOLERANCE`]) is sloping water (a river): it holds its depth, not
//! its surface, and its water stands on the terrain: the vertex height is the mesh height plus
//! the depth, and the depth alone decides where it shows. So a narrow river in a valley does not
//! sink below the coarse mesh or the averaged terrain far from the camera. A quad of texels that
//! mixes the two kinds blends them (a river mouth).
//!
//! **Salt and fresh.** An input that says which water is which ([`WaterKinds`]) gives each texel a
//! kind (a third flag, read only in such an image: [`WaterMap::has_kinds`]) and the two kinds
//! their own look ([`WaterStyle::salt`], [`WaterStyle::fresh`]). A dry texel has the kind of the
//! nearest wet one. Without kinds all the water has the plain look of the style.
//!
//! **The coast.** The fragment shader computes the depth as the surface minus the terrain height
//! that the terrain pass samples at the pixel (not the coarse mesh height) and discards pixels
//! shallower than [`WaterStyle::min_depth_m`]: the true terrain cuts the coast. Water is only
//! allowed on wet texels and on a ring of [`COAST_RING_TEXELS`] around them (a flag in the
//! lowest mantissa bit of each texel, so the image stays one `R32Float`; the next bit marks
//! sloping water): ground below the level
//! of a body but outside it (behind a ridge) stays dry. Nodes whose footprint allows no water
//! are skipped with a coarse occupancy grid built with the image.
//!
//! Approximation: the terrain behind the water is dimmed by the mean of the three channels'
//! transmittance (one blend factor; per-channel blending needs an optional feature); the colour
//! of the column comes from its in-scattered light.

use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::region::{DRect, Region};

/// Largest side of the water surface image on the GPU (pixels).
pub const WATER_CAP: u32 = 4096;
/// Texels per side of one cell of the occupancy grid.
pub const OCCUPANCY_CELL: u32 = 16;
/// Largest difference between the surfaces of two wet neighbours of standing water (a sea or a
/// lake), as a fraction of the larger surface height (at least 1 drawn unit): a few f32 steps.
pub const STANDING_TOLERANCE: f32 = 1e-5;
/// Width of the ring of dry texels around the wet texels where water may still be drawn
/// (texels): the bilinear reads of a coast pixel reach one texel, the second texel keeps the
/// terrain, not the texel grid, as the cut of the coast.
pub const COAST_RING_TEXELS: u16 = 2;

/// The colour of one kind of water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterLook {
    /// Absorption per metre (red, green, blue): Beer-Lambert `exp(-a * path)`.
    pub absorption: [f32; 3],
    /// Colour of the light scattered back by the column (linear RGB).
    pub scatter: [f32; 3],
}

/// The look of the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterStyle {
    /// Absorption per metre (red, green, blue): Beer-Lambert `exp(-a * path)`.
    pub absorption: [f32; 3],
    /// Colour of the light scattered back by the column (linear RGB).
    pub scatter: [f32; 3],
    /// The sea and the salt lakes, where the water says its kind (else the two fields above).
    pub salt: WaterLook,
    /// The rivers and the fresh lakes, where the water says its kind.
    pub fresh: WaterLook,
    /// Wavelength of the longest ripple (metres).
    pub ripple_wavelength_m: f32,
    /// Ripple slope (0 calm).
    pub ripple_strength: f32,
    /// Ripple phase time (seconds; 0 for still images).
    pub time_s: f32,
    /// Strength of the sun glint.
    pub glint: f32,
    /// Depth below which no water is drawn (metres).
    pub min_depth_m: f32,
}

impl Default for WaterStyle {
    fn default() -> Self {
        WaterStyle {
            absorption: [0.45, 0.12, 0.07],
            scatter: [0.05, 0.22, 0.30],
            // Apart in lightness too, not only in hue (colour-blind readers).
            salt: WaterLook {
                absorption: [0.45, 0.14, 0.08],
                scatter: [0.012, 0.06, 0.19],
            },
            fresh: WaterLook {
                absorption: [0.55, 0.14, 0.09],
                scatter: [0.05, 0.42, 0.72],
            },
            ripple_wavelength_m: 24.0,
            ripple_strength: 0.12,
            time_s: 0.0,
            glint: 2.0,
            min_depth_m: 0.05,
        }
    }
}

/// The two renders of the water test probe
/// ([`crate::modes::DisplaySettings::water_probe`]): each writes 24 bits of the f32 surface
/// height of a pixel as its RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterProbe {
    /// Bits 31 ... 8.
    HighBits,
    /// Bits 23 ... 0.
    LowBits,
}

/// The surface height of one pixel from the two probe renders (`Rgba8Unorm`): `None` when the
/// 16 bits that both hold differ (the pixel is not water in both).
pub fn probe_height(high: [u8; 4], low: [u8; 4]) -> Option<f32> {
    (high[1..3] == low[0..2])
        .then(|| f32::from_bits(u32::from_be_bytes([high[0], high[1], high[2], low[2]])))
}

/// Which water is salt and which is fresh.
#[derive(Clone, Copy, Debug)]
pub enum WaterKinds<'a> {
    /// Water types (channel 0): from 2.5 up salt (3 sea, 4 salt lake), below fresh (1 river,
    /// 2 lake; also 0, the thin edge of a stream).
    Types(&'a Field),
    /// Masks of salt water (a wet pixel is salt where one of them is at least 0.5).
    Salt([Option<&'a Field>; 2]),
    /// A mask of fresh water (a wet pixel is salt where it is 0).
    Fresh(&'a Field),
}

/// The lowest water type that is salt.
const SALT_TYPE_MIN: f32 = 2.5;

impl WaterKinds<'_> {
    /// Whether the water at pixel `(x, y)` of `region` is salt.
    fn is_salt(&self, region: &Region, x: u32, y: u32) -> bool {
        let at = |f: &Field| nearest(f, region, x, y);
        match self {
            WaterKinds::Types(f) => at(f) >= SALT_TYPE_MIN,
            WaterKinds::Salt(masks) => masks.iter().flatten().any(|f| at(f) >= 0.5),
            WaterKinds::Fresh(f) => at(f) <= 0.0,
        }
    }
}

/// Channel 0 of `f` at its pixel nearest to the centre of pixel `(x, y)` of `region`.
fn nearest(f: &Field, region: &Region, x: u32, y: u32) -> f32 {
    if f.region == *region {
        return f.get_clamped(i64::from(x), i64::from(y), 0);
    }
    let p = (region.pixel_center(i64::from(x), i64::from(y)) - f.region.origin) / f.region.px;
    f.get_clamped(p.x.floor() as i64, p.y.floor() as i64, 0)
}

/// What a water surface image is made from. Heights are in the drawn units: metres times the
/// vertical exaggeration of the shown terrain.
#[derive(Clone, Copy, Debug)]
pub struct WaterInput<'a> {
    /// Water depth (channel 0; zero, negative and non-finite values are dry).
    pub depth: &'a Field,
    /// The ground the depth stands on (channel 0; any region, sampled at the depth's pixels).
    pub ground: &'a Field,
    /// Factor from the depth's values to drawn heights (the exaggeration).
    pub depth_scale: f32,
    /// Factor from the ground's values to drawn heights (1 for a ground that has it already).
    pub ground_scale: f32,
    /// Salt or fresh, when the source of the water says so.
    pub kinds: Option<WaterKinds<'a>>,
}

impl<'a> WaterInput<'a> {
    /// Depth and ground in drawn units already (scales 1).
    pub fn new(depth: &'a Field, ground: &'a Field) -> Self {
        WaterInput {
            depth,
            ground,
            depth_scale: 1.0,
            ground_scale: 1.0,
            kinds: None,
        }
    }
}

/// A water surface image ready for upload, with its occupancy grid (build it in a job for a
/// large field).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterMap {
    /// World rectangle of the image (pixel edges).
    pub rect: DRect,
    pub w: u32,
    pub h: u32,
    /// Per texel (drawn units, row 0 south): the surface height of standing water, or the depth
    /// of sloping water, with the water flag and the slope flag in the two lowest mantissa bits
    /// (see [`WaterMap::level`], [`WaterMap::allows_water`] and [`WaterMap::is_sloping`]).
    pub surface: Vec<f32>,
    /// The texels have a kind ([`WaterMap::is_fresh`]): a third flag bit.
    pub has_kinds: bool,
    /// Occupancy grid: cells of [`OCCUPANCY_CELL`] texels (plus a one-texel border for the
    /// bilinear reads), `true` where any texel allows water.
    pub cells: Vec<bool>,
    pub cells_w: u32,
    pub cells_h: u32,
}

impl WaterMap {
    /// The surface image of `input` at most `cap` pixels per side. A pixel is wet where its
    /// drawn depth reaches `min_depth`. `None` for an empty field or one without wet pixels.
    pub fn new(input: &WaterInput<'_>, cap: u32, min_depth: f32) -> Option<WaterMap> {
        let r = input.depth.region;
        if r.is_empty() {
            return None;
        }
        let k = r.w.max(r.h).div_ceil(cap.max(1)).max(1);
        let (w, h) = (r.w.div_ceil(k), r.h.div_ceil(k));
        let min_depth = if min_depth.is_finite() {
            min_depth.max(0.0)
        } else {
            0.0
        };
        let Wet {
            mut value,
            depth,
            mut fresh,
        } = wet_texels(input, k, [w, h], min_depth);
        if value.iter().all(|v| v.is_nan()) {
            return None;
        }
        let mut sloping = sloping_texels(&value, &depth, w, h);
        // Dry texels take the surface of the nearest standing water, or a zero depth next to
        // sloping water; then sloping water takes its depth.
        for (v, s) in value.iter_mut().zip(&sloping) {
            if *s {
                *v = 0.0;
            }
        }
        let dist = extend_to_dry_texels(&mut value, &mut sloping, &mut fresh, w, h);
        depth_into_sloping(&mut value, &sloping, &dist, &depth);
        drop(depth);
        let allowed = |d: u16| d <= COAST_RING_TEXELS;
        let (cells, cells_w, cells_h) = occupancy(&dist, allowed, w, h);
        for ((v, s), d) in value.iter_mut().zip(&sloping).zip(&dist) {
            *v = with_flags(*v, allowed(*d), *s);
        }
        for (v, f) in value.iter_mut().zip(&fresh) {
            *v = with_kind(*v, *f);
        }
        let px = r.px * f64::from(k);
        Some(WaterMap {
            rect: DRect::new(
                r.origin,
                r.origin + DVec2::new(f64::from(w) * px, f64::from(h) * px),
            ),
            w,
            h,
            surface: value,
            has_kinds: input.kinds.is_some(),
            cells,
            cells_w,
            cells_h,
        })
    }

    /// Value of texel `(x, y)` (drawn units; the flag bits cleared, as the shader does): the
    /// surface height of standing water, the depth of sloping water.
    pub fn level(&self, x: u32, y: u32) -> f32 {
        let kind = if self.has_kinds { FRESH_FLAG } else { 0 };
        let bits = self.surface[(y * self.w + x) as usize].to_bits();
        f32::from_bits(bits & !(WATER_FLAG | SLOPE_FLAG | kind))
    }

    /// Whether texel `(x, y)` is fresh water (or dry and nearest to it); `None` without kinds.
    pub fn is_fresh(&self, x: u32, y: u32) -> Option<bool> {
        self.has_kinds
            .then(|| self.surface[(y * self.w + x) as usize].to_bits() & FRESH_FLAG != 0)
    }

    /// Whether texel `(x, y)` may show water: it is wet, or in the coast ring around wet texels.
    pub fn allows_water(&self, x: u32, y: u32) -> bool {
        self.surface[(y * self.w + x) as usize].to_bits() & WATER_FLAG != 0
    }

    /// Whether texel `(x, y)` is sloping water (or dry next to it): its value is a depth on the
    /// terrain.
    pub fn is_sloping(&self, x: u32, y: u32) -> bool {
        self.surface[(y * self.w + x) as usize].to_bits() & SLOPE_FLAG != 0
    }

    /// Whether any cell overlapping the world rectangle `min ... max` holds water.
    pub fn has_water_in(&self, min: DVec2, max: DVec2) -> bool {
        let s = self.rect.size();
        let cell = DVec2::new(
            s.x / f64::from(self.w) * f64::from(OCCUPANCY_CELL),
            s.y / f64::from(self.h) * f64::from(OCCUPANCY_CELL),
        );
        let a = ((min - self.rect.min) / cell).floor();
        let b = ((max - self.rect.min) / cell).floor();
        if b.x < 0.0
            || b.y < 0.0
            || a.x >= f64::from(self.cells_w)
            || a.y >= f64::from(self.cells_h)
        {
            return false;
        }
        let x0 = a.x.max(0.0) as u32;
        let y0 = a.y.max(0.0) as u32;
        let x1 = (b.x as u32).min(self.cells_w - 1);
        let y1 = (b.y as u32).min(self.cells_h - 1);
        (y0..=y1).any(|y| (x0..=x1).any(|x| self.cells[(y * self.cells_w + x) as usize]))
    }
}

/// The flags of a texel, in the two lowest mantissa bits (water.wgsl `WATER_FLAG`,
/// `SLOPE_FLAG`): water may be drawn there; the value is the depth of sloping water. They change
/// the value by at most three f32 steps. An image with kinds has one more (`FRESH_FLAG`) and
/// changes by at most seven steps.
const WATER_FLAG: u32 = 1;
const SLOPE_FLAG: u32 = 2;
const FRESH_FLAG: u32 = 4;

fn with_flags(value: f32, allowed: bool, sloping: bool) -> f32 {
    let flags = if allowed { WATER_FLAG } else { 0 } | if sloping { SLOPE_FLAG } else { 0 };
    f32::from_bits((value.to_bits() & !(WATER_FLAG | SLOPE_FLAG)) | flags)
}

fn with_kind(texel: f32, fresh: bool) -> f32 {
    let flag = if fresh { FRESH_FLAG } else { 0 };
    f32::from_bits((texel.to_bits() & !FRESH_FLAG) | flag)
}

/// The texels of the image (drawn units): the mean surface and the mean depth of the wet pixels
/// of each texel; NaN for a texel without wet pixels.
struct Wet {
    value: Vec<f32>,
    depth: Vec<f32>,
    /// Fresh water, by the most wet pixels of the texel; empty without kinds.
    fresh: Vec<bool>,
}

/// The wet texels of the `size` image (blocks of `k` x `k` depth pixels): the mean ground plus
/// depth and the mean depth over the block's wet pixels.
/// The sums are in f64, so a sea (depth = level - ground) gives back its level to the f32 step.
fn wet_texels(input: &WaterInput<'_>, k: u32, size: [u32; 2], min_depth: f32) -> Wet {
    let r = input.depth.region;
    let ch = input.depth.channels.max(1) as usize;
    let depth = input.depth.data();
    let ground = GroundSampler::new(input.ground, r);
    let (depth_scale, ground_scale) = (f64::from(input.depth_scale), f64::from(input.ground_scale));
    let n_texels = size[0] as usize * size[1] as usize;
    let mut out = Wet {
        value: Vec::with_capacity(n_texels),
        depth: Vec::with_capacity(n_texels),
        fresh: Vec::with_capacity(if input.kinds.is_some() { n_texels } else { 0 }),
    };
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (mut sum, mut depth_sum, mut n, mut salt) = (0f64, 0f64, 0u32, 0u32);
            for sy in y * k..((y + 1) * k).min(r.h) {
                for sx in x * k..((x + 1) * k).min(r.w) {
                    let d = depth[(sy as usize * r.w as usize + sx as usize) * ch];
                    let drawn = d * input.depth_scale;
                    let g = ground.at(sx, sy);
                    if drawn.is_finite() && drawn > 0.0 && drawn >= min_depth && g.is_finite() {
                        sum += f64::from(g) * ground_scale + f64::from(d) * depth_scale;
                        depth_sum += f64::from(d) * depth_scale;
                        n += 1;
                        salt += u32::from(input.kinds.is_some_and(|k| k.is_salt(&r, sx, sy)));
                    }
                }
            }
            let mean = |s: f64| {
                if n > 0 {
                    (s / f64::from(n)) as f32
                } else {
                    f32::NAN
                }
            };
            out.value.push(mean(sum));
            out.depth.push(mean(depth_sum));
            if input.kinds.is_some() {
                out.fresh.push(2 * salt < n);
            }
        }
    }
    out
}

/// The ground height (channel 0) at the pixels of a depth region: read directly where the
/// ground covers the pixel on the same grid, else bilinear at the pixel centre.
struct GroundSampler<'a> {
    ground: &'a Field,
    depth_region: Region,
    /// Ground pixel of depth pixel (0, 0) when both share one grid.
    offset: Option<[i64; 2]>,
}

impl<'a> GroundSampler<'a> {
    fn new(ground: &'a Field, depth_region: Region) -> Self {
        let offset = depth_region.same_grid(&ground.region).then(|| {
            let ([dx, dy], [gx, gy]) = (depth_region.world_px(), ground.region.world_px());
            [dx - gx, dy - gy]
        });
        GroundSampler {
            ground,
            depth_region,
            offset,
        }
    }

    fn at(&self, x: u32, y: u32) -> f32 {
        let g = self.ground.region;
        if let Some([ox, oy]) = self.offset {
            let (gx, gy) = (i64::from(x) + ox, i64::from(y) + oy);
            if (0..i64::from(g.w)).contains(&gx) && (0..i64::from(g.h)).contains(&gy) {
                return self.ground.get_clamped(gx, gy, 0);
            }
        }
        let p = self.depth_region.pixel_center(i64::from(x), i64::from(y));
        sample_bilinear(self.ground, p, 0)
    }
}

/// Whether each wet texel is sloping water: the surface of a wet 8-neighbour differs by more than
/// [`STANDING_TOLERANCE`] of the largest height in the two sums (surface or depth: a deep sea
/// below a low level has the f32 step of its depth). Dry texels (NaN) are `false`.
fn sloping_texels(surface: &[f32], depth: &[f32], w: u32, h: u32) -> Vec<bool> {
    let (w, h) = (w as usize, h as usize);
    let mut sloping = vec![false; surface.len()];
    // Each pair of neighbours once: east, north-west, north, north-east.
    let pairs = |x: usize, y: usize| {
        [(1, 0), (-1, 1), (0, 1), (1, 1)]
            .into_iter()
            .map(move |(dx, dy)| (x as i64 + dx, y as i64 + dy))
            .filter(move |(nx, ny)| (0..w as i64).contains(nx) && *ny < h as i64)
            .map(move |(nx, ny)| ny as usize * w + nx as usize)
    };
    let scale = |i: usize| surface[i].abs().max(depth[i].abs());
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if surface[i].is_nan() {
                continue;
            }
            for n in pairs(x, y) {
                if surface[n].is_nan() {
                    continue;
                }
                let tol = STANDING_TOLERANCE * scale(i).max(scale(n)).max(1.0);
                if (surface[i] - surface[n]).abs() > tol {
                    sloping[i] = true;
                    sloping[n] = true;
                }
            }
        }
    }
    sloping
}

/// Gives every dry texel (NaN) the value, the slope flag and the kind (`fresh`, empty without
/// kinds) of the nearest wet texel (chessboard
/// distance, two chamfer passes); returns the distance of each texel to the nearest wet texel
/// (0 for a wet texel).
fn extend_to_dry_texels(
    value: &mut [f32],
    sloping: &mut [bool],
    fresh: &mut [bool],
    w: u32,
    h: u32,
) -> Vec<u16> {
    let mut dist: Vec<u16> = value
        .iter()
        .map(|v| if v.is_nan() { u16::MAX } else { 0 })
        .collect();
    let (w, h) = (w as i64, h as i64);
    let mut relax = |x: i64, y: i64, from: [(i64, i64); 4]| {
        let i = (y * w + x) as usize;
        if dist[i] == 0 {
            // A wet texel keeps its own value.
            return;
        }
        for (dx, dy) in from {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let n = (ny * w + nx) as usize;
            if dist[n].saturating_add(1) < dist[i] {
                dist[i] = dist[n] + 1;
                value[i] = value[n];
                sloping[i] = sloping[n];
                if !fresh.is_empty() {
                    fresh[i] = fresh[n];
                }
            }
        }
    };
    // Forward pass from the south-west, backward pass from the north-east.
    for y in 0..h {
        for x in 0..w {
            relax(x, y, [(-1, 0), (-1, -1), (0, -1), (1, -1)]);
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            relax(x, y, [(1, 0), (1, 1), (0, 1), (-1, 1)]);
        }
    }
    for v in value.iter_mut() {
        // An image without a path to wet texels keeps no NaN (not reached: one texel is wet).
        if v.is_nan() {
            *v = 0.0;
        }
    }
    dist
}

/// Gives each wet texel of sloping water its depth: it stands on the terrain with it.
fn depth_into_sloping(value: &mut [f32], sloping: &[bool], dist: &[u16], depth: &[f32]) {
    for (((v, s), d), wet_depth) in value.iter_mut().zip(sloping).zip(dist).zip(depth) {
        if *s && *d == 0 {
            *v = *wet_depth;
        }
    }
}

/// The occupancy grid of the texels that allow water (`allowed` of their distance to the wet
/// texels), with a one-texel border for the bilinear reads: cells and their count per side.
fn occupancy(dist: &[u16], allowed: impl Fn(u16) -> bool, w: u32, h: u32) -> (Vec<bool>, u32, u32) {
    let (cw, chh) = (w.div_ceil(OCCUPANCY_CELL), h.div_ceil(OCCUPANCY_CELL));
    let mut cells = vec![false; cw as usize * chh as usize];
    for y in 0..h {
        for x in 0..w {
            if !allowed(dist[(y * w + x) as usize]) {
                continue;
            }
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
            for cy in y0 / OCCUPANCY_CELL..=y1 / OCCUPANCY_CELL {
                for cx in x0 / OCCUPANCY_CELL..=x1 / OCCUPANCY_CELL {
                    cells[(cy * cw + cx) as usize] = true;
                }
            }
        }
    }
    (cells, cw, chh)
}

/// The water surface image on the GPU and the water pipeline.
pub(crate) struct WaterPass {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::TextureView,
    map: Option<WaterMap>,
    instances: wgpu::Buffer,
    cap: u64,
    count: u32,
}

impl WaterPass {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        env: &crate::modes::PipelineEnv<'_>,
    ) -> WaterPass {
        let attrs_v = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: 0,
            shader_location: 0,
        }];
        let attrs_i = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: 0,
            shader_location: 1,
        }];
        let pipeline = env.pipeline(
            "terrane-water",
            "vs_water",
            "fs_water",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs_v,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs_i,
                }),
            ],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let cap = 64u64;
        WaterPass {
            pipeline,
            view: Self::empty(device, queue),
            map: None,
            instances: Self::buffer(device, cap),
            cap,
            count: 0,
        }
    }

    fn empty(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        crate::modes::texture_2d(
            device,
            queue,
            "terrane-water",
            wgpu::TextureFormat::R32Float,
            [1, 1],
            4,
            &[0; 4],
        )
        .create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-water-nodes"),
            size: cap * 16,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, m: Option<WaterMap>) {
        match &m {
            Some(m) => {
                self.view = crate::modes::texture_2d(
                    device,
                    queue,
                    "terrane-water",
                    wgpu::TextureFormat::R32Float,
                    [m.w, m.h],
                    4,
                    bytemuck::cast_slice(&m.surface),
                )
                .create_view(&wgpu::TextureViewDescriptor::default());
            }
            None => self.view = Self::empty(device, queue),
        }
        self.map = m;
        self.count = 0;
    }

    pub fn present(&self) -> bool {
        self.map.is_some()
    }

    pub fn rect(&self) -> Option<DRect> {
        self.map.as_ref().map(|m| m.rect)
    }

    pub fn size(&self) -> [u32; 2] {
        self.map.as_ref().map_or([1, 1], |m| [m.w, m.h])
    }

    pub fn has_kinds(&self) -> bool {
        self.map.as_ref().is_some_and(|m| m.has_kinds)
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Keeps the terrain nodes whose footprint holds water.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        nodes: &[([u32; 4], (DVec2, DVec2))],
    ) {
        let Some(m) = &self.map else {
            self.count = 0;
            return;
        };
        let keep: Vec<[u32; 4]> = nodes
            .iter()
            .filter(|(_, (a, b))| m.has_water_in(*a, *b))
            .map(|(n, _)| *n)
            .collect();
        if keep.len() as u64 > self.cap {
            self.cap = (keep.len() as u64).next_power_of_two();
            self.instances = Self::buffer(device, self.cap);
        }
        if !keep.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&keep));
        }
        self.count = keep.len() as u32;
    }

    /// No water this frame.
    pub fn skip(&mut self) {
        self.count = 0;
    }

    /// Nodes drawn by the last frame.
    pub fn node_count(&self) -> u32 {
        self.count
    }

    /// Draws the water (the caller has set bind groups 0 and 1, the grid vertex and index
    /// buffers are passed in).
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        grid_vb: &wgpu::Buffer,
        grid_ib: &wgpu::Buffer,
        index_count: u32,
    ) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, grid_vb.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(grid_ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..index_count, 0, 0..self.count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;

    /// 128 x 64 px of 2 m.
    fn region() -> Region {
        Region::on_grid(2.0, 0, 0, 128, 64)
    }

    /// Water 3 m deep in x 70 ... 89, y 10 ... 19 on flat ground at 100 m.
    fn pond() -> (Field, Field) {
        let depth = Field::from_fn(FieldKind::Scalar, region(), |x, y, _| {
            if (70..90).contains(&x) && (10..20).contains(&y) {
                3.0
            } else {
                0.0
            }
        });
        (depth, Field::filled(FieldKind::Height, region(), 100.0))
    }

    /// Rolling ground (metres) and the depth of a sea at `level` over it.
    fn sea(level: f32) -> (Field, Field) {
        let ground = Field::from_fn(FieldKind::Height, region(), |x, y, _| {
            let (x, y) = (x as f32, y as f32);
            40.0 + 30.0 * (x * 0.11).sin() * (y * 0.17).cos() + 0.2 * x
        });
        let mut depth = Field::new(FieldKind::Height, region());
        for (d, g) in depth.data_mut().iter_mut().zip(ground.data()) {
            *d = (level - g).max(0.0);
        }
        (depth, ground)
    }

    /// The levels of the texels that allow water.
    fn open_levels(m: &WaterMap) -> Vec<f32> {
        (0..m.h)
            .flat_map(|y| (0..m.w).map(move |x| (x, y)))
            .filter(|(x, y)| m.allows_water(*x, *y))
            .map(|(x, y)| m.level(x, y))
            .collect()
    }

    #[test]
    fn water_map_keeps_the_surface_and_finds_the_water() {
        let (depth, ground) = pond();
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("water");
        assert_eq!((m.w, m.h), (128, 64));
        assert_eq!(m.rect, DRect::new(DVec2::ZERO, DVec2::new(256.0, 128.0)));
        assert_eq!(m.level(75, 15), 103.0);
        assert!(m.allows_water(75, 15));
        assert_eq!((m.cells_w, m.cells_h), (8, 4));
        // Water at x 140 ... 180 m, y 20 ... 40 m.
        assert!(m.has_water_in(DVec2::new(150.0, 25.0), DVec2::new(160.0, 30.0)));
        assert!(m.has_water_in(DVec2::new(0.0, 0.0), DVec2::new(1000.0, 1000.0)));
        assert!(!m.has_water_in(DVec2::new(0.0, 80.0), DVec2::new(60.0, 120.0)));
        assert!(!m.has_water_in(DVec2::new(300.0, 0.0), DVec2::new(400.0, 50.0)));
        assert!(!m.has_water_in(DVec2::new(-50.0, -50.0), DVec2::new(-1.0, -1.0)));
    }

    #[test]
    fn the_texels_say_salt_or_fresh_and_keep_one_level() {
        let level = 45.3;
        let (depth, ground) = sea(level);
        let plain = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("sea");
        assert_eq!(plain.is_fresh(3, 3), None);
        // West a lake, then a salt lake and the sea; two bands without a type (stream edges).
        let types = Field::from_fn(FieldKind::Scalar, region(), |x, _, _| match x {
            0..40 => 2.0,
            40..50 => 0.0,
            50..90 => 4.0,
            _ => 3.0,
        });
        let salt = Field::from_fn(FieldKind::Mask, region(), |x, _, _| f32::from(x >= 50));
        let fresh = Field::from_fn(
            FieldKind::Mask,
            region(),
            |x, _, _| {
                if x < 50 { 0.2 } else { 0.0 }
            },
        );
        for kinds in [
            WaterKinds::Types(&types),
            WaterKinds::Salt([None, Some(&salt)]),
            WaterKinds::Fresh(&fresh),
        ] {
            for cap in [WATER_CAP, 32] {
                let input = WaterInput {
                    kinds: Some(kinds),
                    ..WaterInput::new(&depth, &ground)
                };
                let m = WaterMap::new(&input, cap, 0.05).expect("sea");
                let k = region().w / m.w;
                let levels = open_levels(&m);
                assert!(levels.iter().all(|l| *l == levels[0]), "one level");
                assert!((levels[0] - level).abs() < 1e-4, "{}", levels[0]);
                for y in 0..m.h {
                    for x in 0..m.w {
                        // A dry texel may be nearest to water of the other kind.
                        let wet = depth.get_clamped(i64::from(x), i64::from(y), 0) > 0.1;
                        if k == 1 && wet {
                            assert_eq!(m.is_fresh(x, y), Some(x < 50), "{x} {y}");
                        }
                    }
                }
                assert_eq!(m.is_fresh(0, 5), Some(true));
                assert_eq!(m.is_fresh(m.w - 1, 5), Some(false));
            }
        }
    }

    #[test]
    fn dry_ground_has_the_kind_of_the_nearest_water() {
        let (depth, ground) = pond();
        let types = Field::filled(FieldKind::Scalar, region(), 2.0);
        // Types on another grid (4 m pixels) are read at the nearest pixel.
        let coarse = Region::on_grid(4.0, 0, 0, 64, 32);
        let salt = Field::filled(FieldKind::Scalar, coarse, 4.0);
        for (f, want) in [(&types, true), (&salt, false)] {
            let input = WaterInput {
                kinds: Some(WaterKinds::Types(f)),
                ..WaterInput::new(&depth, &ground)
            };
            let m = WaterMap::new(&input, WATER_CAP, 0.05).expect("pond");
            assert_eq!(m.is_fresh(0, 0), Some(want));
            assert_eq!(m.is_fresh(75, 15), Some(want));
            assert_eq!(m.is_fresh(127, 63), Some(want));
        }
    }

    #[test]
    fn a_raised_sea_is_one_level_on_wet_texels_and_the_coast_ring() {
        let level = 45.0;
        let (depth, ground) = sea(level);
        for cap in [WATER_CAP, 32] {
            let m = WaterMap::new(&WaterInput::new(&depth, &ground), cap, 0.05).expect("sea");
            let levels = open_levels(&m);
            assert!(
                levels.len() > 100,
                "cap {cap}: {} open texels",
                levels.len()
            );
            assert!(
                levels.iter().all(|l| *l == level),
                "cap {cap}: every open texel is at the sea level"
            );
            // The dry land far from the sea keeps the level too (flat coast triangles).
            assert!((0..m.h).all(|y| (0..m.w).all(|x| m.level(x, y) == level)));
        }
    }

    #[test]
    fn the_exaggeration_scales_the_level_of_the_sea() {
        let level = 45.0;
        let (depth, ground) = sea(level);
        let input = WaterInput {
            depth_scale: 3.0,
            ground_scale: 3.0,
            ..WaterInput::new(&depth, &ground)
        };
        let m = WaterMap::new(&input, WATER_CAP, 0.05).expect("sea");
        let step = (3.0 * level) * f32::EPSILON;
        for l in open_levels(&m) {
            assert!((l - 3.0 * level).abs() <= step, "{l} vs {}", 3.0 * level);
        }
    }

    #[test]
    fn the_coast_ring_is_two_texels_wide() {
        let (depth, ground) = pond();
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("water");
        // The pond is x 70 ... 89: two texels of ring on each side, then dry.
        assert!(m.allows_water(68, 15) && m.allows_water(91, 15));
        assert!(!m.allows_water(67, 15) && !m.allows_water(92, 15));
        assert!(m.allows_water(80, 21) && !m.allows_water(80, 22));
    }

    #[test]
    fn ground_below_the_level_outside_the_body_stays_dry() {
        // A lake at 103 m in x < 20; behind a ridge the ground falls to 50 m, still dry.
        let ground = Field::from_fn(FieldKind::Height, region(), |x, _, _| match x {
            0..20 => 100.0,
            20..30 => 110.0,
            _ => 50.0,
        });
        let depth = Field::from_fn(
            FieldKind::Height,
            region(),
            |x, _, _| {
                if x < 20 { 3.0 } else { 0.0 }
            },
        );
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("lake");
        assert!(m.allows_water(10, 30));
        assert!(!m.allows_water(40, 30), "the low ground behind the ridge");
        assert_eq!(
            m.level(40, 30),
            103.0,
            "but its texels keep the lake's level"
        );
        assert!(!m.has_water_in(DVec2::new(120.0, 0.0), DVec2::new(250.0, 120.0)));
    }

    #[test]
    fn a_river_keeps_its_sloping_surface() {
        // A channel 2 m deep along y 30 ... 33 on ground that falls to the east.
        let ground = Field::from_fn(FieldKind::Height, region(), |x, _, _| {
            200.0 - 0.5 * x as f32
        });
        let depth = Field::from_fn(FieldKind::Height, region(), |_, y, _| {
            if (30..34).contains(&y) { 2.0 } else { 0.0 }
        });
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("river");
        // Sloping water holds its depth: it stands on the terrain (the mesh far away).
        for x in [0, 40, 127] {
            assert!(m.is_sloping(x, 31) && m.allows_water(x, 31));
            assert_eq!(m.level(x, 31), 2.0);
        }
        // Its dry banks hold a zero depth, so the river does not spread over them.
        assert!(m.is_sloping(40, 28) && m.allows_water(40, 28));
        assert_eq!(m.level(40, 28), 0.0);
        assert!(!m.allows_water(40, 27));
    }

    #[test]
    fn a_low_sea_over_deep_ground_is_standing_water() {
        // A sea at 1.7 m over a floor 200 ... 2000 m deep: the depth (level - ground in f32) is
        // rounded to its own f32 step, which is larger than a step of the level.
        let level = 1.7f32;
        let ground = Field::from_fn(FieldKind::Height, region(), |x, y, _| {
            -200.0 - 14.0 * x as f32 - 0.37 * y as f32
        });
        let mut depth = Field::new(FieldKind::Height, region());
        for (d, g) in depth.data_mut().iter_mut().zip(ground.data()) {
            *d = (level - g).max(0.0);
        }
        for scale in [1.0, 3.0] {
            let input = WaterInput {
                depth_scale: scale,
                ground_scale: scale,
                ..WaterInput::new(&depth, &ground)
            };
            let m = WaterMap::new(&input, WATER_CAP, 0.05).expect("sea");
            assert!(
                (0..m.h).all(|y| (0..m.w).all(|x| !m.is_sloping(x, y))),
                "exaggeration {scale}: no texel of the sea is sloping water"
            );
        }
    }

    #[test]
    fn standing_and_sloping_water_are_told_apart() {
        // A sea and a lake are standing water, also on a capped image; a river into the lake
        // is sloping water, and so is the lake texel at its mouth.
        let level = 45.0;
        let (depth, ground) = sea(level);
        for cap in [WATER_CAP, 32] {
            let m = WaterMap::new(&WaterInput::new(&depth, &ground), cap, 0.05).expect("sea");
            assert!((0..m.h).all(|y| (0..m.w).all(|x| !m.is_sloping(x, y))));
        }
        let ground = Field::from_fn(FieldKind::Height, region(), |x, _, _| {
            if x < 60 {
                100.0
            } else {
                100.0 + 0.5 * (x - 60) as f32
            }
        });
        let depth = Field::from_fn(FieldKind::Height, region(), |x, y, _| match (x, y) {
            (0..60, _) => 3.0,
            (_, 30..34) => 1.0,
            _ => 0.0,
        });
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), WATER_CAP, 0.05).expect("lake");
        assert!(
            !m.is_sloping(30, 10) && m.level(30, 10) == 103.0,
            "the lake"
        );
        assert!(!m.is_sloping(58, 31), "the lake next to the mouth");
        assert!(
            m.is_sloping(59, 31) && m.level(59, 31) == 3.0,
            "the lake at the mouth"
        );
        assert!(m.is_sloping(90, 31) && m.level(90, 31) == 1.0, "the river");
        assert!(
            !m.is_sloping(65, 5) && m.level(65, 5) == 103.0,
            "dry, nearer the lake"
        );
    }

    #[test]
    fn water_map_is_capped_and_cleaned() {
        let (mut depth, ground) = pond();
        depth.data_mut()[0] = f32::NAN;
        depth.data_mut()[1] = -4.0;
        let m = WaterMap::new(&WaterInput::new(&depth, &ground), 32, 0.05).expect("water");
        assert_eq!((m.w, m.h), (32, 16));
        assert_eq!(m.rect.max, DVec2::new(256.0, 128.0));
        assert!(!m.allows_water(0, 0));
        // A block of 4 x 4 pixels: inside and at the edge of the pond it keeps 103 m.
        assert_eq!(m.level(18, 3), 103.0);
        assert_eq!(m.level(17, 2), 103.0);
    }

    #[test]
    fn a_ground_on_another_grid_is_sampled() {
        let (depth, _) = pond();
        let coarse = Field::filled(FieldKind::Height, Region::on_grid(8.0, 0, 0, 32, 16), 100.0);
        let m = WaterMap::new(&WaterInput::new(&depth, &coarse), WATER_CAP, 0.05).expect("water");
        assert_eq!(m.level(75, 15), 103.0);
    }

    #[test]
    fn dry_or_empty_fields_have_no_water() {
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        let ground = Field::new(FieldKind::Height, r);
        let dry = Field::new(FieldKind::Scalar, r);
        assert!(WaterMap::new(&WaterInput::new(&dry, &ground), WATER_CAP, 0.05).is_none());
        let shallow = Field::filled(FieldKind::Scalar, r, 0.01);
        assert!(WaterMap::new(&WaterInput::new(&shallow, &ground), WATER_CAP, 0.05).is_none());
        assert!(WaterMap::new(&WaterInput::new(&shallow, &ground), WATER_CAP, 0.0).is_some());
        let defaults = WaterStyle::default();
        assert!(
            defaults.absorption[0] > defaults.absorption[2],
            "red is absorbed first"
        );
    }

    #[test]
    fn the_two_probe_renders_give_back_the_height() {
        let z = 1234.567f32;
        let b = z.to_bits().to_be_bytes();
        assert_eq!(
            probe_height([b[0], b[1], b[2], 255], [b[1], b[2], b[3], 255]),
            Some(z)
        );
        assert_eq!(
            probe_height([b[0], b[1], b[2], 255], [0, b[2], b[3], 255]),
            None
        );
    }
}
