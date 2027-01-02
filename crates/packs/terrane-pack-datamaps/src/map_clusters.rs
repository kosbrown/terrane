//! `datamaps.map_clusters`: groups the pixels into k classes by the values of two or three
//! maps (k-means). Global locality: the class centres must be the same in every tile, so they
//! are found once on the whole world at the simulation resolution S.
//!
//! `prepare` (at S on the world plus 5 %):
//!
//! 1. Each input is scaled to 0..1 by its lowest and highest finite value at S, so maps of
//!    different units weigh alike. Pixels with a non-finite value are left out.
//! 2. **k-means++ seeding** (Arthur and Vassilvitskii 2007, "k-means++: the advantages of
//!    careful seeding", SODA): the first centre is a pixel picked by a hashed number of the
//!    seed; each further centre is a pixel picked with a probability proportional to its
//!    squared distance to the nearest centre so far, by a hashed number against the running
//!    sum in pixel order. No thread-dependent random stream is used.
//! 3. **Lloyd iterations** (Lloyd 1982, "Least squares quantization in PCM", IEEE Trans.
//!    Information Theory 28(2)): at most [`ITERATIONS`] rounds of "assign every pixel to the
//!    nearest centre (ties to the lower index), move every centre to the mean of its pixels"
//!    (a centre without pixels stays). The sums run in f64 over fixed chunks merged in order,
//!    so the result is the same for every thread count. The rounds stop early when no pixel
//!    changes class (the fixed point; more rounds would not change it).
//! 4. The centres are sorted by their values (map A first, then B, then C), so class 1 is the
//!    group with the lowest A.
//!
//! `eval` scales each full-resolution pixel with the ranges from S and assigns it to the
//! nearest centre: the class edges are as sharp as the inputs. Outputs: `class` (1..k, nearest
//! upsampling) and `masks` (one 0/1 mask per class, keys `user.cluster_<n>`). CPU only.

use crate::common::{channel0, on_region};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::{hash, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{
    Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample, framework::SIM_RES,
};

/// Most Lloyd rounds.
pub const ITERATIONS: u32 = 30;

/// Fewest and most classes.
pub const MIN_CLUSTERS: i64 = 2;
pub const MAX_CLUSTERS: i64 = 8;

/// Hash salt of the seeding numbers ("KMPP").
const SEED_SALT: u32 = 0x4b4d_5050;

/// Pixels per chunk of the parallel sums.
const CHUNK: usize = 1 << 14;

/// Largest simulation resolution (4 M pixels, about 50 MB of features).
const MAX_SIM_RES: u32 = 2048;

/// The input ids, in order.
const INPUTS: [&str; 3] = ["a", "b", "c"];

/// Rule 4 bound of this node: the share of pixels whose class at 256 px differs from the
/// class at 512 px (nearest sample), checked by `tests/metrics.rs` on the HR6 fixture (height
/// and a slope smoothed over 100 m, 5 classes). Measured: 0.064. The edges follow the inputs,
/// so a noisy input (the raw slope: 0.33) gives speckled classes that change with the
/// resolution.
pub const CLASS_DISAGREEMENT_BOUND: f64 = 0.10;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "clusters",
        "Classes",
        ParamKind::Int {
            min: MIN_CLUSTERS,
            max: MAX_CLUSTERS,
            default: 4,
        },
    )
    .help("How many classes the pixels are grouped into, 2 to 8."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .help("Change it for another start of the grouping; the classes can then differ a little."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help("Grid size across the world on which the class centres are found. 0 uses the build setting. The class edges always come from the full-resolution maps."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Groups the pixels into classes by the values of two or three maps (k-means): pixels with similar values fall in one class. Each map is first scaled to 0..1. Class 1 has the lowest values of Map A. The Class output holds the class number; the Mask set output holds one mask per class. The class centres are found on the whole world at the simulation resolution; the edges follow the full-resolution maps.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("a", "Map A", PortKind::Scalar).combine(Combine::Choose),
        InputSpec::new("b", "Map B", PortKind::Scalar).combine(Combine::Choose),
        InputSpec::new("c", "Map C", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
    ],
    outputs: &[
        OutputSpec::new("class", "Class", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 256,
        default_res: 512,
        max_res: MAX_SIM_RES,
    },
    // Rule 9: a bypassed node passes Map A through.
    primary: Some(("a", "class")),
    // The tile phase (k distances per pixel). The whole fixture graph (terrain, slope, clusters)
    // takes about 1.0 s at S = 1024 and 1.5 s at S = 2048 (4 threads; docs/nodes/datamaps.md).
    cost: NodeCost {
        ns_per_px: 15.0,
        mem_layers: 3,
    },
    ..NodeSpec::new("datamaps.map_clusters", "Map Clusters", "datamaps")
};

/// The 0..1 scaling of one input: `(v - low) * scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scaling {
    pub low: f32,
    pub scale: f32,
}

impl Scaling {
    /// The scaling of the finite values of `f` (scale 0 when they are all equal or none).
    pub fn of(f: &Field) -> Self {
        let (lo, hi) = f
            .data()
            .iter()
            .filter(|v| v.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            });
        if hi > lo {
            Scaling {
                low: lo,
                scale: 1.0 / (hi - lo),
            }
        } else {
            Scaling {
                low: if lo.is_finite() { lo } else { 0.0 },
                scale: 0.0,
            }
        }
    }

    #[inline]
    fn apply(&self, v: f32) -> f32 {
        (v - self.low) * self.scale
    }
}

/// The `prepare` result: the scaling of each connected input and the sorted centres.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterState {
    pub scalings: Vec<Scaling>,
    pub centres: Vec<[f32; 3]>,
}

impl SimState for ClusterState {
    fn bytes(&self) -> u64 {
        (self.centres.len() * 12 + self.scalings.len() * 8) as u64
    }
}

/// The Map Clusters node.
pub struct MapClusters;

impl Node for MapClusters {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // A class map is categorical; rule 4 is the class agreement test of tests/metrics.rs.
        ConformanceCfg {
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let k = clusters(ctx.p())?;
        let seed = hash::combine_seeds(ctx.seed(), ctx.p().seed("seed")?);
        let region = ctx.region();
        let maps = connected_maps(INPUTS.iter().map(|id| ctx.field(id)), &region)?;
        let scalings: Vec<Scaling> = maps.iter().map(Scaling::of).collect();
        let features = Features::new(&maps, &scalings);
        ctx.cancelled()?;
        let mut centres = seed_centres(&features, k, seed);
        for _ in 0..ITERATIONS {
            ctx.cancelled()?;
            let (moved, changed) = lloyd_round(&features, &centres);
            centres = moved;
            if !changed {
                break;
            }
        }
        sort_centres(&mut centres);
        Ok(GlobalState::new(ClusterState { scalings, centres }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let state = ctx
            .global::<ClusterState>()
            .ok_or_else(|| NodeError::Contract("datamaps.map_clusters: no prepare state".into()))?
            .clone();
        let maps = connected_maps(INPUTS.iter().map(|id| ctx.field(id)), &r)?;
        let class = assign_classes(&state, &maps, r)?;
        ctx.cancelled()?;
        if ctx.wants("masks") {
            ctx.set("masks", cluster_masks(&class, state.centres.len())?);
        }
        ctx.set("class", class);
        Ok(())
    }
}

/// The class count from the parameters.
fn clusters(p: &Params) -> Result<usize, NodeError> {
    let k = p.int("clusters")?;
    if !(MIN_CLUSTERS..=MAX_CLUSTERS).contains(&k) {
        return Err(NodeError::bad_param(
            "clusters",
            format!("Map Clusters: the number of classes must be 2 to 8, got {k}"),
        ));
    }
    Ok(k as usize)
}

/// Channel 0 of the connected inputs on `r`, in input order (A and B are required).
fn connected_maps<'a>(
    inputs: impl Iterator<Item = Option<&'a Field>>,
    r: &Region,
) -> Result<Vec<Field>, NodeError> {
    let mut out = Vec::new();
    for (id, f) in INPUTS.iter().zip(inputs) {
        match f {
            Some(f) => out.push(on_region(&channel0(f), r)?.into_owned()),
            None if *id == "c" => {}
            None => return Err(NodeError::MissingInput((*id).into())),
        }
    }
    Ok(out)
}

/// The scaled values of the pixels with finite values in every map (`dims` of 3 used).
pub struct Features {
    pub dims: usize,
    pub points: Vec<[f32; 3]>,
}

impl Features {
    /// The features of `maps` (equal regions) scaled by `scalings`.
    pub fn new(maps: &[Field], scalings: &[Scaling]) -> Self {
        let dims = maps.len().min(3);
        let n = maps.first().map_or(0, |m| m.data().len());
        let mut points = Vec::with_capacity(n);
        for i in 0..n {
            let mut p = [0.0f32; 3];
            let mut finite = true;
            for d in 0..dims {
                let v = maps[d].data()[i];
                finite &= v.is_finite();
                p[d] = scalings[d].apply(v);
            }
            if finite {
                points.push(p);
            }
        }
        Features { dims, points }
    }
}

/// Squared distance of `p` to `c` over the first `dims` values, in f64.
#[inline]
fn distance2(p: &[f32; 3], c: &[f32; 3], dims: usize) -> f64 {
    let mut s = 0.0f64;
    for d in 0..dims {
        let e = p[d] as f64 - c[d] as f64;
        s += e * e;
    }
    s
}

/// The index of the centre nearest to `p` (ties to the lower index).
#[inline]
fn nearest(p: &[f32; 3], centres: &[[f32; 3]], dims: usize) -> usize {
    let mut best = 0;
    let mut best_d = f64::INFINITY;
    for (i, c) in centres.iter().enumerate() {
        let d = distance2(p, c, dims);
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

/// k-means++ seeding with hashed numbers of `seed` (see the module docs). With no points every
/// centre is at the origin.
pub fn seed_centres(features: &Features, k: usize, seed: u64) -> Vec<[f32; 3]> {
    let points = &features.points;
    let n = points.len();
    if n == 0 {
        return vec![[0.0; 3]; k];
    }
    let pick = |j: usize| hash::hash_unit(seed, SEED_SALT, j as i64, 0, 0) as f64;
    let first = ((pick(0) * n as f64) as usize).min(n - 1);
    let mut centres = vec![points[first]];
    let mut nearest_d2: Vec<f64> = par::map_chunks(n, CHUNK, |r| {
        r.map(|i| distance2(&points[i], &points[first], features.dims))
            .collect::<Vec<f64>>()
    })
    .concat();
    for j in 1..k {
        let total: f64 = nearest_d2.iter().sum();
        let chosen = if total > 0.0 {
            let target = pick(j) * total;
            let mut running = 0.0f64;
            nearest_d2
                .iter()
                .position(|&d| {
                    running += d;
                    running > target
                })
                .unwrap_or(n - 1)
        } else {
            ((pick(j) * n as f64) as usize).min(n - 1)
        };
        let c = points[chosen];
        centres.push(c);
        nearest_d2 = par::map_chunks(n, CHUNK, |r| {
            r.map(|i| nearest_d2[i].min(distance2(&points[i], &c, features.dims)))
                .collect::<Vec<f64>>()
        })
        .concat();
    }
    centres
}

/// One Lloyd round: the moved centres, and whether any point changed its nearest centre
/// against `centres` compared with the moved ones.
pub fn lloyd_round(features: &Features, centres: &[[f32; 3]]) -> (Vec<[f32; 3]>, bool) {
    let k = centres.len();
    let dims = features.dims;
    let points = &features.points;
    let parts = par::map_chunks(points.len(), CHUNK, |r| {
        let mut sums = vec![[0.0f64; 3]; k];
        let mut counts = vec![0u64; k];
        for p in &points[r] {
            let c = nearest(p, centres, dims);
            for d in 0..dims {
                sums[c][d] += p[d] as f64;
            }
            counts[c] += 1;
        }
        (sums, counts)
    });
    let mut sums = vec![[0.0f64; 3]; k];
    let mut counts = vec![0u64; k];
    for (s, c) in parts {
        for i in 0..k {
            for d in 0..dims {
                sums[i][d] += s[i][d];
            }
            counts[i] += c[i];
        }
    }
    let moved: Vec<[f32; 3]> = (0..k)
        .map(|i| {
            if counts[i] == 0 {
                return centres[i];
            }
            let mut c = [0.0f32; 3];
            for d in 0..dims {
                c[d] = (sums[i][d] / counts[i] as f64) as f32;
            }
            c
        })
        .collect();
    let changed = moved != centres
        && par::map_chunks(points.len(), CHUNK, |r| {
            points[r]
                .iter()
                .any(|p| nearest(p, centres, dims) != nearest(p, &moved, dims))
        })
        .into_iter()
        .any(|b| b);
    (moved, changed)
}

/// Sorts the centres by their values, map A first (a stable sort: equal centres keep their
/// order).
pub fn sort_centres(centres: &mut [[f32; 3]]) {
    centres.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.total_cmp(y))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// The class (1..k) of every pixel of `r`: the nearest centre of its scaled values; 0 where a
/// value is not finite.
pub fn assign_classes(state: &ClusterState, maps: &[Field], r: Region) -> Result<Field, NodeError> {
    if maps.len() != state.scalings.len() {
        return Err(NodeError::Contract(format!(
            "datamaps.map_clusters: {} maps connected, the state has {}",
            maps.len(),
            state.scalings.len()
        )));
    }
    let dims = maps.len().min(3);
    let mut class = Field::new(FieldKind::Scalar, r).with_unit(Unit::None);
    let w = r.w as usize;
    par::for_rows_mut(&mut class, |rows, band| {
        let start = rows.start as usize * w;
        for (i, v) in band.iter_mut().enumerate() {
            let mut p = [0.0f32; 3];
            let mut finite = true;
            for d in 0..dims {
                let x = maps[d].data()[start + i];
                finite &= x.is_finite();
                p[d] = state.scalings[d].apply(x);
            }
            *v = if finite {
                (nearest(&p, &state.centres, dims) + 1) as f32
            } else {
                0.0
            };
        }
    });
    Ok(class)
}

/// One 0/1 mask per class `1..=k` of a class map, keys `user.cluster_<n>`.
pub fn cluster_masks(class: &Field, k: usize) -> Result<MaskSet, NodeError> {
    let mut set = MaskSet::default();
    for n in 1..=k {
        let id = n as f32;
        let mask = crate::common::map1(FieldKind::Mask, Unit::None, class, |c| {
            if c == id { 1.0 } else { 0.0 }
        });
        set.insert(format!("user.cluster_{n}"), Arc::new(mask))?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Two tight groups of points around (0.1, 0.1) and (0.9, 0.8).
    fn two_groups() -> Features {
        let mut points = Vec::new();
        for i in 0..200 {
            let e = (i % 7) as f32 * 0.01;
            points.push([0.1 + e, 0.1 - e, 0.0]);
            points.push([0.9 - e, 0.8 + e, 0.0]);
        }
        Features { dims: 2, points }
    }

    #[test]
    fn two_groups_give_their_means() {
        let f = two_groups();
        let mut c = seed_centres(&f, 2, 7);
        for _ in 0..ITERATIONS {
            let (m, changed) = lloyd_round(&f, &c);
            c = m;
            if !changed {
                break;
            }
        }
        sort_centres(&mut c);
        assert!((c[0][0] - 0.13).abs() < 0.01, "{c:?}");
        assert!((c[1][1] - 0.83).abs() < 0.01, "{c:?}");
    }

    #[test]
    fn ties_go_to_the_lower_index() {
        let centres = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(nearest(&[0.5, 0.0, 0.0], &centres, 2), 0);
    }

    #[test]
    fn scaling_maps_the_range_to_unit() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let f = Field::from_vec(FieldKind::Scalar, r, 1, &[10.0, f32::NAN, 30.0]).unwrap();
        let s = Scaling::of(&f);
        assert_eq!(s.apply(10.0), 0.0);
        assert_eq!(s.apply(30.0), 1.0);
        let flat = Field::filled(FieldKind::Scalar, r, 4.0);
        assert_eq!(Scaling::of(&flat).apply(4.0), 0.0);
    }

    #[test]
    fn centres_sort_by_map_a_first() {
        let mut c = vec![[0.5, 0.0, 0.0], [0.2, 0.9, 0.0], [0.2, 0.1, 0.0]];
        sort_centres(&mut c);
        assert_eq!(c, vec![[0.2, 0.1, 0.0], [0.2, 0.9, 0.0], [0.5, 0.0, 0.0]]);
    }
}
