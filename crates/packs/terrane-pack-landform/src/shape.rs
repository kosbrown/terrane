//! The pure per-pixel maths of `landform.landform`: kinds, footprints, profiles, the kind
//! character and the blend modes. No noise is evaluated here: the caller passes the noise
//! values in, so every function is a plain function of its arguments (and easy to test).
//!
//! Conventions: `u` runs from 0 at the footprint edge to 1 at its centre; `n` is the position in
//! the footprint frame divided by the footprint radii (the footprint fills `|n| <= 1`); a
//! normalised signed distance is negative inside and -1 at the centre.

use terrane_core::ops::curve::CurveTable;
use terrane_core::ops::fmath;

/// The 13 kinds (names approved in `docs/names.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Peak,
    Range,
    Cone,
    Tableland,
    Gorge,
    Basin,
    Impact,
    Rolling,
    Isle,
    Scarp,
    Dome,
    Spire,
    Custom,
}

/// Enum options of the `kind` parameter (id, label).
pub const KIND_OPTIONS: &[(&str, &str)] = &[
    ("peak", "Peak"),
    ("range", "Range"),
    ("cone", "Cone"),
    ("tableland", "Tableland"),
    ("gorge", "Gorge"),
    ("basin", "Basin"),
    ("impact", "Impact"),
    ("rolling", "Rolling"),
    ("isle", "Isle"),
    ("scarp", "Scarp"),
    ("dome", "Dome"),
    ("spire", "Spire"),
    ("custom", "Custom"),
];

/// Which fractal sum gives a kind its detail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailMode {
    Standard,
    Ridged,
    Billow,
}

impl Kind {
    /// Every kind, in the order of [`KIND_OPTIONS`].
    pub const ALL: [Kind; 13] = [
        Kind::Peak,
        Kind::Range,
        Kind::Cone,
        Kind::Tableland,
        Kind::Gorge,
        Kind::Basin,
        Kind::Impact,
        Kind::Rolling,
        Kind::Isle,
        Kind::Scarp,
        Kind::Dome,
        Kind::Spire,
        Kind::Custom,
    ];

    /// The kind of an option id.
    pub fn from_id(id: &str) -> Option<Kind> {
        KIND_OPTIONS
            .iter()
            .position(|(k, _)| *k == id)
            .map(|i| Kind::ALL[i])
    }

    /// The option id.
    pub fn id(self) -> &'static str {
        KIND_OPTIONS[self as usize].0
    }

    /// The label.
    pub fn label(self) -> &'static str {
        KIND_OPTIONS[self as usize].1
    }

    /// +1 for raised kinds, -1 for kinds that cut down (Gorge, Basin).
    pub fn sign(self) -> f32 {
        match self {
            Kind::Gorge | Kind::Basin => -1.0,
            _ => 1.0,
        }
    }

    /// Stretch of the footprint radii (along, across the placement's x axis). Range and Gorge are
    /// long shapes whatever the footprint.
    pub fn aspect(self) -> (f64, f64) {
        match self {
            Kind::Range => (2.0, 0.5),
            Kind::Gorge => (2.2, 0.32),
            _ => (1.0, 1.0),
        }
    }

    /// The profile the kind uses when the `profile` parameter is "By kind".
    pub fn default_profile(self) -> Profile {
        match self {
            Kind::Peak => Profile::Bell,
            Kind::Range | Kind::Cone => Profile::Cone,
            Kind::Tableland | Kind::Gorge => Profile::Plateau,
            Kind::Scarp | Kind::Rolling => Profile::Bell,
            Kind::Basin => Profile::Bowl,
            Kind::Impact => Profile::Crater,
            Kind::Dome => Profile::Dome,
            Kind::Isle => Profile::Shield,
            Kind::Spire => Profile::Spire,
            Kind::Custom => Profile::Custom,
        }
    }

    /// The fractal sum of the kind's detail noise.
    pub fn detail_mode(self) -> DetailMode {
        match self {
            Kind::Peak | Kind::Range | Kind::Isle | Kind::Spire | Kind::Cone => DetailMode::Ridged,
            Kind::Rolling | Kind::Basin => DetailMode::Billow,
            _ => DetailMode::Standard,
        }
    }

    /// True if the kind has radial streaks (ridges, gullies, rays) around its centre.
    pub fn radial(self) -> bool {
        matches!(self, Kind::Peak | Kind::Cone | Kind::Impact | Kind::Spire)
    }

    /// Octaves of the radial streak noise.
    pub fn radial_octaves(self) -> u32 {
        match self {
            Kind::Peak => 1,
            _ => 2,
        }
    }

    /// True if the kind adds a fine derivative-damped detail layer.
    pub fn fine(self) -> bool {
        matches!(self, Kind::Peak | Kind::Range)
    }

    /// Sideways bend of the long axis, as a share of the cross radius (Range and Gorge).
    pub fn meander(self) -> f64 {
        match self {
            Kind::Gorge => 1.1,
            Kind::Range => 0.45,
            _ => 0.0,
        }
    }

    /// Stretch of the detail noise (along x, along y of the footprint frame): Range spurs run
    /// across the crest.
    pub fn detail_stretch(self) -> (f64, f64) {
        match self {
            Kind::Range => (1.3, 0.75),
            Kind::Gorge => (0.5, 1.6),
            _ => (1.0, 1.0),
        }
    }
}

/// Footprint shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footprint {
    Ellipse,
    RoundedBox,
    Polygon,
    Capsule,
    Custom,
}

/// Enum options of the `footprint` parameter.
pub const FOOTPRINT_OPTIONS: &[(&str, &str)] = &[
    ("ellipse", "Ellipse"),
    ("rounded_box", "Rounded box"),
    ("polygon", "Polygon"),
    ("capsule", "Capsule"),
    ("custom", "Custom path"),
];

impl Footprint {
    pub fn from_id(id: &str) -> Option<Footprint> {
        Some(match id {
            "ellipse" => Footprint::Ellipse,
            "rounded_box" => Footprint::RoundedBox,
            "polygon" => Footprint::Polygon,
            "capsule" => Footprint::Capsule,
            "custom" => Footprint::Custom,
            _ => return None,
        })
    }
}

/// Profile presets. `Crater` is the built-in shape of Impact (not offered as a preset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Cone,
    Dome,
    Bell,
    Plateau,
    Shield,
    Spire,
    Bowl,
    Crater,
    Custom,
}

/// Enum options of the `profile` parameter.
pub const PROFILE_OPTIONS: &[(&str, &str)] = &[
    ("by_kind", "By kind"),
    ("cone", "Cone"),
    ("dome", "Dome"),
    ("bell", "Bell"),
    ("plateau", "Plateau"),
    ("shield", "Shield"),
    ("spire", "Spire"),
    ("bowl", "Bowl"),
    ("custom", "Custom curve"),
];

impl Profile {
    /// The profile of an option id; "by_kind" gives the kind's own profile.
    pub fn from_id(id: &str, kind: Kind) -> Option<Profile> {
        Some(match id {
            "by_kind" => kind.default_profile(),
            "cone" => Profile::Cone,
            "dome" => Profile::Dome,
            "bell" => Profile::Bell,
            "plateau" => Profile::Plateau,
            "shield" => Profile::Shield,
            "spire" => Profile::Spire,
            "bowl" => Profile::Bowl,
            "custom" => Profile::Custom,
            _ => return None,
        })
    }
}

/// Blend modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Max,
    SmoothMax,
    Replace,
    Min,
}

/// Enum options of the `mode` parameter.
pub const MODE_OPTIONS: &[(&str, &str)] = &[
    ("add", "Add"),
    ("max", "Max"),
    ("smooth_max", "Smooth max"),
    ("replace", "Replace"),
    ("min", "Min"),
];

impl Mode {
    pub fn from_id(id: &str) -> Option<Mode> {
        Some(match id {
            "add" => Mode::Add,
            "max" => Mode::Max,
            "smooth_max" => Mode::SmoothMax,
            "replace" => Mode::Replace,
            "min" => Mode::Min,
            _ => return None,
        })
    }
}

#[inline]
fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// `t * t * (3 - 2 t)` of `t` clamped to 0..1.
#[inline]
pub fn smooth01(t: f32) -> f32 {
    let t = sat(t);
    t * t * (3.0 - 2.0 * t)
}

/// The crater of Impact as a function of `u`: ejecta from 0 at the edge up to the rim, a bowl
/// inside the rim with a flat floor and a small central peak. Values from about -0.7 (floor) to
/// 0.35 (rim).
pub fn crater(u: f32) -> f32 {
    const RIM: f32 = 0.55; // rim radius as a share of the footprint radius
    let rho = 1.0 - sat(u);
    if rho >= RIM {
        let t = (1.0 - rho) / (1.0 - RIM);
        0.35 * t * t * (0.6 + 0.4 * t)
    } else {
        let t = rho / RIM;
        let bowl = -0.7 + 1.05 * t * t * t;
        let c = t / 0.16;
        bowl + 0.28 * fmath::exp(-c * c)
    }
}

/// The profile value at `u` (0 at the edge, 1 at the centre; `crater` excepted, every preset
/// gives 0 at `u = 0` and 1 at `u = 1`). `curve` is the custom curve's table.
pub fn profile(p: Profile, u: f32, curve: Option<&CurveTable>) -> f32 {
    let u = sat(u);
    match p {
        Profile::Cone => u,
        Profile::Dome => u * (2.0 - u),
        Profile::Bell => u * u * u * (u * (u * 6.0 - 15.0) + 10.0),
        Profile::Plateau => smooth01(u / 0.3),
        Profile::Shield => 0.5 * (u + u * (2.0 - u)) * (0.8 + 0.2 * u),
        Profile::Spire => u * u * u,
        Profile::Bowl => smooth01(u / 0.6),
        Profile::Crater => crater(u),
        Profile::Custom => curve.map_or(u, |c| c.sample(u)),
    }
}

/// Signed distance to the footprint in normalised units (negative inside, -1 at the centre).
/// `n` is the footprint-frame position divided by the radii `(rx, ry)`; `sides` is used by the
/// polygon (its side normals, [`polygon_normals`]), `corner` (0..1) by the rounded box. `Custom`
/// is handled by the caller (path SDF).
pub fn footprint_sd(
    fp: Footprint,
    n: [f64; 2],
    rx: f64,
    ry: f64,
    normals: &[[f64; 2]],
    corner: f64,
) -> f64 {
    let len = |x: f64, y: f64| (x * x + y * y).sqrt();
    match fp {
        Footprint::Ellipse | Footprint::Custom => len(n[0], n[1]) - 1.0,
        Footprint::RoundedBox => {
            // A superellipse: smooth everywhere (no creases along the diagonals).
            let p = box_exponent(corner);
            let (x, y) = (n[0].abs(), n[1].abs());
            let m = x.max(y);
            if m <= 0.0 {
                return -1.0;
            }
            let (a, b) = (x / m, y / m);
            m * fmath::powf64(fmath::powf64(a, p) + fmath::powf64(b, p), 1.0 / p) - 1.0
        }
        Footprint::Polygon => {
            // An 8-norm over the side normals: smooth, slightly rounded corners, no creases.
            let mut acc = 0.0f64;
            let mut m = 0.0f64;
            for e in normals {
                m = m.max(n[0] * e[0] + n[1] * e[1]);
            }
            if m <= 0.0 {
                return -1.0;
            }
            for e in normals {
                let t = (n[0] * e[0] + n[1] * e[1]).max(0.0) / m;
                let t2 = t * t;
                let t4 = t2 * t2;
                acc += t4 * t4;
            }
            m * acc.sqrt().sqrt().sqrt() - 1.0
        }
        Footprint::Capsule => {
            // In units of the cross radius: a segment of half length rx/ry - 1 along x.
            let (rx, ry) = (rx.max(1e-9), ry.max(1e-9));
            let px = n[0] * rx / ry;
            let a = (rx / ry - 1.0).max(0.0);
            len((px.abs() - a).max(0.0), n[1]) - 1.0
        }
    }
}

/// Exponent of the rounded box: 16 (nearly square) at `corner = 0`, 2 (an ellipse) at 1.
pub fn box_exponent(corner: f64) -> f64 {
    let c = 1.0 - corner.clamp(0.0, 1.0);
    2.0 + 14.0 * c * c
}

/// Unit normals of the sides of a regular polygon with `sides` sides (3..64), one side facing
/// +y.
pub fn polygon_normals(sides: u32) -> Vec<[f64; 2]> {
    let k = sides.clamp(3, 64);
    (0..k)
        .map(|i| {
            let a = 0.5 * std::f64::consts::PI + std::f64::consts::TAU * i as f64 / k as f64;
            let (s, c) = fmath::sin_cos64(a);
            [c, s]
        })
        .collect()
}

/// Metres per normalised distance unit of a footprint (an approximation for the stretched
/// shapes: the geometric mean of the radii; the cross radius for the capsule).
pub fn metres_per_unit(fp: Footprint, rx: f64, ry: f64) -> f64 {
    match fp {
        Footprint::Capsule => ry.min(rx),
        _ => (rx * ry).sqrt(),
    }
}

/// Asymmetry: moves the summit to `x = s` (s in -0.9..0.9) and keeps the edges at x = -1 and 1.
pub fn asymmetric_x(x: f64, s: f64) -> f64 {
    let s = s.clamp(-0.9, 0.9);
    if x >= s {
        (x - s) / (1.0 - s)
    } else {
        (x - s) / (1.0 + s)
    }
}

/// Terraces: `steps` steps over 0..1, flat treads and steep risers (`sharp` 0..1).
pub fn terrace(x: f32, steps: f32, sharp: f32) -> f32 {
    let k = sat(x) * steps;
    let i = k.floor();
    let fr = k - i;
    let p = 1.0 + 5.0 * sat(sharp);
    (i + fmath::powf(fr, p)) / steps
}

/// A noise value in -1..1 mapped to 0..1 and sharpened (`sharp` 0..1: higher gives thinner
/// crests).
pub fn ridge01(v: f32, sharp: f32) -> f32 {
    let r = sat(0.5 * (v + 1.0));
    fmath::powf(r, 0.5 + 1.5 * sat(sharp))
}

/// The noise values a pixel's character reads (each in about -1..1; zero when unused).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Noises {
    /// Detail noise of the kind's [`DetailMode`].
    pub detail: f32,
    /// Radial streak noise (ridged).
    pub radial: f32,
    /// Weight of the radial noise (0 at the centre, 1 away from it).
    pub radial_w: f32,
    /// Fine derivative-damped detail.
    pub fine: f32,
    /// Noise along the long axis (Range, Gorge): the crest rises and falls with it.
    pub along: f32,
}

/// The kind's character: the landform height at one pixel as a share of `height` (before the
/// kind's sign). `nx` is the footprint-frame x after asymmetry (Scarp's cliff runs across it).
#[allow(clippy::too_many_arguments)]
pub fn character(
    kind: Kind,
    prof: Profile,
    u: f32,
    nx: f32,
    nz: &Noises,
    rough: f32,
    sharp: f32,
    curve: Option<&CurveTable>,
) -> f32 {
    let r = sat(rough);
    let pf = |x: f32| profile(prof, x, curve);
    let rd = ridge01(nz.detail, sharp);
    let rr = ridge01(nz.radial, sharp);
    match kind {
        Kind::Peak | Kind::Range => {
            let f = if kind == Kind::Range {
                // a soft foot and a crest that rises and falls along the axis
                pf(u) * smooth01(u / 0.35) * (0.8 + 0.2 * nz.along)
            } else {
                pf(u)
            };
            let k = if kind == Kind::Range { 0.65 } else { 0.45 };
            let ridges = if kind == Kind::Peak {
                // broad spurs from the summit, faded in away from it
                let w = smooth01((nz.radial_w - 0.3) / 0.7);
                rd + (ridge01(nz.radial, 0.0) - rd) * 0.35 * w
            } else {
                rd
            };
            f * (1.0 - k * r * (1.0 - ridges)) + 0.1 * r * f * nz.fine
        }
        Kind::Cone => {
            const CR: f32 = 0.16;
            let f = if u <= 1.0 - CR || prof != Profile::Cone {
                pf(u)
            } else {
                let v = (u - (1.0 - CR)) / CR;
                pf(1.0 - CR) - 0.3 * (1.0 - (1.0 - v) * (1.0 - v))
            };
            let env = 4.0 * u * (1.0 - u);
            f - 0.14 * r * (1.0 - rr) * env * nz.radial_w + 0.03 * r * nz.detail * f
        }
        Kind::Tableland => {
            let u2 = sat(u + 0.12 * r * nz.detail);
            let f = pf(u2);
            let t = if f < 1.0 {
                f + (terrace(f, 3.0, sharp) - f) * 0.6
            } else {
                f
            };
            t * (1.0 + 0.03 * r * nz.detail)
        }
        Kind::Gorge => {
            let f = pf(u);
            let t = f + (terrace(f, 5.0, sharp) - f) * 0.7;
            t * (1.0 + 0.08 * r * nz.detail)
        }
        Kind::Basin => {
            let f = pf(u);
            f * (1.0 + 0.15 * r * nz.detail)
        }
        Kind::Impact => {
            let h = pf(u);
            // rays on the ejecta blanket: zero at the edge and inside the rim (u = 0.45)
            let outside = smooth01(u / 0.2) * smooth01((0.47 - u) / 0.06);
            h + 0.06 * r * rr * nz.radial_w * outside + 0.03 * r * nz.detail * h.abs()
        }
        Kind::Rolling => {
            let f = pf(u);
            let hills = sat(0.5 * (nz.detail + 1.0));
            f * (1.0 - (0.5 + 0.45 * r) * (1.0 - hills))
        }
        Kind::Isle => {
            const SHELF: f32 = 0.08;
            let shelf = 0.03 * smooth01(u / SHELF);
            let inner = pf(((u - SHELF) / (1.0 - SHELF)).max(0.0));
            let f = shelf + 0.97 * inner;
            f * (1.0 - 0.6 * r * (1.0 - rd) * smooth01(u / 0.3))
        }
        Kind::Scarp => {
            let e = nx + 0.15 * r * nz.detail;
            let w = 0.03 + 0.2 * (1.0 - sat(sharp));
            let step = smooth01((w - e) / (2.0 * w));
            let top = 1.0 - 0.35 * sat(-e);
            let h = step * top;
            let h = h + (terrace(h, 6.0, sharp) - h) * 0.5 * (1.0 - sat((-e - w) / 0.3));
            h * pf(u) * (1.0 + 0.04 * r * nz.detail)
        }
        Kind::Dome => {
            let f = pf(u);
            f * (1.0 + 0.05 * r * nz.detail)
        }
        Kind::Spire => {
            let f = pf(u);
            let t = f + (terrace(f, 8.0, sharp) - f) * 0.5;
            t * (1.0 - 0.35 * r * nz.radial_w * (1.0 - rr)) + 0.03 * r * nz.detail * t
        }
        Kind::Custom => {
            let f = pf(u);
            f * (1.0 + 0.2 * r * nz.detail)
        }
    }
}

/// Blend weight from the metric signed distance `d` (negative inside): 1 at `-feather` and
/// inside, 0 at `skirt` and outside, smooth between; a hard edge when both are 0.
pub fn blend_weight(d: f64, skirt: f64, feather: f64) -> f32 {
    let span = skirt + feather;
    if span <= 0.0 {
        return if d <= 0.0 { 1.0 } else { 0.0 };
    }
    smooth01(((skirt - d) / span) as f32)
}

/// Polynomial smooth maximum of `a` and `b` with blend width `k` (metres).
pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + 0.25 * h * h * k
}

/// The output height: base `b`, landform surface `l = b_ref + s`, shape `s`, weight `m`, smooth
/// width `k`. Every mode is `b + m * (target - b)`, so `m = 0` gives `b` exactly.
pub fn combine(mode: Mode, b: f32, l: f32, s: f32, m: f32, k: f32) -> f32 {
    if m <= 0.0 {
        return b;
    }
    let delta = match mode {
        Mode::Add => s,
        Mode::Max => b.max(l) - b,
        Mode::SmoothMax => smax(b, l, k) - b,
        Mode::Replace => l - b,
        Mode::Min => b.min(l) - b,
    };
    b + m * delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ops::curve::MonotoneCurve;

    const PRESETS: [Profile; 7] = [
        Profile::Cone,
        Profile::Dome,
        Profile::Bell,
        Profile::Plateau,
        Profile::Shield,
        Profile::Spire,
        Profile::Bowl,
    ];

    #[test]
    fn options_and_ids_round_trip() {
        assert_eq!(KIND_OPTIONS.len(), 13);
        for k in Kind::ALL {
            assert_eq!(Kind::from_id(k.id()), Some(k));
            assert!(!k.label().is_empty());
        }
        assert_eq!(Kind::from_id("nope"), None);
        for (id, _) in FOOTPRINT_OPTIONS {
            assert!(Footprint::from_id(id).is_some());
        }
        for (id, _) in MODE_OPTIONS {
            assert!(Mode::from_id(id).is_some());
        }
        for (id, _) in PROFILE_OPTIONS {
            assert!(Profile::from_id(id, Kind::Peak).is_some());
        }
        assert_eq!(
            Profile::from_id("by_kind", Kind::Impact),
            Some(Profile::Crater)
        );
        assert_eq!(Footprint::from_id("x"), None);
        assert_eq!(Mode::from_id("x"), None);
        assert_eq!(Profile::from_id("x", Kind::Peak), None);
    }

    #[test]
    fn presets_run_from_0_to_1_and_are_monotone() {
        for p in PRESETS {
            assert!(profile(p, 0.0, None).abs() < 1e-6, "{p:?} at 0");
            assert!((profile(p, 1.0, None) - 1.0).abs() < 1e-6, "{p:?} at 1");
            let mut last = -1.0;
            for i in 0..=200 {
                let v = profile(p, i as f32 / 200.0, None);
                assert!(v >= last - 1e-6, "{p:?} not monotone at {i}");
                last = v;
            }
        }
        // outside 0..1 clamps
        assert_eq!(profile(Profile::Cone, -3.0, None), 0.0);
        assert_eq!(profile(Profile::Cone, 7.0, None), 1.0);
    }

    #[test]
    fn custom_profile_reads_the_curve() {
        let c = MonotoneCurve::new(&[[0.0, 0.0], [0.5, 0.9], [1.0, 1.0]]).unwrap();
        let t = CurveTable::new(&c, 256);
        assert!((profile(Profile::Custom, 0.5, Some(&t)) - 0.9).abs() < 1e-3);
        assert_eq!(profile(Profile::Custom, 0.25, None), 0.25);
    }

    #[test]
    fn crater_has_a_floor_a_rim_and_quiet_edges() {
        assert_eq!(crater(0.0), 0.0);
        let rim = crater(0.45);
        assert!((rim - 0.35).abs() < 1e-5, "rim {rim}");
        let floor = crater(0.8);
        assert!(floor < -0.5, "floor {floor}");
        // central peak
        assert!(crater(1.0) > crater(0.9));
        // continuous at the rim
        assert!((crater(0.45 - 1e-4) - crater(0.45 + 1e-4)).abs() < 1e-3);
    }

    #[test]
    fn footprints_are_minus_one_at_the_centre_and_zero_on_the_edge() {
        let hexagon = polygon_normals(6);
        for fp in [
            Footprint::Ellipse,
            Footprint::RoundedBox,
            Footprint::Polygon,
            Footprint::Capsule,
        ] {
            let c = footprint_sd(fp, [0.0, 0.0], 1000.0, 1000.0, &hexagon, 0.3);
            assert!((c + 1.0).abs() < 1e-9, "{fp:?} centre {c}");
            assert!(footprint_sd(fp, [3.0, 0.2], 1000.0, 1000.0, &hexagon, 0.3) > 0.0);
        }
        // ellipse and rounded box edges
        let e = Footprint::Ellipse;
        assert!(footprint_sd(e, [0.6, 0.8], 1.0, 1.0, &[], 0.0).abs() < 1e-12);
        let b = Footprint::RoundedBox;
        assert!(footprint_sd(b, [1.0, 0.0], 1.0, 1.0, &[], 0.3).abs() < 1e-12);
        assert!(footprint_sd(b, [0.0, -1.0], 1.0, 1.0, &[], 0.9).abs() < 1e-12);
        // a square-ish box reaches further along the diagonal than the ellipse
        let diag = footprint_sd(b, [0.7, 0.7], 1.0, 1.0, &[], 0.0);
        assert!(diag < 0.0, "{diag}");
        // hexagon: apothem 1 along the flat side normals (within the corner rounding)
        let hx = footprint_sd(Footprint::Polygon, [0.0, 1.0], 1.0, 1.0, &hexagon, 0.0);
        assert!(hx.abs() < 2e-3, "hexagon flat side {hx}");
        // capsule 3:1 ends at x = 1 (n units) and its sides at y = 1
        let c = Footprint::Capsule;
        assert!(footprint_sd(c, [1.0, 0.0], 3.0, 1.0, &[], 0.0).abs() < 1e-12);
        assert!(footprint_sd(c, [0.3, 1.0], 3.0, 1.0, &[], 0.0).abs() < 1e-12);
        assert_eq!(polygon_normals(1).len(), 3);
        assert!((box_exponent(0.0) - 16.0).abs() < 1e-12);
        assert!((box_exponent(1.0) - 2.0).abs() < 1e-12);
        assert!(metres_per_unit(Footprint::Capsule, 3.0, 1.0) == 1.0);
        assert!((metres_per_unit(Footprint::Ellipse, 4.0, 1.0) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn asymmetry_keeps_the_edges_and_moves_the_summit() {
        for s in [-0.5, 0.0, 0.3, 0.9, 2.0] {
            assert!((asymmetric_x(1.0, s) - 1.0).abs() < 1e-12);
            assert!((asymmetric_x(-1.0, s) + 1.0).abs() < 1e-12);
        }
        assert_eq!(asymmetric_x(0.3, 0.3), 0.0);
    }

    #[test]
    fn terraces_and_ridges_stay_in_range() {
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            for sh in [0.0, 0.5, 1.0] {
                let t = terrace(x, 4.0, sh);
                assert!((0.0..=1.0).contains(&t), "{x} {sh} {t}");
                assert!((0.0..=1.0).contains(&ridge01(2.0 * x - 1.0, sh)));
            }
        }
        assert_eq!(terrace(1.0, 4.0, 0.5), 1.0);
        assert_eq!(terrace(0.0, 4.0, 0.5), 0.0);
    }

    #[test]
    fn blend_weight_ramps_from_skirt_to_feather() {
        assert_eq!(blend_weight(-1.0, 0.0, 0.0), 1.0);
        assert_eq!(blend_weight(1.0, 0.0, 0.0), 0.0);
        assert_eq!(blend_weight(500.0, 500.0, 100.0), 0.0);
        assert_eq!(blend_weight(-100.0, 500.0, 100.0), 1.0);
        let mid = blend_weight(200.0, 500.0, 100.0);
        assert!((mid - 0.5).abs() < 1e-6);
    }

    #[test]
    fn modes_combine_as_documented() {
        let (b, s) = (100.0, 50.0);
        let l = 120.0 + s;
        assert_eq!(combine(Mode::Add, b, l, s, 1.0, 10.0), 150.0);
        assert_eq!(combine(Mode::Max, b, l, s, 1.0, 10.0), 170.0);
        assert_eq!(combine(Mode::Replace, b, l, s, 0.5, 10.0), 135.0);
        assert_eq!(combine(Mode::Min, b, l, s, 1.0, 10.0), 100.0);
        assert!(combine(Mode::SmoothMax, b, 100.0, 0.0, 1.0, 10.0) > 100.0);
        for mode in [
            Mode::Add,
            Mode::Max,
            Mode::SmoothMax,
            Mode::Replace,
            Mode::Min,
        ] {
            assert_eq!(combine(mode, b, f32::NAN, f32::NAN, 0.0, 1.0), b);
        }
        assert_eq!(smax(1.0, 5.0, 0.0), 5.0);
        assert!((smax(3.0, 3.0, 2.0) - 3.5).abs() < 1e-6);
    }

    #[test]
    fn every_character_is_finite_and_bounded() {
        let nz = Noises {
            detail: 0.7,
            radial: -0.4,
            radial_w: 1.0,
            fine: 0.3,
            along: -0.5,
        };
        for k in Kind::ALL {
            let p = k.default_profile();
            for i in 0..=50 {
                let u = i as f32 / 50.0;
                for nx in [-1.0, 0.0, 0.5] {
                    let v = character(k, p, u, nx, &nz, 1.0, 1.0, None);
                    assert!(v.is_finite() && v.abs() <= 1.5, "{k:?} u {u}: {v}");
                }
            }
            // at the edge every kind but Impact is (nearly) flat
            let e = character(k, p, 0.0, 0.0, &nz, 0.5, 0.5, None);
            assert!(e.abs() < 0.05, "{k:?} edge {e}");
        }
    }
}
