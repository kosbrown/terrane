//! Camera ray-marcher: renders a picture of the terrain from its baked light (plan 3.20).
//!
//! Owner: L2.
//!
//! For each pixel sample a ray leaves the camera (perspective: from the eye; orthographic:
//! parallel rays from the image plane) and walks the max pyramid of the height field to its first
//! hit on the bilinear surface ([`crate::pick::Picker`]). The surface's light is read from the
//! texture-space bake ([`crate::bake::BakeOutput`], bilinear between pixel centres), so the
//! picture shows exactly the light of the Light Bake.
//!
//! - **Water** (optional depth field): a second picker walks the water surface (height + depth
//!   where the depth is positive). A water hit mixes, by Schlick's Fresnel approximation
//!   (Schlick, "An inexpensive BRDF model for physically-based rendering", 1994; `F0 = 0.02` for
//!   water), the reflected ray (terrain or sky) and the refracted ray (Snell's law, n = 1.333) to
//!   the bottom, attenuated by Beer-Lambert absorption over the path in water and filled in with
//!   the water body's own scattered light.
//! - **Aerial perspective**: the closed form of [`crate::sky::Atmosphere::aerial`] over the
//!   distance to the hit, with the air's density times `aerial_scale` (so small terrains can
//!   show haze).
//! - **Height fog**: closed form ([`crate::fog::HeightFog::closed_form`]) or, with
//!   `fog_steps`, a march whose steps ask the picker whether the sun is visible (light shafts).
//! - **Edges**: the terrain is a sheet, not a block; a ray that would enter the height field
//!   through its side sees what lies behind (sky), and such hits cast no shadow in the fog.
//! - **Below the horizon** a ray that misses the terrain shows the sky's horizon radiance in its
//!   azimuth, faded towards the mean of the horizon over all azimuths as the ray turns down
//!   (weight `cos^2(depression)`), so the background is smooth around the nadir instead of a
//!   fan of azimuths meeting there.
//! - **Anti-aliasing**: 1, 4 (rotated grid) or 16 (4 x 4 N-rooks) samples per pixel at fixed
//!   positions, averaged with equal weights.
//!
//! The image is filled in bands of rows through `ops::par::for_rows_mut_n`; every pixel depends
//! only on its own samples, so the bits do not depend on the thread count. Cancel is checked once
//! per band. See [`crate::passes`] for the pass images.

use std::sync::atomic::AtomicBool;

use glam::DVec3;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::{fmath, hash, par};

use crate::bake::{BakeOutput, SkyLight, bilinear};
use crate::cancelled;
use crate::fog::{FogLight, FogRay, FogResult, HeightFog};
use crate::passes::{Pass, PassSet, PixelValues};
use crate::pick::{PickHit, Picker};
use crate::sky::{Aerial, Atmosphere};

/// Largest image side (plan 3.20: "up to 8192 x 8192").
pub const MAX_IMAGE_PX: u32 = 8192;
/// Water's index of refraction (fresh water, visible light).
const WATER_IOR: f64 = 1.333;
/// Least water depth that counts as water, metres (thinner films are drawn as wet ground).
const MIN_WATER_DEPTH_M: f32 = 0.01;
/// Offset along a secondary ray before tracing it, metres (keeps it off its own surface).
const RAY_EPSILON_M: f64 = 1e-3;
/// Fog over the sky reaches this many terrain diagonals (the sky has no hit distance).
const SKY_FOG_DIAGONALS: f64 = 4.0;
/// A hit whose ray lies this far below the surface entered through the side of the terrain
/// block (the picker treats the field's border as a wall down to any depth), metres.
const WALL_TOLERANCE_M: f64 = 1e-2;
/// Hash salt of the fog-march jitter.
const FOG_JITTER_SALT: u32 = 0x4c32_f06a;
/// Azimuths averaged for the background straight down (the mean horizon radiance).
const HORIZON_MEAN_AZIMUTHS: u32 = 64;

/// Fixed sample positions inside a pixel (0 ... 1, y down).
const SAMPLES_1: [[f64; 2]; 1] = [[0.5, 0.5]];
/// The rotated-grid pattern of 4x multisampling (the standard 4-sample positions of D3D10.1).
const SAMPLES_4: [[f64; 2]; 4] = [
    [0.375, 0.125],
    [0.875, 0.375],
    [0.125, 0.625],
    [0.625, 0.875],
];

/// Camera projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Parallel rays; the image is `width_m` wide.
    Orthographic { width_m: f64 },
    /// Rays from the eye; vertical field of view in degrees (1 ... 170).
    Perspective { fov_y_deg: f64 },
}

/// A camera looking from `eye` at `target` with z up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: DVec3,
    pub target: DVec3,
    pub projection: Projection,
}

impl Camera {
    /// Checks the camera.
    pub fn validate(&self) -> Result<(), NodeError> {
        let forward = self.target - self.eye;
        if !(self.eye.is_finite() && self.target.is_finite()) || forward.length() < 1e-9 {
            return Err(NodeError::bad_param(
                "camera",
                "eye and target must be finite and apart",
            ));
        }
        let ok = match self.projection {
            Projection::Orthographic { width_m } => width_m.is_finite() && width_m > 0.0,
            Projection::Perspective { fov_y_deg } => (1.0..=170.0).contains(&fov_y_deg),
        };
        if !ok {
            return Err(NodeError::bad_param(
                "camera",
                "orthographic width must be positive; field of view 1 ... 170 degrees",
            ));
        }
        Ok(())
    }

    /// The ray (origin, unit direction) through image position `(sx, sy)` in pixels of a
    /// `width x height` image (x right, y down, `0 ... width`).
    pub fn ray(&self, sx: f64, sy: f64, width: u32, height: u32) -> (DVec3, DVec3) {
        let (forward, right, up) = self.basis();
        let aspect = width as f64 / height as f64;
        let nx = 2.0 * sx / width as f64 - 1.0;
        let ny = 1.0 - 2.0 * sy / height as f64;
        match self.projection {
            Projection::Orthographic { width_m } => {
                let half_w = 0.5 * width_m;
                let origin = self.eye + right * (nx * half_w) + up * (ny * half_w / aspect);
                (origin, forward)
            }
            Projection::Perspective { fov_y_deg } => {
                let t = fmath::tan64(fmath::to_radians64(0.5 * fov_y_deg));
                let dir = forward + right * (nx * t * aspect) + up * (ny * t);
                (self.eye, dir.normalize())
            }
        }
    }

    /// Forward, right and up unit vectors (a camera looking straight down has north up).
    fn basis(&self) -> (DVec3, DVec3, DVec3) {
        let forward = (self.target - self.eye).normalize();
        let side = forward.cross(DVec3::Z);
        let right = if side.length() > 1e-9 {
            side.normalize()
        } else {
            DVec3::X
        };
        (forward, right, right.cross(forward))
    }
}

/// Samples per pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Samples {
    One,
    #[default]
    Four,
    Sixteen,
}

impl Samples {
    /// Sample positions inside a pixel (0 ... 1, y down).
    pub fn positions(self) -> Vec<[f64; 2]> {
        match self {
            Samples::One => SAMPLES_1.to_vec(),
            Samples::Four => SAMPLES_4.to_vec(),
            Samples::Sixteen => n_rooks_4x4(),
        }
    }
}

/// 16 positions on a 4 x 4 grid whose x and y coordinates are all different (N-rooks
/// stratification), so edges at any angle get 16 distinct steps.
fn n_rooks_4x4() -> Vec<[f64; 2]> {
    (0..4)
        .flat_map(|row| {
            (0..4).map(move |col| {
                let (r, c) = (row as f64, col as f64);
                [(c + (r + 0.5) / 4.0) / 4.0, (r + (c + 0.5) / 4.0) / 4.0]
            })
        })
        .collect()
}

/// How water looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterLook {
    /// Absorption per metre for R, G, B.
    pub absorption_per_m: [f32; 3],
    /// Diffuse colour of the light scattered by the water body (linear RGB).
    pub body_albedo: [f32; 3],
}

impl Default for WaterLook {
    /// Clear lake water: absorption of pure water near 650, 550 and 450 nm (about 0.35, 0.06
    /// and 0.01 per metre; Pope and Fry, Applied Optics 36, 1997) raised for dissolved matter,
    /// and a faint blue-green body colour.
    fn default() -> Self {
        WaterLook {
            absorption_per_m: [0.45, 0.09, 0.05],
            body_albedo: [0.01, 0.04, 0.05],
        }
    }
}

/// Settings of a render.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderSettings {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub samples: Samples,
    pub passes: Vec<Pass>,
    /// Aerial perspective; `None` turns it off.
    pub atmosphere: Option<Atmosphere>,
    /// Density of the air for aerial perspective relative to the real atmosphere (1 = real
    /// scale; larger values give small terrains the haze of large ones).
    pub aerial_scale: f64,
    /// Height fog; `None` turns it off.
    pub fog: Option<HeightFog>,
    /// March the fog in this many steps with light shafts; `None` uses the closed form.
    pub fog_steps: Option<u32>,
    pub water: WaterLook,
}

impl RenderSettings {
    /// Beauty only, 4 samples, aerial perspective with the default atmosphere, no fog.
    pub fn new(camera: Camera, width: u32, height: u32) -> RenderSettings {
        RenderSettings {
            camera,
            width,
            height,
            samples: Samples::Four,
            passes: vec![Pass::Beauty],
            atmosphere: Some(Atmosphere::default()),
            aerial_scale: 1.0,
            fog: None,
            fog_steps: None,
            water: WaterLook::default(),
        }
    }

    /// Checks the settings.
    pub fn validate(&self) -> Result<(), NodeError> {
        self.camera.validate()?;
        if self.width == 0
            || self.height == 0
            || self.width > MAX_IMAGE_PX
            || self.height > MAX_IMAGE_PX
        {
            return Err(NodeError::bad_param(
                "size",
                format!("width and height must be 1 ... {MAX_IMAGE_PX} pixels"),
            ));
        }
        if !(self.aerial_scale.is_finite() && self.aerial_scale >= 0.0) {
            return Err(NodeError::bad_param(
                "aerial_scale",
                "must be zero or a positive factor",
            ));
        }
        if let Some(f) = &self.fog {
            f.validate()?;
        }
        if self.fog_steps == Some(0) {
            return Err(NodeError::bad_param("fog_steps", "must be at least 1"));
        }
        Ok(())
    }
}

/// What a render shows.
#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    /// Heights in metres.
    pub height: &'a Field,
    /// Linear RGB(A) albedo on the height's region (for the albedo pass); `None` reads the bake's
    /// default albedo.
    pub albedo: Option<&'a Field>,
    /// The Light Bake on the height's region.
    pub light: &'a BakeOutput,
    /// The light the bake used (sky behind the terrain, water reflections, fog light).
    pub sky: &'a SkyLight,
    /// Water depth in metres on the height's region, if any.
    pub water_depth: Option<&'a Field>,
}

/// Renders the requested passes. Errors: bad settings, inputs on other regions, cancel.
pub fn render(
    scene: &Scene,
    s: &RenderSettings,
    cancel: Option<&AtomicBool>,
) -> Result<PassSet, NodeError> {
    s.validate()?;
    let renderer = Renderer::new(scene, s)?;
    let mut set = PassSet::new(s.width, s.height, &s.passes)?;
    let (passes, mut fields) = set.parts_mut();
    let w = s.width as usize;
    par::for_rows_mut_n(&mut fields, |rows, bands| {
        if cancelled(cancel) {
            return;
        }
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let px = renderer.pixel(x as u32, y);
                write_pixel(&passes, bands, k * w + x, &px);
            }
        }
    });
    if cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    Ok(set)
}

/// The sky's radiance at the horizon averaged over [`HORIZON_MEAN_AZIMUTHS`] azimuths.
fn mean_horizon_radiance(sky: &SkyLight) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    for k in 0..HORIZON_MEAN_AZIMUTHS {
        let a = k as f64 * std::f64::consts::TAU / HORIZON_MEAN_AZIMUTHS as f64;
        let (sin, cos) = fmath::sin_cos64(a);
        let l = sky.radiance([sin, cos, 0.0]);
        for (s, v) in sum.iter_mut().zip(l) {
            *s += v as f64;
        }
    }
    sum.map(|s| (s / HORIZON_MEAN_AZIMUTHS as f64) as f32)
}

/// Writes pixel `i` of a band into every pass image.
fn write_pixel(passes: &[Pass], bands: &mut [&mut [f32]], i: usize, px: &PixelValues) {
    for (pass, band) in passes.iter().zip(bands.iter_mut()) {
        let v = pass.values(px);
        band[i * v.len()..(i + 1) * v.len()].copy_from_slice(v);
    }
}

/// Everything a pixel needs, built once per render.
struct Renderer<'a> {
    scene: &'a Scene<'a>,
    s: &'a RenderSettings,
    terrain: Picker,
    water: Option<Picker>,
    samples: Vec<[f64; 2]>,
    fog_light: FogLight,
    sky_fog_distance: f64,
    sun: DVec3,
    /// Background radiance straight down: the horizon's radiance averaged over all azimuths.
    nadir: [f32; 3],
}

impl<'a> Renderer<'a> {
    fn new(scene: &'a Scene<'a>, s: &'a RenderSettings) -> Result<Self, NodeError> {
        check_scene(scene)?;
        let water = scene
            .water_depth
            .map(|d| Picker::new(&water_surface(scene.height, d)))
            .transpose()?;
        let r = scene.height.region;
        let diagonal = r.px * fmath::hypot64(r.w as f64, r.h as f64);
        let sun_rgb = scene.sky.sun_irradiance();
        let ambient = scene
            .sky
            .irradiance([0.0, 0.0, 1.0])
            .map(|e| e / std::f32::consts::PI);
        Ok(Renderer {
            scene,
            s,
            terrain: Picker::new(scene.height)?,
            water,
            samples: s.samples.positions(),
            fog_light: FogLight {
                sun: sun_rgb,
                ambient,
            },
            sky_fog_distance: SKY_FOG_DIAGONALS * diagonal,
            sun: DVec3::from(scene.sky.sun().vector()),
            nadir: mean_horizon_radiance(scene.sky),
        })
    }

    /// The mean of a pixel's samples.
    fn pixel(&self, x: u32, y: u32) -> PixelValues {
        let values: Vec<PixelValues> = self
            .samples
            .iter()
            .enumerate()
            .map(|(i, [ox, oy])| {
                let (o, d) =
                    self.s
                        .camera
                        .ray(x as f64 + ox, y as f64 + oy, self.s.width, self.s.height);
                let jitter =
                    hash::hash_unit(0, FOG_JITTER_SALT, x as i64, y as i64, i as u32) as f64;
                self.sample(o, d, jitter)
            })
            .collect();
        PixelValues::mean(&values)
    }

    /// One camera ray.
    fn sample(&self, o: DVec3, d: DVec3, jitter: f64) -> PixelValues {
        let terrain = surface_hit(&self.terrain, o, d);
        let water = self.water_hit(o, d, terrain.as_ref());
        let (mut px, dist) = match (water, terrain) {
            (Some(w), _) => (self.shade_water(&w, d), w.t),
            (None, Some(t)) => (self.shade_terrain(&t), t.t),
            (None, None) => (self.shade_sky(d), f64::INFINITY),
        };
        let veil = self.veil(o, d, dist, jitter);
        for c in 0..3 {
            px.beauty[c] = px.beauty[c] * veil.transmittance[c] + veil.inscatter[c];
            px.fog[c] = veil.inscatter[c];
        }
        px
    }

    /// The water surface hit, if it comes before the terrain and has water under it.
    fn water_hit(&self, o: DVec3, d: DVec3, terrain: Option<&PickHit>) -> Option<PickHit> {
        let hit = surface_hit(self.water.as_ref()?, o, d)?;
        let depth = self.scene.water_depth?;
        let [x, y] = self.world_px(&hit);
        let wet = bilinear(depth, x, y, 0) > MIN_WATER_DEPTH_M;
        let first = terrain.is_none_or(|t| hit.t <= t.t);
        (wet && first).then_some(hit)
    }

    /// World pixel coordinates (centres at integers) of a hit.
    fn world_px(&self, hit: &PickHit) -> [f64; 2] {
        let [fx, fy] = self.scene.height.region.world_px();
        [fx as f64 + hit.pixel[0], fy as f64 + hit.pixel[1]]
    }

    fn shade_terrain(&self, hit: &PickHit) -> PixelValues {
        let [x, y] = self.world_px(hit);
        let light = self.scene.light;
        let rgb = |f: &Field| -> [f32; 3] { std::array::from_fn(|c| bilinear(f, x, y, c as u8)) };
        let direct = rgb(&light.direct);
        let sky = rgb(&light.sky);
        let bounce = rgb(&light.bounce);
        let albedo = self
            .scene
            .albedo
            .map_or([crate::bake::DEFAULT_ALBEDO; 3], rgb);
        let normal = normalize3(rgb(&light.normal));
        PixelValues {
            beauty: std::array::from_fn(|c| direct[c] + sky[c] + bounce[c]),
            albedo,
            direct,
            sky,
            bounce,
            shadow: bilinear(&light.shadow, x, y, 0),
            ao: bilinear(&light.ao, x, y, 0),
            fog: [0.0; 3],
            depth: hit.t as f32,
            normal,
            water: 0.0,
        }
    }

    /// Surface radiance (no passes) where a secondary ray ends: terrain light or sky.
    fn radiance_along(&self, o: DVec3, d: DVec3) -> [f32; 3] {
        match surface_hit(&self.terrain, o + d * RAY_EPSILON_M, d) {
            Some(hit) => self.shade_terrain(&hit).beauty,
            None => self.scene.sky.radiance(d.to_array()),
        }
    }

    fn shade_water(&self, hit: &PickHit, d: DVec3) -> PixelValues {
        let [x, y] = self.world_px(hit);
        let cos_i = (-d.z).clamp(0.0, 1.0);
        let fresnel = schlick_fresnel(cos_i) as f32;
        let reflected = self.radiance_along(hit.pos, DVec3::new(d.x, d.y, -d.z));
        let under = self.under_water(hit, d, cos_i);
        let light = self.scene.light;
        PixelValues {
            beauty: std::array::from_fn(|c| fresnel * reflected[c] + (1.0 - fresnel) * under[c]),
            shadow: bilinear(&light.shadow, x, y, 0),
            ao: bilinear(&light.ao, x, y, 0),
            depth: hit.t as f32,
            normal: [0.0, 0.0, 1.0],
            water: 1.0,
            ..PixelValues::default()
        }
    }

    /// Light coming up through the water surface: the bottom seen along the refracted ray,
    /// absorbed on the way, plus the light the water body scatters.
    fn under_water(&self, hit: &PickHit, d: DVec3, cos_i: f64) -> [f32; 3] {
        let eta = 1.0 / WATER_IOR;
        let k = 1.0 - eta * eta * (1.0 - cos_i * cos_i);
        let refracted = (d * eta + DVec3::Z * (eta * cos_i - k.max(0.0).sqrt())).normalize();
        let bottom = surface_hit(
            &self.terrain,
            hit.pos + refracted * RAY_EPSILON_M,
            refracted,
        );
        let (bottom_light, path_m) = match bottom {
            Some(b) => (self.shade_terrain(&b).beauty, b.t),
            None => ([0.0; 3], f64::INFINITY),
        };
        let [x, y] = self.world_px(hit);
        let lit = bilinear(&self.scene.light.shadow, x, y, 0);
        let sun_cos = self.sun.z.max(0.0) as f32 * lit;
        let sun_rgb = self.scene.sky.sun_irradiance();
        let look = &self.s.water;
        std::array::from_fn(|c| {
            let t = fmath::exp64(-(look.absorption_per_m[c] as f64) * path_m) as f32;
            let e = sun_rgb[c] * sun_cos + self.fog_light.ambient[c] * std::f32::consts::PI;
            let body = look.body_albedo[c] / std::f32::consts::PI * e;
            bottom_light[c] * t + body * (1.0 - t)
        })
    }

    fn shade_sky(&self, d: DVec3) -> PixelValues {
        PixelValues {
            beauty: self.background(d),
            depth: f32::INFINITY,
            ..PixelValues::default()
        }
    }

    /// What a ray that misses the terrain sees: the sky above the horizon; below it the
    /// horizon's radiance in the ray's azimuth, faded by `cos^2(depression)` towards
    /// [`Renderer::nadir`] (continuous at the horizon, smooth at the nadir).
    fn background(&self, d: DVec3) -> [f32; 3] {
        let horizon = self.scene.sky.radiance(d.to_array());
        if d.z >= 0.0 {
            return horizon;
        }
        let w = (d.x * d.x + d.y * d.y).min(1.0) as f32;
        std::array::from_fn(|c| fmath::lerp(self.nadir[c], horizon[c], w))
    }

    /// Transmittance and in-scattered light of aerial perspective and fog between the camera
    /// and a hit at ray distance `dist` (infinite for the sky).
    fn veil(&self, o: DVec3, d: DVec3, dist: f64, jitter: f64) -> Veil {
        let fog = self.fog(o, d, dist, jitter);
        let Some(atm) = self.s.atmosphere.filter(|_| dist.is_finite()) else {
            return Veil {
                transmittance: [fog.transmittance; 3],
                inscatter: fog.inscatter,
            };
        };
        let aerial = denser_air(
            atm.aerial(o.z, d.to_array(), dist, &self.scene.sky.sun()),
            self.s.aerial_scale,
        );
        let scale = self.scene.sky.scale();
        // Fog is the layer near the ground: the aerial veil lies over the fogged surface.
        Veil {
            transmittance: aerial.transmittance.map(|t| t * fog.transmittance),
            inscatter: std::array::from_fn(|c| {
                fog.inscatter[c] * aerial.transmittance[c] + aerial.inscatter[c] * scale
            }),
        }
    }

    fn fog(&self, o: DVec3, d: DVec3, dist: f64, jitter: f64) -> FogResult {
        let Some(fog) = &self.s.fog else {
            return FogResult::CLEAR;
        };
        let ray = FogRay {
            origin: o,
            dir: d,
            dist: dist.min(self.sky_fog_distance),
        };
        match self.s.fog_steps {
            None => fog.closed_form(&ray, &self.fog_light),
            Some(steps) => fog.march(&ray, &self.fog_light, steps, jitter, |p| {
                self.sun_visible(p)
            }),
        }
    }

    /// 1 if the sun is above the horizon and no terrain blocks it from `p`, else 0.
    fn sun_visible(&self, p: DVec3) -> f32 {
        if self.sun.z <= 0.0 || surface_hit(&self.terrain, p, self.sun).is_some() {
            0.0
        } else {
            1.0
        }
    }
}

/// Aerial perspective in air `k` times as dense: the optical depth `tau` becomes `k tau`, so the
/// transmittance is `T^k`, and the in-scattered light keeps its colour and grows with
/// `1 - T^k` (the closed form is `L_in = S (1 - T)` with a source `S` that does not depend on
/// the density).
fn denser_air(a: Aerial, k: f64) -> Aerial {
    let mut out = a;
    for c in 0..3 {
        let t = a.transmittance[c] as f64;
        let tk = fmath::powf64(t, k);
        out.transmittance[c] = tk as f32;
        let gain = if 1.0 - t > 1e-9 {
            (1.0 - tk) / (1.0 - t)
        } else {
            k
        };
        out.inscatter[c] = (a.inscatter[c] as f64 * gain) as f32;
    }
    out
}

/// What lies between the camera and a hit: `seen = surface * transmittance + inscatter`.
struct Veil {
    transmittance: [f32; 3],
    inscatter: [f32; 3],
}

/// Checks that the bake, albedo and water fields lie on the height's region.
fn check_scene(scene: &Scene) -> Result<(), NodeError> {
    let r = scene.height.region;
    let light = scene.light;
    let mut fields = vec![
        &light.direct,
        &light.sky,
        &light.bounce,
        &light.shadow,
        &light.ao,
        &light.normal,
    ];
    fields.extend(scene.albedo);
    fields.extend(scene.water_depth);
    if fields.iter().any(|f| f.region != r) {
        return Err(NodeError::Contract(
            "camera render: bake, albedo and water must lie on the height's region".into(),
        ));
    }
    Ok(())
}

/// The first hit of a ray on the top of the surface (`None` for a hit on the side of the block).
fn surface_hit(picker: &Picker, o: DVec3, d: DVec3) -> Option<PickHit> {
    let hit = picker.pick(o, d)?;
    let ray_z = o.z + d.z * hit.t;
    (ray_z >= hit.pos.z - WALL_TOLERANCE_M).then_some(hit)
}

/// The water surface: height plus depth where the depth is positive, else the terrain.
fn water_surface(height: &Field, depth: &Field) -> Field {
    let mut surface = Field::new(FieldKind::Height, height.region);
    for (i, v) in surface.data_mut().iter_mut().enumerate() {
        let h = height.data()[i * height.channels as usize];
        let d = depth.data()[i * depth.channels as usize];
        *v = if d > 0.0 { h + d } else { h };
    }
    surface
}

/// Schlick's Fresnel reflectance of water for the cosine of the incidence angle.
fn schlick_fresnel(cos_i: f64) -> f64 {
    let r = (WATER_IOR - 1.0) / (WATER_IOR + 1.0);
    let f0 = r * r;
    let m = 1.0 - cos_i;
    f0 + (1.0 - f0) * m * m * m * m * m
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 { v.map(|c| c / len) } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::{BakeInputs, BakeSettings, Bounces, bake};
    use crate::sky::SkyTable;
    use crate::sun_pos::SunDir;
    use crate::tonemap::ToneMap;
    use std::sync::atomic::Ordering;
    use terrane_core::ctx::Quality;
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::region::Region;
    use terrane_testkit::golden::Golden;

    const PX: f64 = 10.0;
    const SIZE: u32 = 96;
    const LAKE_LEVEL_M: f32 = 40.0;

    /// Hills with a valley that holds a lake.
    fn hills() -> Field {
        let r = Region::on_grid(PX, 0, 0, SIZE, SIZE);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (fx, fy) = (x as f32, y as f32);
            let valley = 0.02 * (fx - 48.0) * (fx - 48.0);
            60.0 * fmath::sin(fy * 0.08) * fmath::cos(fx * 0.05) + valley + 30.0
        })
    }

    fn lake(height: &Field) -> Field {
        let mut d = Field::new(FieldKind::Scalar, height.region);
        for (v, h) in d.data_mut().iter_mut().zip(height.data()) {
            *v = (LAKE_LEVEL_M - h).max(0.0);
        }
        d
    }

    fn colours(height: &Field) -> Field {
        Field::from_fn(FieldKind::Color, height.region, |x, y, c| {
            let h = height.get(x, y, 0).unwrap_or(0.0);
            let t = (h / 150.0).clamp(0.0, 1.0);
            match c {
                0 => 0.12 + 0.25 * t,
                1 => 0.18 + 0.12 * t,
                2 => 0.08 + 0.15 * t,
                _ => 1.0,
            }
        })
    }

    struct Fixture {
        height: Field,
        albedo: Field,
        water: Field,
        light: SkyLight,
        baked: BakeOutput,
    }

    fn fixture(sun: SunDir) -> Fixture {
        let height = hills();
        let albedo = colours(&height);
        let water = lake(&height);
        let atm = Atmosphere::default();
        let light = SkyLight::from_table(SkyTable::new(sun, &atm), &atm, 3.0);
        let s = BakeSettings {
            bounce_radius_px: 16,
            ..BakeSettings::for_quality(Quality::Preview, sun, 500.0)
        };
        let inputs = BakeInputs {
            height: &height,
            albedo: Some(&albedo),
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        };
        let baked = bake(&inputs, height.region, &s, None).unwrap();
        Fixture {
            height,
            albedo,
            water,
            light,
            baked,
        }
    }

    fn scene(f: &Fixture) -> Scene<'_> {
        Scene {
            height: &f.height,
            albedo: Some(&f.albedo),
            light: &f.baked,
            sky: &f.light,
            water_depth: Some(&f.water),
        }
    }

    fn perspective() -> Camera {
        Camera {
            eye: DVec3::new(-150.0, -250.0, 450.0),
            target: DVec3::new(500.0, 520.0, 30.0),
            projection: Projection::Perspective { fov_y_deg: 50.0 },
        }
    }

    /// Straight down on a square terrain of side `size_m`, framing its inner 90 % (the
    /// bilinear surface ends half a pixel inside the field's border).
    fn top_down(size_m: f64) -> Camera {
        Camera {
            eye: DVec3::new(0.5 * size_m, 0.5 * size_m, 5000.0),
            target: DVec3::new(0.5 * size_m, 0.5 * size_m, 0.0),
            projection: Projection::Orthographic {
                width_m: 0.9 * size_m,
            },
        }
    }

    #[test]
    fn flat_plane_under_uniform_sky_renders_albedo_times_sky() {
        let r = Region::on_grid(PX, 0, 0, 32, 32);
        let height = Field::filled(FieldKind::Height, r, 5.0);
        let albedo = Field::filled(FieldKind::Color, r, 0.4);
        let sun = SunDir::new(0.0, -10.0);
        let light = SkyLight::uniform([0.5, 0.6, 0.7], sun, [1.0; 3]);
        let s = BakeSettings::for_quality(Quality::Preview, sun, 200.0);
        let inputs = BakeInputs {
            height: &height,
            albedo: Some(&albedo),
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        };
        let baked = bake(&inputs, r, &s, None).unwrap();
        let scene = Scene {
            height: &height,
            albedo: Some(&albedo),
            light: &baked,
            sky: &light,
            water_depth: None,
        };
        let mut rs = RenderSettings::new(top_down(320.0), 16, 16);
        rs.atmosphere = None;
        rs.passes = vec![Pass::Beauty, Pass::Albedo, Pass::Depth];
        let out = render(&scene, &rs, None).unwrap();
        let beauty = out.get(Pass::Beauty).unwrap();
        for px in beauty.data().chunks_exact(3) {
            for (c, want) in [0.2f32, 0.24, 0.28].into_iter().enumerate() {
                assert!((px[c] - want).abs() < 1e-6, "{} {want}", px[c]);
            }
        }
        assert!(
            out.get(Pass::Albedo)
                .unwrap()
                .data()
                .iter()
                .all(|&v| (v - 0.4).abs() < 1e-6)
        );
        assert!(
            out.get(Pass::Depth)
                .unwrap()
                .data()
                .iter()
                .all(|&v| (v - 4995.0).abs() < 1e-3)
        );
    }

    #[test]
    fn beauty_is_surface_light_through_the_veil_plus_fog() {
        let f = fixture(SunDir::new(220.0, 30.0));
        let sc = Scene {
            water_depth: None,
            ..scene(&f)
        };
        let mut rs = RenderSettings::new(perspective(), 40, 30);
        rs.samples = Samples::One;
        rs.aerial_scale = 20.0;
        rs.fog = Some(HeightFog {
            density_per_m: 2e-3,
            base_height_m: 0.0,
            falloff_m: 80.0,
            albedo: [0.9; 3],
        });
        rs.passes = Pass::ALL.to_vec();
        let out = render(&sc, &rs, None).unwrap();
        let get = |p: Pass| out.get(p).unwrap().data().to_vec();
        let (beauty, direct, sky, bounce, fog, depth) = (
            get(Pass::Beauty),
            get(Pass::Direct),
            get(Pass::Sky),
            get(Pass::Bounce),
            get(Pass::Fog),
            get(Pass::Depth),
        );
        let mut terrain_pixels = 0;
        for (i, d) in depth.iter().enumerate() {
            if !d.is_finite() {
                continue;
            }
            terrain_pixels += 1;
            for c in 0..3 {
                let k = i * 3 + c;
                let surface = direct[k] + sky[k] + bounce[k];
                // beauty - fog = surface * T with 0 <= T <= 1, up to f32 rounding (long rays
                // through dense fog have T near 0).
                let seen = beauty[k] - fog[k];
                let rounding = 1e-6 * beauty[k];
                assert!(
                    seen <= surface + rounding && seen >= -rounding,
                    "pixel {i}: {seen} {surface}"
                );
                assert!(fog[k] > 0.0);
            }
        }
        assert!(terrain_pixels > 400, "{terrain_pixels}");
    }

    #[test]
    fn sky_pixels_show_the_sky_and_infinite_depth() {
        let f = fixture(SunDir::new(220.0, 30.0));
        let mut cam = perspective();
        cam.target = cam.eye + DVec3::new(0.0, 1.0, 2.0);
        let mut rs = RenderSettings::new(cam, 8, 8);
        rs.passes = vec![Pass::Beauty, Pass::Depth];
        let out = render(&scene(&f), &rs, None).unwrap();
        assert!(
            out.get(Pass::Depth)
                .unwrap()
                .data()
                .iter()
                .all(|d| d.is_infinite())
        );
        let (o, d) = cam.ray(4.0, 4.0, 8, 8);
        assert_eq!(o, cam.eye);
        let want = f.light.radiance(d.to_array());
        let beauty = out.get(Pass::Beauty).unwrap();
        let got = beauty.get(4, 4, 2).unwrap();
        assert!((got - want[2]).abs() < 0.05 * want[2], "{got} {want:?}");
    }

    /// Side of the picture of `background_below_the_horizon_has_no_seam_at_the_nadir`.
    const NADIR_VIEW_PX: u32 = 129;

    /// A wide view straight down past the terrain: the background below the horizon is smooth
    /// around the nadir (no fan of azimuths meeting there) and meets the sky at the horizon.
    #[test]
    fn background_below_the_horizon_has_no_seam_at_the_nadir() {
        let f = fixture(SunDir::new(220.0, 30.0));
        let eye = DVec3::new(-5000.0, -5000.0, 400.0);
        let cam = Camera {
            eye,
            target: eye - DVec3::Z,
            projection: Projection::Perspective { fov_y_deg: 120.0 },
        };
        let mut rs = RenderSettings::new(cam, NADIR_VIEW_PX, NADIR_VIEW_PX);
        rs.samples = Samples::One;
        rs.atmosphere = None;
        rs.passes = vec![Pass::Beauty, Pass::Depth];
        let out = render(&scene(&f), &rs, None).unwrap();
        assert!(
            out.get(Pass::Depth)
                .unwrap()
                .data()
                .iter()
                .all(|d| d.is_infinite())
        );
        let beauty = out.get(Pass::Beauty).unwrap();
        // Neighbour steps within about 23 degrees of the nadir (the image centre, about 0.9
        // degrees per pixel), where every azimuth meets; farther out the horizon's own variation
        // with azimuth shows.
        let (lo, hi) = (NADIR_VIEW_PX / 2 - 16, NADIR_VIEW_PX / 2 + 16);
        let mut worst = 0.0f32;
        for y in lo..=hi {
            for x in lo..hi {
                for c in 0..3 {
                    let a = beauty.get(x, y, c).unwrap();
                    let b = beauty.get(x + 1, y, c).unwrap();
                    worst = worst.max((a - b).abs() / a.max(b).max(1e-6));
                }
            }
        }
        assert!(worst < 0.03, "relative step between neighbours {worst}");
        let sc = scene(&f);
        let renderer = Renderer::new(&sc, &rs).unwrap();
        let level = DVec3::new(0.6, 0.8, 0.0);
        let just_below = DVec3::new(0.6, 0.8, -1e-6).normalize();
        let (a, b) = (renderer.background(level), renderer.background(just_below));
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() <= 1e-5 * a[c], "{a:?} {b:?}");
        }
    }

    #[test]
    fn water_shows_in_the_water_pass_and_reflects_more_at_grazing_angles() {
        let f = fixture(SunDir::new(220.0, 30.0));
        let mut rs = RenderSettings::new(top_down(SIZE as f64 * PX), 48, 48);
        rs.passes = vec![Pass::Water, Pass::Normal];
        let out = render(&scene(&f), &rs, None).unwrap();
        let water = out.get(Pass::Water).unwrap();
        let wet = water.data().iter().filter(|&&v| v == 1.0).count();
        let dry = water.data().iter().filter(|&&v| v == 0.0).count();
        assert!(wet > 50 && dry > 500, "{wet} {dry}");
        assert!(schlick_fresnel(0.1) > 10.0 * schlick_fresnel(1.0));
        assert!((schlick_fresnel(1.0) - 0.0204).abs() < 1e-3);
    }

    #[test]
    fn camera_rays_aim_at_the_target_and_orthographic_rays_are_parallel() {
        let cam = perspective();
        let (_, d) = cam.ray(50.0, 50.0, 100, 100);
        let want = (cam.target - cam.eye).normalize();
        assert!((d - want).length() < 1e-12);
        let ortho = top_down(100.0);
        let (o1, d1) = ortho.ray(0.0, 0.0, 10, 10);
        let (o2, d2) = ortho.ray(10.0, 10.0, 10, 10);
        assert_eq!(d1, d2);
        assert!(
            (o2 - o1 - DVec3::new(90.0, -90.0, 0.0)).length() < 1e-9,
            "north is up"
        );
    }

    #[test]
    fn sample_patterns_are_inside_the_pixel_and_stratified() {
        for s in [Samples::One, Samples::Four, Samples::Sixteen] {
            let p = s.positions();
            assert!(
                p.iter()
                    .all(|[x, y]| (0.0..1.0).contains(x) && (0.0..1.0).contains(y))
            );
            let mean_x = p.iter().map(|q| q[0]).sum::<f64>() / p.len() as f64;
            assert!((mean_x - 0.5).abs() < 1e-12);
        }
        let mut xs: Vec<f64> = Samples::Sixteen.positions().iter().map(|q| q[0]).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        assert_eq!(xs.len(), 16);
    }

    #[test]
    fn results_do_not_depend_on_the_thread_count() {
        let f = fixture(SunDir::new(120.0, 25.0));
        let mut rs = RenderSettings::new(perspective(), 37, 23);
        rs.fog = Some(HeightFog {
            density_per_m: 1e-3,
            base_height_m: 0.0,
            falloff_m: 100.0,
            albedo: [1.0; 3],
        });
        rs.fog_steps = Some(8);
        let go = |n: u32| {
            EvalPool::new("render-t", n, 0)
                .unwrap()
                .install(|| render(&scene(&f), &rs, None).unwrap())
        };
        let (one, three) = (go(1), go(3));
        assert!(
            one.get(Pass::Beauty)
                .unwrap()
                .bits_eq(three.get(Pass::Beauty).unwrap())
        );
    }

    #[test]
    fn cancel_is_honoured() {
        let f = fixture(SunDir::new(120.0, 25.0));
        let flag = AtomicBool::new(false);
        flag.store(true, Ordering::Relaxed);
        let rs = RenderSettings::new(perspective(), 16, 16);
        assert!(matches!(
            render(&scene(&f), &rs, Some(&flag)),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn bad_settings_are_errors() {
        let f = fixture(SunDir::new(120.0, 25.0));
        let mut rs = RenderSettings::new(perspective(), MAX_IMAGE_PX + 1, 16);
        assert!(render(&scene(&f), &rs, None).is_err());
        rs.width = 16;
        rs.camera.target = rs.camera.eye;
        assert!(render(&scene(&f), &rs, None).is_err());
        rs.camera = perspective();
        rs.fog_steps = Some(0);
        assert!(render(&scene(&f), &rs, None).is_err());
        let small = Field::new(FieldKind::Scalar, Region::on_grid(PX, 0, 0, 4, 4));
        let sc = Scene {
            water_depth: Some(&small),
            ..scene(&f)
        };
        assert!(render(&sc, &RenderSettings::new(perspective(), 8, 8), None).is_err());
    }

    /// The test scene (hills, lake, sun, sky, aerial perspective, fog shafts, 16 samples) must
    /// match the stored image `tests/golden/camera_scene_beauty.tgf`. `TERRANE_BLESS=1` writes it.
    #[test]
    fn test_scene_matches_the_stored_image() {
        let f = fixture(SunDir::new(250.0, 18.0));
        let mut rs = RenderSettings::new(perspective(), 64, 48);
        rs.samples = Samples::Sixteen;
        rs.aerial_scale = 4.0;
        rs.fog = Some(HeightFog {
            density_per_m: 6e-4,
            base_height_m: 0.0,
            falloff_m: 40.0,
            albedo: [0.95; 3],
        });
        rs.fog_steps = Some(16);
        let out = render(&scene(&f), &rs, None).unwrap();
        let beauty = out.get(Pass::Beauty).unwrap();
        write_review_image("camera_scene_beauty", beauty);
        Golden::for_crate(env!("CARGO_MANIFEST_DIR"))
            .check_field("camera_scene_beauty", beauty, 1e-5)
            .unwrap();
    }

    /// With `TERRANE_L2_REVIEW_DIR` set, writes an 8-bit PPM of an image for a visual check.
    fn write_review_image(name: &str, image: &Field) {
        let Some(dir) = std::env::var_os("TERRANE_L2_REVIEW_DIR") else {
            return;
        };
        let bytes = ToneMap::default().encode_rgb8(image, true);
        let mut ppm = format!("P6\n{} {}\n255\n", image.w(), image.h()).into_bytes();
        ppm.extend(bytes);
        let path = std::path::Path::new(&dir).join(format!("{name}.ppm"));
        std::fs::write(&path, ppm).unwrap();
    }

    /// Renders a real terrain for a visual review: `TERRANE_L2_SCENE=<stem>` names the files
    /// `<stem>.height.f32` (row 0 south), `<stem>.info` ("<size px> <pixel size m>") and optionally
    /// `<stem>.albedo.f32` (linear RGB); images go to `TERRANE_L2_REVIEW_DIR`. Also bakes in 2 x 2
    /// tiles with a 256 px halo and a context field at /4 and reports the difference to the
    /// whole bake at the same settings.
    #[test]
    #[ignore = "visual review on real terrain files; see the handoff note of L2"]
    fn review_real_terrain() {
        let stem = std::env::var("TERRANE_L2_SCENE").expect("TERRANE_L2_SCENE");
        let review = ReviewScene::load(&stem);
        let threads = std::env::var("TERRANE_L2_THREADS").map_or(4, |t| t.parse().unwrap());
        EvalPool::new("review", threads, 0)
            .unwrap()
            .install(|| review.run());
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let peak = status
            .lines()
            .find(|l| l.starts_with("VmHWM"))
            .unwrap_or("VmHWM ?");
        eprintln!("{threads} threads; peak memory {peak}");
    }

    struct ReviewScene {
        height: Field,
        albedo: Option<Field>,
    }

    impl ReviewScene {
        fn load(stem: &str) -> ReviewScene {
            let info = std::fs::read_to_string(format!("{stem}.info")).unwrap();
            let mut it = info.split_whitespace();
            let n: u32 = it.next().unwrap().parse().unwrap();
            let px: f64 = it.next().unwrap().parse().unwrap();
            let region = Region::on_grid(px, 0, 0, n, n);
            let read = |path: String| -> Option<Vec<f32>> {
                let b = std::fs::read(path).ok()?;
                Some(
                    b.chunks_exact(4)
                        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect(),
                )
            };
            let h = read(format!("{stem}.height.f32")).unwrap();
            let height = Field::from_vec(FieldKind::Height, region, 1, &h).unwrap();
            let albedo = read(format!("{stem}.albedo.f32")).map(|rgb| {
                let rgba: Vec<f32> = rgb
                    .chunks_exact(3)
                    .flat_map(|p| [p[0], p[1], p[2], 1.0])
                    .collect();
                Field::from_vec(FieldKind::Color, region, 4, &rgba).unwrap()
            });
            ReviewScene { height, albedo }
        }

        fn run(&self) {
            let sun = SunDir::new(235.0, 28.0);
            let atm = Atmosphere::default();
            let light = SkyLight::from_table(SkyTable::new(sun, &atm), &atm, 3.0);
            let r = self.height.region;
            let size_m = r.w as f64 * r.px;
            let coarse = crate::horizon::CoarseHeights::new(&coarse_of(&self.height, 4)).unwrap();
            let shadow = crate::sun_sweep::CoarseShadow::compute(
                coarse.heights(),
                sun,
                crate::sun_sweep::SUN_DISC_RADIUS_DEG,
                None,
            )
            .unwrap();
            let s = BakeSettings {
                bounces: Bounces::One,
                ..BakeSettings::for_quality(Quality::Preview, sun, size_m * 0.15)
            }
            .with_halo(256)
            .unwrap();
            let inputs = BakeInputs {
                height: &self.height,
                albedo: self.albedo.as_ref(),
                coarse_heights: Some(&coarse),
                coarse_shadow: Some(&shadow),
                light: &light,
            };
            // The whole-image reference reads the same clamped halo as the tiles (an engine fetch).
            let fetch = r.expand_px(s.halo_px());
            let height = padded(&self.height, fetch);
            let albedo = self.albedo.as_ref().map(|a| padded(a, fetch));
            let t0 = std::time::Instant::now();
            let whole = bake(
                &BakeInputs {
                    height: &height,
                    albedo: albedo.as_ref(),
                    ..inputs
                },
                r,
                &s,
                None,
            )
            .unwrap();
            eprintln!("bake {}x{}: {:.2} s", r.w, r.h, t0.elapsed().as_secs_f64());
            let tiled = self.bake_tiles(&inputs, &s);
            let d = max_diff(&whole.combined, &tiled);
            eprintln!("tiled vs whole combined: max abs diff {d:e}");
            write_review_image("bake_combined_tiled", &flip(&tiled));
            write_review_image("bake_direct", &flip(&whole.direct));
            write_review_image("bake_sky", &flip(&whole.sky));
            write_review_image("bake_bounce_x4", &scale(&flip(&whole.bounce), 4.0));
            let water = self.water_below(0.12);
            let scene = Scene {
                height: &self.height,
                albedo: self.albedo.as_ref(),
                light: &whole,
                sky: &light,
                water_depth: Some(&water),
            };
            self.render_views(&scene, size_m);
        }

        fn bake_tiles(&self, inputs: &BakeInputs, s: &BakeSettings) -> Field {
            let r = self.height.region;
            let mut out = Field::new(FieldKind::Color, r);
            let (hw, hh) = (r.w / 2, r.h / 2);
            for (tx, ty) in [(0, 0), (hw, 0), (0, hh), (hw, hh)] {
                let tile = Region::on_grid(r.px, tx as i64, ty as i64, hw, hh);
                let fetch = tile.expand_px(s.halo_px());
                let height = padded(&self.height, fetch);
                let albedo = self.albedo.as_ref().map(|a| padded(a, fetch));
                let t = bake(
                    &BakeInputs {
                        height: &height,
                        albedo: albedo.as_ref(),
                        ..*inputs
                    },
                    tile,
                    s,
                    None,
                )
                .unwrap();
                out.paste(&t.combined).unwrap();
            }
            out
        }

        /// A depth field for the lowest `fraction` of the height range.
        fn water_below(&self, fraction: f32) -> Field {
            let (lo, hi) = self.height.min_max(0).unwrap();
            let level = lo + fraction * (hi - lo);
            let mut d = Field::new(FieldKind::Scalar, self.height.region);
            for (v, h) in d.data_mut().iter_mut().zip(self.height.data()) {
                *v = (level - h).max(0.0);
            }
            d
        }

        fn render_views(&self, scene: &Scene, size_m: f64) {
            let (_, hi) = self.height.min_max(0).unwrap();
            let c = 0.5 * size_m;
            let views = [
                (
                    "render_perspective",
                    Camera {
                        eye: DVec3::new(-0.25 * size_m, -0.35 * size_m, hi as f64 + 0.35 * size_m),
                        target: DVec3::new(c, c, 0.0),
                        projection: Projection::Perspective { fov_y_deg: 45.0 },
                    },
                ),
                (
                    "render_isometric",
                    Camera {
                        eye: DVec3::new(c - size_m, c - size_m, size_m * 1.0),
                        target: DVec3::new(c, c, 0.0),
                        projection: Projection::Orthographic {
                            width_m: size_m * 1.5,
                        },
                    },
                ),
                ("render_top", top_down(size_m)),
            ];
            for (name, cam) in views {
                let mut rs = RenderSettings::new(cam, 640, 400);
                rs.aerial_scale = 2.0;
                if name == "render_perspective" {
                    let (lo, _) = self.height.min_max(0).unwrap();
                    rs.fog = Some(HeightFog {
                        density_per_m: 3e-4,
                        base_height_m: lo as f64,
                        falloff_m: 0.15 * (hi - lo) as f64,
                        albedo: [0.95; 3],
                    });
                    rs.fog_steps = Some(crate::fog::DEFAULT_MARCH_STEPS);
                }
                if name == "render_top" {
                    rs.width = 400;
                    rs.passes = vec![Pass::Beauty, Pass::Water];
                }
                let t0 = std::time::Instant::now();
                let out = render(scene, &rs, None).unwrap();
                eprintln!(
                    "{name} {}x{}: {:.2} s",
                    rs.width,
                    rs.height,
                    t0.elapsed().as_secs_f64()
                );
                write_review_image(name, out.get(Pass::Beauty).unwrap());
            }
        }
    }

    /// Point-sampled coarse field (every `k`-th pixel's block centre) for the review's context.
    fn coarse_of(f: &Field, k: u32) -> Field {
        let r = f.region.coarsen(k);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            f.get_clamped((x * k + k / 2) as i64, (y * k + k / 2) as i64, 0)
        })
    }

    /// The field on `fetch`, clamped at the field's border (as an engine fetch would).
    fn padded(f: &Field, fetch: Region) -> Field {
        let [fx, fy] = fetch.world_px();
        Field::from_fn(f.kind, fetch, |x, y, c| {
            f.get_clamped(fx + x as i64, fy + y as i64, c)
        })
    }

    fn max_diff(a: &Field, b: &Field) -> f32 {
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    /// A world field (row 0 south) as an image (row 0 top).
    fn flip(f: &Field) -> Field {
        let h = f.h();
        Field::from_fn(f.kind, f.region, |x, y, c| {
            f.get(x, h - 1 - y, c).unwrap_or(0.0)
        })
    }

    fn scale(f: &Field, k: f32) -> Field {
        let mut o = f.clone();
        o.data_mut().iter_mut().for_each(|v| *v *= k);
        o
    }
}
