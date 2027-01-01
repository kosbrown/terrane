//! Texture-space light bake: direct sun, sky, one or two diffuse bounces (plan 2.6, 3.20).
//!
//! Owner: L2.
//!
//! The bake writes, for every pixel of the output region, the light that a Lambert surface
//! reflects: outgoing radiance `L = albedo / pi * E` for each kind of irradiance `E`. It is not
//! path tracing; every term comes from the L1 kernels:
//!
//! - **direct**: `E = E_sun * max(0, n . s) * lit`, with the Horn normal `n`
//!   ([`terrane_core::ops::gradient::normals`]), the sun vector `s` and the soft-shadow lit
//!   fraction of [`crate::sun_sweep::sun_shadow`].
//! - **sky**: `E = ao * E_sky(b)`, the cosine-weighted sky irradiance of the open sky around the
//!   bent normal `b`, scaled by the sky visibility `ao` of [`crate::horizon::horizon_scan`]
//!   (Landis, "Production-ready global illumination", SIGGRAPH 2002 course 16: ambient occlusion
//!   with bent normals). On open flat ground `ao = 1` and `b = z`, so the sky term is the exact
//!   irradiance of the sky; under a uniform sky of radiance `L` it is `albedo * L`.
//! - **bounce**: a second horizon march gathers the light of the terrain that hides the sky.
//!   Along 16 fixed azimuths the march keeps the largest slope `s` seen so far; when a step raises
//!   it from `s0` to `s1`, the band of the sky it hides has the cosine weight
//!   `1 / (1 + s0^2) - 1 / (1 + s1^2)` (the same `cos^2 e` measure as `ao`), and that band sees
//!   the radiance of the surface at the step. So `E = pi / 16 * sum(weight * L_step)`, and
//!   `ao + sum(weights) / 16 = 1`: what the sky term loses, the bounce term gathers from the
//!   terrain (the idea of horizon-based indirect light: Mayaux, "Horizon-based indirect
//!   lighting", GPU Zen 2018; Jimenez et al., "Practical real-time strategies for accurate
//!   indirect occlusion", 2016). The second bounce repeats the gather over the first-bounce
//!   result. The gather runs on every second world pixel (even indices) and is upsampled with
//!   depth-aware bilinear weights, like the horizon scan, unless `bounce_half_res` is off
//!   (`Quality::Final`).
//!
//! `combined = direct + sky + bounce` exactly (one f32 sum per channel in that order).
//!
//! # Tiles
//!
//! Every value on the output region depends only on the heights inside the region plus
//! [`BakeSettings::halo_px`] and on the coarse world fields, so a tile equals the direct result
//! with the same settings (the horizon and sun kernels are tile-invariant, and the bounce reads a
//! fixed neighbourhood of [`BakeSettings::bounce_reach_px`] per bounce). Parallel loops run
//! through `ops::par` only; the bits do not depend on the thread count.
//!
//! # Light
//!
//! [`SkyLight`] holds the light of one sun and sky in the units of the sky table (radiance
//! relative to a sun irradiance of 1 outside the atmosphere) times a scale `sun_irradiance`.

use std::f64::consts::PI;
use std::sync::atomic::AtomicBool;

use terrane_core::ctx::Quality;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::gradient::normals;
use terrane_core::ops::{fmath, par};
use terrane_core::region::Region;

use crate::cancelled;
use crate::horizon::{CoarseHeights, HorizonParams, STEPS, horizon_scan};
use crate::sky::{Atmosphere, SkyTable};
use crate::sun_pos::SunDir;
use crate::sun_sweep::{CoarseShadow, SunShadowParams, sun_shadow};

/// Albedo used when no colour input is given: a mid-grey soil or rock (dry soils and rocks
/// reflect about 0.1 ... 0.4 of visible light; Oke, "Boundary Layer Climates", 1987, table 1.1).
pub const DEFAULT_ALBEDO: f32 = 0.3;
/// Default bounce gather radius in pixels: wide enough for valley walls at preview scale, small
/// enough to leave most of a 256 px tile halo to the horizon scan.
pub const DEFAULT_BOUNCE_RADIUS_PX: u32 = 48;
/// Azimuths of the bounce gather (fixed, so the result has no rotation pattern to blur away).
const BOUNCE_DIRS: usize = 16;
/// Pixels the bounce reads beyond its radius: 1 for bilinear samples, 2 for the half-resolution
/// grid and 1 for its upsampling.
const BOUNCE_MARGIN_PX: u32 = 4;
/// Depth-aware upsampling: sigma in half-resolution samples (the horizon scan's value).
const DEPTH_SIGMA_SAMPLES: f64 = 2.0;
/// Azimuth and elevation entries of the sky irradiance table (normal directions).
const IRR_AZ: usize = 64;
const IRR_EL: usize = 17;
/// Quadrature of the sky hemisphere for the irradiance table (midpoint rule).
const QUAD_AZ: usize = 128;
const QUAD_EL: usize = 32;

/// The sun and sky light of a bake or render, scaled to the chosen sun irradiance.
#[derive(Clone, Debug)]
pub struct SkyLight {
    sun: SunDir,
    /// Sun irradiance outside the atmosphere (the unit of the sky table's radiance).
    scale: f32,
    /// Sun irradiance at normal incidence on the ground, linear RGB.
    sun_rgb: [f32; 3],
    sky: SkySource,
    /// Cosine-weighted sky irradiance by normal direction, `IRR_EL` rows of `IRR_AZ`.
    irradiance: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
enum SkySource {
    Table { table: SkyTable, scale: f32 },
    Uniform([f32; 3]),
}

impl SkyLight {
    /// Light from a sky table: sun irradiance `sun_irradiance` outside the atmosphere, the sun's
    /// transmittance to sea level from `atm`, and the table's sky scaled by the same factor.
    pub fn from_table(table: SkyTable, atm: &Atmosphere, sun_irradiance: f32) -> SkyLight {
        let sun = table.sun();
        let t = atm.sun_transmittance(0.0, sun.elevation_deg);
        let sun_rgb = t.map(|v| (v * sun_irradiance as f64) as f32);
        let sky = SkySource::Table {
            table,
            scale: sun_irradiance,
        };
        let irradiance = irradiance_table(&|v| sky.radiance(v));
        SkyLight {
            sun,
            scale: sun_irradiance,
            sun_rgb,
            sky,
            irradiance,
        }
    }

    /// A uniform sky of radiance `sky_radiance` above the horizon and a sun of irradiance
    /// `sun_rgb` at normal incidence (zero below the horizon). The irradiance is exact:
    /// `pi * L * (1 + n_z) / 2` for a plane with unit normal `n`. The scale of aerial
    /// perspective is the mean of `sun_rgb`.
    pub fn uniform(sky_radiance: [f32; 3], sun: SunDir, sun_rgb: [f32; 3]) -> SkyLight {
        let scale = (sun_rgb[0] + sun_rgb[1] + sun_rgb[2]) / 3.0;
        let sun_rgb = if sun.elevation_deg > 0.0 {
            sun_rgb
        } else {
            [0.0; 3]
        };
        SkyLight {
            sun,
            scale,
            sun_rgb,
            sky: SkySource::Uniform(sky_radiance),
            irradiance: Vec::new(),
        }
    }

    /// The sun.
    pub fn sun(&self) -> SunDir {
        self.sun
    }

    /// Sun irradiance outside the atmosphere: the factor that turns the sky model's relative
    /// radiance (sky table, aerial perspective) into this light's units.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Sun irradiance at normal incidence on the ground, linear RGB.
    pub fn sun_irradiance(&self) -> [f32; 3] {
        self.sun_rgb
    }

    /// Sky radiance seen in unit direction `view` (x east, y north, z up); below the horizon the
    /// horizon's radiance.
    pub fn radiance(&self, view: [f64; 3]) -> [f32; 3] {
        self.sky.radiance(view)
    }

    /// Irradiance from the whole open sky on a plane with unit normal `n` (no terrain).
    pub fn irradiance(&self, n: [f32; 3]) -> [f32; 3] {
        match self.sky {
            SkySource::Uniform(l) => {
                let k = (PI * (1.0 + n[2].clamp(-1.0, 1.0) as f64) * 0.5) as f32;
                l.map(|c| c * k)
            }
            SkySource::Table { .. } => lookup_irradiance(&self.irradiance, n),
        }
    }
}

impl SkySource {
    fn radiance(&self, view: [f64; 3]) -> [f32; 3] {
        match self {
            SkySource::Table { table, scale } => table.radiance(view).map(|c| c * scale),
            SkySource::Uniform(l) => *l,
        }
    }
}

/// How many diffuse bounces the bake gathers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bounces {
    Off,
    #[default]
    One,
    Two,
}

impl Bounces {
    /// Number of gathers.
    pub const fn count(self) -> u32 {
        match self {
            Bounces::Off => 0,
            Bounces::One => 1,
            Bounces::Two => 2,
        }
    }
}

/// Settings of a bake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BakeSettings {
    /// Horizon scan for `ao` and the bent normal (`bent_normal` is switched on by the bake).
    pub horizon: HorizonParams,
    /// Sun shadow; its sun must be the light's sun.
    pub shadow: SunShadowParams,
    pub bounces: Bounces,
    /// Gather radius of a bounce, pixels (at least 1).
    pub bounce_radius_px: u32,
    /// Gather the bounce on every second pixel and upsample.
    pub bounce_half_res: bool,
}

impl BakeSettings {
    /// Whole-image settings for a quality level (plan 2.6: AO and bounce at half resolution
    /// unless `Quality::Final`), horizon radius `radius_m`, one bounce.
    pub fn for_quality(q: Quality, sun: SunDir, radius_m: f64) -> BakeSettings {
        BakeSettings {
            horizon: HorizonParams::for_quality(q, radius_m),
            shadow: SunShadowParams::new(sun),
            bounces: Bounces::One,
            bounce_radius_px: DEFAULT_BOUNCE_RADIUS_PX,
            bounce_half_res: q != Quality::Final,
        }
    }

    /// Pixels around a region that one bounce reads.
    pub fn bounce_reach_px(&self) -> u32 {
        self.bounce_radius_px + BOUNCE_MARGIN_PX
    }

    /// The halo in pixels the height field needs around the output region.
    pub fn halo_px(&self) -> u32 {
        let light = self
            .horizon_params()
            .halo_px()
            .max(self.shadow.halo_px())
            .max(1);
        light.saturating_add(self.bounces.count() * self.bounce_reach_px())
    }

    /// Tile settings for a height halo of `halo` pixels: the bounces keep their reach and the
    /// horizon scan and the sun shadow share the rest. Errors if the halo is smaller than the
    /// bounces' reach plus 8 pixels.
    pub fn with_halo(mut self, halo: u32) -> Result<BakeSettings, NodeError> {
        let bounce = self.bounces.count() * self.bounce_reach_px();
        let light = halo
            .checked_sub(bounce)
            .filter(|l| *l >= 8)
            .ok_or_else(|| {
                NodeError::bad_param(
                    "bounce_radius",
                    format!("the bounces need {bounce} px of a {halo} px halo; lower the radius"),
                )
            })?;
        self.horizon = self.horizon.with_halo(light);
        self.shadow = self.shadow.with_halo(light);
        Ok(self)
    }

    /// Checks the settings.
    pub fn validate(&self) -> Result<(), NodeError> {
        self.horizon.validate()?;
        self.shadow.validate()?;
        if self.bounce_radius_px == 0 {
            return Err(NodeError::bad_param(
                "bounce_radius",
                "must be at least 1 pixel",
            ));
        }
        Ok(())
    }

    fn horizon_params(&self) -> HorizonParams {
        HorizonParams {
            bent_normal: true,
            ..self.horizon
        }
    }
}

/// The inputs of a bake.
#[derive(Clone, Copy, Debug)]
pub struct BakeInputs<'a> {
    /// Heights in metres covering the output region. Tiles pass the tile plus
    /// [`BakeSettings::halo_px`] (from [`BakeSettings::with_halo`]); a whole-image bake passes the
    /// whole field with unlimited settings.
    pub height: &'a Field,
    /// Linear RGB(A) albedo on the same grid, covering the output region plus the bounces'
    /// reach (as far as the height field reaches); `None` uses [`DEFAULT_ALBEDO`].
    pub albedo: Option<&'a Field>,
    /// The coarse world heights of the horizon scan (`ctx.coarse`), if any.
    pub coarse_heights: Option<&'a CoarseHeights>,
    /// The coarse sweep of the sun shadow, if any.
    pub coarse_shadow: Option<&'a CoarseShadow>,
    pub light: &'a SkyLight,
}

/// Bake results on the output region.
#[derive(Clone, Debug)]
pub struct BakeOutput {
    /// `direct + sky + bounce` (Color, alpha 1).
    pub combined: Field,
    /// Reflected sunlight (Color).
    pub direct: Field,
    /// Reflected skylight (Color).
    pub sky: Field,
    /// Reflected terrain light (Color; zero with [`Bounces::Off`]).
    pub bounce: Field,
    /// Lit fraction of the sun (Mask).
    pub shadow: Field,
    /// Sky visibility (Mask).
    pub ao: Field,
    /// Unit surface normal, x east, y north, z up (Scalar, 3 channels).
    pub normal: Field,
}

/// Bakes the light on `out`. Errors: bad settings, a sun that differs from the light's sun,
/// inputs that do not cover the regions they must cover, cancel.
pub fn bake(
    inputs: &BakeInputs,
    out: Region,
    s: &BakeSettings,
    cancel: Option<&AtomicBool>,
) -> Result<BakeOutput, NodeError> {
    check_inputs(inputs, out, s)?;
    let lit_region = within(
        inputs.height,
        out.expand_px(s.bounces.count() * s.bounce_reach_px()),
    );
    let albedo = AlbedoMap::new(inputs.albedo, lit_region)?;
    let surface = Surface::compute(inputs, lit_region, s, cancel)?;
    let (direct, sky) = first_light(&surface, &albedo, inputs.light);
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    let bounce = bounce_light(inputs.height, &direct, &sky, &albedo, out, s, cancel)?;
    let direct = direct.crop(&out)?;
    let sky = sky.crop(&out)?;
    let mut combined = Field::new(FieldKind::Color, out);
    for (i, c) in combined.data_mut().iter_mut().enumerate() {
        *c = direct.data()[i] + sky.data()[i] + bounce.data()[i];
    }
    set_alpha(&mut combined);
    Ok(BakeOutput {
        combined,
        direct,
        sky,
        bounce,
        shadow: surface.lit.crop(&out)?,
        ao: surface.ao.crop(&out)?,
        normal: surface.normal.crop(&out)?,
    })
}

/// The part of `r` inside the height field (at the edge of a whole-image bake the bounce reach
/// ends at the field's border; in tiles the halo covers it all).
fn within(height: &Field, r: Region) -> Region {
    r.intersect(&height.region).unwrap_or(r)
}

/// Checks settings, sun and coverage of the inputs.
fn check_inputs(inputs: &BakeInputs, out: Region, s: &BakeSettings) -> Result<(), NodeError> {
    s.validate()?;
    if s.shadow.sun != inputs.light.sun() {
        return Err(NodeError::Contract(
            "light bake: the shadow's sun differs from the light's sun".into(),
        ));
    }
    if out.is_empty() || !inputs.height.region.same_grid(&out) {
        return Err(NodeError::Contract(
            "light bake: output region not on the height field's grid".into(),
        ));
    }
    if inputs.height.region.offset_of(&out).is_none() {
        return Err(NodeError::Contract(
            "light bake: the height field must cover the output region".into(),
        ));
    }
    Ok(())
}

/// Geometry and visibility on the lit region.
struct Surface {
    normal: Field,
    ao: Field,
    bent: Field,
    lit: Field,
}

impl Surface {
    fn compute(
        inputs: &BakeInputs,
        region: Region,
        s: &BakeSettings,
        cancel: Option<&AtomicBool>,
    ) -> Result<Surface, NodeError> {
        let normal = normals(inputs.height, region)?;
        let scan = horizon_scan(
            inputs.height,
            region,
            inputs.coarse_heights,
            &s.horizon_params(),
            cancel,
        )?;
        let lit = sun_shadow(
            inputs.height,
            region,
            inputs.coarse_shadow,
            &s.shadow,
            cancel,
        )?;
        let bent = scan.bent_normal.ok_or_else(|| {
            NodeError::Contract("light bake: horizon scan gave no bent normal".into())
        })?;
        Ok(Surface {
            normal,
            ao: scan.ao,
            bent,
            lit,
        })
    }
}

/// Albedo look-up by world pixel.
struct AlbedoMap<'a> {
    field: Option<&'a Field>,
}

impl<'a> AlbedoMap<'a> {
    fn new(field: Option<&'a Field>, needed: Region) -> Result<Self, NodeError> {
        if let Some(f) = field
            && (f.channels < 3 || f.region.offset_of(&needed).is_none())
        {
            return Err(NodeError::Contract(
                "light bake: the albedo must be RGB(A) on the height grid and cover the output plus the bounce reach".into(),
            ));
        }
        Ok(AlbedoMap { field })
    }

    fn at(&self, wx: i64, wy: i64) -> [f32; 3] {
        let Some(f) = self.field else {
            return [DEFAULT_ALBEDO; 3];
        };
        let [fx, fy] = f.region.world_px();
        std::array::from_fn(|c| f.get_clamped(wx - fx, wy - fy, c as u8))
    }
}

/// Direct and sky radiance on the surface's region (Color fields).
fn first_light(surface: &Surface, albedo: &AlbedoMap, light: &SkyLight) -> (Field, Field) {
    let region = surface.normal.region;
    let [x0, y0] = region.world_px();
    let sun = light.sun().vector().map(|v| v as f32);
    let sun_rgb = light.sun_irradiance();
    let mut direct = Field::new(FieldKind::Color, region);
    let mut sky = Field::new(FieldKind::Color, region);
    let w = region.w as usize;
    par::for_rows_mut_n(&mut [&mut direct, &mut sky], |rows, bands| {
        let [d_band, s_band] = bands else { return };
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let (xu, yu) = (x as u32, y);
                let n = vec3_at(&surface.normal, xu, yu);
                let b = vec3_at(&surface.bent, xu, yu);
                let lit = surface.lit.get(xu, yu, 0).unwrap_or(0.0);
                let ao = surface.ao.get(xu, yu, 0).unwrap_or(0.0);
                let cos = (n[0] * sun[0] + n[1] * sun[1] + n[2] * sun[2]).max(0.0) * lit;
                let e_sky = light.irradiance(b);
                let a = albedo.at(x0 + x as i64, y0 + y as i64);
                let i = (k * w + x) * 4;
                for c in 0..3 {
                    let brdf = a[c] / std::f32::consts::PI;
                    d_band[i + c] = brdf * sun_rgb[c] * cos;
                    s_band[i + c] = brdf * ao * e_sky[c];
                }
                d_band[i + 3] = 1.0;
                s_band[i + 3] = 1.0;
            }
        }
    });
    (direct, sky)
}

/// The bounce radiance on `out` (Color): `bounces` gathers, each over the previous light.
fn bounce_light(
    height: &Field,
    direct: &Field,
    sky: &Field,
    albedo: &AlbedoMap,
    out: Region,
    s: &BakeSettings,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let n = s.bounces.count();
    if n == 0 {
        let mut zero = Field::new(FieldKind::Color, out);
        set_alpha(&mut zero);
        return Ok(zero);
    }
    let mut radiance = add_fields(direct, sky, direct.region)?;
    let mut bounce = Field::new(FieldKind::Color, out);
    for k in 0..n {
        let target = within(height, out.expand_px((n - 1 - k) * s.bounce_reach_px()));
        let e = gather_irradiance(height, &radiance, target, s, cancel)?;
        bounce = reflect(&e, albedo);
        if k + 1 < n {
            radiance = add_fields(&add_fields(direct, sky, target)?, &bounce, target)?;
        }
    }
    Ok(bounce)
}

/// `a + b` on `region` (both cover it; RGB summed, alpha 1).
fn add_fields(a: &Field, b: &Field, region: Region) -> Result<Field, NodeError> {
    let a = a.crop(&region)?;
    let b = b.crop(&region)?;
    let mut sum = Field::new(FieldKind::Color, region);
    for (i, v) in sum.data_mut().iter_mut().enumerate() {
        *v = a.data()[i] + b.data()[i];
    }
    set_alpha(&mut sum);
    Ok(sum)
}

/// Lambert reflection of an irradiance field (3 channels) as Color radiance.
fn reflect(irradiance: &Field, albedo: &AlbedoMap) -> Field {
    let region = irradiance.region;
    let [x0, y0] = region.world_px();
    let mut out = Field::new(FieldKind::Color, region);
    let w = region.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let e = vec3_at(irradiance, x as u32, y);
                let a = albedo.at(x0 + x as i64, y0 + y as i64);
                let i = (k * w + x) * 4;
                for c in 0..3 {
                    band[i + c] = a[c] / std::f32::consts::PI * e[c];
                }
                band[i + 3] = 1.0;
            }
        }
    });
    out
}

/// Sets channel 3 of a Color field to 1.
fn set_alpha(f: &mut Field) {
    f.data_mut().chunks_exact_mut(4).for_each(|p| p[3] = 1.0);
}

/// Channels 0 ... 2 of a field at a local pixel (zeros outside).
fn vec3_at(f: &Field, x: u32, y: u32) -> [f32; 3] {
    std::array::from_fn(|c| f.get(x, y, c as u8).unwrap_or(0.0))
}

/// The bounce gather of one pass: irradiance (3 channels) on `target` from the terrain
/// radiance `radiance`, which covers `target` plus the bounce reach.
fn gather_irradiance(
    height: &Field,
    radiance: &Field,
    target: Region,
    s: &BakeSettings,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let gather = Gather::new(height, radiance, s.bounce_radius_px);
    let stride: i64 = if s.bounce_half_res { 2 } else { 1 };
    let samples = SampleLattice::covering(target, stride);
    let values = par::map_chunks(samples.rows as usize, 1, |rows| {
        rows.flat_map(|j| (0..samples.cols).map(move |i| (i, j)))
            .map(|(i, j)| {
                let (wx, wy) = samples.world(i, j as i64);
                gather.at(wx, wy)
            })
            .collect::<Vec<_>>()
    });
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    let values: Vec<[f32; 3]> = values.into_iter().flatten().collect();
    let sigma = (DEPTH_SIGMA_SAMPLES * height.region.px * stride as f64) as f32;
    Ok(samples.upsample(&values, height, target, sigma))
}

/// The world-aligned lattice of gather points (every `stride`-th world pixel) around a region.
struct SampleLattice {
    /// World pixel index of lattice point (0, 0).
    x0: i64,
    y0: i64,
    stride: i64,
    cols: i64,
    rows: i64,
}

impl SampleLattice {
    /// Lattice points whose bilinear cells cover every pixel of `r`.
    fn covering(r: Region, stride: i64) -> SampleLattice {
        let [rx, ry] = r.world_px();
        let x0 = rx.div_euclid(stride) * stride;
        let y0 = ry.div_euclid(stride) * stride;
        let x1 = (rx + r.w as i64 - 1).div_euclid(stride) * stride + stride;
        let y1 = (ry + r.h as i64 - 1).div_euclid(stride) * stride + stride;
        SampleLattice {
            x0,
            y0,
            stride,
            cols: (x1 - x0) / stride + 1,
            rows: (y1 - y0) / stride + 1,
        }
    }

    fn world(&self, i: i64, j: i64) -> (i64, i64) {
        (self.x0 + i * self.stride, self.y0 + j * self.stride)
    }

    /// Depth-aware bilinear upsampling of the lattice values to `target`: bilinear weights
    /// divided by `1 + (dh / sigma)^2`, `dh` the height difference to the target pixel.
    fn upsample(&self, values: &[[f32; 3]], height: &Field, target: Region, sigma: f32) -> Field {
        let mut out = Field::with_channels(FieldKind::Scalar, target, 3);
        let [tx, ty] = target.world_px();
        let w = target.w as usize;
        par::for_rows_mut(&mut out, |rows, band| {
            for (k, y) in rows.enumerate() {
                for x in 0..w {
                    let (wx, wy) = (tx + x as i64, ty + y as i64);
                    let v = self.blend(values, height, wx, wy, sigma);
                    band[(k * w + x) * 3..(k * w + x) * 3 + 3].copy_from_slice(&v);
                }
            }
        });
        out
    }

    fn blend(&self, values: &[[f32; 3]], height: &Field, wx: i64, wy: i64, sigma: f32) -> [f32; 3] {
        let i = (wx - self.x0).div_euclid(self.stride);
        let j = (wy - self.y0).div_euclid(self.stride);
        let fx = ((wx - self.x0) - i * self.stride) as f32 / self.stride as f32;
        let fy = ((wy - self.y0) - j * self.stride) as f32 / self.stride as f32;
        let h0 = world_height(height, wx, wy);
        let mut acc = [0.0f32; 3];
        let mut total = 0.0f32;
        for (di, dj, wb) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            if wb == 0.0 {
                continue;
            }
            let (sx, sy) = self.world(i + di, j + dj);
            let dh = (world_height(height, sx, sy) - h0) / sigma;
            let wgt = wb / (1.0 + dh * dh);
            let v = values[((j + dj) * self.cols + i + di) as usize];
            for c in 0..3 {
                acc[c] += wgt * v[c];
            }
            total += wgt;
        }
        acc.map(|a| a / total)
    }
}

/// Height at a world pixel (clamped into the field).
fn world_height(f: &Field, wx: i64, wy: i64) -> f32 {
    let [fx, fy] = f.region.world_px();
    f.get_clamped(wx - fx, wy - fy, 0)
}

/// Bilinear value of channel `c` at a fractional world pixel position (centres at integers),
/// clamped into the field.
pub(crate) fn bilinear(f: &Field, x: f64, y: f64, c: u8) -> f32 {
    let [fx, fy] = f.region.world_px();
    let (lx, ly) = (x - fx as f64, y - fy as f64);
    let (ix, iy) = (lx.floor() as i64, ly.floor() as i64);
    let (tx, ty) = ((lx - ix as f64) as f32, (ly - iy as f64) as f32);
    let g = |dx: i64, dy: i64| f.get_clamped(ix + dx, iy + dy, c);
    let a = fmath::lerp(g(0, 0), g(1, 0), tx);
    let b = fmath::lerp(g(0, 1), g(1, 1), tx);
    fmath::lerp(a, b, ty)
}

/// One bounce gather over a height field and a radiance field.
struct Gather<'a> {
    height: &'a Field,
    radiance: &'a Field,
    /// Step distances in pixels up to the radius.
    steps: Vec<f64>,
    /// Unit directions (x, y) of the azimuths.
    dirs: [[f64; 2]; BOUNCE_DIRS],
    px: f64,
    /// Pixels around a point that its steps can read, rounding included.
    reach: i64,
}

/// The cell of a bilinear read: index of its first pixel and the two weights.
struct Cell {
    first: usize,
    tx: f32,
    ty: f32,
}

impl Cell {
    /// The cell of `f` at a world pixel position whose four pixels are all inside `f`. The
    /// numbers are those of [`bilinear`]: inside, the local position is not negative, so the
    /// cast is the floor. Each field has its own cell: the local position of another field can
    /// have another rounding.
    #[inline(always)]
    fn inside(f: &Field, origin: [f64; 2], x: f64, y: f64) -> Cell {
        let (lx, ly) = (x - origin[0], y - origin[1]);
        let (ix, iy) = (lx as i64, ly as i64);
        Cell {
            first: (iy as usize * f.region.w as usize + ix as usize) * f.channels as usize,
            tx: (lx - ix as f64) as f32,
            ty: (ly - iy as f64) as f32,
        }
    }
}

/// The blend of [`bilinear`] of the four pixels of a cell.
#[inline(always)]
fn blend4(a: f32, b: f32, c: f32, d: f32, cell: &Cell) -> f32 {
    fmath::lerp(
        fmath::lerp(a, b, cell.tx),
        fmath::lerp(c, d, cell.tx),
        cell.ty,
    )
}

/// World pixel index of the first pixel of a field.
fn origin(f: &Field) -> [f64; 2] {
    f.region.world_px().map(|v| v as f64)
}

/// Channels of the radiance that the fast gather reads.
const RADIANCE_CHANNELS: usize = 4;

impl<'a> Gather<'a> {
    fn new(height: &'a Field, radiance: &'a Field, radius_px: u32) -> Self {
        let steps: Vec<f64> = STEPS
            .iter()
            .map(|s| s.dist_px as f64)
            .filter(|d| *d <= radius_px as f64)
            .collect();
        let reach = steps.iter().fold(0.0, |a: f64, b| a.max(*b)) as i64 + 2;
        let dirs = std::array::from_fn(|k| {
            let a = (k as f64 + 0.5) * 2.0 * PI / BOUNCE_DIRS as f64;
            let (s, c) = fmath::sin_cos64(a);
            [c, s]
        });
        Gather {
            height,
            radiance,
            steps,
            dirs,
            px: height.region.px,
            reach,
        }
    }

    /// True when every read of a gather at `(wx, wy)` is inside `f`.
    fn is_inside(&self, f: &Field, wx: i64, wy: i64) -> bool {
        let [fx, fy] = f.region.world_px();
        let fits = |v: i64, size: u32| v >= self.reach && v + self.reach < i64::from(size);
        fits(wx - fx, f.region.w) && fits(wy - fy, f.region.h)
    }

    /// Irradiance from the terrain at world pixel `(wx, wy)`.
    fn at(&self, wx: i64, wy: i64) -> [f32; 3] {
        let fast = self.height.channels == 1
            && self.radiance.channels as usize == RADIANCE_CHANNELS
            && self.is_inside(self.height, wx, wy)
            && self.is_inside(self.radiance, wx, wy);
        if fast {
            self.at_inside(wx, wy)
        } else {
            self.at_border(wx, wy)
        }
    }

    /// [`Gather::at_border`] without the clamps, for a point whose reads are all inside both
    /// fields: the same operations in the same order, so the same bits.
    fn at_inside(&self, wx: i64, wy: i64) -> [f32; 3] {
        const C: usize = RADIANCE_CHANNELS;
        let (h, l) = (self.height.data(), self.radiance.data());
        let (ho, lo) = (origin(self.height), origin(self.radiance));
        let (hw, lw) = (
            self.height.region.w as usize,
            self.radiance.region.w as usize * C,
        );
        let h0 = world_height(self.height, wx, wy) as f64;
        let mut acc = [0.0f64; 3];
        for [dx, dy] in self.dirs {
            let mut max_slope = 0.0f64;
            for &d in &self.steps {
                let (x, y) = (wx as f64 + d * dx, wy as f64 + d * dy);
                let cell = Cell::inside(self.height, ho, x, y);
                let (p, q) = (&h[cell.first..][..2], &h[cell.first + hw..][..2]);
                let v = blend4(p[0], p[1], q[0], q[1], &cell);
                let slope = (v as f64 - h0) / (d * self.px);
                if slope <= max_slope {
                    continue;
                }
                let weight = 1.0 / (1.0 + max_slope * max_slope) - 1.0 / (1.0 + slope * slope);
                let cell = Cell::inside(self.radiance, lo, x, y);
                let (p, q) = (&l[cell.first..][..C + 3], &l[cell.first + lw..][..C + 3]);
                for (c, a) in acc.iter_mut().enumerate() {
                    *a += weight * blend4(p[c], p[c + C], q[c], q[c + C], &cell) as f64;
                }
                max_slope = slope;
            }
        }
        acc.map(|a| (a * PI / BOUNCE_DIRS as f64) as f32)
    }

    /// The gather with each read clamped into its field.
    fn at_border(&self, wx: i64, wy: i64) -> [f32; 3] {
        let h0 = world_height(self.height, wx, wy) as f64;
        let mut acc = [0.0f64; 3];
        for [dx, dy] in self.dirs {
            let mut max_slope = 0.0f64;
            for &d in &self.steps {
                let (x, y) = (wx as f64 + d * dx, wy as f64 + d * dy);
                let slope = (bilinear(self.height, x, y, 0) as f64 - h0) / (d * self.px);
                if slope <= max_slope {
                    continue;
                }
                let weight = 1.0 / (1.0 + max_slope * max_slope) - 1.0 / (1.0 + slope * slope);
                for (c, a) in acc.iter_mut().enumerate() {
                    *a += weight * bilinear(self.radiance, x, y, c as u8) as f64;
                }
                max_slope = slope;
            }
        }
        acc.map(|a| (a * PI / BOUNCE_DIRS as f64) as f32)
    }
}

/// The cosine-weighted irradiance of the open sky for `IRR_EL x IRR_AZ` normal directions
/// (normal elevation `j / (IRR_EL - 1) * 90` degrees, compass azimuth `i / IRR_AZ * 360`),
/// integrated with the midpoint rule over `QUAD_EL x QUAD_AZ` sky directions.
fn irradiance_table(radiance: &(dyn Fn([f64; 3]) -> [f32; 3] + Sync)) -> Vec<[f32; 3]> {
    let quad = sky_quadrature(radiance);
    let rows = par::map_chunks(IRR_EL, 1, |r| {
        let mut row = Vec::with_capacity(IRR_AZ * r.len());
        for j in r {
            for i in 0..IRR_AZ {
                let n = SunDir::new(
                    i as f64 * 360.0 / IRR_AZ as f64,
                    j as f64 * 90.0 / (IRR_EL - 1) as f64,
                )
                .vector();
                row.push(integrate_cosine(&quad, n));
            }
        }
        row
    });
    rows.into_iter().flatten().collect()
}

/// Sky directions with radiance times solid angle.
fn sky_quadrature(radiance: &(dyn Fn([f64; 3]) -> [f32; 3] + Sync)) -> Vec<([f64; 3], [f64; 3])> {
    let d_el = 90.0 / QUAD_EL as f64;
    let d_az = 360.0 / QUAD_AZ as f64;
    let mut quad = Vec::with_capacity(QUAD_EL * QUAD_AZ);
    for j in 0..QUAD_EL {
        let el = (j as f64 + 0.5) * d_el;
        let d_omega = fmath::cos64(el.to_radians()) * d_el.to_radians() * d_az.to_radians();
        for i in 0..QUAD_AZ {
            let v = SunDir::new((i as f64 + 0.5) * d_az, el).vector();
            let l = radiance(v);
            quad.push((v, l.map(|c| c as f64 * d_omega)));
        }
    }
    quad
}

fn integrate_cosine(quad: &[([f64; 3], [f64; 3])], n: [f64; 3]) -> [f32; 3] {
    let mut e = [0.0f64; 3];
    for (v, l) in quad {
        let cos = (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]).max(0.0);
        for c in 0..3 {
            e[c] += l[c] * cos;
        }
    }
    e.map(|v| v as f32)
}

/// Bilinear look-up of the irradiance table for a unit normal (wraps in azimuth; normals below
/// the horizontal read the horizontal row).
fn lookup_irradiance(table: &[[f32; 3]], n: [f32; 3]) -> [f32; 3] {
    let horiz = (n[0] * n[0] + n[1] * n[1]).sqrt();
    let el_deg = fmath::atan2(n[2].max(0.0), horiz).to_degrees();
    let az_deg = if horiz > 0.0 {
        fmath::atan2(n[0], n[1]).to_degrees().rem_euclid(360.0)
    } else {
        0.0
    };
    let fi = az_deg / 360.0 * IRR_AZ as f32;
    let fj = (el_deg / 90.0).clamp(0.0, 1.0) * (IRR_EL - 1) as f32;
    let i0 = (fi.floor() as usize) % IRR_AZ;
    let i1 = (i0 + 1) % IRR_AZ;
    let j0 = (fj.floor() as usize).min(IRR_EL - 2);
    let (ti, tj) = (fi - fi.floor(), fj - j0 as f32);
    let g = |i: usize, j: usize| table[j * IRR_AZ + i];
    std::array::from_fn(|c| {
        let a = fmath::lerp(g(i0, j0)[c], g(i1, j0)[c], ti);
        let b = fmath::lerp(g(i0, j0 + 1)[c], g(i1, j0 + 1)[c], ti);
        fmath::lerp(a, b, tj)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::horizon::CoarseHeights;
    use crate::sky::Atmosphere;
    use std::sync::atomic::Ordering;
    use terrane_core::eval::threads::EvalPool;

    const PX: f64 = 10.0;
    /// Height halo of the test bakes.
    const HALO: u32 = 64;

    fn grid(ix: i64, iy: i64, w: u32, h: u32) -> Region {
        Region::on_grid(PX, ix, iy, w, h)
    }

    /// Ridged test terrain with valleys and a cliff, by world pixel.
    fn terrain_at(wx: f32, wy: f32) -> f32 {
        let ridge = 120.0 * fmath::sin(wx * 0.045).abs() + 60.0 * fmath::cos(wy * 0.07);
        let cliff = if wx + 0.3 * wy > 40.0 { 80.0 } else { 0.0 };
        ridge + cliff
    }

    /// The test terrain on a fine region (any region of it is the same surface).
    fn terrain(r: Region) -> Field {
        let [x0, y0] = r.world_px();
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            terrain_at((x0 + x as i64) as f32, (y0 + y as i64) as f32)
        })
    }

    /// The test terrain point-sampled at the centres of a coarse region's pixels.
    fn terrain_coarse(r: Region) -> Field {
        let k = (r.px / PX).round() as f32;
        let [x0, y0] = r.world_px();
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let cx = (x0 + x as i64) as f32 * k + 0.5 * k;
            let cy = (y0 + y as i64) as f32 * k + 0.5 * k;
            terrain_at(cx, cy)
        })
    }

    fn flat(r: Region, h: f32) -> Field {
        Field::filled(FieldKind::Height, r, h)
    }

    fn uniform_light(sky: f32, sun: SunDir, sun_e: f32) -> SkyLight {
        SkyLight::uniform([sky * 0.8, sky, sky * 1.2], sun, [sun_e; 3])
    }

    fn settings(q: Quality, sun: SunDir) -> BakeSettings {
        BakeSettings {
            bounce_radius_px: 12,
            ..BakeSettings::for_quality(q, sun, 400.0)
        }
        .with_halo(HALO)
        .unwrap()
    }

    fn run(
        height: &Field,
        albedo: Option<&Field>,
        light: &SkyLight,
        out: Region,
        s: &BakeSettings,
    ) -> BakeOutput {
        let inputs = BakeInputs {
            height,
            albedo,
            coarse_heights: None,
            coarse_shadow: None,
            light,
        };
        bake(&inputs, out, s, None).unwrap()
    }

    fn albedo_field(r: Region) -> Field {
        Field::from_fn(FieldKind::Color, r, |x, y, c| match c {
            0 => 0.2 + 0.001 * x as f32,
            1 => 0.4,
            2 => 0.1 + 0.002 * y as f32,
            _ => 1.0,
        })
    }

    #[test]
    fn flat_plane_under_uniform_sky_returns_albedo_times_sky() {
        let sun = SunDir::new(135.0, -10.0);
        let light = uniform_light(0.5, sun, 3.0);
        let out = grid(3, 5, 20, 16);
        let s = settings(Quality::Preview, sun);
        let h = flat(out.expand_px(HALO), 50.0);
        let albedo = albedo_field(out.expand_px(s.bounces.count() * s.bounce_reach_px()));
        let r = run(&h, Some(&albedo), &light, out, &s);
        let sky = [0.4f32, 0.5, 0.6];
        let [ox, oy] = out.world_px();
        let [ax, ay] = albedo.region.world_px();
        for y in 0..out.h {
            for x in 0..out.w {
                for c in 0..3u8 {
                    let a = albedo
                        .get((ox - ax) as u32 + x, (oy - ay) as u32 + y, c)
                        .unwrap();
                    let v = r.combined.get(x, y, c).unwrap();
                    let want = a * sky[c as usize];
                    assert!((v - want).abs() <= 1e-6 * want.max(1.0), "{v} {want}");
                    assert_eq!(r.bounce.get(x, y, c), Some(0.0));
                    assert_eq!(r.direct.get(x, y, c), Some(0.0));
                }
            }
        }
    }

    #[test]
    fn flat_plane_in_sun_adds_lambert_direct_light() {
        let sun = SunDir::new(200.0, 30.0);
        let light = uniform_light(0.0, sun, 2.0);
        let out = grid(0, 0, 8, 8);
        let s = settings(Quality::Draft, sun);
        let h = flat(out.expand_px(HALO), 0.0);
        let r = run(&h, None, &light, out, &s);
        let want = DEFAULT_ALBEDO / std::f32::consts::PI * 2.0 * 0.5;
        for v in r.direct.data().chunks_exact(4) {
            assert!((v[0] - want).abs() < 1e-6, "{} {want}", v[0]);
        }
        assert!(r.shadow.data().iter().all(|&v| v == 1.0));
    }

    #[test]
    fn passes_sum_to_combined() {
        let sun = SunDir::new(240.0, 25.0);
        let light = SkyLight::from_table(
            SkyTable::new(sun, &Atmosphere::default()),
            &Atmosphere::default(),
            3.0,
        );
        let out = grid(-7, 11, 40, 33);
        let s = BakeSettings {
            bounces: Bounces::Two,
            bounce_radius_px: 12,
            ..BakeSettings::for_quality(Quality::Preview, sun, 400.0)
        }
        .with_halo(HALO)
        .unwrap();
        let h = terrain(out.expand_px(HALO));
        let r = run(&h, None, &light, out, &s);
        for i in 0..r.combined.data().len() {
            if i % 4 == 3 {
                continue;
            }
            let sum = r.direct.data()[i] + r.sky.data()[i] + r.bounce.data()[i];
            assert_eq!(sum, r.combined.data()[i]);
        }
        assert!(r.bounce.data().iter().any(|&v| v > 0.0));
    }

    #[test]
    fn sky_lost_to_occlusion_comes_back_as_bounce() {
        // A uniform sky and albedo 1 everywhere: every surface has radiance close to the sky's,
        // so sky + bounce stays near the open-plane value although `ao` drops in the valleys.
        let sun = SunDir::new(0.0, -5.0);
        let light = SkyLight::uniform([1.0; 3], sun, [0.0; 3]);
        let out = grid(0, 0, 32, 32);
        let s = BakeSettings {
            bounces: Bounces::Two,
            bounce_radius_px: 40,
            ..BakeSettings::for_quality(Quality::Final, sun, 400.0)
        }
        .with_halo(2 * HALO)
        .unwrap();
        let h = terrain(out.expand_px(2 * HALO));
        let white = Field::filled(
            FieldKind::Color,
            out.expand_px(2 * s.bounce_reach_px()),
            1.0,
        );
        let r = run(&h, Some(&white), &light, out, &s);
        let mean = |f: &Field| {
            f.data().chunks_exact(4).map(|p| p[1] as f64).sum::<f64>() / out.pixel_count() as f64
        };
        let ao = r.ao.data().iter().map(|&v| v as f64).sum::<f64>() / out.pixel_count() as f64;
        assert!(ao < 0.97, "test terrain should occlude: ao {ao}");
        let total = mean(&r.combined);
        assert!(total > mean(&r.sky) + 0.02, "bounce adds light");
        assert!(total <= 1.0 + 1e-3, "no energy gain: {total}");
    }

    #[test]
    fn tiles_equal_the_direct_result() {
        let sun = SunDir::new(300.0, 20.0);
        let light = SkyLight::from_table(
            SkyTable::new(sun, &Atmosphere::default()),
            &Atmosphere::default(),
            3.0,
        );
        let whole = grid(13, -9, 60, 45);
        let coarse_field = terrain_coarse(whole.expand_px(320).coarsen(4));
        let ch = CoarseHeights::new(&coarse_field).unwrap();
        let cs = CoarseShadow::compute(
            &coarse_field,
            sun,
            crate::sun_sweep::SUN_DISC_RADIUS_DEG,
            None,
        )
        .unwrap();
        let s = settings(Quality::Preview, sun).with_halo(96).unwrap();
        let bake_on = |r: Region| {
            let h = terrain(r.expand_px(96));
            let inputs = BakeInputs {
                height: &h,
                albedo: None,
                coarse_heights: Some(&ch),
                coarse_shadow: Some(&cs),
                light: &light,
            };
            bake(&inputs, r, &s, None).unwrap()
        };
        let direct = bake_on(whole);
        let [wx, wy] = whole.world_px();
        for (tx, ty, tw, th) in [
            (0, 0, 20, 15),
            (20, 15, 20, 15),
            (40, 30, 20, 15),
            (0, 30, 20, 15),
        ] {
            let tile = Region::on_grid(PX, wx + tx, wy + ty, tw, th);
            let t = bake_on(tile);
            let reference = direct.combined.crop(&tile).unwrap();
            assert!(t.combined.bits_eq(&reference), "tile at {tx},{ty}");
        }
    }

    #[test]
    fn results_do_not_depend_on_the_thread_count() {
        let sun = SunDir::new(100.0, 35.0);
        let light = uniform_light(0.3, sun, 2.0);
        let out = grid(1, 2, 37, 29);
        let s = settings(Quality::Preview, sun);
        let h = terrain(out.expand_px(HALO));
        let one = EvalPool::new("bake-t1", 1, 0)
            .unwrap()
            .install(|| run(&h, None, &light, out, &s));
        let four = EvalPool::new("bake-t4", 4, 0)
            .unwrap()
            .install(|| run(&h, None, &light, out, &s));
        assert!(one.combined.bits_eq(&four.combined));
        assert!(one.bounce.bits_eq(&four.bounce));
    }

    #[test]
    fn cancel_is_honoured() {
        let sun = SunDir::new(100.0, 35.0);
        let light = uniform_light(0.3, sun, 2.0);
        let out = grid(0, 0, 32, 32);
        let s = settings(Quality::Preview, sun);
        let h = terrain(out.expand_px(HALO));
        let flag = AtomicBool::new(false);
        flag.store(true, Ordering::Relaxed);
        let inputs = BakeInputs {
            height: &h,
            albedo: None,
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        };
        assert!(matches!(
            bake(&inputs, out, &s, Some(&flag)),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn uncovered_output_and_wrong_sun_are_errors() {
        let sun = SunDir::new(100.0, 35.0);
        let light = uniform_light(0.3, sun, 2.0);
        let out = grid(0, 0, 16, 16);
        let s = settings(Quality::Preview, sun);
        let short = flat(grid(4, 4, 8, 8), 0.0);
        let inputs = BakeInputs {
            height: &short,
            albedo: None,
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        };
        assert!(bake(&inputs, out, &s, None).is_err());
        let other = SunDir::new(10.0, 35.0);
        let mut wrong = s;
        wrong.shadow.sun = other;
        let h = flat(out.expand_px(HALO), 0.0);
        let inputs = BakeInputs {
            height: &h,
            ..inputs
        };
        assert!(bake(&inputs, out, &wrong, None).is_err());
        assert!(s.with_halo(10).is_err());
    }

    #[test]
    fn table_irradiance_matches_the_uniform_closed_form() {
        let table = irradiance_table(&|_| [1.0, 1.0, 1.0]);
        for (az, el) in [(0.0, 90.0), (37.0, 60.0), (200.0, 30.0), (300.0, 5.0)] {
            let n = SunDir::new(az, el).vector().map(|v| v as f32);
            let got = lookup_irradiance(&table, n)[0];
            let want = (PI * (1.0 + n[2] as f64) * 0.5) as f32;
            assert!((got - want).abs() < 4e-3 * want, "{az} {el}: {got} {want}");
        }
    }

    #[test]
    fn sky_table_light_is_brighter_towards_the_sun() {
        let sun = SunDir::new(90.0, 20.0);
        let atm = Atmosphere::default();
        let light = SkyLight::from_table(SkyTable::new(sun, &atm), &atm, 1.0);
        let towards = light.irradiance(SunDir::new(90.0, 45.0).vector().map(|v| v as f32));
        let away = light.irradiance(SunDir::new(270.0, 45.0).vector().map(|v| v as f32));
        assert!(towards[2] > away[2]);
        assert!(light.sun_irradiance().iter().all(|&v| v > 0.0 && v < 1.0));
        let below = SkyLight::from_table(SkyTable::new(SunDir::new(90.0, -20.0), &atm), &atm, 1.0);
        assert_eq!(below.sun_irradiance(), [0.0; 3]);
    }

    /// The gather of version 1.2.8, kept as it was: the reference of the fast one.
    mod old {
        use super::*;

        fn bilinear(f: &Field, x: f64, y: f64, c: u8) -> f32 {
            let [fx, fy] = f.region.world_px();
            let (lx, ly) = (x - fx as f64, y - fy as f64);
            let (ix, iy) = (lx.floor() as i64, ly.floor() as i64);
            let (tx, ty) = ((lx - ix as f64) as f32, (ly - iy as f64) as f32);
            let g = |dx: i64, dy: i64| f.get_clamped(ix + dx, iy + dy, c);
            let a = fmath::lerp(g(0, 0), g(1, 0), tx);
            let b = fmath::lerp(g(0, 1), g(1, 1), tx);
            fmath::lerp(a, b, ty)
        }

        pub fn at(g: &Gather, wx: i64, wy: i64) -> [f32; 3] {
            let h0 = world_height(g.height, wx, wy) as f64;
            let mut acc = [0.0f64; 3];
            for [dx, dy] in g.dirs {
                let mut max_slope = 0.0f64;
                for &d in &g.steps {
                    let (x, y) = (wx as f64 + d * dx, wy as f64 + d * dy);
                    let slope = (bilinear(g.height, x, y, 0) as f64 - h0) / (d * g.px);
                    if slope <= max_slope {
                        continue;
                    }
                    let weight = 1.0 / (1.0 + max_slope * max_slope) - 1.0 / (1.0 + slope * slope);
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += weight * bilinear(g.radiance, x, y, c as u8) as f64;
                    }
                    max_slope = slope;
                }
            }
            acc.map(|a| (a * PI / BOUNCE_DIRS as f64) as f32)
        }
    }

    /// A random field: smooth ground, noise, steps of equal height, both zeros, and at times NaN,
    /// infinite and very large values.
    fn random_field(r: Region, channels: u8, seed: u64, wild: bool) -> Field {
        let mut s = seed | 1;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let mut f = Field::with_channels(FieldKind::Scalar, r, channels);
        for (i, v) in f.data_mut().iter_mut().enumerate() {
            let n = next();
            let noise = (n >> 40) as f32 / (1u32 << 24) as f32;
            *v = match n % 16 {
                0 => 0.0,
                1 => -0.0,
                2..=5 => (noise * 4.0).floor() * 25.0,
                6..=10 => noise * 300.0 - 100.0,
                _ => terrain_at((i % 97) as f32, (i / 97) as f32),
            };
            if wild && n.is_multiple_of(97) {
                *v = [
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    1e38,
                    -3e38,
                    1e-42,
                ][(n >> 20) as usize % 6];
            }
        }
        f
    }

    fn same_bits(a: [f32; 3], b: [f32; 3]) -> bool {
        // which NaN comes out of two NaNs is open in Rust, so any NaN equals any NaN
        let same = |(a, b): (&f32, &f32)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
        a.iter().zip(&b).all(same)
    }

    #[test]
    fn the_fast_gather_has_the_bits_of_the_old_one() {
        let mut fast = 0;
        for case in 0..120u64 {
            let wild = case % 3 == 2;
            let (w, h) = (1 + (case * 37 % 90) as u32, 1 + (case * 53 % 70) as u32);
            let (ox, oy) = ((case as i64 * 7919) % 5000 - 2500, case as i64 * 31 - 1900);
            let px = [0.5, 1.0, 9.7, 16.0, 433.0][case as usize % 5];
            let region = Region::on_grid(px, ox, oy, w, h);
            let height = random_field(region, 1, case * 77 + 5, wild);
            // the same region, or one with its own offset and size
            let other = match case % 2 {
                0 => region,
                _ => Region::on_grid(px, ox - 3, oy + 2, w + 1, h.max(6) - 5),
            };
            let channels = if case % 10 == 9 { 3 } else { 4 };
            let radiance = random_field(other, channels, case * 91 + 3, wild);
            let g = Gather::new(
                &height,
                &radiance,
                [1, 5, 12, 21, 48][case as usize / 5 % 5],
            );
            for y in -2..i64::from(h) + 2 {
                for x in -2..i64::from(w) + 2 {
                    let (wx, wy) = (ox + x, oy + y);
                    fast +=
                        usize::from(g.is_inside(&height, wx, wy) && g.is_inside(&radiance, wx, wy));
                    let (new, old) = (g.at(wx, wy), old::at(&g, wx, wy));
                    assert!(
                        same_bits(new, old),
                        "case {case} at {x}, {y}: {new:?} {old:?}"
                    );
                }
            }
        }
        assert!(fast > 50_000, "only {fast} points take the fast way");
    }

    /// The pass of version 1.2.8: one thread and the old gather.
    fn old_irradiance(g: &Gather, target: Region, s: &BakeSettings) -> Field {
        let stride = if s.bounce_half_res { 2 } else { 1 };
        let samples = SampleLattice::covering(target, stride);
        let mut values = Vec::new();
        for j in 0..samples.rows {
            for i in 0..samples.cols {
                let (wx, wy) = samples.world(i, j);
                values.push(old::at(g, wx, wy));
            }
        }
        let sigma = (DEPTH_SIGMA_SAMPLES * g.height.region.px * stride as f64) as f32;
        samples.upsample(&values, g.height, target, sigma)
    }

    /// The whole pass against the old loop, full and half resolution, for 1 to 7 threads.
    #[test]
    fn the_irradiance_of_a_region_has_the_old_bits() {
        let out = grid(-31, 17, 64, 50);
        let sun = SunDir::new(20.0, 40.0);
        for (case, q) in [(1, Quality::Final), (2, Quality::Preview)] {
            let s = settings(q, sun);
            let height = random_field(out.expand_px(13), 1, case, false);
            let radiance = random_field(out.expand_px(9), 4, case + 9, false);
            let g = Gather::new(&height, &radiance, s.bounce_radius_px);
            let old = old_irradiance(&g, out, &s);
            for threads in [1, 2, 4, 7] {
                let pool = EvalPool::new("t", threads, 0).unwrap();
                let new = pool.install(|| gather_irradiance(&height, &radiance, out, &s, None));
                assert!(new.unwrap().bits_eq(&old), "{q:?} {threads} threads");
            }
        }
    }

    /// Time of the old and the new gather on 1024 px; run with `--release --ignored`.
    #[test]
    #[ignore = "a measurement"]
    fn gather_time() {
        let region = grid(0, 0, 1024, 1024);
        let height = terrain(region);
        let radiance = random_field(region, 4, 3, false);
        let g = Gather::new(&height, &radiance, DEFAULT_BOUNCE_RADIUS_PX);
        for _ in 0..3 {
            let mut times = [0.0; 2];
            let mut sums = [0u64; 2];
            type At = fn(&Gather<'_>, i64, i64) -> [f32; 3];
            let ways: [At; 2] = [old::at, |g, x, y| g.at(x, y)];
            for (k, f) in ways.into_iter().enumerate() {
                let t = std::time::Instant::now();
                for y in (0..1024).step_by(3) {
                    for x in (0..1024).step_by(3) {
                        let v = f(&g, x, y);
                        sums[k] = v
                            .iter()
                            .fold(sums[k], |s, v| s.rotate_left(5) ^ v.to_bits() as u64);
                    }
                }
                times[k] = t.elapsed().as_secs_f64() * 1e9 / (342.0 * 342.0);
            }
            assert_eq!(sums[0], sums[1]);
            println!(
                "old {:.0} ns, new {:.0} ns for each pixel",
                times[0], times[1]
            );
        }
    }

    #[test]
    fn bounces_count_their_gathers() {
        assert_eq!(Bounces::Off.count(), 0);
        assert_eq!(Bounces::One.count(), 1);
        assert_eq!(Bounces::Two.count(), 2);
        let s = settings(Quality::Final, SunDir::new(0.0, 45.0));
        assert!(!s.bounce_half_res);
        assert_eq!(s.halo_px(), HALO);
    }
}
