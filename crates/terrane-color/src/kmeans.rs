//! k-means++ and quantile palette extraction. Owner: E8.
//!
//! Used by Photo Gradient (plan 3.17) and `terrane palette extract` (plan 5). Both methods
//! work in Oklab, are single-threaded and deterministic: the same samples and options give
//! the same clusters bit for bit.

use crate::error::{ColorError, Result};
use crate::gradient::{Gradient, GradientStop};
use crate::oklab::{Oklab, Rgba, oklab_to_rgba_clipped};
use crate::palette::{Palette, PaletteSource, Swatch};
use crate::rng::SplitMix64;

/// One extracted colour with the share of samples it stands for (weights sum to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    /// Mean colour.
    pub color: Oklab,
    /// Share of samples, 0..1.
    pub weight: f32,
}

/// Options of [`kmeans_oklab`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KMeansOpts {
    /// Number of clusters (1..=[`MAX_CLUSTERS`]).
    pub k: usize,
    /// Seed of the k-means++ initialisation.
    pub seed: u64,
    /// Lloyd iterations at most.
    pub max_iter: u32,
    /// Larger inputs are subsampled with a fixed stride to about this many samples.
    pub max_samples: usize,
}

impl Default for KMeansOpts {
    fn default() -> Self {
        Self {
            k: 6,
            seed: 0,
            max_iter: 32,
            max_samples: 65_536,
        }
    }
}

/// Extraction method of [`extract_palette`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExtractMethod {
    /// k-means++ in Oklab.
    KMeans(KMeansOpts),
    /// `n` lightness quantiles (mean colour of each equal-count lightness band).
    Quantiles(usize),
}

/// Oklab of every pixel with alpha above zero and finite channels.
pub fn pixels_to_oklab(pixels: &[Rgba]) -> Vec<Oklab> {
    pixels
        .iter()
        .filter(|p| p.is_finite() && p.a > 0.0)
        .map(|p| p.to_oklab())
        .collect()
}

/// Oklab of 8-bit sRGB RGBA bytes (4 per pixel; a trailing partial pixel is ignored; alpha 0
/// pixels are skipped). Uses a 256-entry decode table.
pub fn srgb8_to_oklab(rgba8: &[u8]) -> Vec<Oklab> {
    let table: Vec<f32> = (0..=255u8)
        .map(|v| Rgba::from_srgb8([v, 0, 0, 255]).r)
        .collect();
    rgba8
        .chunks_exact(4)
        .filter(|p| p[3] > 0)
        .map(|p| {
            crate::oklab::linear_to_oklab([
                table[p[0] as usize],
                table[p[1] as usize],
                table[p[2] as usize],
            ])
        })
        .collect()
}

fn subsample(samples: &[Oklab], max: usize) -> Vec<Oklab> {
    let max = max.max(1);
    if samples.len() <= max {
        return samples.to_vec();
    }
    let stride = samples.len().div_ceil(max);
    samples.iter().step_by(stride).copied().collect()
}

fn sort_clusters(c: &mut [Cluster]) {
    c.sort_by(|x, y| {
        x.color
            .l
            .total_cmp(&y.color.l)
            .then(x.color.a.total_cmp(&y.color.a))
            .then(x.color.b.total_cmp(&y.color.b))
    });
}

fn nearest(p: Oklab, centers: &[Oklab]) -> (usize, f32) {
    let mut best = (0, f32::INFINITY);
    for (j, c) in centers.iter().enumerate() {
        let d = p.distance_sq(*c);
        if d < best.1 {
            best = (j, d);
        }
    }
    best
}

/// Largest `k` of [`kmeans_oklab`]: the palette tools never need more colours, and the
/// O(n k) assignment step stays cheap at this size.
pub const MAX_CLUSTERS: usize = 64;

/// k-means++ in Oklab. Returns at most `k` clusters (fewer when there are fewer distinct
/// colours), sorted by lightness, weights summing to 1. Errors on no samples or `k` outside
/// 1..=[`MAX_CLUSTERS`]. Empty clusters are re-seeded at the sample farthest from its centre.
pub fn kmeans_oklab(samples: &[Oklab], opts: KMeansOpts) -> Result<Vec<Cluster>> {
    if !(1..=MAX_CLUSTERS).contains(&opts.k) {
        return Err(ColorError::Empty(format!(
            "k = {} is outside 1..={MAX_CLUSTERS}",
            opts.k
        )));
    }
    let pts: Vec<Oklab> = subsample(samples, opts.max_samples)
        .into_iter()
        .filter(|p| p.l.is_finite() && p.a.is_finite() && p.b.is_finite())
        .collect();
    if pts.is_empty() {
        return Err(ColorError::Empty("no colour samples".into()));
    }
    let mut rng = SplitMix64::new(opts.seed);
    let mut centers = seed_kmeans_pp(&pts, opts.k, &mut rng);
    let mut assign = vec![usize::MAX; pts.len()];
    for _ in 0..opts.max_iter.max(1) {
        let reassigned = assign_nearest(&pts, &centers, &mut assign);
        let reseeded = update_centers(&pts, &assign, &mut centers);
        if !reassigned && !reseeded {
            break;
        }
    }
    let mut out = cluster_weights(&pts, centers);
    sort_clusters(&mut out);
    Ok(out)
}

/// k-means++ seeding: the first centre is a uniform sample, each next one a sample drawn with
/// probability proportional to its squared distance to the nearest centre so far. Stops early
/// when every sample sits on a centre.
fn seed_kmeans_pp(pts: &[Oklab], k: usize, rng: &mut SplitMix64) -> Vec<Oklab> {
    let first = ((rng.next_f64() * pts.len() as f64) as usize).min(pts.len() - 1);
    let mut centers = vec![pts[first]];
    let mut d2: Vec<f64> = pts
        .iter()
        .map(|p| f64::from(p.distance_sq(centers[0])))
        .collect();
    while centers.len() < k {
        let total: f64 = d2.iter().sum();
        if total <= 0.0 {
            break;
        }
        let target = rng.next_f64() * total;
        let mut acc = 0.0;
        let mut pick = pts.len() - 1;
        for (i, d) in d2.iter().enumerate() {
            acc += d;
            if acc > target && *d > 0.0 {
                pick = i;
                break;
            }
        }
        let c = pts[pick];
        centers.push(c);
        for (d, p) in d2.iter_mut().zip(pts) {
            *d = d.min(f64::from(p.distance_sq(c)));
        }
    }
    centers
}

/// Lloyd assignment step: every sample goes to its nearest centre. Returns whether any
/// assignment changed.
fn assign_nearest(pts: &[Oklab], centers: &[Oklab], assign: &mut [usize]) -> bool {
    let mut changed = false;
    for (a, p) in assign.iter_mut().zip(pts) {
        let (j, _) = nearest(*p, centers);
        if *a != j {
            *a = j;
            changed = true;
        }
    }
    changed
}

/// Lloyd update step: every centre moves to the mean of its samples (summed in f64). An
/// empty cluster is re-seeded at the worst-fitting sample, measured against the centres
/// updated so far in this pass. Returns whether a cluster was re-seeded.
fn update_centers(pts: &[Oklab], assign: &[usize], centers: &mut [Oklab]) -> bool {
    let k = centers.len();
    let mut sum = vec![[0.0f64; 3]; k];
    let mut cnt = vec![0usize; k];
    for (a, p) in assign.iter().zip(pts) {
        sum[*a][0] += f64::from(p.l);
        sum[*a][1] += f64::from(p.a);
        sum[*a][2] += f64::from(p.b);
        cnt[*a] += 1;
    }
    let mut reseeded = false;
    for j in 0..k {
        if cnt[j] > 0 {
            let n = cnt[j] as f64;
            centers[j] = Oklab::new(
                (sum[j][0] / n) as f32,
                (sum[j][1] / n) as f32,
                (sum[j][2] / n) as f32,
            );
        } else {
            centers[j] = pts[worst_fitting_sample(pts, centers, assign)];
            reseeded = true;
        }
    }
    reseeded
}

/// Index of the sample farthest from its assigned centre (the first one on a tie).
fn worst_fitting_sample(pts: &[Oklab], centers: &[Oklab], assign: &[usize]) -> usize {
    let mut worst = (0, -1.0f32);
    for (i, p) in pts.iter().enumerate() {
        let d = p.distance_sq(centers[assign[i]]);
        if d > worst.1 {
            worst = (i, d);
        }
    }
    worst.0
}

/// One cluster per centre that is nearest to at least one sample, weighted by its share of
/// the samples.
fn cluster_weights(pts: &[Oklab], centers: Vec<Oklab>) -> Vec<Cluster> {
    let mut cnt = vec![0usize; centers.len()];
    for p in pts {
        cnt[nearest(*p, &centers).0] += 1;
    }
    let n = pts.len() as f32;
    centers
        .into_iter()
        .zip(cnt)
        .filter(|(_, c)| *c > 0)
        .map(|(color, c)| Cluster {
            color,
            weight: c as f32 / n,
        })
        .collect()
}

/// Lightness quantiles: sort samples by Oklab L (stable), split into `n` bands of equal count
/// and return the mean colour of each band, darkest first. `n` is lowered to the number of
/// samples when there are fewer. Errors on no samples or `n = 0`.
pub fn quantiles_oklab(samples: &[Oklab], n: usize) -> Result<Vec<Cluster>> {
    let mut pts: Vec<Oklab> = samples
        .iter()
        .copied()
        .filter(|p| p.l.is_finite() && p.a.is_finite() && p.b.is_finite())
        .collect();
    if pts.is_empty() || n == 0 {
        return Err(ColorError::Empty("quantiles need samples and n > 0".into()));
    }
    pts.sort_by(|x, y| x.l.total_cmp(&y.l));
    let n = n.min(pts.len());
    let len = pts.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (s, e) = (i * len / n, (i + 1) * len / n);
        let band = &pts[s..e];
        let mut acc = [0.0f64; 3];
        for p in band {
            acc[0] += f64::from(p.l);
            acc[1] += f64::from(p.a);
            acc[2] += f64::from(p.b);
        }
        let m = band.len() as f64;
        out.push(Cluster {
            color: Oklab::new(
                (acc[0] / m) as f32,
                (acc[1] / m) as f32,
                (acc[2] / m) as f32,
            ),
            weight: band.len() as f32 / len as f32,
        });
    }
    Ok(out)
}

/// Gradient through clusters (darkest first). Each stop sits at the middle of its cluster's
/// share of the cumulative weight, and the ends are pinned to 0 and 1.
pub fn gradient_from_clusters(clusters: &[Cluster]) -> Result<Gradient> {
    if clusters.is_empty() {
        return Err(ColorError::Empty("no clusters".into()));
    }
    let total: f32 = clusters.iter().map(|c| c.weight.max(0.0)).sum();
    let n = clusters.len();
    let mut acc = 0.0f32;
    let mut stops = Vec::with_capacity(n);
    for (i, c) in clusters.iter().enumerate() {
        let w = if total > 0.0 {
            c.weight.max(0.0) / total
        } else {
            1.0 / n as f32
        };
        let mut pos = (acc + 0.5 * w).clamp(0.0, 1.0);
        if i == 0 {
            pos = 0.0;
        }
        if i + 1 == n && n > 1 {
            pos = 1.0;
        }
        acc += w;
        stops.push(GradientStop::new(pos, oklab_to_rgba_clipped(c.color, 1.0)));
    }
    Gradient::new(stops)
}

/// Make a palette (source `Extracted`, tag `extracted`) from colour samples: one swatch per
/// cluster and a gradient through them, darkest first.
pub fn extract_palette(
    id: &str,
    name: &str,
    samples: &[Oklab],
    method: ExtractMethod,
) -> Result<Palette> {
    let mut clusters = match method {
        ExtractMethod::KMeans(o) => kmeans_oklab(samples, o)?,
        ExtractMethod::Quantiles(n) => quantiles_oklab(samples, n)?,
    };
    sort_clusters(&mut clusters);
    let gradient = gradient_from_clusters(&clusters)?;
    let mut p = Palette::new(id, name, gradient);
    p.source = PaletteSource::Extracted;
    p.tags = vec!["extracted".into()];
    p.swatches = clusters
        .iter()
        .map(|c| Swatch::new(oklab_to_rgba_clipped(c.color, 1.0)))
        .collect();
    p.normalize()?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blobs() -> (Vec<Oklab>, [Oklab; 3]) {
        let centers = [
            Oklab::new(0.3, 0.05, 0.02),
            Oklab::new(0.6, -0.08, 0.06),
            Oklab::new(0.9, 0.0, -0.03),
        ];
        let mut rng = SplitMix64::new(11);
        let mut v = Vec::new();
        for (i, c) in centers.iter().enumerate() {
            for _ in 0..(200 * (i + 1)) {
                v.push(Oklab::new(
                    c.l + 0.01 * rng.signed() as f32,
                    c.a + 0.01 * rng.signed() as f32,
                    c.b + 0.01 * rng.signed() as f32,
                ));
            }
        }
        (v, centers)
    }

    #[test]
    fn kmeans_finds_three_blobs() {
        let (pts, centers) = blobs();
        let c = kmeans_oklab(
            &pts,
            KMeansOpts {
                k: 3,
                ..Default::default()
            },
        )
        .expect("ok");
        assert_eq!(c.len(), 3);
        for (got, want) in c.iter().zip(centers) {
            assert!(got.color.distance(want) < 0.005, "{got:?} vs {want:?}");
        }
        assert!((c[0].weight - 200.0 / 1200.0).abs() < 1e-6);
        assert!((c.iter().map(|c| c.weight).sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn kmeans_is_deterministic_and_handles_edges() {
        let (pts, _) = blobs();
        let o = KMeansOpts {
            k: 5,
            seed: 3,
            ..Default::default()
        };
        assert_eq!(
            kmeans_oklab(&pts, o).expect("a"),
            kmeans_oklab(&pts, o).expect("b")
        );
        assert!(kmeans_oklab(&[], o).is_err());
        assert!(kmeans_oklab(&pts, KMeansOpts { k: 0, ..o }).is_err());
        assert!(kmeans_oklab(&pts, KMeansOpts { k: 65, ..o }).is_err());
        // fewer distinct colours than k
        let same = vec![Oklab::new(0.5, 0.0, 0.0); 10];
        let c = kmeans_oklab(&same, o).expect("ok");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].weight, 1.0);
        // subsampling keeps the result close
        let s = kmeans_oklab(
            &pts,
            KMeansOpts {
                k: 3,
                max_samples: 100,
                ..o
            },
        )
        .expect("ok");
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn quantiles_split_by_lightness() {
        let pts: Vec<Oklab> = (0..100)
            .map(|i| Oklab::new(i as f32 / 100.0, 0.0, 0.0))
            .collect();
        let q = quantiles_oklab(&pts, 4).expect("ok");
        assert_eq!(q.len(), 4);
        assert!((q[0].color.l - 0.12).abs() < 1e-5 && (q[3].color.l - 0.87).abs() < 1e-5);
        assert!(q.iter().all(|c| (c.weight - 0.25).abs() < 1e-6));
        assert_eq!(quantiles_oklab(&pts[..2], 5).expect("ok").len(), 2);
        assert!(quantiles_oklab(&[], 3).is_err());
        assert!(quantiles_oklab(&pts, 0).is_err());
    }

    #[test]
    fn conversions_and_palette() {
        let px = [
            Rgba::BLACK,
            Rgba::TRANSPARENT,
            Rgba::WHITE,
            Rgba::new(f32::NAN, 0.0, 0.0, 1.0),
        ];
        assert_eq!(pixels_to_oklab(&px).len(), 2);
        let bytes = [255u8, 0, 0, 255, 0, 0, 0, 0, 10, 20, 30, 255, 7];
        let lab = srgb8_to_oklab(&bytes);
        assert_eq!(lab.len(), 2);
        assert!(lab[0].distance(Rgba::from_srgb8([255, 0, 0, 255]).to_oklab()) < 1e-7);
        let (pts, _) = blobs();
        let p = extract_palette(
            "x.y",
            "From image",
            &pts,
            ExtractMethod::KMeans(KMeansOpts {
                k: 3,
                ..Default::default()
            }),
        )
        .expect("ok");
        assert_eq!(p.swatches.len(), 3);
        assert_eq!(p.source, PaletteSource::Extracted);
        assert_eq!(p.gradient.stops()[0].pos, 0.0);
        assert_eq!(p.gradient.stops()[2].pos, 1.0);
        let q = extract_palette("x.q", "Q", &pts, ExtractMethod::Quantiles(5)).expect("ok");
        assert_eq!(q.gradient.len(), 5);
        assert!(gradient_from_clusters(&[]).is_err());
        let one = gradient_from_clusters(&[Cluster {
            color: Oklab::new(0.5, 0.0, 0.0),
            weight: 1.0,
        }])
        .expect("ok");
        assert_eq!(one.len(), 1);
    }
}
