//! `trial.noise`: the Pointwise trial node. Value noise on square lattices of `period` metres in
//! world coordinates, `octaves` octaves (period and weight halve per octave), smoothstep
//! interpolation of `to_unit(hash(..))` lattice values.
//!
//! The per-axis lattice cells and smoothed fractions come from [`axis_table`] (f64 world
//! maths), so the CPU path and the trial GPU kernel (`tests/gpu_kernels`) do the same f32
//! operations per pixel: four lattice values, two `mix` in x, one in y, a weighted sum.

use crate::common::{metres, mix, smooth01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::hash::{combine_seeds, hash, to_unit};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{NodeCost, NodeSpec, OutputSpec};

/// Most octaves.
pub const MAX_OCTAVES: u32 = 4;
/// Salt of octave 0 (octave `k` uses `SALT + k`).
pub const SALT: u32 = 0x7e1a_0000;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("seed", "Seed", ParamKind::Seed),
    metres(
        "period",
        "Period",
        (200.0, 20_000.0),
        (1500.0, 6000.0),
        2500.0,
    ),
    metres(
        "amplitude",
        "Amplitude",
        (0.0, 4096.0),
        (100.0, 2000.0),
        1000.0,
    ),
    ParamSpec::new(
        "octaves",
        "Octaves",
        ParamKind::Int {
            min: 1,
            max: MAX_OCTAVES as i64,
            default: 3,
        },
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Pointwise source: value noise on world lattices.",
    params: PARAMS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    cost: NodeCost {
        ns_per_px: 8.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("trial.noise", "Trial Noise", "trial")
};

/// The normalised parameters of the noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseParams {
    /// Node seed combined with the `seed` parameter.
    pub seed: u64,
    pub period: f64,
    pub amplitude: f32,
    pub octaves: u32,
}

impl NoiseParams {
    /// Read the parameters; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let period = p.float("period")?;
        if !(period.is_finite() && period > 0.0) {
            return Err(NodeError::bad_param("period", "must be positive"));
        }
        Ok(Self {
            seed: combine_seeds(node_seed, p.seed("seed")?),
            period,
            amplitude: p.float32("amplitude")?,
            octaves: p.int("octaves")?.clamp(1, MAX_OCTAVES as i64) as u32,
        })
    }

    /// Period in metres and weight of octave `k`.
    pub fn octave(&self, k: u32) -> (f64, f32) {
        let f = (1u32 << k) as f64;
        (self.period / f, 1.0 / (1u32 << k) as f32)
    }

    /// `amplitude / sum of the octave weights`: the factor applied to the weighted sum.
    pub fn scale(&self) -> f32 {
        let mut w = 0.0f32;
        for k in 0..self.octaves {
            w += self.octave(k).1;
        }
        self.amplitude / w
    }
}

/// One pixel column (or row) of a lattice: the lattice cell and the smoothed fraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisCell {
    pub cell: i64,
    pub s: f32,
}

/// Lattice cells and smoothed fractions of the pixel centres `first .. first + n` (world pixel
/// indices on a grid of `px` metres) for a lattice of `period` metres.
pub fn axis_table(first: i64, n: u32, px: f64, period: f64) -> Vec<AxisCell> {
    (0..n as i64)
        .map(|i| {
            let t = ((first + i) as f64 + 0.5) * px / period;
            let c = t.floor();
            // `t - floor(t)` is exact in f64.
            let f = (t - c) as f32;
            AxisCell {
                cell: c as i64,
                s: smooth01(f.clamp(0.0, 1.0)),
            }
        })
        .collect()
}

/// The lattice value of octave `octave` at cell `(cx, cy)`, in 0..1.
#[inline]
pub fn lattice(seed: u64, octave: u32, cx: i64, cy: i64) -> f32 {
    to_unit(hash(seed, SALT + octave, cx, cy, 0))
}

/// Per-row cache of the lattice values of one octave: the cells `x0 ..= x1` of two lattice rows.
struct RowCache {
    x0: i64,
    lo: Vec<f32>,
    hi: Vec<f32>,
}

impl RowCache {
    fn new(seed: u64, octave: u32, xs: &[AxisCell], cy: i64) -> Self {
        let x0 = xs.first().map(|c| c.cell).unwrap_or(0);
        let x1 = xs.last().map(|c| c.cell).unwrap_or(0) + 1;
        let n = (x1 - x0 + 1).max(0) as usize;
        let mut lo = Vec::with_capacity(n);
        let mut hi = Vec::with_capacity(n);
        for cx in x0..=x1 {
            lo.push(lattice(seed, octave, cx, cy));
            hi.push(lattice(seed, octave, cx, cy + 1));
        }
        Self { x0, lo, hi }
    }
}

/// The noise on `region` (one channel, metres).
pub fn render(region: Region, np: &NoiseParams) -> Field {
    let [ix, iy] = region.world_px();
    let tables: Vec<(Vec<AxisCell>, Vec<AxisCell>, f32)> = (0..np.octaves)
        .map(|k| {
            let (period, weight) = np.octave(k);
            (
                axis_table(ix, region.w, region.px, period),
                axis_table(iy, region.h, region.px, period),
                weight,
            )
        })
        .collect();
    let scale = np.scale();
    let mut out = Field::new(FieldKind::Height, region);
    let w = region.w as usize;
    par::for_rows_mut(&mut out, |rows, vals| {
        for (j, y) in rows.enumerate() {
            let row = &mut vals[j * w..(j + 1) * w];
            row.fill(0.0);
            for (k, (xs, ys, weight)) in tables.iter().enumerate() {
                let yc = ys[y as usize];
                let cache = RowCache::new(np.seed, k as u32, xs, yc.cell);
                for (v, xc) in row.iter_mut().zip(xs) {
                    let i = (xc.cell - cache.x0) as usize;
                    let a = mix(cache.lo[i], cache.lo[i + 1], xc.s);
                    let b = mix(cache.hi[i], cache.hi[i + 1], xc.s);
                    *v += weight * mix(a, b, yc.s);
                }
            }
            for v in row.iter_mut() {
                *v *= scale;
            }
        }
    });
    out
}

/// The reference value of one pixel (no caches), for tests.
pub fn value_at(np: &NoiseParams, ix: i64, iy: i64, px: f64) -> f32 {
    let mut v = 0.0f32;
    for k in 0..np.octaves {
        let (period, weight) = np.octave(k);
        let xc = axis_table(ix, 1, px, period)[0];
        let yc = axis_table(iy, 1, px, period)[0];
        let l = |dx: i64, dy: i64| lattice(np.seed, k, xc.cell + dx, yc.cell + dy);
        let a = mix(l(0, 0), l(1, 0), xc.s);
        let b = mix(l(0, 1), l(1, 1), xc.s);
        v += weight * mix(a, b, yc.s);
    }
    v * np.scale()
}

/// The Pointwise trial node.
pub struct TrialNoise;

impl Node for TrialNoise {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let np = NoiseParams::from_params(ctx.p(), ctx.seed())?;
        let out = render(ctx.region(), &np);
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;

    fn np() -> NoiseParams {
        NoiseParams {
            seed: 7,
            period: 1000.0,
            amplitude: 1000.0,
            octaves: 3,
        }
    }

    #[test]
    fn axis_table_cells_and_fractions() {
        let t = axis_table(-3, 6, 10.0, 20.0);
        // centres -25, -15, -5, 5, 15, 25 m on a 20 m lattice
        let cells: Vec<i64> = t.iter().map(|c| c.cell).collect();
        assert_eq!(cells, vec![-2, -1, -1, 0, 0, 1]);
        assert_eq!(t[0].s, smooth01(0.75));
        assert_eq!(t[3].s, smooth01(0.25));
        assert!(t.iter().all(|c| (0.0..=1.0).contains(&c.s)));
    }

    #[test]
    fn octave_weights_and_scale() {
        let p = np();
        assert_eq!(p.octave(0), (1000.0, 1.0));
        assert_eq!(p.octave(2), (250.0, 0.25));
        assert!((p.scale() - 1000.0 / 1.75).abs() < 1e-3);
    }

    #[test]
    fn render_equals_the_per_pixel_reference_and_stays_in_range() {
        let r = Region::on_grid(16.0, -37, 2001, 70, 45);
        let p = np();
        let f = render(r, &p);
        let [ix, iy] = r.world_px();
        for y in 0..r.h {
            for x in 0..r.w {
                let v = f.get(x, y, 0).unwrap_or(f32::NAN);
                let e = value_at(&p, ix + x as i64, iy + y as i64, r.px);
                assert_eq!(v.to_bits(), e.to_bits(), "pixel {x},{y}");
                assert!((0.0..=1000.0).contains(&v));
            }
        }
    }

    #[test]
    fn tiles_equal_whole_bit_for_bit() {
        let p = np();
        let whole = Region::on_grid(8.0, 101, -77, 64, 48);
        let w = render(whole, &p);
        for (x, y, tw, th) in [(0, 0, 17, 13), (17, 13, 47, 35), (5, 30, 20, 18)] {
            let t = Region::on_grid(8.0, 101 + x, -77 + y, tw, th);
            let f = render(t, &p);
            assert!(f.bits_eq(&w.crop(&t).unwrap()));
        }
    }

    #[test]
    fn params_are_read_and_checked() {
        let p = Params::defaults(PARAMS);
        let n = NoiseParams::from_params(&p, 3).unwrap();
        assert_eq!(n.octaves, 3);
        assert_eq!(n.seed, combine_seeds(3, 0));
        let bad = p
            .clone()
            .with("period", terrane_core::params::ParamValue::Float(0.0));
        assert!(NoiseParams::from_params(&bad, 3).is_err());
    }

    #[test]
    fn node_runs_on_mem_backend() {
        let r = Region::on_grid(32.0, 0, 0, 16, 16);
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&TrialNoise).unwrap();
        let f = b.output_field("height").unwrap();
        assert_eq!(f.region, r);
        assert!(f.all_finite());
    }
}
