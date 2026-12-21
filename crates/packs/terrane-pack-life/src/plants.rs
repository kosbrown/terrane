//! The plant engine shared by Plant Cover and Habitat Layers (plan 3.15).
//!
//! **Climate.** Temperature falls with altitude (`T = sea-level temperature - lapse rate x
//! height above sea level`). Moisture is `rainfall + wetness gain x (wetness - 0.5) + water gain
//! x nearness to fresh water`, clamped to 0..1. Wetness is the `wetness` input, or an estimate
//! from flat ground (flatness blurred over *Wetness scale*). Nearness to water is the water mask
//! blurred over *Water reach*.
//!
//! **Species.** Each species has a response to temperature and to moisture (bell curves around
//! an optimum with a tolerance) and a largest slope. Its density is the product, times its
//! weight, times the habitat factor `(1 - w_water water)(1 - w_snow snow)(1 - w_sand sand)
//! (1 - w_dead dead zone)`; ground below sea level is bare.
//!
//! **Layers.** Species sit in layers (0 the tallest). Inside a layer densities that add up to
//! more than 1 are scaled down to 1 (self-thinning). A layer is shaded by the layers above it:
//! its densities are multiplied by `1 - shade x cover above`.
//!
//! **Points.** One Poisson scatter (minimum distance *Spacing*) keeps a candidate with the
//! total density and picks its species in proportion to the species densities, all read from
//! the whole-world coarse inputs, so the points are the same for every request and tile. Plant
//! size shrinks where the stand is crowded (self-thinning of size).

use crate::common::{Cancel, bell, crop, ramp, srgb8};
use crate::scatter::{MAX_WORLD_CELLS, MBox, scatter_box};
use crate::stamp::Stamp;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::noise::value::WPos;
use terrane_core::ops::blur::{gaussian, halo_px};
use terrane_core::ops::gradient::slope;
use terrane_core::ops::hash::{fmix, to_unit};
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::scatter::{HALO_FACTOR, ScatterCfg};
use terrane_core::ops::{fmath, par};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;

/// Most layers.
pub const LAYERS: usize = 4;
/// Most species of one engine (Plant Cover uses up to 8, Habitat Layers up to 16).
pub const MAX_SPECIES: usize = 16;
/// Candidates per scatter cell.
pub const PER_CELL: u32 = 4;

const SALT_PICK: u32 = 0x7EA5_0001;
const SALT_SIZE: u32 = 0x7EA5_0002;

/// Slopes (tan) of the flatness estimate of the wetness: ground flatter than the first is
/// fully wet, steeper than the second fully dry.
const FLAT_WET_SLOPE: (f32, f32) = (0.03, 0.5);
/// Gain of the blurred water mask: half-covered surroundings count as next to water.
const NEAR_WATER_GAIN: f32 = 2.0;
/// Wetness at which the wetness term adds no moisture.
const WETNESS_MID: f32 = 0.5;
/// Metres per kilometre (the lapse rate is per kilometre).
const M_PER_KM: f32 = 1000.0;
/// Degrees per radian.
const DEG_PER_RAD: f32 = 180.0 / core::f32::consts::PI;

/// One species.
#[derive(Clone, Debug, PartialEq)]
pub struct Species {
    /// Name, used in the mask key `user.species.<name>`.
    pub name: String,
    /// Layer 0..3 (0 the tallest).
    pub layer: u8,
    /// Best temperature and tolerance, degrees Celsius.
    pub temp_opt: f32,
    pub temp_tol: f32,
    /// Best moisture and tolerance (0..1).
    pub moist_opt: f32,
    pub moist_tol: f32,
    /// Largest slope in degrees.
    pub slope_max: f32,
    /// Typical height in metres.
    pub height: f32,
    /// Linear colour.
    pub color: [f32; 4],
    /// Relative abundance.
    pub weight: f32,
}

/// Climate settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climate {
    /// Temperature at sea level, degrees Celsius.
    pub temp_sea: f32,
    /// Fall of temperature per kilometre of height.
    pub lapse: f32,
    /// Base moisture (0..1).
    pub rainfall: f32,
    /// Gain of the wetness term.
    pub wet_gain: f32,
    /// Gain of the nearness to water.
    pub water_gain: f32,
    /// Blur of the wetness estimate, metres.
    pub wet_scale: f64,
    /// Blur of the water mask, metres.
    pub water_reach: f64,
    /// Sea level, metres.
    pub sea_level: f32,
}

impl Climate {
    /// Temperature (degrees Celsius) and moisture (0..1) at height `h` (m) with wetness `wet`
    /// and nearness to water `near` (both 0..1).
    pub fn at(&self, h: f32, wet: f32, near: f32) -> (f32, f32) {
        let t = self.temp_sea - self.lapse * (h - self.sea_level).max(0.0) / M_PER_KM;
        let m = (self.rainfall + self.wet_gain * (wet - WETNESS_MID) + self.water_gain * near)
            .clamp(0.0, 1.0);
        (t, m)
    }
}

/// How strongly each cover removes plants (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub water: f32,
    pub snow: f32,
    pub sand: f32,
    pub dead: f32,
}

impl Weights {
    /// The habitat factor of a point from its cover by water, snow, sand and dead ground
    /// (each 0..1): every cover removes its weight of the plants.
    pub fn habitat(&self, water: f32, snow: f32, sand: f32, dead: f32) -> f32 {
        let f = |v: f32, wt: f32| 1.0 - wt * v.clamp(0.0, 1.0);
        f(water, self.water) * f(snow, self.snow) * f(sand, self.sand) * f(dead, self.dead)
    }

    /// Every cover removes plants fully.
    pub const FULL: Weights = Weights {
        water: 1.0,
        snow: 1.0,
        sand: 1.0,
        dead: 1.0,
    };
}

/// The inputs of the density model. `height` and `water` may be larger than the output region
/// (the blur reads around it); the others are read at the output pixels.
#[derive(Clone, Copy, Default)]
pub struct Env<'a> {
    pub height: Option<&'a Field>,
    pub wetness: Option<&'a Field>,
    pub water: Option<&'a Field>,
    pub snow: Option<&'a Field>,
    pub sand: Option<&'a Field>,
    pub dead: Option<&'a Field>,
}

/// The plant engine.
#[derive(Clone, Debug, PartialEq)]
pub struct Plants {
    pub species: Vec<Species>,
    pub climate: Climate,
    pub weights: Weights,
    /// Overall density (0..1).
    pub amount: f32,
    /// Shading of lower layers by higher ones (0..1).
    pub shade: f32,
    /// Scatter spacing in metres.
    pub spacing: f64,
    pub seed: u64,
    pub salt: u32,
}

/// Species densities on a region: one Mask per species.
pub struct Densities {
    pub region: Region,
    pub maps: Vec<Field>,
}

impl Densities {
    /// The total density (sum over species) at pixel `i`.
    pub fn total_at(&self, i: usize) -> f32 {
        self.maps.iter().map(|m| m.data()[i]).sum()
    }

    /// The total density field.
    pub fn total(&self) -> Field {
        let mut t = Field::new(FieldKind::Mask, self.region);
        for m in &self.maps {
            for (o, v) in t.data_mut().iter_mut().zip(m.data()) {
                *o += *v;
            }
        }
        t
    }

    /// The sum of the species of `layer` (clamped to 1).
    pub fn layer(&self, species: &[Species], layer: u8) -> Field {
        let mut t = Field::new(FieldKind::Mask, self.region);
        for (m, s) in self.maps.iter().zip(species) {
            if s.layer == layer {
                for (o, v) in t.data_mut().iter_mut().zip(m.data()) {
                    *o += *v;
                }
            }
        }
        for v in t.data_mut() {
            *v = v.min(1.0);
        }
        t
    }
}

/// A placed plant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub pos: DVec2,
    pub z: f32,
    pub species: u16,
    pub height: f32,
    pub yaw: f32,
    pub key: (i64, i64, u32),
}

impl Plants {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), NodeError> {
        if self.species.is_empty() || self.species.len() > MAX_SPECIES {
            return Err(NodeError::bad_param(
                "species",
                format!("{} species (1..{MAX_SPECIES})", self.species.len()),
            ));
        }
        if !(self.spacing.is_finite() && self.spacing > 0.0) {
            return Err(NodeError::bad_param("spacing", "must be positive"));
        }
        for s in &self.species {
            if s.layer as usize >= LAYERS {
                return Err(NodeError::bad_param("layer", format!("{} (0..3)", s.layer)));
            }
        }
        Ok(())
    }

    /// The blur radius in pixels at pixel size `px`.
    pub fn blur_px(&self, px: f64) -> u32 {
        halo_px(self.climate.wet_scale, px).max(halo_px(self.climate.water_reach, px))
    }

    /// The halo of the height and water inputs, metres.
    pub fn halo_m(&self, px: f64) -> f64 {
        (self.blur_px(px) + 2) as f64 * px
    }

    /// Species densities on `out` from the inputs of `env` (see the module doc).
    pub fn densities(
        &self,
        env: &Env,
        out: Region,
        cancel: &Cancel,
    ) -> Result<Densities, NodeError> {
        let hf = env
            .height
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        let c = self.climate;
        let px = out.px;
        // slope on out, in degrees
        let sl = slope(hf, out)?;
        // wetness: the input, or flatness blurred
        let wet = match env.wetness {
            Some(w) => crop(w, &out)?,
            None => {
                let grown = out.expand_px(halo_px(c.wet_scale, px));
                let mut flat = slope(hf, grown)?;
                for v in flat.data_mut() {
                    *v = 1.0 - ramp(FLAT_WET_SLOPE.0, FLAT_WET_SLOPE.1, *v);
                }
                gaussian(&flat, out, c.wet_scale)?
            }
        };
        cancel.check()?;
        let near = match env.water {
            Some(w) => {
                let mut b = gaussian(w, out, c.water_reach)?;
                for v in b.data_mut() {
                    *v = (NEAR_WATER_GAIN * *v).clamp(0.0, 1.0);
                }
                Some(b)
            }
            None => None,
        };
        let water = env.water.map(|f| crop(f, &out)).transpose()?;
        let snow = env.snow.map(|f| crop(f, &out)).transpose()?;
        let sand = env.sand.map(|f| crop(f, &out)).transpose()?;
        let dead = env.dead.map(|f| crop(f, &out)).transpose()?;
        let z = crop(hf, &out)?;
        cancel.check()?;
        let ns = self.species.len();
        let mut maps: Vec<Field> = (0..ns).map(|_| Field::new(FieldKind::Mask, out)).collect();
        let w = out.w as usize;
        let get = |f: &Option<Field>, i: usize| f.as_ref().map_or(0.0, |f| f.data()[i]);
        let mut refs: Vec<&mut Field> = maps.iter_mut().collect();
        par::for_rows_mut_n(&mut refs, |rows, o| {
            let mut d = [0.0f32; MAX_SPECIES];
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    let k = j * w + x;
                    let h = z.data()[i];
                    let habitat = if h < c.sea_level || !h.is_finite() {
                        0.0
                    } else {
                        self.weights.habitat(
                            get(&water, i),
                            get(&snow, i),
                            get(&sand, i),
                            get(&dead, i),
                        )
                    };
                    let (t, m) = c.at(h, wet.data()[i], get(&near, i));
                    let deg = fmath::atan(sl.data()[i]) * DEG_PER_RAD;
                    self.point_densities(t, m, deg, habitat, &mut d[..ns]);
                    for (s, v) in d[..ns].iter().enumerate() {
                        o[s][k] = *v;
                    }
                }
            }
        });
        Ok(Densities { region: out, maps })
    }

    /// Species densities at one point from temperature `t`, moisture `m`, slope `deg` and the
    /// habitat factor (see the module doc), written into `d`.
    pub fn point_densities(&self, t: f32, m: f32, deg: f32, habitat: f32, d: &mut [f32]) {
        for (s, v) in self.species.iter().zip(d.iter_mut()) {
            *v = if habitat <= 0.0 {
                0.0
            } else {
                self.amount
                    * s.weight
                    * bell(t, s.temp_opt, s.temp_tol)
                    * bell(m, s.moist_opt, s.moist_tol)
                    * (1.0 - ramp(0.75 * s.slope_max, s.slope_max, deg))
                    * habitat
            };
        }
        let mut above = 0.0f32;
        for layer in 0..LAYERS as u8 {
            let mut sum = 0.0f32;
            for (s, v) in self.species.iter().zip(d.iter()) {
                if s.layer == layer {
                    sum += *v;
                }
            }
            if sum <= 0.0 {
                continue;
            }
            let thin = if sum > 1.0 { 1.0 / sum } else { 1.0 };
            let lit = 1.0 - self.shade * above.min(1.0);
            for (s, v) in self.species.iter().zip(d.iter_mut()) {
                if s.layer == layer {
                    *v *= thin * lit;
                }
            }
            above += (sum * thin * lit).min(1.0);
        }
    }

    /// The coarse densities around `rect` (plus the scatter halo) on the whole-world coarse
    /// inputs `env`: the window of coarse pixels covering it, clamped to the coarse field.
    pub fn coarse_densities(
        &self,
        env: &Env,
        rect: &DRect,
        cancel: &Cancel,
    ) -> Result<Densities, NodeError> {
        let hc = env
            .height
            .ok_or_else(|| NodeError::MissingInput("height (context)".into()))?;
        let g = hc.region;
        let grow = (HALO_FACTOR + 2) as f64 * self.spacing + 2.0 * g.px;
        let r = rect.grow(grow);
        let [gx, gy] = g.world_px();
        let clamp = |v: f64, lo: i64, n: u32| (v.floor() as i64).clamp(lo, lo + n as i64 - 1);
        let x0 = clamp(r.min.x / g.px, gx, g.w);
        let y0 = clamp(r.min.y / g.px, gy, g.h);
        let x1 = clamp(r.max.x / g.px, gx, g.w);
        let y1 = clamp(r.max.y / g.px, gy, g.h);
        let out = Region::on_grid(g.px, x0, y0, (x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32);
        self.densities(env, out, cancel)
    }

    /// The scatter settings.
    pub fn scatter_cfg(&self) -> Result<ScatterCfg, NodeError> {
        ScatterCfg::new(self.seed, self.salt, self.spacing, PER_CELL)
    }

    /// The plants whose scatter candidate lies in box `b`, from the coarse densities `cd`
    /// (which must cover the box and the scatter halo) and the coarse height `hc`.
    pub fn plants(
        &self,
        b: MBox,
        cd: &Densities,
        hc: &Field,
        cancel: &Cancel,
    ) -> Result<Vec<Plant>, NodeError> {
        let total = cd.total();
        let keep = |w: WPos| {
            let p = DVec2::new(w.x as f64, w.y as f64) / 4_294_967_296.0;
            sample_bilinear(&total, p, 0).clamp(0.0, 1.0)
        };
        let pts = scatter_box(&self.scatter_cfg()?, b, keep, cancel)?;
        cancel.check()?;
        let out = par::map_chunks(pts.len(), 4096, |r| {
            let mut v = Vec::with_capacity(r.len());
            let mut d = [0.0f32; MAX_SPECIES];
            for sp in &pts[r] {
                let p = DVec2::from(sp.pos_m());
                let mut sum = 0.0;
                for (k, m) in cd.maps.iter().enumerate() {
                    d[k] = sample_bilinear(m, p, 0).max(0.0);
                    sum += d[k];
                }
                if sum <= 0.0 {
                    continue;
                }
                let u = to_unit(fmix(sp.id ^ SALT_PICK)) * sum;
                let mut k = 0usize;
                let mut acc = 0.0;
                for (i, di) in d[..cd.maps.len()].iter().enumerate() {
                    acc += *di;
                    k = i;
                    if u < acc && *di > 0.0 {
                        break;
                    }
                }
                let crowd = sum.min(1.0);
                let s = 0.7 + 0.6 * to_unit(fmix(sp.id ^ SALT_SIZE));
                v.push(Plant {
                    pos: p,
                    z: sample_bilinear(hc, p, 0),
                    species: k as u16,
                    height: self.species[k].height * s * (1.0 - 0.3 * crowd),
                    yaw: sp.yaw(),
                    key: (sp.cell[0], sp.cell[1], sp.slot),
                });
            }
            v
        });
        Ok(out.concat())
    }

    /// The point of a plant: class = species index, scale = height, yaw in degrees.
    pub fn point(&self, p: &Plant) -> Point {
        let mut q = Point::at([p.pos.x, p.pos.y]);
        q.z = p.z;
        q.scale = p.height;
        q.yaw = p.yaw * (180.0 / core::f32::consts::PI);
        q.class = p.species;
        q.color = srgb8(self.species[p.species as usize].color);
        q
    }

    /// The crown of a plant as a stamp (a dome of the plant's height on a flat base at 0).
    pub fn crown(&self, p: &Plant) -> Stamp {
        let r = self.crown_radius(p.height);
        Stamp {
            centre: p.pos,
            cos: 1.0,
            sin: 0.0,
            a: r,
            b: r,
            height: p.height,
            base: 0.0,
            tilt: DVec2::ZERO,
            n: 2.0,
            m: 2.0,
            key: p.key,
        }
    }

    /// Crown radius of a plant of height `h`: a quarter of the height, at most half the
    /// spacing, at least 0.2 m.
    pub fn crown_radius(&self, h: f32) -> f64 {
        (0.25 * h as f64).min(0.5 * self.spacing).max(0.2)
    }

    /// The whole-world point set, or `None` (with the reason) when the world holds more than
    /// [`MAX_WORLD_CELLS`] scatter cells.
    pub fn world_points(
        &self,
        world: &WorldInfo,
        env: &Env,
        cancel: &Cancel,
    ) -> Result<Result<PointSet, String>, NodeError> {
        let b = MBox::around(&world.rect);
        let cells = b.cells(self.spacing);
        if cells > MAX_WORLD_CELLS {
            return Ok(Err(format!(
                "points: the world holds {cells:.0} scatter cells (at most {MAX_WORLD_CELLS:.0}); \
                 raise the spacing to get points"
            )));
        }
        let hc = env
            .height
            .ok_or_else(|| NodeError::MissingInput("height (context)".into()))?;
        let cd = self.coarse_densities(env, &world.rect, cancel)?;
        let plants = self.plants(b, &cd, hc, cancel)?;
        Ok(Ok(plants.iter().map(|p| self.point(p)).collect()))
    }
}

/// A Scalar metres field (for depth-like outputs).
pub fn metres_field(r: Region) -> Field {
    Field::new(FieldKind::Scalar, r).with_unit(Unit::Metres)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sp(name: &str, layer: u8, t: f32, m: f32) -> Species {
        Species {
            name: name.into(),
            layer,
            temp_opt: t,
            temp_tol: 6.0,
            moist_opt: m,
            moist_tol: 0.3,
            slope_max: 40.0,
            height: 10.0,
            color: [0.1, 0.2, 0.05, 1.0],
            weight: 1.0,
        }
    }

    pub(crate) fn engine(species: Vec<Species>) -> Plants {
        Plants {
            species,
            climate: Climate {
                temp_sea: 12.0,
                lapse: 6.5,
                rainfall: 0.5,
                wet_gain: 0.4,
                water_gain: 0.4,
                wet_scale: 20.0,
                water_reach: 30.0,
                sea_level: 0.0,
            },
            weights: Weights::FULL,
            amount: 1.0,
            shade: 0.5,
            spacing: 6.0,
            seed: 3,
            salt: 11,
        }
    }

    #[test]
    fn responses_layers_and_shade() {
        let e = engine(vec![sp("a", 0, 12.0, 0.5), sp("b", 1, 12.0, 0.5)]);
        let mut d = [0.0; 2];
        e.point_densities(12.0, 0.5, 0.0, 1.0, &mut d);
        assert!((d[0] - 1.0).abs() < 1e-6);
        assert!((d[1] - 0.5).abs() < 1e-6, "shaded by half: {}", d[1]);
        // colder: less
        let mut c = [0.0; 2];
        e.point_densities(0.0, 0.5, 0.0, 1.0, &mut c);
        assert!(c[0] < 0.1);
        // too steep: none
        e.point_densities(12.0, 0.5, 45.0, 1.0, &mut c);
        assert_eq!(c, [0.0, 0.0]);
        // habitat 0: none
        e.point_densities(12.0, 0.5, 0.0, 0.0, &mut c);
        assert_eq!(c, [0.0, 0.0]);
        // self-thinning: two full species of one layer share it
        let e2 = engine(vec![sp("a", 0, 12.0, 0.5), sp("b", 0, 12.0, 0.5)]);
        e2.point_densities(12.0, 0.5, 0.0, 1.0, &mut c);
        assert!((c[0] - 0.5).abs() < 1e-6 && (c[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn check_rejects_bad_settings() {
        assert!(engine(vec![]).check().is_err());
        assert!(engine(vec![sp("a", 4, 0.0, 0.0)]).check().is_err());
        let mut e = engine(vec![sp("a", 0, 0.0, 0.0)]);
        assert!(e.check().is_ok());
        e.spacing = 0.0;
        assert!(e.check().is_err());
    }

    #[test]
    fn covers_remove_plants() {
        let e = engine(vec![sp("a", 0, 12.0, 0.5)]);
        let big = Region::on_grid(2.0, -40, -40, 100, 100);
        let r = Region::on_grid(2.0, 0, 0, 20, 20);
        let h = Field::filled(FieldKind::Height, big, 10.0);
        let one = Field::filled(FieldKind::Mask, big, 1.0);
        let c = Cancel::default();
        let base = e
            .densities(
                &Env {
                    height: Some(&h),
                    ..Env::default()
                },
                r,
                &c,
            )
            .unwrap();
        let v0 = base.maps[0].data()[0];
        assert!(v0 > 0.5, "{v0}");
        for which in 0..4 {
            let mut env = Env {
                height: Some(&h),
                ..Env::default()
            };
            match which {
                0 => env.water = Some(&one),
                1 => env.snow = Some(&one),
                2 => env.sand = Some(&one),
                _ => env.dead = Some(&one),
            }
            let d = e.densities(&env, r, &c).unwrap();
            assert!(d.maps[0].data().iter().all(|v| *v == 0.0), "cover {which}");
        }
        // below sea level: bare
        let low = Field::filled(FieldKind::Height, big, -5.0);
        let d = e
            .densities(
                &Env {
                    height: Some(&low),
                    ..Env::default()
                },
                r,
                &c,
            )
            .unwrap();
        assert!(d.maps[0].data().iter().all(|v| *v == 0.0));
    }

    #[test]
    fn nearby_water_makes_it_wetter() {
        // a dry-loving and a wet-loving species; water on the west half
        let e = engine(vec![sp("dry", 0, 12.0, 0.2), sp("wet", 1, 12.0, 0.9)]);
        let big = Region::on_grid(2.0, -40, -40, 120, 100);
        let r = Region::on_grid(2.0, 0, 0, 40, 20);
        let h = Field::filled(FieldKind::Height, big, 10.0);
        let water = Field::from_fn(
            FieldKind::Mask,
            big,
            |x, _, _| if x < 50 { 1.0 } else { 0.0 },
        );
        let d = e
            .densities(
                &Env {
                    height: Some(&h),
                    water: Some(&water),
                    ..Env::default()
                },
                r,
                &Cancel::default(),
            )
            .unwrap();
        // pixel x = 12 of r is world pixel 12 (big pixel 52): just east of the water
        let near = d.maps[1].data()[10 * 40 + 12];
        let far = d.maps[1].data()[10 * 40 + 39];
        assert!(near > far, "wet species near water {near} vs far {far}");
        let dry_near = d.maps[0].data()[10 * 40 + 12];
        let dry_far = d.maps[0].data()[10 * 40 + 39];
        assert!(dry_far > dry_near);
    }

    #[test]
    fn densities_of_a_window_equal_the_whole() {
        let e = engine(vec![sp("a", 0, 10.0, 0.6), sp("b", 2, 8.0, 0.4)]);
        let big = Region::on_grid(2.0, 0, 0, 120, 110);
        let h = Field::from_fn(FieldKind::Height, big, |x, y, _| {
            300.0 + 40.0 * fmath::sin(x as f32 * 0.11) + 25.0 * fmath::cos(y as f32 * 0.07)
        });
        let env = Env {
            height: Some(&h),
            ..Env::default()
        };
        let c = Cancel::default();
        let whole = e.densities(&env, big, &c).unwrap();
        let win = Region::on_grid(2.0, 0, 37, 51, 40);
        let part = e.densities(&env, win, &c).unwrap();
        for k in 0..2 {
            assert!(part.maps[k].bits_eq(&whole.maps[k].crop(&win).unwrap()));
        }
    }

    #[test]
    fn plants_pick_species_and_the_crown_is_bounded() {
        let e = engine(vec![sp("a", 0, 12.0, 0.5)]);
        let big = Region::on_grid(4.0, 0, 0, 64, 64);
        let h = Field::filled(FieldKind::Height, big, 10.0);
        let env = Env {
            height: Some(&h),
            ..Env::default()
        };
        let c = Cancel::default();
        let cd = e.densities(&env, big, &c).unwrap();
        let b = MBox {
            x0: 40,
            y0: 40,
            x1: 200,
            y1: 200,
        };
        let pl = e.plants(b, &cd, &h, &c).unwrap();
        assert!(pl.len() > 100, "{}", pl.len());
        assert!(pl.iter().all(|p| p.species == 0 && p.z == 10.0));
        assert!(pl.iter().all(|p| p.height > 0.0 && p.height <= 13.0));
        let cr = e.crown(&pl[0]);
        assert!(cr.a <= 3.0 && cr.a >= 0.2);
        let pt = e.point(&pl[0]);
        assert_eq!(pt.class, 0);
        assert!((0.0..360.0).contains(&pt.yaw));
    }
}
