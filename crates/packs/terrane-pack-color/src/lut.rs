//! The colour lookup table of Palette Map and Photo Gradient: a gradient (Oklab interpolation,
//! terrane-color) baked into [`LUT_SIZE`] = 1024 entries of linear RGBA.
//!
//! Entry `i` is `Gradient::sample(i / 1023)`. [`ColorLut::sample`] interpolates linearly between
//! the two entries around `t`. That is exact at the entries and within a tiny second-order error
//! inside a cell, **except** in a cell where the gradient has a kink (a stop inside the cell, or
//! a colour that leaves the 0..1 range and is clamped) or bends strongly (very dark colours,
//! where linear RGB is the cube of Oklab: the midpoint error is above 1/4096). Such cells are marked when the table is
//! built and sampled exactly with `Gradient::sample`. So the table matches `Gradient::sample`
//! within 1/1024 everywhere (tested), and almost every pixel costs one lerp.

use terrane_color::{Gradient, Rgba};

/// Number of table entries (plan 3.17).
pub const LUT_SIZE: usize = 1024;

/// How far an unclamped channel may lie outside 0..1 before its cell counts as kinked.
const CLAMP_SLACK: f32 = 1e-4;

/// Largest midpoint error of a lerped cell; larger cells are sampled exactly.
const MID_TOL: f32 = 0.25 / 1024.0;

/// A gradient baked into a table; see the module docs.
#[derive(Clone, Debug)]
pub struct ColorLut {
    grad: Gradient,
    entries: Vec<[f32; 4]>,
    /// One flag per cell (`LUT_SIZE - 1` cells): sample this cell exactly.
    exact: Vec<bool>,
}

fn rgba(c: Rgba) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

fn out_of_range(c: Rgba) -> bool {
    [c.r, c.g, c.b]
        .iter()
        .any(|&v| !(-CLAMP_SLACK..=1.0 + CLAMP_SLACK).contains(&v))
}

impl ColorLut {
    /// Bake `g`.
    pub fn new(g: &Gradient) -> Self {
        let last = (LUT_SIZE - 1) as f32;
        let ts: Vec<f32> = (0..LUT_SIZE).map(|i| i as f32 / last).collect();
        let entries: Vec<[f32; 4]> = ts.iter().map(|&t| rgba(g.sample(t))).collect();
        let raw_out: Vec<bool> = ts
            .iter()
            .map(|&t| out_of_range(Rgba::from_oklab(g.sample_oklab(t), 1.0)))
            .collect();
        let mut exact: Vec<bool> = (0..LUT_SIZE - 1)
            .map(|i| raw_out[i] || raw_out[i + 1])
            .collect();
        // strongly curved cells (dark colours: linear RGB is a cube of Oklab): the midpoint
        // error of the lerp is the cell's largest error, so check it
        for (i, e) in exact.iter_mut().enumerate() {
            if *e {
                continue;
            }
            let m = rgba(g.sample(0.5 * (ts[i] + ts[i + 1])));
            let (a, b) = (entries[i], entries[i + 1]);
            *e = (0..4).any(|c| (0.5 * (a[c] + b[c]) - m[c]).abs() > MID_TOL);
        }
        for s in g.stops() {
            for (i, e) in exact.iter_mut().enumerate() {
                if ts[i] <= s.pos && s.pos <= ts[i + 1] {
                    *e = true;
                }
            }
        }
        Self {
            grad: g.clone(),
            entries,
            exact,
        }
    }

    /// The gradient this table was built from.
    pub fn gradient(&self) -> &Gradient {
        &self.grad
    }

    /// The entries (linear RGBA).
    pub fn entries(&self) -> &[[f32; 4]] {
        &self.entries
    }

    /// Number of cells sampled exactly.
    pub fn exact_cells(&self) -> usize {
        self.exact.iter().filter(|e| **e).count()
    }

    /// Colour at `t` (clamped to 0..1; NaN is 0), linear RGBA.
    #[inline]
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let last = LUT_SIZE - 1;
        let x = t * last as f32;
        let i = (x as usize).min(last - 1);
        if self.exact[i] {
            return rgba(self.grad.sample(t));
        }
        let f = x - i as f32;
        let (a, b) = (self.entries[i], self.entries[i + 1]);
        [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
            a[3] + (b[3] - a[3]) * f,
        ]
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use proptest::prelude::*;
    use terrane_color::GradientStop;

    fn max_err(l: &ColorLut, g: &Gradient, n: usize) -> f32 {
        let mut worst = 0.0f32;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let a = l.sample(t);
            let b = rgba(g.sample(t));
            for c in 0..4 {
                worst = worst.max((a[c] - b[c]).abs());
            }
        }
        worst
    }

    #[test]
    fn steep_black_white_steps_stay_within_1_of_1024() {
        // The case E8 measured at 8/1024 for a plain linear LUT.
        let g = Gradient::new(vec![
            GradientStop::new(0.0, Rgba::BLACK),
            GradientStop::new(0.3, Rgba::BLACK),
            GradientStop::new(0.5, Rgba::WHITE),
            GradientStop::new(0.5004, Rgba::rgb(1.0, 0.0, 0.0)),
            GradientStop::new(0.7, Rgba::rgb(0.0, 0.0, 1.0)),
            GradientStop::new(1.0, Rgba::rgb(0.0, 1.0, 0.0)),
        ])
        .unwrap();
        let l = ColorLut::new(&g);
        assert!(l.exact_cells() >= 4);
        let e = max_err(&l, &g, 200_000);
        assert!(e <= 1.0 / 1024.0, "{e}");
        // entries are exact
        for (i, en) in l.entries().iter().enumerate() {
            assert_eq!(*en, rgba(g.sample(i as f32 / 1023.0)));
        }
        assert_eq!(l.sample(f32::NAN), rgba(g.sample(0.0)));
        assert_eq!(l.sample(5.0), rgba(g.sample(1.0)));
        assert_eq!(l.sample(-5.0), rgba(g.sample(0.0)));
    }

    #[test]
    fn single_stop_and_two_stop_gradients() {
        let one = Gradient::new(vec![GradientStop::new(0.4, Rgba::rgb(0.2, 0.3, 0.4))]).unwrap();
        let l = ColorLut::new(&one);
        assert!(max_err(&l, &one, 5000) <= 1e-6);
        let two = Gradient::two(Rgba::rgb(0.05, 0.2, 0.01), Rgba::rgb(0.9, 0.8, 0.7));
        let l = ColorLut::new(&two);
        assert!(max_err(&l, &two, 50_000) <= 1.0 / 1024.0);
        assert!(l.exact_cells() <= 2, "{}", l.exact_cells());
        assert_eq!(l.gradient(), &two);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]
        /// DoD: the LUT matches `Gradient::sample` within 1/1024 for any gradient.
        #[test]
        fn lut_matches_gradient_sample(
            stops in prop::collection::vec((0.0f32..=1.0, any::<[u8; 3]>(), 0.0f32..=1.0), 1..9),
        ) {
            let g = Gradient::new(
                stops
                    .iter()
                    .map(|(p, c, a)| {
                        let mut col = Rgba::from_srgb8([c[0], c[1], c[2], 255]);
                        col.a = *a;
                        GradientStop::new(*p, col)
                    })
                    .collect(),
            )
            .unwrap();
            let l = ColorLut::new(&g);
            let e = max_err(&l, &g, 20_000);
            prop_assert!(e <= 1.0 / 1024.0, "error {}", e);
        }
    }
}
