//! Pack Ice (`ice.pack_ice`): ice floes on open water (plan 3.14). Procedural and pointwise.
//!
//! Water is where the height is below the water level (the world sea level, or a level of
//! its own). Floes are cells of a hashed Voronoi pattern on a world lattice. The lattice size
//! depends on the water depth at the pixel: plates are `shore_size` wide in shallow water
//! and double in size, level by level, up to `plate_size` where the water is `shore_depth`
//! deep or deeper, so plates are small and dense near the shore and large in open water. A
//! smooth hashed wobble moves the borders between the size zones. Each plate is there or not
//! by a hash and `coverage`; it floats `freeboard` above the water with a hashed thickness and
//! tilt, rounded at its rim. Gaps between plates are `gap` wide and antialiased over a pixel.
//! The floes sit on top of the water level: where there is ice, the height is the ice top;
//! in the gaps and open water the input height stays.

use crate::common::{field_of, flag, input, mask_on, mask_set, metres, number};
use terrane_core::ctx::{EvalCtx, NO_SEA_NOTICE};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{fmath, hash, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Freeboard as a share of the floe thickness (sea ice floats with about a tenth above water).
pub const FREEBOARD_SHARE: f32 = 0.1;
/// Most size levels between the shore size and the plate size.
pub const MAX_LEVELS: u32 = 8;
const SALT_SITE: u32 = 0x0F10_E000;
const SALT_PLATE: u32 = 0x0F10_E100;
const SALT_ZONE: u32 = 0x0F10_E200;

static PARAMS: &[ParamSpec] = &[
    flag("use_sea_level", "Use sea level", true)
        .group("Water")
        .help("On: floes float at the world's sea level. Off: at the water level below."),
    metres(
        "water_level",
        "Water level",
        (-10_000.0, 10_000.0),
        (-100.0, 1000.0),
        0.0,
    )
    .group("Water")
    .help("Height of the water surface the floes float on.")
    .visible_when(Cond::Is {
        param: "use_sea_level",
        value: CondValue::Bool(false),
    }),
    number("coverage", "Coverage", (0.0, 1.0), (0.2, 1.0), 0.75)
        .group("Floes")
        .help("Share of the plates that are there. 1 closes the pack.")
        .mutation(0.2),
    metres(
        "plate_size",
        "Plate size",
        (2.0, 5000.0),
        (80.0, 1000.0),
        320.0,
    )
    .group("Floes")
    .help("Size of the large plates in open water.")
    .mutation(0.2),
    metres(
        "shore_size",
        "Shore size",
        (1.0, 5000.0),
        (10.0, 120.0),
        40.0,
    )
    .group("Floes")
    .help("Size of the small plates near the shore."),
    metres(
        "shore_depth",
        "Shore depth",
        (0.1, 2000.0),
        (2.0, 200.0),
        30.0,
    )
    .group("Floes")
    .help("Water depth over which the plates grow from the shore size to the plate size."),
    metres("gap", "Gap", (0.0, 500.0), (0.0, 30.0), 6.0)
        .group("Floes")
        .help("Width of the open water between plates."),
    metres("freeboard", "Freeboard", (0.0, 50.0), (0.2, 5.0), 1.5)
        .group("Shape")
        .help("Height of the ice above the water."),
    number("roughness", "Roughness", (0.0, 1.0), (0.0, 1.0), 0.4)
        .group("Shape")
        .help("How much plates differ in height and tilt."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Floes")
        .help("Changes the pattern of the plates."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Covers open water with floating ice plates. Plates are small and dense near the \
           shore and large in open water. Land does not change.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("ice", "Ice", PortKind::Mask),
        OutputSpec::new("ice_depth", "Ice depth", PortKind::Height),
        OutputSpec::new("plate_id", "Plate id", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 150.0,
        mem_layers: 5,
    },
    impl_version: 1,
    ..NodeSpec::new("ice.pack_ice", "Pack Ice", "ice")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub level: f64,
    pub coverage: f32,
    pub plate_size: f64,
    pub shore_size: f64,
    pub shore_depth: f64,
    pub gap: f64,
    pub freeboard: f32,
    pub roughness: f32,
    pub seed: u64,
    /// Size levels above the shore size.
    pub levels: u32,
}

/// The settings from the params and the world's sea level.
pub fn settings(p: &Params, sea_level: f32) -> Result<Settings, NodeError> {
    let shore = p.float("shore_size")?.clamp(1.0, 5000.0);
    let plate = p.float("plate_size")?.clamp(2.0, 5000.0).max(shore);
    let levels = (fmath::log2_64(plate / shore).round().max(0.0) as u32).min(MAX_LEVELS);
    Ok(Settings {
        level: if p.bool("use_sea_level")? {
            sea_level as f64
        } else {
            p.float("water_level")?
        },
        coverage: p.float32("coverage")?.clamp(0.0, 1.0),
        plate_size: plate,
        shore_size: shore,
        shore_depth: p.float("shore_depth")?.clamp(0.1, 2000.0),
        gap: p.float("gap")?.clamp(0.0, 500.0),
        freeboard: p.float32("freeboard")?.clamp(0.0, 50.0),
        roughness: p.float32("roughness")?.clamp(0.0, 1.0),
        seed: p.seed("seed")?,
        levels,
    })
}

/// One pixel of pack ice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Floe {
    /// Plate coverage 0..1 (antialiased).
    pub mask: f32,
    /// Height of the ice top above the water level (m).
    pub top: f32,
    /// Plate id in (0, 1), 0 for no plate.
    pub id: f32,
}

/// Smooth hashed value noise in 0..1 at `(x, y)` in lattice units.
fn value_noise(seed: u64, x: f64, y: f64) -> f64 {
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let (i, j) = (i as i64, j as i64);
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let v = |a: i64, b: i64| hash::hash_unit(seed, SALT_ZONE, a, b, 0) as f64;
    let (sx, sy) = (s(fx), s(fy));
    let a = v(i, j) * (1.0 - sx) + v(i + 1, j) * sx;
    let b = v(i, j + 1) * (1.0 - sx) + v(i + 1, j + 1) * sx;
    a * (1.0 - sy) + b * sy
}

/// The floe at world point `(x, y)` over water of depth `depth` (> 0), pixel size `px`.
pub fn floe(s: &Settings, x: f64, y: f64, depth: f64, px: f64) -> Floe {
    let t = (depth / s.shore_depth).clamp(0.0, 1.0);
    let wob = value_noise(s.seed, x / (3.0 * s.plate_size), y / (3.0 * s.plate_size)) - 0.5;
    let sigma = t * s.levels as f64 + 0.9 * wob;
    let k = (sigma + 0.5).floor().clamp(0.0, s.levels as f64) as u32;
    let size = s.shore_size * f64::from(1u32 << k);
    let salt = SALT_SITE.wrapping_add(k);
    let (cx, cy) = ((x / size).floor() as i64, (y / size).floor() as i64);
    let mut sites = [(0i64, 0i64, 0.0f64, 0.0f64); 9];
    let mut best = (f64::INFINITY, 0usize);
    let mut m = 0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (a, b) = (cx + dx, cy + dy);
            let jx = hash::hash_unit(s.seed, salt, a, b, 0) as f64;
            let jy = hash::hash_unit(s.seed, salt, a, b, 1) as f64;
            let sx = (a as f64 + 0.1 + 0.8 * jx) * size;
            let sy = (b as f64 + 0.1 + 0.8 * jy) * size;
            let d2 = (x - sx) * (x - sx) + (y - sy) * (y - sy);
            if d2 < best.0 {
                best = (d2, m);
            }
            sites[m] = (a, b, sx, sy);
            m += 1;
        }
    }
    let (a1, b1, s1x, s1y) = sites[best.1];
    let mut edge = f64::INFINITY;
    for (q, &(_, _, sx, sy)) in sites.iter().enumerate() {
        if q == best.1 {
            continue;
        }
        let (ex, ey) = (sx - s1x, sy - s1y);
        let l = (ex * ex + ey * ey).sqrt();
        if l <= 0.0 {
            continue;
        }
        let (mx, my) = (0.5 * (sx + s1x), 0.5 * (sy + s1y));
        let d = ((mx - x) * ex + (my - y) * ey) / l;
        edge = edge.min(d);
    }
    let ps = SALT_PLATE.wrapping_add(k);
    let present = hash::hash_unit(s.seed, ps, a1, b1, 0) < s.coverage;
    if !present {
        return Floe::default();
    }
    let half = 0.5 * s.gap;
    let aa = 0.5 * px;
    let mask = fmath::smoothstep((half - aa) as f32, (half + aa) as f32, edge as f32);
    if mask <= 0.0 {
        return Floe::default();
    }
    let u_thick = hash::hash_unit(s.seed, ps, a1, b1, 1);
    let u_dir = hash::hash_unit(s.seed, ps, a1, b1, 2);
    let id = hash::hash_unit(s.seed, ps, a1, b1, 3) * 0.998 + 0.001;
    let rim = fmath::smoothstep(0.0, (0.12 * size).max(px) as f32, (edge - half) as f32);
    let (sn, cs) = fmath::sin_cos64(std::f64::consts::TAU * u_dir as f64);
    let tilt = (((x - s1x) * cs + (y - s1y) * sn) / size) as f32;
    let r = s.roughness;
    let top = s.freeboard
        * (1.0 + r * (u_thick - 0.5))
        * (0.55 + 0.45 * rim)
        * (1.0 + 0.6 * r * tilt).max(0.2);
    Floe {
        mask,
        top: top.max(0.0),
        id,
    }
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p(), ctx.world().sea_level)?;
    let hin = input(ctx, "height")?;
    if hin.region != r {
        return Err(NodeError::Contract(format!(
            "ice.pack_ice: input region {:?} differs from {r:?}",
            hin.region
        )));
    }
    let is_dry = ctx.p().bool("use_sea_level")? && ctx.has_no_sea(hin.data());
    let area = ctx.field("area").map(|f| mask_on(Some(f), r, 1.0));
    let w = r.w as usize;
    let [ix, iy] = r.world_px();
    let ch = hin.channels.max(1) as usize;
    let parts = par::map_chunks(r.h as usize, par::BAND_ROWS as usize, |rows| {
        let n = rows.len() * w;
        let (mut h, mut m, mut d, mut id) = (
            Vec::with_capacity(n),
            Vec::with_capacity(n),
            Vec::with_capacity(n),
            Vec::with_capacity(n),
        );
        for y in rows {
            for x in 0..w {
                let i = y * w + x;
                let v = hin.data()[i * ch];
                let a = area.as_ref().map_or(1.0, |a| a[i]);
                let depth = s.level - v as f64;
                let f = if v.is_finite() && depth > 0.0 && a > 0.0 {
                    let px = ((ix + x as i64) as f64 + 0.5) * r.px;
                    let py = ((iy + y as i64) as f64 + 0.5) * r.px;
                    let mut f = floe(&s, px, py, depth, r.px);
                    f.mask *= a;
                    f
                } else {
                    Floe::default()
                };
                let top = (s.level as f32 + f.top).max(v);
                h.push(if f.mask > 0.0 {
                    v + (top - v) * f.mask
                } else {
                    v
                });
                m.push(f.mask);
                d.push(f.mask * f.top / FREEBOARD_SHARE);
                id.push(if f.mask > 0.0 { f.id } else { 0.0 });
            }
        }
        (h, m, d, id)
    });
    ctx.cancelled()?;
    if is_dry {
        ctx.warn(NO_SEA_NOTICE.into());
    }
    let n = r.pixel_count() as usize;
    let (mut h, mut m, mut d, mut id) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    for (a, b, c, e) in parts {
        h.extend(a);
        m.extend(b);
        d.extend(c);
        id.extend(e);
    }
    let mask_f = field_of(FieldKind::Mask, r, m)?;
    let depth_f = field_of(FieldKind::Height, r, d)?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![("ice", mask_f.clone()), ("ice_depth", depth_f.clone())],
    )?;
    ctx.set("height", field_of(FieldKind::Height, r, h)?);
    ctx.set("ice", mask_f);
    ctx.set("ice_depth", depth_f);
    ctx.set(
        "plate_id",
        field_of(FieldKind::Scalar, r, id)?.with_unit(Unit::None),
    );
    ctx.set("masks", masks);
    Ok(())
}

/// Pack Ice.
pub struct PackIce;

impl Node for PackIce {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(400.0),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Settings {
        settings(&Params::defaults(SPEC.params), 0.0).unwrap()
    }

    #[test]
    fn settings_and_levels() {
        let s = defaults();
        assert_eq!(s.levels, 3); // 40, 80, 160, 320
        assert!(SPEC.validate().is_ok());
    }

    /// Mean plate area grows with the water depth: small, dense plates near the shore.
    #[test]
    fn plates_are_smaller_near_the_shore() {
        let s = Settings {
            coverage: 1.0,
            ..defaults()
        };
        let count = |depth: f64| {
            let mut ids = std::collections::BTreeSet::new();
            for j in 0..200 {
                for i in 0..200 {
                    let f = floe(
                        &s,
                        5000.0 + i as f64 * 4.0,
                        7000.0 + j as f64 * 4.0,
                        depth,
                        4.0,
                    );
                    if f.mask > 0.5 {
                        ids.insert((f.id * 1e6) as u64);
                    }
                }
            }
            ids.len()
        };
        let (shallow, deep) = (count(1.0), count(500.0));
        assert!(
            shallow > 8 * deep,
            "{shallow} plates near the shore, {deep} in open water"
        );
    }

    #[test]
    fn coverage_and_gaps() {
        let s = Settings {
            coverage: 0.0,
            ..defaults()
        };
        assert_eq!(floe(&s, 10.0, 20.0, 50.0, 1.0), Floe::default());
        let s = Settings {
            coverage: 1.0,
            gap: 10.0,
            ..defaults()
        };
        let mut open = 0;
        for i in 0..2000 {
            let f = floe(&s, i as f64 * 1.3, 333.0, 100.0, 1.0);
            assert!((0.0..=1.0).contains(&f.mask) && f.top >= 0.0);
            if f.mask == 0.0 {
                open += 1;
            }
        }
        // gaps of 10 m between plates of about 320 m: a few percent open water
        assert!(open > 20 && open < 400, "{open}");
    }
}
