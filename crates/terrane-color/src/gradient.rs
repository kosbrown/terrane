//! Gradient with LUT, interpolated in Oklab. Owner: E8.
//!
//! A [`Gradient`] is a sorted list of stops (position 0..1, linear RGBA colour). Between two
//! stops the colour is interpolated in Oklab (alpha linearly) and converted back to linear RGB,
//! clamped to 0..1. [`GradientLut`] bakes a gradient into a table (1024 entries by default,
//! plan 3.17) for per-pixel lookups.

use serde::{Deserialize, Serialize};

use crate::error::{ColorError, Result};
use crate::oklab::{Oklab, Rgba};

/// Number of entries of the default LUT (plan 3.17 Palette Map).
pub const DEFAULT_LUT_SIZE: usize = 1024;

/// Number of Oklab samples of a gradient signature (plan 3.21 similarity).
pub const SIGNATURE_SAMPLES: usize = 8;

/// One stop of a gradient.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// Position, 0..1.
    pub pos: f32,
    /// Colour at this position (linear RGBA; written to files as hex when 8-bit exact).
    #[serde(with = "crate::palette::color_serde")]
    pub color: Rgba,
}

impl GradientStop {
    /// A stop at `pos` with `color`.
    pub const fn new(pos: f32, color: Rgba) -> Self {
        Self { pos, color }
    }
}

#[derive(Serialize, Deserialize)]
struct GradientRepr {
    stops: Vec<GradientStop>,
}

/// Colour ramp with at least one stop, sorted by position, interpolated in Oklab.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "GradientRepr", into = "GradientRepr")]
pub struct Gradient {
    stops: Vec<GradientStop>,
    labs: Vec<Oklab>,
}

impl PartialEq for Gradient {
    fn eq(&self, other: &Self) -> bool {
        self.stops == other.stops
    }
}

impl TryFrom<GradientRepr> for Gradient {
    type Error = ColorError;
    fn try_from(r: GradientRepr) -> Result<Self> {
        Gradient::new(r.stops)
    }
}

impl From<Gradient> for GradientRepr {
    fn from(g: Gradient) -> Self {
        GradientRepr { stops: g.stops }
    }
}

fn check_stop(s: &GradientStop) -> Result<()> {
    if !s.pos.is_finite() || !(0.0..=1.0).contains(&s.pos) {
        return Err(ColorError::Invalid(format!(
            "gradient stop position {} is not in 0..1",
            s.pos
        )));
    }
    if !s.color.is_finite() {
        return Err(ColorError::Invalid(
            "gradient stop colour is not finite".into(),
        ));
    }
    Ok(())
}

impl Gradient {
    /// Build from stops. Positions must be finite and in 0..1, colours finite; at least one
    /// stop. Stops are sorted by position (stable, so equal positions keep their order and make
    /// a hard edge).
    pub fn new(mut stops: Vec<GradientStop>) -> Result<Self> {
        if stops.is_empty() {
            return Err(ColorError::Empty(
                "a gradient needs at least one stop".into(),
            ));
        }
        for s in &stops {
            check_stop(s)?;
        }
        stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        let labs = stops.iter().map(|s| s.color.to_oklab()).collect();
        Ok(Self { stops, labs })
    }

    /// Stops spaced evenly from 0 to 1 (one colour gives a flat gradient).
    pub fn from_colors_even(colors: &[Rgba]) -> Result<Self> {
        let n = colors.len();
        let stops = colors
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                GradientStop::new(
                    if n > 1 {
                        i as f32 / (n - 1) as f32
                    } else {
                        0.0
                    },
                    c,
                )
            })
            .collect();
        Self::new(stops)
    }

    /// Two-stop gradient from `a` at 0 to `b` at 1.
    pub fn two(a: Rgba, b: Rgba) -> Self {
        let stops = vec![GradientStop::new(0.0, a), GradientStop::new(1.0, b)];
        let labs = stops.iter().map(|s| s.color.to_oklab()).collect();
        Self { stops, labs }
    }

    /// The stops, sorted by position.
    pub fn stops(&self) -> &[GradientStop] {
        &self.stops
    }

    /// Number of stops (at least 1).
    pub fn len(&self) -> usize {
        self.stops.len()
    }

    /// Always false: a gradient has at least one stop.
    pub fn is_empty(&self) -> bool {
        self.stops.is_empty()
    }

    /// Insert a stop; returns its index after sorting.
    pub fn insert(&mut self, stop: GradientStop) -> Result<usize> {
        check_stop(&stop)?;
        let i = self.stops.partition_point(|s| s.pos <= stop.pos);
        self.stops.insert(i, stop);
        self.labs.insert(i, stop.color.to_oklab());
        Ok(i)
    }

    /// Remove stop `i`. The last remaining stop cannot be removed.
    pub fn remove(&mut self, i: usize) -> Result<GradientStop> {
        if i >= self.stops.len() {
            return Err(ColorError::Invalid(format!("no gradient stop {i}")));
        }
        if self.stops.len() == 1 {
            return Err(ColorError::Invalid(
                "cannot remove the last gradient stop".into(),
            ));
        }
        self.labs.remove(i);
        Ok(self.stops.remove(i))
    }

    /// Replace stop `i` (moving it if its position changed); returns its new index.
    pub fn set(&mut self, i: usize, stop: GradientStop) -> Result<usize> {
        check_stop(&stop)?;
        if i >= self.stops.len() {
            return Err(ColorError::Invalid(format!("no gradient stop {i}")));
        }
        self.stops.remove(i);
        self.labs.remove(i);
        let j = self.stops.partition_point(|s| s.pos <= stop.pos);
        self.stops.insert(j, stop);
        self.labs.insert(j, stop.color.to_oklab());
        Ok(j)
    }

    /// The same gradient mirrored (position p becomes 1 - p).
    pub fn reversed(&self) -> Self {
        let stops: Vec<GradientStop> = self
            .stops
            .iter()
            .rev()
            .map(|s| GradientStop::new(1.0 - s.pos, s.color))
            .collect();
        let labs = self.labs.iter().rev().copied().collect();
        Self { stops, labs }
    }

    fn segment(&self, t: f32) -> (usize, usize, f32) {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let n = self.stops.len();
        // first stop with pos > t
        let j = self.stops.partition_point(|s| s.pos <= t);
        if j == 0 {
            return (0, 0, 0.0);
        }
        if j == n {
            return (n - 1, n - 1, 0.0);
        }
        let (p0, p1) = (self.stops[j - 1].pos, self.stops[j].pos);
        let u = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
        (j - 1, j, u)
    }

    /// Colour at `t` (clamped to 0..1, NaN is 0) in Oklab, before conversion.
    pub fn sample_oklab(&self, t: f32) -> Oklab {
        let (i, j, u) = self.segment(t);
        self.labs[i].lerp(self.labs[j], u)
    }

    /// Colour at `t` (clamped to 0..1, NaN is 0): Oklab interpolation, alpha linear, result
    /// clamped to 0..1 linear RGB.
    pub fn sample(&self, t: f32) -> Rgba {
        let (i, j, u) = self.segment(t);
        let lab = self.labs[i].lerp(self.labs[j], u);
        let a = self.stops[i].color.a + (self.stops[j].color.a - self.stops[i].color.a) * u;
        Rgba::from_oklab(lab, a).clamped()
    }

    /// Bake into a LUT of `size` entries (at least 2).
    pub fn lut(&self, size: usize) -> GradientLut {
        GradientLut::new(self, size)
    }

    /// Eight Oklab samples at `(i + 0.5) / 8`, the similarity signature of plan 3.21.
    pub fn signature(&self) -> [Oklab; SIGNATURE_SAMPLES] {
        std::array::from_fn(|i| {
            self.sample(((i as f32) + 0.5) / SIGNATURE_SAMPLES as f32)
                .to_oklab()
        })
    }
}

/// A gradient baked into a table of linear RGBA values; entry `i` is the colour at
/// `i / (len - 1)`. [`GradientLut::sample`] interpolates linearly between entries.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientLut {
    entries: Vec<Rgba>,
}

impl GradientLut {
    /// Bake `g` into `size` entries (sizes below 2 become 2).
    pub fn new(g: &Gradient, size: usize) -> Self {
        let n = size.max(2);
        let entries = (0..n)
            .map(|i| g.sample(i as f32 / (n - 1) as f32))
            .collect();
        Self { entries }
    }

    /// The table.
    pub fn entries(&self) -> &[Rgba] {
        &self.entries
    }

    /// Number of entries (at least 2).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Always false.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Colour at `t` (clamped to 0..1, NaN is 0), linear interpolation between entries.
    pub fn sample(&self, t: f32) -> Rgba {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let last = self.entries.len() - 1;
        let x = t * last as f32;
        let i = (x.floor() as usize).min(last);
        if i == last {
            return self.entries[last];
        }
        self.entries[i].lerp(self.entries[i + 1], x - i as f32)
    }

    /// Nearest entry (no interpolation), for the cheapest lookups.
    pub fn sample_nearest(&self, t: f32) -> Rgba {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let last = self.entries.len() - 1;
        self.entries[((t * last as f32).round() as usize).min(last)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn hex(s: &str) -> Rgba {
        Rgba::from_hex(s).expect("hex")
    }

    fn max_diff(a: Rgba, b: Rgba) -> f32 {
        [
            (a.r - b.r).abs(),
            (a.g - b.g).abs(),
            (a.b - b.b).abs(),
            (a.a - b.a).abs(),
        ]
        .into_iter()
        .fold(0.0, f32::max)
    }

    #[test]
    fn construction_validates_and_sorts() {
        assert!(Gradient::new(vec![]).is_err());
        assert!(Gradient::new(vec![GradientStop::new(1.5, Rgba::BLACK)]).is_err());
        assert!(Gradient::new(vec![GradientStop::new(f32::NAN, Rgba::BLACK)]).is_err());
        assert!(
            Gradient::new(vec![GradientStop::new(
                0.5,
                Rgba::new(f32::NAN, 0.0, 0.0, 1.0)
            )])
            .is_err()
        );
        let g = Gradient::new(vec![
            GradientStop::new(1.0, Rgba::WHITE),
            GradientStop::new(0.0, Rgba::BLACK),
        ])
        .expect("ok");
        assert_eq!(g.stops()[0].color, Rgba::BLACK);
        assert_eq!(g.len(), 2);
        assert!(!g.is_empty());
        assert_eq!(g, Gradient::two(Rgba::BLACK, Rgba::WHITE));
    }

    #[test]
    fn sample_endpoints_stops_and_midpoint_in_oklab() {
        let a = hex("#204060");
        let b = hex("#e0c080");
        let g = Gradient::two(a, b);
        assert!(max_diff(g.sample(0.0), a) < 1e-5);
        assert!(max_diff(g.sample(1.0), b) < 1e-5);
        assert!(max_diff(g.sample(-3.0), a) < 1e-5);
        assert!(max_diff(g.sample(f32::NAN), a) < 1e-5);
        let mid = g.sample(0.5).to_oklab();
        let want = a.to_oklab().lerp(b.to_oklab(), 0.5);
        assert!(mid.distance(want) < 1e-5);
        // flat gradient
        let f = Gradient::from_colors_even(&[a]).expect("ok");
        assert!(max_diff(f.sample(0.7), a) < 1e-5);
        let lab = g.sample_oklab(0.25);
        assert!(max_diff(Rgba::from_oklab(lab, 1.0).clamped(), g.sample(0.25)) < 1e-5);
    }

    #[test]
    fn hard_edge_and_alpha() {
        let g = Gradient::new(vec![
            GradientStop::new(0.0, Rgba::BLACK),
            GradientStop::new(0.5, Rgba::BLACK),
            GradientStop::new(0.5, Rgba::WHITE),
            GradientStop::new(1.0, Rgba::new(1.0, 1.0, 1.0, 0.0)),
        ])
        .expect("ok");
        assert_eq!(g.sample(0.49).r, 0.0);
        assert!(g.sample(0.5).r > 0.999);
        assert!((g.sample(0.75).a - 0.5).abs() < 1e-6);
    }

    #[test]
    fn edit_stops() {
        let mut g = Gradient::two(Rgba::BLACK, Rgba::WHITE);
        let i = g
            .insert(GradientStop::new(0.5, hex("#ff0000")))
            .expect("ok");
        assert_eq!(i, 1);
        assert!(g.insert(GradientStop::new(2.0, Rgba::BLACK)).is_err());
        let j = g
            .set(1, GradientStop::new(1.0, hex("#00ff00")))
            .expect("ok");
        assert_eq!(j, 2);
        assert!(g.set(9, GradientStop::new(0.0, Rgba::BLACK)).is_err());
        assert!(max_diff(g.sample(1.0), hex("#00ff00")) < 1e-5);
        let r = g.remove(0).expect("ok");
        assert_eq!(r.color, Rgba::BLACK);
        assert!(g.remove(5).is_err());
        g.remove(0).expect("ok");
        assert!(g.remove(0).is_err());
        // labs stay in step with stops
        assert_eq!(
            g.sample(0.3),
            Gradient::new(g.stops().to_vec()).expect("ok").sample(0.3)
        );
    }

    #[test]
    fn reversed_mirrors() {
        let g = Gradient::from_colors_even(&[hex("#102030"), hex("#808000"), hex("#f0e0d0")])
            .expect("ok");
        let r = g.reversed();
        for k in 0..=20 {
            let t = k as f32 / 20.0;
            assert!(max_diff(g.sample(t), r.sample(1.0 - t)) < 1e-5);
        }
    }

    #[test]
    fn lut_matches_sample_within_1_over_1024() {
        let g = Gradient::from_colors_even(&[
            hex("#0b1d3a"),
            hex("#2f6fd0"),
            hex("#58c27d"),
            hex("#e5a73b"),
            hex("#f0685f"),
            hex("#ffffff"),
        ])
        .expect("ok");
        let lut = g.lut(DEFAULT_LUT_SIZE);
        assert_eq!(lut.len(), 1024);
        assert!(!lut.is_empty());
        assert_eq!(lut.entries()[0], g.sample(0.0));
        // exact at the entries
        for i in 0..1024 {
            let t = i as f32 / 1023.0;
            assert!(max_diff(lut.sample(t), g.sample(t)) <= 1e-6);
        }
        // between entries: within 1/1024 inside a segment; a cell that holds a stop of a
        // steep gradient can be off by up to |slope change| / (4 * 1023) (measured 1.2/1024 here)
        let mut worst = 0.0f32;
        for k in 0..=10_000 {
            let t = k as f32 / 10_000.0;
            let d = max_diff(lut.sample(t), g.sample(t));
            let near_stop = g.stops().iter().any(|s| (s.pos - t).abs() <= 1.0 / 1023.0);
            assert!(
                d <= if near_stop { 2.0 } else { 1.0 } / 1024.0,
                "t={t} d={d}"
            );
            worst = worst.max(d);
            assert!(max_diff(lut.sample_nearest(t), g.sample(t)) <= 4.0 / 1024.0);
        }
        assert!(worst > 0.0);
        assert_eq!(g.lut(0).len(), 2);
        assert_eq!(lut.sample(f32::NAN), lut.entries()[0]);
    }

    #[test]
    fn signature_has_eight_samples() {
        let g = Gradient::two(Rgba::BLACK, Rgba::WHITE);
        let s = g.signature();
        assert_eq!(s.len(), 8);
        assert!(s.windows(2).all(|w| w[0].l < w[1].l));
    }

    #[test]
    fn serde_round_trip() {
        let g = Gradient::from_colors_even(&[hex("#102030"), Rgba::new(0.123, 0.5, 0.9, 0.25)])
            .expect("ok");
        let s = serde_json::to_string(&g).expect("ser");
        assert!(s.contains("#102030"));
        let back: Gradient = serde_json::from_str(&s).expect("de");
        assert_eq!(back, g);
        assert!(serde_json::from_str::<Gradient>(r##"{"stops":[]}"##).is_err());
        assert!(
            serde_json::from_str::<Gradient>(r##"{"stops":[{"pos":3,"color":"#000"}]}"##).is_err()
        );
    }

    proptest! {
        #[test]
        fn sample_is_in_range(cols in proptest::collection::vec((0u8..=255, 0u8..=255, 0u8..=255), 1..6), t in -1.0f32..2.0) {
            let colors: Vec<Rgba> = cols.iter().map(|&(r, g, b)| Rgba::from_srgb8([r, g, b, 255])).collect();
            let g = Gradient::from_colors_even(&colors).expect("ok");
            let c = g.sample(t);
            prop_assert!([c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v)));
            let l = g.lut(DEFAULT_LUT_SIZE);
            // 1/1024 inside segments; next to a stop the kink bound is |slope change| / (4 * 1023),
            // at most about 8/1024 for black-white steps 0.2 apart
            let near_stop = g.stops().iter().any(|s| (s.pos - t.clamp(0.0, 1.0)).abs() <= 1.0 / 1023.0);
            let tol = if near_stop { 8.0 / 1024.0 } else { 1.0 / 1024.0 };
            prop_assert!(max_diff(l.sample(t), c) <= tol);
        }
    }
}
