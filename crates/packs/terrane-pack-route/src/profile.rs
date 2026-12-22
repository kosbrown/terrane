//! The road profile solve (plan 3.4): terrain samples at the stations, a Whittaker smoother
//! (second differences, solved by a banded Cholesky factorisation), and a grade limiter, five
//! alternations, with the knot elevations kept as pins.
//!
//! **Target.** `y = follow * terrain + (1 - follow) * line`, where `line` joins the anchors (the
//! pins and, on an open route, the terrain at both ends) linearly by arc length. Pins enter the
//! smoother with a weight of 1e6.
//!
//! **Smoother.** `(W + lambda D'D) z = W y`. One pass alone has its half-power wavelength at
//! `smooth_length` for `lambda0 = (smooth_length / (2 pi ds))^4`; five passes are run, so each
//! uses `lambda0 (2^(1/5) - 1)` and the five together keep the half-power point at
//! `smooth_length`.
//!
//! **Grade limiter.** First every station is clamped into the envelope the pins allow
//! (`pin -+ g * distance`), then the lower and the upper Lipschitz envelopes of the result are
//! formed (a forward and a backward pass each: `min(z_i, z_(i-1) + g ds)` and the `max` form) and
//! averaged. Both envelopes and so their mean keep every piece within the grade, and both equal
//! the pin at a pin, so the result meets the pins exactly and never exceeds the grade (up to
//! rounding). Two pins that need a steeper grade than the limit keep the grade they need on the
//! stretch between them (reported as a conflict).
//!
//! **Closed routes** are smoothed as open lines; the jump at the closing point is spread linearly
//! along the route before each limiter pass, and the limiter passes run around the loop twice.

use terrane_core::ops::fmath;

/// Alternations of smoother and limiter.
pub const ALTERNATIONS: usize = 5;
/// Weight of a pin in the smoother.
pub const PIN_WEIGHT: f64 = 1.0e6;

/// Profile settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileSettings {
    /// Largest grade as a ratio (0.08 = 8 %).
    pub max_grade: f64,
    /// Half-power wavelength of the smoother in metres (0 = no smoothing).
    pub smooth_length: f64,
    /// 1 follows the (smoothed) terrain, 0 the straight line between pins and ends.
    pub follow: f64,
}

/// Two pins whose height difference needs more than the grade limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinConflict {
    /// Station indices of the two pins.
    pub from: usize,
    pub to: usize,
    /// The grade they need (ratio).
    pub grade: f64,
}

/// A solved profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Station arc lengths.
    pub s: Vec<f64>,
    /// Road centre height at each station.
    pub z: Vec<f64>,
    /// Terrain height at each station.
    pub terrain: Vec<f64>,
    pub conflicts: Vec<PinConflict>,
}

impl Profile {
    /// Height at arc length `s` (linear between stations, clamped at the ends).
    pub fn at(&self, s: f64) -> f64 {
        let n = self.s.len();
        if n == 0 {
            return 0.0;
        }
        if s <= self.s[0] {
            return self.z[0];
        }
        if s >= self.s[n - 1] {
            return self.z[n - 1];
        }
        let i = self.s.partition_point(|&a| a <= s).clamp(1, n - 1);
        let (a0, a1) = (self.s[i - 1], self.s[i]);
        let t = if a1 > a0 { (s - a0) / (a1 - a0) } else { 0.0 };
        self.z[i - 1] + (self.z[i] - self.z[i - 1]) * t
    }

    /// Largest grade between neighbouring stations (ratio).
    pub fn max_grade(&self) -> f64 {
        self.s
            .windows(2)
            .zip(self.z.windows(2))
            .filter(|(s, _)| s[1] > s[0])
            .map(|(s, z)| (z[1] - z[0]).abs() / (s[1] - s[0]))
            .fold(0.0, f64::max)
    }

    /// Cut and fill along the centre line, `(cut, fill)` in cubic metres for a road `width` wide
    /// (trapezoid rule over the stations; a rough balance, slopes not counted).
    pub fn balance(&self, width: f64) -> (f64, f64) {
        let (mut cut, mut fill) = (0.0, 0.0);
        for i in 1..self.s.len() {
            let ds = self.s[i] - self.s[i - 1];
            let d = 0.5 * ((self.terrain[i] - self.z[i]) + (self.terrain[i - 1] - self.z[i - 1]));
            if d > 0.0 {
                cut += d * ds * width;
            } else {
                fill -= d * ds * width;
            }
        }
        (cut, fill)
    }
}

/// Solve `(diag(w) + lambda D'D) z = diag(w) y` (D: second differences) by an LDL'
/// factorisation of the pentadiagonal matrix. Needs at least three stations, else returns `y`.
pub fn whittaker(y: &[f64], w: &[f64], lambda: f64) -> Vec<f64> {
    let n = y.len();
    if n < 3 || lambda <= 0.0 {
        return y.to_vec();
    }
    // bands of A: a0 diagonal, a1 first upper, a2 second upper
    let mut a0: Vec<f64> = w.to_vec();
    let mut a1 = vec![0.0; n];
    let mut a2 = vec![0.0; n];
    for r in 0..n - 2 {
        let d = [1.0, -2.0, 1.0];
        for i in 0..3 {
            a0[r + i] += lambda * d[i] * d[i];
            for j in i + 1..3 {
                let v = lambda * d[i] * d[j];
                if j - i == 1 {
                    a1[r + i] += v;
                } else {
                    a2[r + i] += v;
                }
            }
        }
    }
    let mut dd = vec![0.0; n];
    let mut l1 = vec![0.0; n];
    let mut l2 = vec![0.0; n];
    for i in 0..n {
        if i >= 2 {
            l2[i] = a2[i - 2] / dd[i - 2];
        }
        if i >= 1 {
            let corr = if i >= 2 {
                l2[i] * dd[i - 2] * l1[i - 1]
            } else {
                0.0
            };
            l1[i] = (a1[i - 1] - corr) / dd[i - 1];
        }
        let mut d = a0[i];
        if i >= 1 {
            d -= l1[i] * l1[i] * dd[i - 1];
        }
        if i >= 2 {
            d -= l2[i] * l2[i] * dd[i - 2];
        }
        dd[i] = d;
    }
    let mut u = vec![0.0; n];
    for i in 0..n {
        let mut v = w[i] * y[i];
        if i >= 1 {
            v -= l1[i] * u[i - 1];
        }
        if i >= 2 {
            v -= l2[i] * u[i - 2];
        }
        u[i] = v;
    }
    let mut z = vec![0.0; n];
    for i in (0..n).rev() {
        let mut v = u[i] / dd[i];
        if i + 1 < n {
            v -= l1[i + 1] * z[i + 1];
        }
        if i + 2 < n {
            v -= l2[i + 2] * z[i + 2];
        }
        z[i] = v;
    }
    if z.iter().all(|v| v.is_finite()) {
        z
    } else {
        y.to_vec()
    }
}

/// Indices of the ring: open lines use stations `0..n`; closed lines `0..n-1` (the last station
/// is the first again), with a closing piece from `n-2` to `0`.
struct Ring<'a> {
    s: &'a [f64],
    closed: bool,
}

impl Ring<'_> {
    fn m(&self) -> usize {
        if self.closed {
            self.s.len() - 1
        } else {
            self.s.len()
        }
    }
    /// Length of the piece from station `i` to the next.
    fn ds(&self, i: usize) -> f64 {
        self.s[i + 1] - self.s[i]
    }
    /// Relax `v[j] = op(v[j], v[i] +- g ds)` along every piece, forward then backward (twice
    /// around a closed ring).
    fn passes(&self, v: &mut [f64], g: &[f64], f: impl Fn(f64, f64, f64) -> f64) {
        let m = self.m();
        if m < 2 {
            return;
        }
        let rounds = if self.closed { 2 } else { 1 };
        let pieces = if self.closed { m } else { m - 1 };
        for _ in 0..rounds {
            for (k, gk) in g.iter().enumerate().take(pieces) {
                let (i, j) = (k, (k + 1) % m);
                v[j] = f(v[j], v[i], gk * self.ds(k));
            }
        }
        for _ in 0..rounds {
            for k in (0..pieces).rev() {
                let (i, j) = (k, (k + 1) % m);
                v[i] = f(v[i], v[j], g[k] * self.ds(k));
            }
        }
    }
}

/// Grade limiter (module docs): clamp into the pin envelope, then the mean of the lower and
/// upper Lipschitz envelopes. `g[k]` is the grade limit of the piece after station `k`.
pub fn limit(z: &mut [f64], s: &[f64], pins: &[Option<f64>], g: &[f64], closed: bool) {
    let ring = Ring { s, closed };
    let m = ring.m();
    if m == 0 {
        return;
    }
    let mut lo: Vec<f64> = (0..m)
        .map(|i| pins[i].unwrap_or(f64::NEG_INFINITY))
        .collect();
    let mut hi: Vec<f64> = (0..m).map(|i| pins[i].unwrap_or(f64::INFINITY)).collect();
    ring.passes(&mut lo, g, |v, n, d| v.max(n - d));
    ring.passes(&mut hi, g, |v, n, d| v.min(n + d));
    let mut base: Vec<f64> = (0..m)
        .map(|i| {
            if lo[i] <= hi[i] {
                z[i].clamp(lo[i], hi[i])
            } else {
                0.5 * (lo[i] + hi[i])
            }
        })
        .collect();
    for (i, b) in base.iter_mut().enumerate() {
        if let Some(p) = pins[i] {
            *b = p;
        }
    }
    let mut low = base.clone();
    let mut up = base;
    ring.passes(&mut low, g, |v, n, d| v.min(n + d));
    ring.passes(&mut up, g, |v, n, d| v.max(n - d));
    for i in 0..m {
        z[i] = match pins[i] {
            Some(p) => p,
            None => 0.5 * (low[i] + up[i]),
        };
    }
    if closed {
        z[m] = z[0];
    }
}

/// Solve the profile of one route line (module docs). `pins[i]` is the pin of station `i` (a
/// closed line gives the same pin at its first and last station).
pub fn solve(
    s: &[f64],
    terrain: &[f64],
    pins: &[Option<f64>],
    closed: bool,
    set: &ProfileSettings,
) -> Profile {
    let n = s.len();
    let (g, conflicts) = pin_grade_floors(s, pins, closed, set.max_grade.max(1e-6));
    let mut y = target_profile(s, terrain, pins, closed, set.follow.clamp(0.0, 1.0));
    let w: Vec<f64> = (0..n)
        .map(|i| if pins[i].is_some() { PIN_WEIGHT } else { 1.0 })
        .collect();
    let lambda = smoothing_lambda(s, set.smooth_length);
    for _ in 0..ALTERNATIONS {
        y = whittaker(&y, &w, lambda);
        if closed && n > 1 {
            close_loop(&mut y, s);
        }
        limit(&mut y, s, pins, &g, closed);
    }
    Profile {
        s: s.to_vec(),
        z: y,
        terrain: terrain.to_vec(),
        conflicts,
    }
}

/// A pin pair that needs more than the grade limit gets a limit this much above its need, so
/// rounding does not make it miss a pin.
const GRADE_MARGIN: f64 = 1e-9;

/// The grade limit of each piece (`g0`, raised where a pair of neighbouring pins needs a
/// steeper grade) and the pin pairs that need it.
fn pin_grade_floors(
    s: &[f64],
    pins: &[Option<f64>],
    closed: bool,
    g0: f64,
) -> (Vec<f64>, Vec<PinConflict>) {
    let n = s.len();
    let mut g = vec![g0; n.saturating_sub(1)];
    let mut conflicts = Vec::new();
    let pinned: Vec<usize> = (0..n).filter(|&i| pins[i].is_some()).collect();
    let mut pairs: Vec<(usize, usize)> = pinned.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && pinned.len() >= 2 {
        // the closing pair runs from the last pin around through station 0
        if let (Some(&a), Some(&b)) = (pinned.last(), pinned.first())
            && (a != n - 1 || b != 0)
        {
            pairs.push((a, b));
        }
    }
    for (a, b) in pairs {
        let (za, zb) = match (pins[a], pins[b]) {
            (Some(x), Some(y)) => (x, y),
            _ => continue,
        };
        let pieces: Vec<usize> = if a < b {
            (a..b).collect()
        } else {
            (a..n - 1).chain(0..b).collect()
        };
        let len: f64 = pieces.iter().map(|&k| s[k + 1] - s[k]).sum();
        if len <= 0.0 {
            continue;
        }
        let need = (zb - za).abs() / len;
        if need > g0 {
            for k in pieces {
                g[k] = g[k].max(need * (1.0 + GRADE_MARGIN));
            }
            conflicts.push(PinConflict {
                from: a,
                to: b,
                grade: need,
            });
        }
    }
    (g, conflicts)
}

/// The target heights: the pins, elsewhere the terrain blended (`follow`) with the line
/// through the anchors (the pins, and the terrain at the ends of an open line).
fn target_profile(
    s: &[f64],
    terrain: &[f64],
    pins: &[Option<f64>],
    closed: bool,
    follow: f64,
) -> Vec<f64> {
    let n = s.len();
    let mut anchors: Vec<(f64, f64)> = (0..n).filter_map(|i| pins[i].map(|p| (s[i], p))).collect();
    if !closed && n > 0 {
        if pins[0].is_none() {
            anchors.insert(0, (s[0], terrain[0]));
        }
        if pins[n - 1].is_none() {
            anchors.push((s[n - 1], terrain[n - 1]));
        }
    }
    let mean = if n > 0 {
        terrain.iter().sum::<f64>() / n as f64
    } else {
        0.0
    };
    let line_at = |x: f64| -> f64 {
        match anchors.len() {
            0 => mean,
            1 => anchors[0].1,
            _ => {
                let k = anchors
                    .partition_point(|a| a.0 <= x)
                    .clamp(1, anchors.len() - 1);
                let (a, b) = (anchors[k - 1], anchors[k]);
                if b.0 > a.0 {
                    let t = ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
                    a.1 + (b.1 - a.1) * t
                } else {
                    a.1
                }
            }
        }
    };
    (0..n)
        .map(|i| match pins[i] {
            Some(p) => p,
            None => follow * terrain[i] + (1.0 - follow) * line_at(s[i]),
        })
        .collect()
}

/// The Whittaker smoothing weight of one alternation for a smoothing length in metres:
/// `ALTERNATIONS` passes together cut wavelengths of `smooth_length` by half.
fn smoothing_lambda(s: &[f64], smooth_length: f64) -> f64 {
    let n = s.len();
    let ds_mean = if n > 1 {
        (s[n - 1] - s[0]) / (n - 1) as f64
    } else {
        1.0
    };
    if smooth_length > 0.0 && ds_mean > 0.0 {
        let q = smooth_length / (std::f64::consts::TAU * ds_mean);
        fmath::powi64(q, 4) * (fmath::exp2_64(1.0 / ALTERNATIONS as f64) - 1.0)
    } else {
        0.0
    }
}

/// Spreads the gap between the last and the first height of a closed line along it, so the
/// loop closes.
fn close_loop(y: &mut [f64], s: &[f64]) {
    let n = s.len();
    let len = s[n - 1] - s[0];
    let jump = y[n - 1] - y[0];
    if len > 0.0 {
        for i in 0..n {
            y[i] -= jump * (s[i] - s[0]) / len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(n: usize, ds: f64) -> Vec<f64> {
        (0..n).map(|i| i as f64 * ds).collect()
    }

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn whittaker_keeps_lines_and_matches_a_dense_solve() {
        // a straight line is in the null space of D: unchanged
        let y: Vec<f64> = (0..20).map(|i| 3.0 + 0.5 * i as f64).collect();
        let w = vec![1.0; 20];
        let z = whittaker(&y, &w, 1000.0);
        for (a, b) in y.iter().zip(&z) {
            assert!((a - b).abs() < 1e-6);
        }
        // compare with a dense Gauss solve on a small noisy case
        let n = 7;
        let y: Vec<f64> = (0..n).map(|i| ((i * 37) % 11) as f64).collect();
        let w: Vec<f64> = (0..n).map(|i| 1.0 + i as f64 * 0.1).collect();
        let lam = 2.5;
        let z = whittaker(&y, &w, lam);
        let mut a = vec![vec![0.0; n + 1]; n];
        for i in 0..n {
            a[i][i] += w[i];
            a[i][n] = w[i] * y[i];
        }
        for r in 0..n - 2 {
            let d = [1.0, -2.0, 1.0];
            for i in 0..3 {
                for j in 0..3 {
                    a[r + i][r + j] += lam * d[i] * d[j];
                }
            }
        }
        for c in 0..n {
            for r in c + 1..n {
                let f = a[r][c] / a[c][c];
                for k in c..=n {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
        let mut x = vec![0.0; n];
        for r in (0..n).rev() {
            let mut v = a[r][n];
            for k in r + 1..n {
                v -= a[r][k] * x[k];
            }
            x[r] = v / a[r][r];
        }
        for (p, q) in x.iter().zip(&z) {
            assert!((p - q).abs() < 1e-9, "{p} {q}");
        }
    }

    #[test]
    fn limiter_bounds_grade_and_keeps_pins() {
        let s = st(50, 10.0);
        let mut z: Vec<f64> = (0..50)
            .map(|i| if i % 7 == 0 { 40.0 } else { 0.0 })
            .collect();
        let mut pins = vec![None; 50];
        pins[10] = Some(5.0);
        pins[30] = Some(-3.0);
        let g = vec![0.05; 49];
        limit(&mut z, &s, &pins, &g, false);
        assert_eq!(z[10], 5.0);
        assert_eq!(z[30], -3.0);
        for i in 1..50 {
            assert!((z[i] - z[i - 1]).abs() <= 0.05 * 10.0 * (1.0 + 1e-12));
        }
    }

    #[test]
    fn closed_limiter_wraps() {
        let s = st(21, 10.0); // 20 pieces around a 200 m loop
        let mut z: Vec<f64> = (0..21).map(|i| i as f64 * 2.0).collect(); // jump of 40 at the seam
        let pins = vec![None; 21];
        let g = vec![0.1; 20];
        limit(&mut z, &s, &pins, &g, true);
        assert_eq!(z[20], z[0]);
        for i in 1..21 {
            assert!((z[i] - z[i - 1]).abs() <= 1.0 + 1e-9, "{i} {:?}", z);
        }
    }

    #[test]
    fn solve_meets_grade_pins_and_reports_conflicts() {
        let n = 200;
        let s = st(n, 12.5);
        let terrain: Vec<f64> = (0..n)
            .map(|i| 300.0 * fmath::sin64(i as f64 * 0.07) + 0.8 * i as f64)
            .collect();
        let mut pins = vec![None; n];
        pins[0] = Some(10.0);
        pins[120] = Some(80.0);
        let set = ProfileSettings {
            max_grade: 0.06,
            smooth_length: 300.0,
            follow: 0.8,
        };
        let p = solve(&s, &terrain, &pins, false, &set);
        assert!(p.max_grade() <= 0.06 * 1.001, "{}", p.max_grade());
        assert!((p.z[0] - 10.0).abs() < 0.01);
        assert!((p.z[120] - 80.0).abs() < 0.01);
        assert!(p.conflicts.is_empty());
        // pins 1 km apart and 200 m apart in height: 20 % needed, 6 % allowed
        pins[120] = Some(210.0);
        pins[40] = Some(10.0);
        let q = solve(&s, &terrain, &pins, false, &set);
        assert_eq!(q.conflicts.len(), 1);
        assert!((q.z[120] - 210.0).abs() < 0.01 && (q.z[40] - 10.0).abs() < 0.01);
        // outside the conflict the limit holds
        for i in 121..n {
            assert!((q.z[i] - q.z[i - 1]).abs() <= 0.06 * 12.5 * 1.001);
        }
        assert!(q.balance(8.0).0 >= 0.0 && q.balance(8.0).1 >= 0.0);
    }

    #[test]
    fn follow_zero_gives_the_straight_line() {
        let s = st(11, 10.0);
        let terrain: Vec<f64> = vec![0.0, 9.0, -9.0, 9.0, -9.0, 9.0, -9.0, 9.0, -9.0, 9.0, 10.0];
        let set = ProfileSettings {
            max_grade: 1.0,
            smooth_length: 0.0,
            follow: 0.0,
        };
        let p = solve(&s, &terrain, &[None; 11], false, &set);
        for (i, z) in p.z.iter().enumerate() {
            assert!((z - i as f64).abs() < 1e-9);
        }
        assert!((p.at(15.0) - 1.5).abs() < 1e-12);
        assert_eq!(p.at(-5.0), p.z[0]);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]
        /// Any terrain, any grade, smoothing and follow, open or closed, one or two pins: the
        /// grade holds within 0.1 % (unless the pins need more) and the pins within 1 cm.
        #[test]
        fn grade_and_pins_hold(
            terrain in proptest::collection::vec(-500.0f64..2500.0, 4..160),
            ds in 1.0f64..30.0,
            grade in 0.005f64..0.3,
            smooth in 0.0f64..2000.0,
            follow in 0.0f64..1.0,
            closed in proptest::bool::ANY,
            pin_a in proptest::option::of((0usize..1000, -200.0f64..2200.0)),
            pin_b in proptest::option::of((0usize..1000, -200.0f64..2200.0)),
        ) {
            let n = terrain.len();
            let s = st(n, ds);
            let mut pins = vec![None; n];
            for (i, z) in [pin_a, pin_b].into_iter().flatten() {
                pins[i % n] = Some(z);
            }
            if closed {
                // a closed line repeats its first station at the end
                if pins[n - 1].is_some() && pins[0].is_none() {
                    pins[0] = pins[n - 1];
                }
                pins[n - 1] = pins[0];
            }
            let set = ProfileSettings { max_grade: grade, smooth_length: smooth, follow };
            let p = solve(&s, &terrain, &pins, closed, &set);
            proptest::prop_assert!(p.z.iter().all(|z| z.is_finite()));
            for (i, pin) in pins.iter().enumerate() {
                if let Some(v) = pin {
                    proptest::prop_assert!((p.z[i] - v).abs() < 0.01);
                }
            }
            if p.conflicts.is_empty() {
                proptest::prop_assert!(p.max_grade() <= grade * 1.001, "{} > {}", p.max_grade(), grade);
            }
            if closed {
                proptest::prop_assert_eq!(p.z[n - 1], p.z[0]);
            }
        }
    }
}
