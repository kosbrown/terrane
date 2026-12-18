//! ops::curve: monotone cubic curves (the `Curve1D` parameter) and their lookup table.
//!
//! Owner: E2.
//!
//! [`MonotoneCurve`] is the piecewise cubic Hermite interpolant of Fritsch and Carlson (1980)
//! through sorted control points: it passes through every point, and it is monotone wherever the
//! points are (no overshoot between points). Outside the first and last point the curve is flat.
//! Tangents and evaluation are in f64.
//!
//! [`CurveTable`] samples a curve at [`TABLE_SIZE`] (or any) evenly spaced positions between the
//! first and last control point and reads it back with linear interpolation: the fast form used
//! per pixel (Remap and friends), and the form a GPU kernel can upload as a buffer.

use crate::error::NodeError;

/// Default number of entries of a [`CurveTable`].
pub const TABLE_SIZE: usize = 1024;

/// A monotone piecewise cubic through sorted points.
#[derive(Clone, Debug, PartialEq)]
pub struct MonotoneCurve {
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Tangent dy/dx at every point.
    ms: Vec<f64>,
}

impl MonotoneCurve {
    /// Build from points `[x, y]` (the `ParamValue::Curve1D` form). The points must be finite,
    /// at least one, with strictly increasing x; otherwise an error.
    pub fn new(points: &[[f32; 2]]) -> Result<Self, NodeError> {
        let bad = |m: &str| NodeError::bad_param("curve", m.to_string());
        if points.is_empty() {
            return Err(bad("a curve needs at least one point"));
        }
        if points
            .iter()
            .any(|p| !(p[0].is_finite() && p[1].is_finite()))
        {
            return Err(bad("curve points must be finite"));
        }
        if points.windows(2).any(|w| w[1][0] <= w[0][0]) {
            return Err(bad("curve points must have strictly increasing x"));
        }
        let xs: Vec<f64> = points.iter().map(|p| p[0] as f64).collect();
        let ys: Vec<f64> = points.iter().map(|p| p[1] as f64).collect();
        let n = xs.len();
        let mut ms = vec![0.0; n];
        if n >= 2 {
            let d: Vec<f64> = (0..n - 1)
                .map(|i| (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]))
                .collect();
            ms[0] = d[0];
            ms[n - 1] = d[n - 2];
            for i in 1..n - 1 {
                ms[i] = if d[i - 1] * d[i] <= 0.0 {
                    0.0
                } else {
                    (d[i - 1] + d[i]) / 2.0
                };
            }
            // Fritsch-Carlson limiter: keep (alpha, beta) inside the circle of radius 3.
            for i in 0..n - 1 {
                if d[i] == 0.0 {
                    ms[i] = 0.0;
                    ms[i + 1] = 0.0;
                    continue;
                }
                let a = ms[i] / d[i];
                let b = ms[i + 1] / d[i];
                let s = a * a + b * b;
                if s > 9.0 {
                    let t = 3.0 / s.sqrt();
                    ms[i] = t * a * d[i];
                    ms[i + 1] = t * b * d[i];
                }
            }
        }
        Ok(Self { xs, ys, ms })
    }

    /// The identity curve on 0..1.
    pub fn identity() -> Self {
        Self {
            xs: vec![0.0, 1.0],
            ys: vec![0.0, 1.0],
            ms: vec![1.0, 1.0],
        }
    }

    /// First and last control x.
    pub fn domain(&self) -> (f64, f64) {
        (self.xs[0], self.xs[self.xs.len() - 1])
    }

    /// Value at `x` (flat outside the control points).
    pub fn eval(&self, x: f64) -> f64 {
        let n = self.xs.len();
        if x.is_nan() {
            return self.ys[0];
        }
        if x <= self.xs[0] {
            return self.ys[0];
        }
        if x >= self.xs[n - 1] {
            return self.ys[n - 1];
        }
        // Segment i with xs[i] <= x < xs[i + 1].
        let i = self.xs.partition_point(|&v| v <= x) - 1;
        let h = self.xs[i + 1] - self.xs[i];
        let t = (x - self.xs[i]) / h;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        h00 * self.ys[i] + h10 * h * self.ms[i] + h01 * self.ys[i + 1] + h11 * h * self.ms[i + 1]
    }
}

/// A curve sampled at evenly spaced positions, read with linear interpolation.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveTable {
    pub x0: f32,
    pub x1: f32,
    /// `values[k]` is the curve at `x0 + k * (x1 - x0) / (len - 1)`.
    pub values: Vec<f32>,
}

impl CurveTable {
    /// Sample `curve` at `n` (at least 2) positions over its domain.
    pub fn new(curve: &MonotoneCurve, n: usize) -> Self {
        let n = n.max(2);
        let (a, b) = curve.domain();
        let values = (0..n)
            .map(|k| {
                let x = if b > a {
                    a + (b - a) * k as f64 / (n - 1) as f64
                } else {
                    a
                };
                curve.eval(x) as f32
            })
            .collect();
        Self {
            x0: a as f32,
            x1: b as f32,
            values,
        }
    }

    /// Value at `x`: linear between entries, flat outside `x0..x1`, the first entry for NaN.
    pub fn sample(&self, x: f32) -> f32 {
        let n = self.values.len();
        let span = self.x1 - self.x0;
        if span.is_nan() || span <= 0.0 || x.is_nan() || x <= self.x0 {
            return self.values[0];
        }
        if x >= self.x1 {
            return self.values[n - 1];
        }
        let u = (x - self.x0) / span * (n - 1) as f32;
        let i = (u.floor() as usize).min(n - 2);
        let t = u - i as f32;
        self.values[i] + (self.values[i + 1] - self.values[i]) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn passes_through_points_and_is_flat_outside() {
        let pts = [[0.0, 0.0], [0.3, 0.6], [0.6, 0.65], [1.0, 1.0]];
        let c = MonotoneCurve::new(&pts).unwrap();
        for p in pts {
            assert!((c.eval(p[0] as f64) - p[1] as f64).abs() < 1e-12);
        }
        assert_eq!(c.eval(-1.0), 0.0);
        assert_eq!(c.eval(2.0), 1.0);
        assert_eq!(c.eval(f64::NAN), 0.0);
        assert_eq!(c.domain(), (0.0, 1.0));
    }

    #[test]
    fn linear_points_give_a_line() {
        let c = MonotoneCurve::new(&[[0.0, 1.0], [1.0, 3.0], [2.0, 5.0]]).unwrap();
        for k in 0..=20 {
            let x = k as f64 * 0.1;
            assert!((c.eval(x) - (1.0 + 2.0 * x)).abs() < 1e-12);
        }
        let id = MonotoneCurve::identity();
        assert!((id.eval(0.37) - 0.37).abs() < 1e-12);
    }

    #[test]
    fn single_point_is_constant_and_errors() {
        let c = MonotoneCurve::new(&[[0.5, 0.25]]).unwrap();
        assert_eq!(c.eval(0.0), 0.25);
        assert_eq!(c.eval(9.0), 0.25);
        assert!(MonotoneCurve::new(&[]).is_err());
        assert!(MonotoneCurve::new(&[[0.0, 0.0], [0.0, 1.0]]).is_err());
        assert!(MonotoneCurve::new(&[[1.0, 0.0], [0.0, 1.0]]).is_err());
        assert!(MonotoneCurve::new(&[[0.0, f32::NAN]]).is_err());
    }

    #[test]
    fn flat_segment_stays_flat() {
        let c = MonotoneCurve::new(&[[0.0, 0.0], [0.4, 0.5], [0.6, 0.5], [1.0, 1.0]]).unwrap();
        for k in 0..=20 {
            let x = 0.4 + 0.2 * k as f64 / 20.0;
            assert!((c.eval(x) - 0.5).abs() < 1e-12);
        }
    }

    #[test]
    fn table_matches_curve() {
        let c = MonotoneCurve::new(&[[0.0, 0.0], [0.2, 0.7], [1.0, 1.0]]).unwrap();
        let t = CurveTable::new(&c, TABLE_SIZE);
        assert_eq!(t.values.len(), TABLE_SIZE);
        for k in 0..=1000 {
            let x = k as f32 / 1000.0;
            assert!((t.sample(x) - c.eval(x as f64) as f32).abs() < 1e-4);
        }
        assert_eq!(t.sample(-3.0), 0.0);
        assert_eq!(t.sample(3.0), 1.0);
        assert_eq!(t.sample(f32::NAN), 0.0);
        let one = CurveTable::new(&MonotoneCurve::new(&[[0.5, 2.0]]).unwrap(), 1);
        assert_eq!(one.values.len(), 2);
        assert_eq!(one.sample(0.7), 2.0);
    }

    proptest! {
        #[test]
        fn monotone_data_gives_a_monotone_curve(
            steps in proptest::collection::vec((0.01f32..1.0, 0.0f32..1.0), 2..8),
            down in any::<bool>(),
        ) {
            let mut pts = Vec::new();
            let (mut x, mut y) = (0.0f32, 0.0f32);
            pts.push([x, y]);
            for (dx, dy) in steps {
                x += dx;
                y += if down { -dy } else { dy };
                pts.push([x, y]);
            }
            let c = MonotoneCurve::new(&pts).unwrap();
            let (a, b) = c.domain();
            let mut prev = c.eval(a);
            for k in 1..=400 {
                let v = c.eval(a + (b - a) * k as f64 / 400.0);
                if down { prop_assert!(v <= prev + 1e-9); } else { prop_assert!(v >= prev - 1e-9); }
                prev = v;
            }
            // No overshoot: values stay between the end values.
            let (lo, hi) = if down { (pts[pts.len() - 1][1], 0.0) } else { (0.0, pts[pts.len() - 1][1]) };
            prop_assert!(prev >= lo as f64 - 1e-6 && prev <= hi as f64 + 1e-6);
        }
    }
}
