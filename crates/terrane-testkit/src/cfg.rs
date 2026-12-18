//! Test tiers and the test set-up derived from a node's [`ConformanceCfg`] (plan 2.3, 9).
//!
//! Owner: E7.
//!
//! - [`Tier`]: the quick tier (every `cargo test`) and the full tier (CI `--full`).
//! - [`TestSetup`]: the request region at an odd, non-zero world offset, the 3 x 3 tile layout,
//!   the context resolutions of set-up 3b, the thread counts of rule 2, the far-corner region of a
//!   256K grid and the resolutions of rule 4, all from the node's `ConformanceCfg`.
//! - [`random_params`]: parameter set `i` of a node (set 0 = defaults), deterministic.

use terrane_core::eval::global::SIM_RES_PARAM;
use terrane_core::node::ConformanceCfg;
use terrane_core::ops::hash::BlockRng;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

/// Environment variable that selects the tier of [`Tier::from_env`] (`quick` or `full`).
pub const TIER_ENV: &str = "TERRANE_TIER";
/// Edge length of a 256K grid (rule 7: finite at its far corner).
pub const GRID_256K: u32 = 262_144;
/// Edge length of the far-corner request of rule 7.
pub const FAR_CORNER_PX: u32 = 64;
/// Halo cap of set-up 3b (plan 2.3 rule 3).
pub const COARSE_HALO_CAP_PX: u32 = 32;
/// Context resolution divisors of set-up 3b (request / 4 and request / 16).
pub const COARSE_DIVISORS: [u32; 2] = [4, 16];
/// Thread counts of rule 2 for every parameter set.
pub const THREADS_ALL: [u32; 2] = [1, 4];
/// Extra thread counts of rule 2 in the full tier, for one parameter set per node (plan 2.9 asks
/// for 2 and 7; 3 is the app's Auto on a 4-core machine, added by the M0 threads verifier).
pub const THREADS_FULL_EXTRA: [u32; 3] = [2, 3, 7];
/// Seed of the parameter-set generator.
pub const PARAM_SEED: u64 = 0x7e57_ca5e_0000_0001;

/// Quick tier (default) or full tier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tier {
    #[default]
    Quick,
    Full,
}

impl Tier {
    /// Parse a tier name; anything but `full` (any case, surrounding space ignored) is Quick.
    pub fn parse(v: Option<&str>) -> Tier {
        match v.map(|s| s.trim().to_ascii_lowercase()) {
            Some(s) if s == "full" => Tier::Full,
            _ => Tier::Quick,
        }
    }

    /// The tier named by `TERRANE_TIER` (default Quick).
    pub fn from_env() -> Tier {
        Tier::parse(std::env::var(TIER_ENV).ok().as_deref())
    }

    /// Number of parameter sets of a node in this tier (at least 1; set 0 is the defaults).
    pub fn param_sets(self, cfg: &ConformanceCfg) -> u32 {
        match self {
            Tier::Quick => cfg.param_sets_quick,
            Tier::Full => cfg.param_sets_full,
        }
        .max(1)
    }
}

/// Everything the harness derives from a `ConformanceCfg` and a tier.
#[derive(Clone, Debug, PartialEq)]
pub struct TestSetup {
    pub tier: Tier,
    pub cfg: ConformanceCfg,
    pub world: WorldInfo,
    /// Edge length of the test request (`cfg.size`, at least 8).
    pub size: u32,
    /// Resolution of the test grid (pixels across the world): `2 * size`, so the request fits
    /// inside the world at an odd offset.
    pub grid_res: u32,
    /// The test request: `size x size` at an odd, non-zero world offset on the test grid.
    pub region: Region,
    /// The 3 x 3 tile layout of `region` (odd cut positions, unequal tiles).
    pub tiles: Vec<Region>,
    /// Number of parameter sets (set 0 = defaults).
    pub param_sets: u32,
    /// Thread counts compared for every parameter set.
    pub threads: Vec<u32>,
    /// Thread counts compared for parameter set 0 only (full tier).
    pub extra_threads: Vec<u32>,
    /// Context resolutions of set-up 3b (`grid_res / 4`, `grid_res / 16`; values below 1 left out).
    pub coarse_context: Vec<u32>,
    /// Halo cap of set-up 3b.
    pub coarse_halo_cap: u32,
    /// The far-corner request of a 256K grid (rule 7).
    pub far_corner: Region,
    /// Resolutions of rule 4: `(size / 2, size)` across the whole world.
    pub coherence_res: (u32, u32),
    /// Context resolution of ordinary runs of Global nodes (`cfg.sim_res.1`, at least 1).
    pub sim_res: u32,
}

impl TestSetup {
    pub fn new(cfg: ConformanceCfg, tier: Tier, world: WorldInfo) -> Self {
        let size = cfg.size.max(8);
        let grid_res = size.saturating_mul(2);
        let ox = (size / 2) | 1;
        let oy = (size / 3) | 1;
        let px = world.px_for_res(grid_res);
        let g = world.grid_region(grid_res);
        let [gx, gy] = g.world_px();
        let region = Region::on_grid(px, gx + ox as i64, gy + oy as i64, size, size);
        let coarse_context = COARSE_DIVISORS
            .iter()
            .map(|d| grid_res / d)
            .filter(|r| *r >= 1)
            .collect();
        let extra_threads = match tier {
            Tier::Quick => Vec::new(),
            Tier::Full => THREADS_FULL_EXTRA.to_vec(),
        };
        TestSetup {
            tier,
            cfg,
            size,
            grid_res,
            tiles: tile_layout(&region),
            region,
            param_sets: tier.param_sets(&cfg),
            threads: THREADS_ALL.to_vec(),
            extra_threads,
            coarse_context,
            coarse_halo_cap: COARSE_HALO_CAP_PX,
            far_corner: far_corner_region(&world, GRID_256K, FAR_CORNER_PX),
            coherence_res: ((size / 2).max(1), size),
            sim_res: cfg.sim_res.1.max(1),
            world,
        }
    }
}

/// Cut positions of one axis of length `n` into three parts at odd offsets (fewer parts when `n`
/// is too small). Returns the part lengths.
fn cuts(n: u32) -> Vec<u32> {
    if n < 6 {
        return vec![n];
    }
    let c1 = (n / 3) | 1;
    let c2 = ((2 * n) / 3) | 1;
    if c1 == 0 || c2 <= c1 || c2 >= n {
        return vec![n];
    }
    vec![c1, c2 - c1, n - c2]
}

/// The 3 x 3 tile layout of a region: cut positions at odd offsets from the region's origin, so
/// tiles have unequal sizes and odd world offsets; row-major from the south. A region below 6
/// pixels on an axis is not cut on that axis.
pub fn tile_layout(r: &Region) -> Vec<Region> {
    let [x0, y0] = r.world_px();
    let mut out = Vec::new();
    let mut y = y0;
    for th in cuts(r.h) {
        let mut x = x0;
        for tw in cuts(r.w) {
            out.push(Region::on_grid(r.px, x, y, tw, th));
            x += tw as i64;
        }
        y += th as i64;
    }
    out
}

/// The `n x n` region at the far (north-east) corner of the world grid of `res` pixels.
pub fn far_corner_region(world: &WorldInfo, res: u32, n: u32) -> Region {
    let g = world.grid_region(res);
    let [gx, gy] = g.world_px();
    let n = n.min(g.w).min(g.h).max(1);
    Region::on_grid(g.px, gx + (g.w - n) as i64, gy + (g.h - n) as i64, n, n)
}

fn unit(rng: &mut BlockRng) -> f64 {
    // 53 random bits from two words.
    let hi = (rng.next_u32() >> 5) as u64;
    let lo = (rng.next_u32() >> 6) as u64;
    ((hi << 26) | lo) as f64 / (1u64 << 53) as f64
}

/// A random value for one spec, or `None` to keep the default (kinds without a sensible random
/// value, and a Global node's `sim_res`, which the harness controls through the context
/// resolution).
pub fn random_value(spec: &ParamSpec, rng: &mut BlockRng) -> Option<ParamValue> {
    if spec.id == SIM_RES_PARAM {
        return None;
    }
    let finite = |v: f64, d: f64| if v.is_finite() { v } else { d };
    match spec.kind {
        ParamKind::Float {
            soft_min,
            soft_max,
            min,
            max,
            default,
            ..
        } => {
            let lo = finite(soft_min.max(min), default - 1e3);
            let hi = finite(soft_max.min(max), default + 1e3);
            let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
            Some(ParamValue::Float(lo + (hi - lo) * unit(rng)))
        }
        ParamKind::Int { min, max, .. } => {
            let span = (max as i128 - min as i128 + 1).max(1) as u128;
            let r = ((rng.next_u32() as u128) << 32 | rng.next_u32() as u128) % span;
            Some(ParamValue::Int((min as i128 + r as i128) as i64))
        }
        ParamKind::Bool { .. } => Some(ParamValue::Bool(rng.next_u32() & 1 == 1)),
        ParamKind::Enum { options, .. } if !options.is_empty() => {
            let i = rng.next_u32() as usize % options.len();
            Some(ParamValue::Enum(options[i].0.to_string()))
        }
        ParamKind::Seed => Some(ParamValue::Seed(
            (rng.next_u32() as u64) << 32 | rng.next_u32() as u64,
        )),
        ParamKind::Angle { .. } => Some(ParamValue::Angle(360.0 * unit(rng))),
        _ => None,
    }
}

/// Parameter set `set` of a node: set 0 is the defaults; every other set draws a random value
/// for each Float, Int, Bool, Enum, Seed and Angle param (soft range for floats). Deterministic
/// in `(specs, set, seed)`.
pub fn random_params(specs: &[ParamSpec], set: u32, seed: u64) -> Params {
    let mut p = Params::defaults(specs);
    if set == 0 {
        return p;
    }
    let mut rng = BlockRng::new(seed, set, 0, 0);
    for s in specs {
        if let Some(v) = random_value(s, &mut rng) {
            p.set(s.id, v);
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::spec::Locality;

    #[test]
    fn tier_parse_and_sets() {
        assert_eq!(Tier::parse(None), Tier::Quick);
        assert_eq!(Tier::parse(Some(" FULL ")), Tier::Full);
        assert_eq!(Tier::parse(Some("quick")), Tier::Quick);
        assert_eq!(Tier::parse(Some("nonsense")), Tier::Quick);
        let c = ConformanceCfg::for_locality(Locality::Halo);
        assert_eq!(Tier::Quick.param_sets(&c), 4);
        assert_eq!(Tier::Full.param_sets(&c), 16);
        let z = ConformanceCfg {
            param_sets_quick: 0,
            ..c
        };
        assert_eq!(Tier::Quick.param_sets(&z), 1);
        // from_env only reads; it must not panic whatever the variable holds.
        let _ = Tier::from_env();
    }

    #[test]
    fn setup_is_odd_offset_inside_the_world() {
        for l in [
            Locality::Pointwise,
            Locality::Halo,
            Locality::Global {
                base_res: 64,
                default_res: 128,
                max_res: 8192,
            },
        ] {
            let c = ConformanceCfg::for_locality(l);
            let s = TestSetup::new(c, Tier::Quick, WorldInfo::default());
            let [x, y] = s.region.world_px();
            assert!(x % 2 == 1 && y % 2 == 1, "odd offset {x} {y}");
            assert_eq!((s.region.w, s.region.h), (c.size, c.size));
            let g = s.world.grid_region(s.grid_res);
            assert!(g.contains_region(&s.region));
            assert_eq!(s.tiles.len(), 9);
            assert_eq!(s.coarse_context, vec![2 * c.size / 4, 2 * c.size / 16]);
            assert!(s.extra_threads.is_empty());
            assert_eq!(s.threads, vec![1, 4]);
        }
        let full = TestSetup::new(
            ConformanceCfg::for_locality(Locality::Pointwise),
            Tier::Full,
            WorldInfo::default(),
        );
        assert_eq!(full.extra_threads, vec![2, 3, 7]);
        assert_eq!(full.param_sets, 16);
        assert_eq!(full.coherence_res, (512, 1024));
    }

    #[test]
    fn tiles_cover_the_region_exactly_once() {
        let r = Region::on_grid(2.0, 7, 11, 100, 37);
        let t = tile_layout(&r);
        assert_eq!(t.len(), 9);
        let total: u64 = t.iter().map(|q| q.pixel_count()).sum();
        assert_eq!(total, r.pixel_count());
        for (i, a) in t.iter().enumerate() {
            assert!(r.contains_region(a));
            for b in &t[i + 1..] {
                assert!(a.intersect(b).is_none());
            }
        }
        // inner tile origins are at odd offsets from the region origin
        let [x0, _] = r.world_px();
        assert_eq!((t[1].world_px()[0] - x0) % 2, 1);
        // small regions are not cut
        assert_eq!(tile_layout(&Region::on_grid(1.0, 0, 0, 5, 5)).len(), 1);
        assert_eq!(tile_layout(&Region::on_grid(1.0, 0, 0, 5, 9)).len(), 3);
    }

    #[test]
    fn far_corner_is_the_last_block_of_the_grid() {
        let w = WorldInfo::default();
        let r = far_corner_region(&w, GRID_256K, 64);
        assert_eq!(r.world_px(), [262_144 - 64, 262_144 - 64]);
        assert_eq!(r.px, 16_384.0 / 262_144.0);
        let max = r.rect().max;
        assert!((max.x - 16_384.0).abs() < 1e-9 && (max.y - 16_384.0).abs() < 1e-9);
    }

    #[test]
    fn random_params_are_deterministic_and_in_range() {
        const SPECS: &[ParamSpec] = &[
            ParamSpec::float("f", "F", -2.0, 3.0, 0.5),
            ParamSpec::new(
                "i",
                "I",
                ParamKind::Int {
                    min: -5,
                    max: 5,
                    default: 0,
                },
            ),
            ParamSpec::new("b", "B", ParamKind::Bool { default: false }),
            ParamSpec::new(
                "e",
                "E",
                ParamKind::Enum {
                    options: &[("a", "A"), ("b", "B"), ("c", "C")],
                    default: "a",
                },
            ),
            ParamSpec::new("s", "S", ParamKind::Seed),
            ParamSpec::new(
                "sim_res",
                "Sim",
                ParamKind::Int {
                    min: 0,
                    max: 8192,
                    default: 0,
                },
            ),
            ParamSpec::new("t", "T", ParamKind::Text),
        ];
        assert_eq!(random_params(SPECS, 0, 1), Params::defaults(SPECS));
        let a = random_params(SPECS, 3, 1);
        assert_eq!(a, random_params(SPECS, 3, 1));
        assert_ne!(a, random_params(SPECS, 4, 1));
        // every value passes the spec's own check unchanged (in range, right type)
        let n = Params::normalize(SPECS, &a).unwrap();
        assert_eq!(n, a);
        assert_eq!(a.int("sim_res").unwrap(), 0);
        assert_eq!(a.text("t").unwrap(), "");
        for set in 1..50 {
            let p = random_params(SPECS, set, 9);
            let f = p.float("f").unwrap();
            assert!((-2.0..=3.0).contains(&f));
            assert!((-5..=5).contains(&p.int("i").unwrap()));
        }
    }

    #[test]
    fn random_value_of_infinite_float_range_is_finite() {
        let s = ParamSpec::new(
            "x",
            "X",
            ParamKind::Float {
                min: f64::NEG_INFINITY,
                max: f64::INFINITY,
                soft_min: f64::NEG_INFINITY,
                soft_max: f64::INFINITY,
                default: 2.0,
                step: 0.0,
                unit: terrane_core::field::Unit::None,
                log: false,
            },
        );
        let mut rng = BlockRng::new(1, 2, 0, 0);
        for _ in 0..20 {
            match random_value(&s, &mut rng) {
                Some(ParamValue::Float(v)) => assert!((-998.0..=1002.0).contains(&v)),
                other => panic!("{other:?}"),
            }
        }
    }
}
