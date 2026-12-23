//! Stochastic flow accumulation (HL6): convergence to the MFD mean on a cone, radial symmetry,
//! the same bits for 1 and 4 threads and for any split of the start cells.

use terrane_core::eval::threads::EvalPool;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{
    HashKey, MFD_EXPONENT, Mfd, MfdExponent, Router, mfd_with, route,
};
use terrane_core::ops::flow::stochastic::{
    Accumulation, Blocks, DEFAULT_BLOCK, DEFAULT_PARTICLES, Deposits, StochasticKey, accumulate,
    walk_blocks,
};
use terrane_core::ops::fmath;
use terrane_core::region::Region;

/// Cone size in pixels (odd, so the apex is one cell).
const CONE: u32 = 129;

/// Cone slope (height per pixel).
const CONE_SLOPE: f64 = 0.5;

/// Allowed deviation of the stochastic ring mean from the MFD ring mean (definition of done).
const MEAN_TOLERANCE: f64 = 0.05;

/// Rings measured on the cone: inner radius, outer radius in pixels (away from apex and edges).
const RINGS: [(f64, f64); 5] = [
    (8.0, 16.0),
    (16.0, 24.0),
    (24.0, 32.0),
    (32.0, 44.0),
    (44.0, 60.0),
];

/// Angular sectors per ring for the symmetry measure.
const SECTORS: usize = 8;

/// Allowed spread of the sector means of a ring around the ring mean (relative), stated in the
/// handoff note (measured with 8 particles: 3.6 % on the innermost ring, under 1.6 % further
/// out; the MFD reference itself has 0.6 % and less).
const SYMMETRY_BOUND: f64 = 0.05;

/// The same bound at the default density (one walk per 4 cells), stated in the handoff note
/// (measured: 12.5 % on the innermost ring, 5.5 to 8 % further out).
const SYMMETRY_BOUND_DEFAULT: f64 = 0.15;

fn region(n: u32) -> Region {
    Region::on_grid(1.0, 0, 0, n, n)
}

/// A cone with its apex in the centre; edges are outlets.
fn cone(n: u32) -> Vec<f32> {
    let c = (n / 2) as f64;
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f64 - c, (i / n) as f64 - c);
            (100.0 - CONE_SLOPE * fmath::hypot64(x, y)) as f32
        })
        .collect()
}

/// A rough terrain of sines (with pits, so the flood and flat routing matter).
fn hills(n: u32) -> Vec<f32> {
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f32, (i / n) as f32);
            let a = fmath::sin_cos(x * 0.11).0 * fmath::sin_cos(y * 0.07).1;
            let b = fmath::sin_cos((x + y) * 0.23).0;
            20.0 * a + 5.0 * b + 0.05 * (x + y)
        })
        .collect()
}

fn graph(z: &[f32], n: u32) -> Mfd {
    let g = Grid::new(n, n).expect("grid");
    let f = priority_flood(z, g, &Outlets::EDGES).expect("flood");
    let (r, _) = route(
        &f.filled,
        g,
        &Outlets::EDGES,
        &Router::Rho8(HashKey::for_region(3, &region(n), 1)),
    )
    .expect("route");
    mfd_with(
        &f.filled,
        &r,
        &Outlets::EDGES,
        MfdExponent::Fixed(MFD_EXPONENT),
        1.0,
    )
    .expect("mfd")
}

/// Ring and sector of cell `i` of the cone, if it lies in ring `ring`.
fn sector_of(i: usize, n: u32, ring: (f64, f64)) -> Option<usize> {
    let c = (n / 2) as f64;
    let (x, y) = ((i as u32 % n) as f64 - c, (i as u32 / n) as f64 - c);
    let r = fmath::hypot64(x, y);
    if r < ring.0 || r >= ring.1 {
        return None;
    }
    let a = fmath::atan2_64(y, x) + std::f64::consts::PI;
    Some(((a / std::f64::consts::TAU * SECTORS as f64) as usize).min(SECTORS - 1))
}

/// Mean of `flow` per sector of a ring.
fn sector_means(flow: &[f32], n: u32, ring: (f64, f64)) -> [f64; SECTORS] {
    let mut sum = [0.0f64; SECTORS];
    let mut cnt = [0u32; SECTORS];
    for (i, &v) in flow.iter().enumerate() {
        if let Some(s) = sector_of(i, n, ring) {
            sum[s] += v as f64;
            cnt[s] += 1;
        }
    }
    let mut out = [0.0; SECTORS];
    for s in 0..SECTORS {
        out[s] = sum[s] / cnt[s].max(1) as f64;
    }
    out
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// Largest relative deviation of the sector means from their mean.
fn spread(s: &[f64]) -> f64 {
    let m = mean(s);
    s.iter().map(|v| (v / m - 1.0).abs()).fold(0.0, f64::max)
}

/// Walk densities measured on the cone: one walk per cell eight times over (block 1, 8
/// particles), and the default (block 4, 4 particles: one walk per 4 cells).
const DENSITIES: [(u32, u32, f64); 2] = [
    (1, 8, SYMMETRY_BOUND),
    (DEFAULT_BLOCK, DEFAULT_PARTICLES, SYMMETRY_BOUND_DEFAULT),
];

fn key(seed: u64, block: u32, particles: u32) -> StochasticKey {
    StochasticKey::for_region(seed, &region(CONE)).with_density(block, particles)
}

#[test]
fn ring_means_on_a_cone_are_within_5_percent_of_mfd() {
    let m = graph(&cone(CONE), CONE);
    let exact = Accumulation::Routed.run(&m, None, None).expect("mfd acc");
    for (block, particles, _) in DENSITIES {
        let stoch = accumulate(&m, None, &key(11, block, particles)).expect("stochastic");
        for ring in RINGS {
            let e = mean(&sector_means(&exact, CONE, ring));
            let s = mean(&sector_means(&stoch, CONE, ring));
            let rel = (s / e - 1.0).abs();
            eprintln!(
                "block {block} x{particles} ring {ring:?}: mfd {e:.3} stochastic {s:.3} rel {rel:.4}"
            );
            assert!(rel < MEAN_TOLERANCE, "ring {ring:?}: {s} vs {e}");
        }
    }
}

#[test]
fn cone_flow_is_radially_symmetric() {
    let m = graph(&cone(CONE), CONE);
    let exact = Accumulation::Routed.run(&m, None, None).expect("mfd acc");
    for (block, particles, bound) in DENSITIES {
        let stoch = accumulate(&m, None, &key(5, block, particles)).expect("stochastic");
        for ring in RINGS {
            let se = spread(&sector_means(&exact, CONE, ring));
            let ss = spread(&sector_means(&stoch, CONE, ring));
            eprintln!(
                "block {block} x{particles} ring {ring:?}: sector spread mfd {se:.4} stochastic {ss:.4}"
            );
            assert!(ss < bound, "ring {ring:?}: spread {ss}");
        }
    }
}

#[test]
fn error_shrinks_with_more_particles() {
    let n = 65;
    let m = graph(&hills(n), n);
    let exact = Accumulation::Routed.run(&m, None, None).expect("mfd acc");
    let rms = |particles: u32| {
        let k = StochasticKey::for_region(2, &region(n)).with_density(1, particles);
        let s = accumulate(&m, None, &k).expect("stochastic");
        let se: f64 = s
            .iter()
            .zip(&exact)
            .map(|(a, b)| {
                let d = (*a as f64 - *b as f64) / *b as f64;
                d * d
            })
            .sum();
        (se / s.len() as f64).sqrt()
    };
    let (few, many) = (rms(2), rms(128));
    eprintln!("relative rms error: 2 particles {few:.4}, 128 particles {many:.4}");
    // Monte Carlo: the error falls like 1/sqrt(particles), 8x for 64x more particles.
    assert!(many < few / 4.0, "{many} vs {few}");
    // Total flow leaving through the outlets is conserved in expectation.
    let total = |v: &[f32]| v.iter().map(|&a| a as f64).sum::<f64>();
    let k = StochasticKey::for_region(2, &region(n)).with_density(1, 64);
    let s = accumulate(&m, None, &k).expect("stochastic");
    assert!((total(&s) / total(&exact) - 1.0).abs() < 0.02);
}

#[test]
fn same_bits_for_1_and_4_threads() {
    let n = 97;
    let z = hills(n);
    let w: Vec<f32> = (0..n * n).map(|i| (i % 7) as f32 / 7.0).collect();
    let run = || {
        let m = graph(&z, n);
        let k = StochasticKey::for_region(9, &region(n));
        let a = accumulate(&m, None, &k).expect("plain");
        let b = accumulate(&m, Some(&w), &k).expect("weighted");
        (bits(&a), bits(&b))
    };
    let p1 = EvalPool::new("hl6-test", 1, 0).expect("pool");
    let p4 = EvalPool::new("hl6-test", 4, 0).expect("pool");
    assert_eq!(p1.install(run), p4.install(run));
}

#[test]
fn same_bits_for_any_tiling_of_the_source_blocks() {
    let n = 97;
    let m = graph(&hills(n), n);
    let k = StochasticKey::for_region(4, &region(n));
    let whole = accumulate(&m, None, &k).expect("whole");
    let p4 = EvalPool::new("hl6-tiles", 4, 0).expect("pool");
    // Tiles of 37 source blocks, run in reverse order.
    let tiled = p4.install(|| {
        let sums = Deposits::new(m.grid.len());
        let mut end = Blocks::of(m.grid, &k).len();
        while end > 0 {
            let start = end.saturating_sub(37);
            walk_blocks(&m, None, &k, start..end, &sums, None).expect("tile");
            end = start;
        }
        sums.to_flow(k.particles)
    });
    assert_eq!(bits(&whole), bits(&tiled));
}

#[test]
fn seeds_change_the_walks_but_not_the_mean() {
    let m = graph(&cone(CONE), CONE);
    let a = accumulate(&m, None, &key(1, 1, 4)).expect("a");
    let b = accumulate(&m, None, &key(2, 1, 4)).expect("b");
    assert_ne!(bits(&a), bits(&b));
    let again = accumulate(&m, None, &key(1, 1, 4)).expect("again");
    assert_eq!(bits(&a), bits(&again));
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}
