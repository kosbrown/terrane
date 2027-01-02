//! `color.lava_tint`: colors lava in one pass. Pointwise, maskable.
//!
//! Per pixel with lava `m > 0` (a 0..1 mask) and heat `h` (0..1; [`HEAT_WITHOUT_INPUT`] when
//! the Heat input is not connected):
//!
//! 1. Glow moves the heat: `t = clamp(h + 2 glow - 1)`. At 0.5 the heat map is used as it is,
//!    at 0 everything is cold, at 1 everything is molten.
//! 2. The glow color follows a ramp like that of a hot body, `ramp(t) = hot * t^e` with a
//!    larger exponent for shorter wavelengths ([`RAMP_EXP`]): dark red, orange, then the hot
//!    color.
//! 3. Smooth lava is `cool (1 - t) + ramp(t)`. Cracked lava is a dark crust of plates (cells of
//!    a Voronoi diagram, bent by a little noise) with a glowing core and a dark red rim along
//!    the plate edges. The cracks get wider and brighter with `t`; near `t = 1` they
//!    close over the plates and the surface is open melt. Hot plates get finer cracks inside.
//!    A soft noise makes patches of hotter and cooler lava. Cracks blends from smooth to
//!    cracked.
//! 4. `out = lerp(base, lava, m)`. Pixels without lava keep their color bit for bit; alpha is
//!    kept.
//! 5. With the Steam input, white steam lies on top: `out = lerp(out, STEAM, STEAM_COVER v)` for
//!    a steam mask `v`, also where there is no lava. Steam over water needs a base color that
//!    has the water.
//!
//! The pattern is locked to the world in fixed-point positions, so tiles equal the whole. A
//! crack thinner than a pixel is drawn about one pixel wide and fainter; when the plates are only
//! two to four pixels large the pattern fades to its mean ([`mean_cover`]), so small and large builds
//! agree.

use crate::common::{input_on, number, opt_input_on, ratio, unit01};
use std::sync::atomic::Ordering;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::cellular::edge_distance2_many;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{Freq, Grid, NoiseKey, WPos};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// The heat of lava when the Heat input is not connected.
pub const HEAT_WITHOUT_INPUT: f32 = 0.5;
/// Exponents of the glow ramp for red, green and blue.
pub const RAMP_EXP: [f32; 3] = [1.3, 3.2, 5.5];
/// The color of steam, linear RGB.
pub const STEAM: [f32; 3] = [0.80, 0.82, 0.84];
/// The share of the color that thick steam covers.
pub const STEAM_COVER: f32 = 0.9;
/// Period of the fine cracks as a share of Crust Scale.
const FINE: f32 = 0.31;
/// Pixel sizes (in plate sizes) from which the lines start to fade to their mean and at which
/// only the mean is left.
const FADE_PX: (f32, f32) = (0.25, 0.5);
/// Randomness of the plate centers.
const JITTER: f32 = 0.95;
const SALT_PLATE: u32 = 0x1A7A_0001;
const SALT_FINE: u32 = 0x1A7A_0002;
const SALT_WARP: u32 = 0x1A7A_0003;

static PARAMS: &[ParamSpec] = &[
    ratio("glow", "Glow", 0.5)
        .help("How much of the lava is hot. 0 is cold rock, 1 is all molten.")
        .mutation(0.2),
    ParamSpec::new(
        "hot_color",
        "Hot Color",
        ParamKind::Color {
            default: [1.0, 0.52, 0.06, 1.0],
        },
    )
    .group("Colors")
    .help("The color of the hottest lava. Cooler lava turns orange, then dark red."),
    ParamSpec::new(
        "cool_color",
        "Cool Color",
        ParamKind::Color {
            default: [0.017, 0.015, 0.015, 1.0],
        },
    )
    .group("Colors")
    .help("The color of the cold crust. The default is dark basalt."),
    ratio("cracks", "Cracks", 1.0)
        .group("Crust")
        .help("Glowing cracks in a dark crust. 0 gives a smooth glow with no crust.")
        .mutation(0.2),
    number(
        "crust_scale",
        "Crust Scale",
        (1.0, 5000.0),
        (10.0, 500.0),
        120.0,
        Unit::Metres,
    )
    .group("Crust")
    .visible_when(Cond::Greater {
        param: "cracks",
        value: 0.0,
    })
    .help("The size of the crust plates between the cracks.")
    .mutation(0.2),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Colors lava over a color map. Hot lava glows from dark red to orange and yellow. \
           Cooler lava has a dark crust with glowing cracks. Connect Lava and Heat of Lava Flow.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("color", "Color", PortKind::Color),
        InputSpec::new("lava", "Lava", PortKind::Mask),
        InputSpec::new("heat", "Heat", PortKind::Mask).optional(),
        InputSpec::new("steam", "Steam", PortKind::Mask).optional(),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("color", "color")),
    cost: NodeCost {
        ns_per_px: 550.0, // measured with lava on every pixel; pixels without lava are nearly free
        mem_layers: 1,
    },
    ..NodeSpec::new("color.lava_tint", "Lava Tint", "color")
};

/// The part of the plane closer than `x` (in plate sizes) to a plate edge. A fit to the edge
/// distance of the plates (test `mean_cover_matches_the_pattern`).
#[inline]
pub fn mean_cover(x: f32) -> f32 {
    let x = x.max(0.0);
    1.0 - fmath::exp(-x * (3.9 + 6.9 * x))
}

/// How one crack pattern looks on pixels of a given size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lines {
    /// Pixel size in plate sizes.
    px: f32,
    /// 0: draw the lines, 1: draw their mean.
    fade: f32,
}

impl Lines {
    fn new(px: f32, scale: f32) -> Self {
        let px = px / scale;
        Self {
            px,
            fade: fmath::smoothstep(FADE_PX.0, FADE_PX.1, px),
        }
    }

    /// Cover (0..1) of a line at edge distance `d`: 1 up to `a`, then falling to 0 over `w`
    /// (all in plate sizes). The fall is softened by the pixel size; when that would widen the
    /// line, it gets fainter instead.
    #[inline]
    fn cover(&self, d: f32, a: f32, w: f32) -> f32 {
        let half = a + 0.5 * w;
        if self.fade >= 1.0 {
            return mean_cover(half);
        }
        let soft = (w * w + self.px * self.px).sqrt();
        let from = half - 0.5 * soft;
        if from >= 0.0 && self.fade <= 0.0 {
            return 1.0 - fmath::smoothstep(from, from + soft, d);
        }
        let mean = mean_cover(half);
        let v = if from >= 0.0 {
            1.0 - fmath::smoothstep(from, from + soft, d)
        } else {
            mean / mean_cover(0.5 * soft).max(1e-6) * (1.0 - fmath::smoothstep(0.0, soft, d))
        };
        v + (mean - v) * self.fade
    }
}

/// The settings of a Lava Tint node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LavaSettings {
    pub glow: f32,
    /// Linear RGB.
    pub hot: [f32; 3],
    /// Linear RGB.
    pub cool: [f32; 3],
    pub cracks: f32,
    /// Plate size in metres.
    pub scale: f32,
}

impl LavaSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let rgb = |c: [f32; 4]| [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)];
        Ok(Self {
            glow: p.float32("glow")?.clamp(0.0, 1.0),
            hot: rgb(p.color("hot_color")?),
            cool: rgb(p.color("cool_color")?),
            cracks: p.float32("cracks")?.clamp(0.0, 1.0),
            scale: p.float32("crust_scale")?.max(1.0),
        })
    }

    /// The heat after Glow, 0..1.
    #[inline]
    pub fn temperature(&self, heat: f32) -> f32 {
        unit01(unit01(heat) + (2.0 * self.glow - 1.0))
    }

    /// The glow color at temperature `t` (0..1).
    pub fn ramp(&self, t: f32) -> [f32; 3] {
        let l = fmath::ln(t.max(1e-6));
        let mut c = [0.0; 3];
        for k in 0..3 {
            c[k] = self.hot[k] * fmath::exp(RAMP_EXP[k] * l);
        }
        c
    }

    /// Lava without a crust.
    #[inline]
    fn smooth(&self, t: f32, ramp: &Ramp) -> [f32; 3] {
        let r = ramp.at(t);
        let mut c = [0.0; 3];
        for k in 0..3 {
            c[k] = self.cool[k] * (1.0 - t) + r[k];
        }
        c
    }

    /// Strength of the fine cracks at temperature `t`.
    #[inline]
    fn fine_share(t: f32) -> f32 {
        0.6 * fmath::smoothstep(0.35, 0.8, t)
    }

    /// Lava with a crust: `d` and `df` are the edge distances of the plates and of the fine
    /// cracks (in their own plate sizes), `tone` the brightness of the crust.
    fn cracked(
        &self,
        t: f32,
        (d, df): (f32, f32),
        tone: f32,
        l: &[Lines; 2],
        ramp: &Ramp,
    ) -> [f32; 3] {
        let seen = fmath::smoothstep(0.02, 0.35, t);
        let mut out = self.cool;
        for v in &mut out {
            *v *= tone;
        }
        if seen <= 0.0 {
            return out;
        }
        let open = fmath::smoothstep(0.65, 1.0, t);
        let (a, w) = (0.85 * open, 0.05 + 0.13 * t);
        let rim = seen * l[0].cover(d, a, 2.3 * w);
        let core = seen * l[0].cover(d, a, w);
        let hot = ramp.at(0.35 + 0.65 * t);
        let red = ramp.at(0.12 + 0.4 * t);
        let f = Self::fine_share(t);
        let fine = if f > 0.0 {
            f * l[1].cover(df, 0.0, 0.05 + 0.12 * t)
        } else {
            0.0
        };
        let glow = ramp.at(0.25 + 0.5 * t);
        for k in 0..3 {
            let mut v = out[k];
            v += (red[k] - v) * rim;
            v += (glow[k] - v) * fine;
            out[k] = v + (hot[k] - v) * core;
        }
        out
    }
}

/// [`LavaSettings::ramp`] as a table (speed only).
struct Ramp([[f32; 3]; Ramp::N + 1]);

impl Ramp {
    const N: usize = 512;

    fn new(s: &LavaSettings) -> Self {
        Self(std::array::from_fn(|i| s.ramp(i as f32 / Self::N as f32)))
    }

    /// The glow color at `t` in 0..1, linear between the entries.
    #[inline]
    fn at(&self, t: f32) -> [f32; 3] {
        let x = t * Self::N as f32;
        let i = (x as usize).min(Self::N - 1);
        let f = x - i as f32;
        let (a, b) = (self.0[i], self.0[i + 1]);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
    }
}

/// The crust pattern on a pixel grid.
struct Pattern {
    plate: (NoiseKey, Freq),
    fine: (NoiseKey, Freq),
    warp: [FbmPlan; 2],
    /// Metres.
    bend: f32,
    lines: [Lines; 2],
}

/// The pattern along a row of pixels.
#[derive(Default)]
struct RowPattern {
    at: Vec<WPos>,
    d: Vec<f32>,
    df: Vec<f32>,
    n: [Vec<f32>; 2],
}

impl Pattern {
    fn new(s: &LavaSettings, seed: u64, px: f32) -> Result<Self, NodeError> {
        let warp = |k: u32| {
            Fbm::new(
                NoiseKey::new(seed, SALT_WARP + k),
                Basis::Gradient,
                FbmMode::Standard,
                1.2 * s.scale,
                2,
                2.0,
                0.5,
            )?
            .plan()
        };
        Ok(Self {
            plate: (
                NoiseKey::new(seed, SALT_PLATE),
                Freq::from_period_m(s.scale)?,
            ),
            fine: (
                NoiseKey::new(seed, SALT_FINE),
                Freq::from_period_m(FINE * s.scale)?,
            ),
            warp: [warp(0)?, warp(1)?],
            bend: 0.35 * s.scale,
            lines: [Lines::new(px, s.scale), Lines::new(px, FINE * s.scale)],
        })
    }

    /// Fills `row` for the pixel centers in `row.at` (moves them). `heat` is the temperature of
    /// each pixel; the patches change it in place. Lines that are faded to their mean, and fine
    /// cracks that no pixel of the row shows, are not computed.
    fn fill(&self, row: &mut RowPattern, heat: &mut [f32]) {
        let n = row.at.len();
        for v in [&mut row.d, &mut row.df] {
            v.clear();
            v.resize(n, 0.0);
        }
        for (v, plan) in row.n.iter_mut().zip(&self.warp) {
            v.clear();
            v.resize(n, 0.0);
            plan.eval_many(&row.at, v);
        }
        for (t, n) in heat.iter_mut().zip(&row.n[1]) {
            *t = patchy(*t, n * (1.0 - self.lines[0].fade));
        }
        // after the patches: they can lift lava over the start of the fine cracks
        let fine = heat.iter().any(|t| LavaSettings::fine_share(*t) > 0.0);
        for (i, w) in row.at.iter_mut().enumerate() {
            *w = w.displaced([self.bend * row.n[0][i], self.bend * row.n[1][i]]);
        }
        if self.lines[0].fade < 1.0 {
            edge_distance2_many(self.plate.0, self.plate.1, JITTER, &row.at, &mut row.d);
        }
        if fine && self.lines[1].fade < 1.0 {
            edge_distance2_many(self.fine.0, self.fine.1, JITTER, &row.at, &mut row.df);
        }
    }
}

/// The temperature `t` with patches: the noise `n` makes some places cooler and some hotter, most
/// in half-hot lava. Cold lava stays cold.
#[inline]
fn patchy(t: f32, n: f32) -> f32 {
    unit01(t + 0.9 * n * t * (1.25 - t))
}

/// The Lava Tint node.
pub struct LavaTint;

impl Node for LavaTint {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = LavaSettings::from_params(ctx.p())?;
        let mut out = input_on(ctx, "color", &r)?.into_owned();
        if out.channels != 4 {
            return Err(NodeError::Contract(
                "lava_tint: `color` is not a color field".into(),
            ));
        }
        let lava = input_on(ctx, "lava", &r)?;
        let heat = opt_input_on(ctx, "heat", &r)?;
        let (ms, mc) = (lava.data(), lava.channels as usize);
        let steam = opt_input_on(ctx, "steam", &r)?;
        let steam = steam.as_ref().map(|f| (f.data(), f.channels as usize));
        let hs = heat.as_ref().map(|f| (f.data(), f.channels as usize));
        let grid = Grid::from_region(&r)?;
        let pattern = if s.cracks > 0.0 {
            Some(Pattern::new(&s, ctx.seed(), r.px as f32)?)
        } else {
            None
        };
        let ramp = Ramp::new(&s);
        let cancel = ctx.cancel_handle();
        let w = r.w as usize;
        par::for_rows_mut(&mut out, |rows, band| {
            // The pixels with lava of one row: index, cover, temperature.
            let mut hit: Vec<(usize, f32, f32)> = Vec::with_capacity(w);
            let mut row = RowPattern::default();
            let mut patched: Vec<f32> = Vec::with_capacity(w);
            for (y, line) in rows.zip(band.chunks_exact_mut(w.max(1) * 4)) {
                if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return;
                }
                let start = y as usize * w;
                let steam_over = |line: &mut [f32]| {
                    let Some((v, c)) = steam else { return };
                    let row = v[start * c..].iter().step_by(c);
                    for (px, v) in line.chunks_exact_mut(4).zip(row) {
                        let v = STEAM_COVER * unit01(*v);
                        if v > 0.0 {
                            for (p, s) in px.iter_mut().zip(STEAM) {
                                *p += (s - *p) * v;
                            }
                        }
                    }
                };
                hit.clear();
                for x in 0..w {
                    let m = unit01(ms[(start + x) * mc]);
                    if m > 0.0 {
                        let h = hs.map_or(HEAT_WITHOUT_INPUT, |(v, c)| v[(start + x) * c]);
                        hit.push((x, m, s.temperature(h)));
                    }
                }
                if hit.is_empty() {
                    steam_over(line);
                    continue;
                }
                if let Some(p) = &pattern {
                    row.at.clear();
                    let wy = grid.center_of(grid.iy0 + y as i64);
                    row.at.extend(
                        hit.iter()
                            .map(|h| WPos::new(grid.center_of(grid.ix0 + h.0 as i64), wy)),
                    );
                    patched.clear();
                    patched.extend(hit.iter().map(|h| h.2));
                    p.fill(&mut row, &mut patched);
                }
                for (i, &(x, m, t)) in hit.iter().enumerate() {
                    let mut c = if s.cracks < 1.0 {
                        s.smooth(t, &ramp)
                    } else {
                        [0.0; 3]
                    };
                    if let Some(p) = &pattern {
                        let tone = 1.0 + 0.6 * row.n[0][i];
                        let k = s.cracked(patched[i], (row.d[i], row.df[i]), tone, &p.lines, &ramp);
                        for (c, k) in c.iter_mut().zip(k) {
                            *c = k * s.cracks + *c * (1.0 - s.cracks);
                        }
                    }
                    for (v, c) in line[x * 4..x * 4 + 3].iter_mut().zip(c) {
                        *v += (c - *v) * m;
                    }
                }
                steam_over(line);
            }
        });
        ctx.cancelled()?;
        ctx.set("color", out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // Two cell patterns and two noises per lava pixel: about 550 ns.
            max_ns_per_px: Some(if cfg!(debug_assertions) {
                10_000.0
            } else {
                2000.0
            }),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn settings() -> LavaSettings {
        LavaSettings::from_params(&Params::defaults(PARAMS)).unwrap()
    }

    fn float(id: &str, v: f64) -> Params {
        Params::defaults(PARAMS).with(id, ParamValue::Float(v))
    }

    /// Lava 1 and heat `heat` everywhere on grey ground.
    fn run(p: &Params, r: Region, heat: Option<f32>) -> Field {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("color", Field::filled(FieldKind::Color, r, 0.25))
            .input("lava", Field::filled(FieldKind::Mask, r, 1.0));
        if let Some(h) = heat {
            b = b.input("heat", Field::filled(FieldKind::Mask, r, h));
        }
        b.run(&LavaTint).unwrap();
        b.output_field("color").unwrap().as_ref().clone()
    }

    fn mean(f: &Field, c: usize) -> f32 {
        let v: Vec<f32> = f.data().iter().skip(c).step_by(4).copied().collect();
        v.iter().sum::<f32>() / v.len() as f32
    }

    #[test]
    fn ramp_goes_from_dark_red_to_the_hot_color() {
        let s = settings();
        assert!(s.ramp(0.0).iter().all(|v| *v < 1e-6));
        assert_eq!(s.ramp(1.0), s.hot);
        let mut last = s.ramp(0.05);
        for i in 2..=20 {
            let c = s.ramp(i as f32 / 20.0);
            assert!(c[0] > c[1] && c[1] > c[2]);
            assert!((0..3).all(|k| c[k] > last[k]));
            // hotter is less red
            assert!(c[1] / c[0] > last[1] / last[0]);
            last = c;
        }
    }

    #[test]
    fn glow_moves_the_heat() {
        let s = settings();
        assert_eq!(s.temperature(0.3), 0.3);
        assert_eq!(s.temperature(f32::NAN), 0.0);
        let cold = LavaSettings { glow: 0.0, ..s };
        let hot = LavaSettings { glow: 1.0, ..s };
        assert_eq!(cold.temperature(1.0), 0.0);
        assert_eq!(hot.temperature(0.0), 1.0);
        // cold lava is the cool color, molten lava the hot color
        assert_eq!(cold.smooth(0.0, &Ramp::new(&cold)), {
            let r = s.ramp(0.0);
            [s.cool[0] + r[0], s.cool[1] + r[1], s.cool[2] + r[2]]
        });
        assert_eq!(hot.smooth(1.0, &Ramp::new(&hot)), s.hot);
        let r = Region::on_grid(4.0, 0, 0, 128, 128);
        let mean_at = |g: f64| mean(&run(&float("glow", g), r, Some(0.5)), 0);
        assert!(mean_at(0.0) < 0.03);
        assert!(mean_at(0.0) < mean_at(0.4) && mean_at(0.4) < mean_at(0.8));
        assert!(mean_at(1.0) > 0.9);
    }

    #[test]
    fn dry_pixels_and_alpha_are_kept() {
        let r = Region::on_grid(4.0, -3, 7, 6, 1);
        let base = Field::from_fn(FieldKind::Color, r, |x, _, c| {
            if c == 3 { 0.7 } else { 0.1 * x as f32 + 0.03 }
        });
        let lava = [0.0, -1.0, f32::NAN, 0.5, 1.0, 9.0];
        let lava = Field::from_fn(FieldKind::Mask, r, |x, _, _| lava[x as usize]);
        let p = float("glow", 1.0).with("cracks", ParamValue::Float(0.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("color", base.clone())
            .input("lava", lava);
        b.run(&LavaTint).unwrap();
        let o = b.output_field("color").unwrap();
        assert_eq!(&o.data()[..12], &base.data()[..12]);
        for x in 0..6 {
            assert_eq!(o.get(x, 0, 3).unwrap(), 0.7);
        }
        let s = settings();
        for k in 0..3 {
            // half cover is half way; full cover is molten lava
            let g = base.get(3, 0, k).unwrap();
            let full = o.get(4, 0, k).unwrap();
            assert!((full - s.hot[k as usize]).abs() < 0.02, "{k}: {full}");
            assert!((o.get(3, 0, k).unwrap() - 0.5 * (g + full)).abs() < 0.02);
        }
    }

    #[test]
    fn crust_is_dark_with_bright_cracks() {
        let r = Region::on_grid(2.0, 0, 0, 512, 256);
        let f = run(&float("cracks", 1.0), r, Some(0.45));
        let lum: Vec<f32> = f
            .data()
            .chunks_exact(4)
            .map(|p| crate::common::luminance(p[0], p[1], p[2]))
            .collect();
        let share = |t: &dyn Fn(f32) -> bool| {
            lum.iter().filter(|v| t(**v)).count() as f32 / lum.len() as f32
        };
        let (dark, bright) = (share(&|v| v < 0.04), share(&|v| v > 0.15));
        assert!(dark > 0.35, "dark {dark}");
        assert!((0.04..0.35).contains(&bright), "bright {bright}");
        // Cracks 0: one even color
        let f = run(&float("cracks", 0.0), r, Some(0.45));
        assert!(f.data().chunks_exact(4).all(|p| p == &f.data()[..4]));
        // hotter lava is brighter
        let m = |h: f32| mean(&run(&float("cracks", 1.0), r, Some(h)), 0);
        assert!(m(0.1) < m(0.4) && m(0.4) < m(0.7) && m(0.7) < m(1.0));
    }

    #[test]
    fn heat_is_optional() {
        let r = Region::on_grid(4.0, 0, 0, 64, 64);
        let p = Params::defaults(PARAMS);
        let a = run(&p, r, None);
        let b = run(&p, r, Some(HEAT_WITHOUT_INPUT));
        assert_eq!(a.data(), b.data());
    }

    /// Steam lies on the base where there is no lava, and on the lava. Zero steam changes nothing.
    #[test]
    fn steam_lies_on_water_and_on_lava() {
        let r = Region::on_grid(4.0, 0, 0, 6, 1);
        let run = |steam: Option<[f32; 6]>| {
            let lava = Field::from_fn(FieldKind::Mask, r, |x, _, _| f32::from(u8::from(x > 2)));
            let mut b = MemBackend::new(&SPEC, r)
                .input("color", Field::filled(FieldKind::Color, r, 0.1))
                .input("lava", lava);
            if let Some(s) = steam {
                let f = Field::from_fn(FieldKind::Mask, r, |x, _, _| s[x as usize]);
                b = b.input("steam", f);
            }
            b.run(&LavaTint).unwrap();
            b.output_field("color").unwrap().as_ref().clone()
        };
        let none = run(None);
        let some = run(Some([0.0, 0.5, 1.0, f32::NAN, 0.5, 1.0]));
        assert!(none.bits_eq(&run(Some([0.0; 6]))));
        for x in 0..6 {
            assert_eq!(some.get(x, 0, 3), none.get(x, 0, 3), "alpha is kept");
            for k in 0..3 {
                let (a, b) = (none.get(x, 0, k).unwrap(), some.get(x, 0, k).unwrap());
                let v = STEAM_COVER * [0.0, 0.5, 1.0, 0.0, 0.5, 1.0][x as usize];
                assert!((b - (a + (STEAM[k as usize] - a) * v)).abs() < 1e-6);
            }
        }
    }

    /// The pattern is locked to the world: a tile has the bits of the whole.
    #[test]
    fn tiles_equal_the_whole() {
        let p = Params::defaults(PARAMS);
        let whole = run(&p, Region::on_grid(8.0, -64, -64, 128, 128), Some(0.7));
        let tr = Region::on_grid(8.0, -10, 5, 40, 33);
        let tile = run(&p, tr, Some(0.7));
        assert_eq!(whole.crop(&tr).unwrap().data(), tile.data());
    }

    /// Hot lava in the same row does not change the color of cool lava.
    #[test]
    fn cool_lava_does_not_depend_on_the_other_lava_of_the_row() {
        let p = Params::defaults(PARAMS);
        let (whole, tile) = (
            Region::on_grid(8.0, 0, 0, 256, 64),
            Region::on_grid(8.0, 0, 0, 128, 64),
        );
        for heat in [0.2, 0.3, 0.34, 0.36] {
            let color = |r: Region| {
                // hot from column 128 on
                let hot = Field::from_fn(
                    FieldKind::Mask,
                    r,
                    |x, _, _| if x < 128 { heat } else { 0.9 },
                );
                let mut b = MemBackend::new(&SPEC, r)
                    .with_params(&p)
                    .unwrap()
                    .input("color", Field::filled(FieldKind::Color, r, 0.25))
                    .input("lava", Field::filled(FieldKind::Mask, r, 1.0))
                    .input("heat", hot);
                b.run(&LavaTint).unwrap();
                b.output_field("color").unwrap().as_ref().clone()
            };
            let (a, b) = (color(whole).crop(&tile).unwrap(), color(tile));
            assert!(a.bits_eq(&b), "heat {heat}");
        }
    }

    #[test]
    fn mean_cover_matches_the_pattern() {
        let s = settings();
        let p = Pattern::new(&s, 3, 2.0).unwrap();
        let mut row = RowPattern::default();
        let mut all = Vec::new();
        for y in 0..200 {
            row.at = (0..200)
                .map(|x| WPos::from_metres(x * 17, y * 17))
                .collect();
            p.fill(&mut row, &mut []);
            all.extend_from_slice(&row.d);
        }
        for i in 1..=12 {
            let x = i as f32 * 0.05;
            let got = all.iter().filter(|d| **d < x).count() as f32 / all.len() as f32;
            assert!((got - mean_cover(x)).abs() < 0.03, "{x}: {got}");
        }
    }

    /// Small pixels and large pixels agree on the mean color.
    #[test]
    fn mean_color_does_not_depend_on_the_pixel_size() {
        for h in [0.3, 0.6, 0.85] {
            let p = Params::defaults(PARAMS);
            let fine = run(&p, Region::on_grid(8.0, 0, 0, 1024, 1024), Some(h));
            for px in [16.0, 32.0, 64.0] {
                let n = (8192.0 / px) as u32;
                let f = run(&p, Region::on_grid(px, 0, 0, n, n), Some(h));
                for c in 0..3 {
                    let (a, b) = (mean(&fine, c), mean(&f, c));
                    assert!((a - b).abs() < 0.03, "heat {h} px {px} c {c}: {a} {b}");
                }
            }
        }
    }
}
