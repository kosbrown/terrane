//! The pure per-pixel maths of `landform.landform`: kinds, footprints, profiles, the kind
//! character and the blend modes. No noise is evaluated here: the caller passes the noise
//! values in, so every function is a plain function of its arguments (and easy to test).
//!
//! Conventions: `u` runs from 0 at the footprint edge to 1 at its centre; `n` is the position in
//! the footprint frame divided by the footprint radii (the footprint fills `|n| <= 1`); a
//! normalised signed distance is negative inside and -1 at the centre.
//!
//! The cell lattices of Plate Field and Basalt Columns ([`cells`]) are hashed here too: a
//! jittered square grid and a hex lattice (Terrane's own code, the method of the form3d
//! Pattern's hex tiles; packs do not share code).

use terrane_core::ops::curve::CurveTable;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;

/// The 18 kinds (names in `docs/names.md`; the last five, from Cirque on, were added by HR14).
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
    Cirque,
    ValleyHead,
    Badlands,
    PlateField,
    BasaltColumns,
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
    ("cirque", "Cirque"),
    ("valley_head", "Valley Head"),
    ("badlands", "Badlands"),
    ("plate_field", "Plate Field"),
    ("basalt_columns", "Basalt Columns"),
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
    pub const ALL: [Kind; 18] = [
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
        Kind::Cirque,
        Kind::ValleyHead,
        Kind::Badlands,
        Kind::PlateField,
        Kind::BasaltColumns,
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
            // Cirque: the outer flank of its back wall
            Kind::Cirque => Profile::Bell,
            Kind::ValleyHead | Kind::PlateField | Kind::BasaltColumns => Profile::Plateau,
            Kind::Badlands => Profile::Dome,
            Kind::Custom => Profile::Custom,
        }
    }

    /// The fractal sum of the kind's detail noise.
    pub fn detail_mode(self) -> DetailMode {
        match self {
            Kind::Peak
            | Kind::Range
            | Kind::Isle
            | Kind::Spire
            | Kind::Cone
            | Kind::Cirque
            | Kind::Badlands => DetailMode::Ridged,
            Kind::Rolling | Kind::Basin => DetailMode::Billow,
            _ => DetailMode::Standard,
        }
    }

    /// True if the kind has radial streaks (ridges, gullies, rays) around its centre.
    pub fn radial(self) -> bool {
        matches!(
            self,
            Kind::Peak | Kind::Cone | Kind::Impact | Kind::Spire | Kind::Badlands
        )
    }

    /// Octaves of the radial streak noise.
    pub fn radial_octaves(self) -> u32 {
        match self {
            Kind::Peak => 1,
            // Badlands: many rills running down the slope
            Kind::Badlands => 4,
            _ => 2,
        }
    }

    /// True if the kind adds a fine derivative-damped detail layer.
    pub fn fine(self) -> bool {
        matches!(self, Kind::Peak | Kind::Range | Kind::Badlands)
    }

    /// The period of the kind's first detail octave as a share of Detail scale. Badlands has a
    /// high drainage density: its rills are much closer than the detail of the other kinds.
    pub fn detail_period_factor(self) -> f32 {
        match self {
            Kind::Badlands => BADLANDS_DETAIL_FACTOR,
            _ => 1.0,
        }
    }

    /// The cell lattice of the kind, if it has one.
    pub fn lattice(self) -> Option<Lattice> {
        match self {
            Kind::PlateField => Some(Lattice::Plates),
            Kind::BasaltColumns => Some(Lattice::Hex),
            _ => None,
        }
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

/// Badlands: the first detail octave at this share of Detail scale (dense rills).
pub const BADLANDS_DETAIL_FACTOR: f32 = 0.3;
/// Plate Field: plate spacing as a share of Detail scale.
pub const PLATE_SPACING_FACTOR: f64 = 0.5;
/// Basalt Columns: column spacing (centre to centre) as a share of Detail scale.
pub const COLUMN_SPACING_FACTOR: f64 = 0.1;
/// Salt of the cell hashes (sites and levels).
pub const SALT_CELLS: u32 = 0x4c46_0007;
/// Cells narrower than this many pixels lose their relief (it would only alias); the relief
/// fades in up to twice this width.
pub const CELL_FADE_PX: f64 = 3.0;
/// Plate Field: plate sites sit in the middle `1 - 2 * PLATE_JITTER_MARGIN` of their grid cell,
/// so a 5 x 5 search always finds the nearest site and every neighbour that shares an edge band.
const PLATE_JITTER_MARGIN: f64 = 0.15;
/// `sqrt(3) / 2`: row spacing of the hex lattice in units of the column spacing.
const SQRT3_2: f64 = 0.866_025_403_784_438_6;

/// A cell lattice: the plates of Plate Field or the hex columns of Basalt Columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lattice {
    /// One site per square grid cell, jittered: irregular polygons (a Voronoi diagram).
    Plates,
    /// A regular hex lattice: centres at `(spacing * (i + (j mod 2) / 2), spacing * sqrt(3)/2 * j)`.
    Hex,
}

impl Lattice {
    /// Distance between neighbouring cells (metres) for a Detail scale (metres).
    pub fn spacing(self, detail_scale: f64) -> f64 {
        match self {
            Lattice::Plates => detail_scale * PLATE_SPACING_FACTOR,
            Lattice::Hex => detail_scale * COLUMN_SPACING_FACTOR,
        }
    }
}

/// The settings of one cell evaluation, fixed for a whole node evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellGrid {
    pub lattice: Lattice,
    /// Distance between neighbouring cells, metres.
    pub spacing: f64,
    /// Half width (metres) of the band at a cell edge where the levels of the two cells blend:
    /// the step between plates or columns. At least one pixel, so steps do not alias.
    pub step_width: f64,
    /// Width (metres) of the bevel at a column's rim (Hex only).
    pub bevel_width: f64,
    /// 0..1: how much relief the cells have at this pixel size.
    pub fade: f32,
    pub seed: u64,
}

impl CellGrid {
    /// The grid of `lattice` for Detail scale `detail_scale` (metres), pixels of `px` metres,
    /// Ridge sharpness `sharp` (0..1: sharper steps and bevels) and the node's seed.
    pub fn new(lattice: Lattice, detail_scale: f64, px: f64, sharp: f32, seed: u64) -> Self {
        let spacing = lattice.spacing(detail_scale).max(1e-3);
        let soft = 1.0 - sat(sharp) as f64;
        let (step, bevel) = match lattice {
            Lattice::Plates => (0.012 + 0.05 * soft, 0.0),
            Lattice::Hex => (0.015 + 0.035 * soft, 0.04 + 0.1 * soft),
        };
        let cells_px = spacing / px.max(1e-9);
        Self {
            lattice,
            spacing,
            step_width: (step * spacing).max(px),
            bevel_width: (bevel * spacing).max(px),
            fade: smooth01(((cells_px - CELL_FADE_PX) / CELL_FADE_PX) as f32),
            seed,
        }
    }
}

/// What a pixel's character reads from the cell lattice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellSample {
    /// The hashed level (0..1) of the nearest cell, blended with its neighbours' levels inside
    /// the step band at the cell edges (continuous everywhere).
    pub level: f32,
    /// 0 on a cell edge, 1 from the bevel width inwards (smooth).
    pub rim: f32,
    /// 0..1: the relief of the cells at this pixel size ([`CellGrid::fade`]).
    pub fade: f32,
    /// Lattice indices of the nearest cell.
    pub id: [i64; 2],
}

/// One candidate cell: its site, its lattice indices and its squared distance.
#[derive(Clone, Copy, Debug, Default)]
struct Site {
    pos: [f64; 2],
    id: [i64; 2],
    d2: f64,
}

/// Most candidate sites of a lookup (the 5 x 5 plate search).
const MAX_SITES: usize = 25;

/// The cell sample at `p` (footprint-frame metres).
///
/// Levels blend by the difference of squared distances `d_i^2 - d_min^2`, which is continuous
/// everywhere (also where three cells meet), so the steps have no seams or cracks: the weight
/// of cell `i` is `(1 - t)^2` with `t = (d_i^2 - d_min^2) / (2 spacing step_width)` clamped to
/// 0..1, about the distance to the bisector over the step width. Its slope is steepest on the
/// edge, so a step is one ramp (no shelf in the middle).
pub fn cells(g: &CellGrid, p: [f64; 2]) -> CellSample {
    let mut sites = [Site::default(); MAX_SITES];
    let n = match g.lattice {
        Lattice::Plates => plate_sites(g, p, &mut sites),
        Lattice::Hex => hex_sites(g, p, &mut sites),
    };
    let sites = &mut sites[..n];
    for s in sites.iter_mut() {
        let (dx, dy) = (p[0] - s.pos[0], p[1] - s.pos[1]);
        s.d2 = dx * dx + dy * dy;
    }
    // the first of equal distances wins: a fixed order, so the result is deterministic
    let mut near = sites[0];
    for s in sites.iter() {
        if s.d2 < near.d2 {
            near = *s;
        }
    }
    let level_of = |s: &Site| hash_unit(g.seed, SALT_CELLS, s.id[0], s.id[1], 2) as f64;
    let blend_scale = 2.0 * g.spacing * g.step_width;
    let (mut sum, mut weights) = (0.0f64, 0.0f64);
    let mut edge = f64::INFINITY;
    for s in sites.iter() {
        let delta = s.d2 - near.d2;
        if s.id != near.id {
            let (sx, sy) = (s.pos[0] - near.pos[0], s.pos[1] - near.pos[1]);
            let separation = (sx * sx + sy * sy).sqrt().max(1e-9);
            edge = edge.min(delta / (2.0 * separation));
        }
        let t = (delta / blend_scale).clamp(0.0, 1.0);
        let w = (1.0 - t) * (1.0 - t);
        if w > 0.0 {
            sum += w * level_of(s);
            weights += w;
        }
    }
    let rim = match g.lattice {
        Lattice::Plates => 1.0,
        Lattice::Hex => smooth01((edge / g.bevel_width) as f32),
    };
    CellSample {
        level: (sum / weights) as f32,
        rim,
        fade: g.fade,
        id: near.id,
    }
}

/// The 5 x 5 jittered sites around `p`; returns their count.
fn plate_sites(g: &CellGrid, p: [f64; 2], out: &mut [Site; MAX_SITES]) -> usize {
    let c = g.spacing;
    let (ci, cj) = ((p[0] / c).floor() as i64, (p[1] / c).floor() as i64);
    let span = 1.0 - 2.0 * PLATE_JITTER_MARGIN;
    let mut n = 0;
    for j in cj - 2..=cj + 2 {
        for i in ci - 2..=ci + 2 {
            let jx = PLATE_JITTER_MARGIN + span * hash_unit(g.seed, SALT_CELLS, i, j, 0) as f64;
            let jy = PLATE_JITTER_MARGIN + span * hash_unit(g.seed, SALT_CELLS, i, j, 1) as f64;
            out[n] = Site {
                pos: [(i as f64 + jx) * c, (j as f64 + jy) * c],
                id: [i, j],
                d2: 0.0,
            };
            n += 1;
        }
    }
    n
}

/// The hex centre of lattice indices `(i, j)` for a spacing `c`.
pub fn hex_centre(i: i64, j: i64, c: f64) -> [f64; 2] {
    let offset = 0.5 * j.rem_euclid(2) as f64;
    [(i as f64 + offset) * c, j as f64 * SQRT3_2 * c]
}

/// The 3 x 3 hex centres around `p` (the nearest and every centre within 0.86 spacings);
/// returns their count.
fn hex_sites(g: &CellGrid, p: [f64; 2], out: &mut [Site; MAX_SITES]) -> usize {
    let c = g.spacing;
    let row = (p[1] / (SQRT3_2 * c)).floor() as i64;
    let mut n = 0;
    for j in row - 1..=row + 1 {
        let offset = 0.5 * j.rem_euclid(2) as f64;
        let col = (p[0] / c - offset).floor() as i64;
        for i in col - 1..=col + 1 {
            out[n] = Site {
                pos: hex_centre(i, j, c),
                id: [i, j],
                d2: 0.0,
            };
            n += 1;
        }
    }
    n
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
    /// The cell lattice sample (Plate Field, Basalt Columns).
    pub cell: CellSample,
}

/// The kind's character: the landform height at one pixel as a share of `height` (before the
/// kind's sign). `n` is the footprint-frame position over the radii, x after asymmetry: Scarp's
/// cliff runs across x, Cirque and Valley Head open towards +x.
///
/// The gains inside the per-kind functions are visual tuning of each kind's look.
#[allow(clippy::too_many_arguments)]
pub fn character(
    kind: Kind,
    prof: Profile,
    u: f32,
    n: [f32; 2],
    nz: &Noises,
    rough: f32,
    sharp: f32,
    curve: Option<&CurveTable>,
) -> f32 {
    let px = Pixel {
        prof,
        curve,
        u,
        n,
        nz,
        r: sat(rough),
        sharp,
        rd: ridge01(nz.detail, sharp),
        rr: ridge01(nz.radial, sharp),
    };
    let (u, r) = (px.u, px.r);
    match kind {
        Kind::Peak => px.peak(),
        Kind::Range => px.range(),
        Kind::Cone => px.cone(),
        Kind::Tableland => px.tableland(),
        Kind::Gorge => px.gorge(),
        Kind::Basin => px.scaled_by_detail(0.15),
        Kind::Impact => px.impact(),
        Kind::Rolling => px.rolling(),
        Kind::Isle => px.isle(),
        Kind::Scarp => px.scarp(),
        Kind::Dome => px.scaled_by_detail(0.05),
        Kind::Spire => px.spire(),
        Kind::Cirque => {
            let outer = px.pf((u + 0.04 * r * nz.detail) / CIRQUE_CREST_U);
            cirque(outer, u, n, nz, r, sharp)
        }
        Kind::ValleyHead => valley_head(px.pf(u), n, nz, r, sharp),
        Kind::Badlands => px.badlands(),
        Kind::PlateField => px.plate_field(),
        Kind::BasaltColumns => px.basalt_columns(),
        Kind::Custom => px.scaled_by_detail(0.2),
    }
}

/// Range: the share of `u` over which the soft foot rises.
const RANGE_FOOT_U: f32 = 0.35;
/// Peak and Badlands: the radial weight from which the spurs and streaks fade in (over the
/// remaining 0.7).
const SPUR_START: f32 = 0.3;
/// Cone: the share of `u` at the top that the crater takes (Cone profile only).
const CONE_CRATER_U: f32 = 0.16;
/// Isle: the share of `u` of the shallow shelf around the island.
const ISLE_SHELF_U: f32 = 0.08;

/// The inputs of [`character`] at one pixel.
struct Pixel<'a> {
    prof: Profile,
    curve: Option<&'a CurveTable>,
    u: f32,
    n: [f32; 2],
    nz: &'a Noises,
    /// Roughness, saturated.
    r: f32,
    sharp: f32,
    /// Ridged detail and ridged radial noise (0..1).
    rd: f32,
    rr: f32,
}

impl Pixel<'_> {
    /// The side-view profile at `x`.
    fn pf(&self, x: f32) -> f32 {
        profile(self.prof, x, self.curve)
    }

    /// Basin, Dome, Custom: the profile scaled by the detail noise with gain `gain`.
    fn scaled_by_detail(&self, gain: f32) -> f32 {
        let f = self.pf(self.u);
        f * (1.0 + gain * self.r * self.nz.detail)
    }

    /// Peak: ridged detail with broad spurs from the summit, faded in away from it.
    fn peak(&self) -> f32 {
        let (r, nz, rd) = (self.r, self.nz, self.rd);
        let f = self.pf(self.u);
        let w = smooth01((nz.radial_w - SPUR_START) / 0.7);
        let ridges = rd + (ridge01(nz.radial, 0.0) - rd) * 0.35 * w;
        f * (1.0 - 0.45 * r * (1.0 - ridges)) + 0.1 * r * f * nz.fine
    }

    /// Range: a soft foot and a crest that rises and falls along the axis.
    fn range(&self) -> f32 {
        let (u, r, nz) = (self.u, self.r, self.nz);
        let f = self.pf(u) * smooth01(u / RANGE_FOOT_U) * (0.8 + 0.2 * nz.along);
        f * (1.0 - 0.65 * r * (1.0 - self.rd)) + 0.1 * r * f * nz.fine
    }

    /// Cone: a crater at the top (Cone profile) and radial gullies on the flanks.
    fn cone(&self) -> f32 {
        const CR: f32 = CONE_CRATER_U;
        let (u, r, nz) = (self.u, self.r, self.nz);
        let f = if u <= 1.0 - CR || self.prof != Profile::Cone {
            self.pf(u)
        } else {
            let v = (u - (1.0 - CR)) / CR;
            self.pf(1.0 - CR) - 0.3 * (1.0 - (1.0 - v) * (1.0 - v))
        };
        let env = 4.0 * u * (1.0 - u);
        f - 0.14 * r * (1.0 - self.rr) * env * nz.radial_w + 0.03 * r * nz.detail * f
    }

    /// Tableland: three terraces below a ragged edge.
    fn tableland(&self) -> f32 {
        let (r, nz) = (self.r, self.nz);
        let u2 = sat(self.u + 0.12 * r * nz.detail);
        let f = self.pf(u2);
        let t = if f < 1.0 {
            f + (terrace(f, 3.0, self.sharp) - f) * 0.6
        } else {
            f
        };
        t * (1.0 + 0.03 * r * nz.detail)
    }

    /// Gorge: five terraces on the walls.
    fn gorge(&self) -> f32 {
        let f = self.pf(self.u);
        let t = f + (terrace(f, 5.0, self.sharp) - f) * 0.7;
        t * (1.0 + 0.08 * self.r * self.nz.detail)
    }

    /// Impact: rays on the ejecta blanket, zero at the edge and inside the rim (u = 0.45).
    fn impact(&self) -> f32 {
        let (u, r, nz) = (self.u, self.r, self.nz);
        let h = self.pf(u);
        let outside = smooth01(u / 0.2) * smooth01((0.47 - u) / 0.06);
        h + 0.06 * r * self.rr * nz.radial_w * outside + 0.03 * r * nz.detail * h.abs()
    }

    /// Rolling hills: the detail noise cuts the profile into hills.
    fn rolling(&self) -> f32 {
        let f = self.pf(self.u);
        let hills = sat(0.5 * (self.nz.detail + 1.0));
        f * (1.0 - (0.5 + 0.45 * self.r) * (1.0 - hills))
    }

    /// Isle: a shallow shelf around a ridged island.
    fn isle(&self) -> f32 {
        const SHELF: f32 = ISLE_SHELF_U;
        let u = self.u;
        let shelf = 0.03 * smooth01(u / SHELF);
        let inner = self.pf(((u - SHELF) / (1.0 - SHELF)).max(0.0));
        let f = shelf + 0.97 * inner;
        f * (1.0 - 0.6 * self.r * (1.0 - self.rd) * smooth01(u / 0.3))
    }

    /// Scarp: a terraced cliff across x.
    fn scarp(&self) -> f32 {
        let (r, nz, sharp) = (self.r, self.nz, self.sharp);
        let e = self.n[0] + 0.15 * r * nz.detail;
        let w = 0.03 + 0.2 * (1.0 - sat(sharp));
        let step = smooth01((w - e) / (2.0 * w));
        let top = 1.0 - 0.35 * sat(-e);
        let h = step * top;
        let h = h + (terrace(h, 6.0, sharp) - h) * 0.5 * (1.0 - sat((-e - w) / 0.3));
        h * self.pf(self.u) * (1.0 + 0.04 * r * nz.detail)
    }

    /// Spire: eight terraces with radial grooves.
    fn spire(&self) -> f32 {
        let (r, nz) = (self.r, self.nz);
        let f = self.pf(self.u);
        let t = f + (terrace(f, 8.0, self.sharp) - f) * 0.5;
        t * (1.0 - 0.35 * r * nz.radial_w * (1.0 - self.rr)) + 0.03 * r * nz.detail * t
    }

    /// Badlands: dense rills (ridged detail), turned down the slope by the radial streaks.
    fn badlands(&self) -> f32 {
        let (r, nz, sharp) = (self.r, self.nz, self.sharp);
        let f = self.pf(self.u);
        let rills = ridge01(nz.detail, sharp);
        let downslope = smooth01((nz.radial_w - SPUR_START) / 0.7);
        let crests = rills + (ridge01(nz.radial, sharp) - rills) * 0.5 * downslope;
        f * (1.0 - (0.4 + 0.45 * r) * (1.0 - crests)) + 0.08 * r * f * nz.fine
    }

    /// Plate Field: plates of the cell lattice at their own levels.
    fn plate_field(&self) -> f32 {
        let (r, nz) = (self.r, self.nz);
        let f = self.pf(self.u);
        let spread = 0.4 + 0.6 * r;
        let top = 1.0 - spread * (1.0 - faded_level(&nz.cell));
        f * top * (1.0 + 0.01 * r * nz.detail)
    }

    /// Basalt Columns: columns of the cell lattice with a bevel groove at their rims.
    fn basalt_columns(&self) -> f32 {
        let nz = self.nz;
        let f = self.pf(self.u);
        let spread = 0.1 + 0.3 * self.r;
        let top = 1.0 - spread * (1.0 - faded_level(&nz.cell));
        let groove = COLUMN_GROOVE * (1.0 - nz.cell.rim) * nz.cell.fade;
        f * (top - groove)
    }
}

/// Basalt Columns: depth of the bevel groove at a column's rim, as a share of the height.
pub const COLUMN_GROOVE: f32 = 0.04;
/// Cirque: `u` of the crest of the back wall. On the back axis of the default ellipse the crest
/// is 0.6 radii behind the centre, so the cirque length (lip to crest) is 1.6 radii: 4.8 km at
/// the default Size of 3 km and Height of 1.5 km, a length to height ratio of 3.2 (Evans and
/// Cox 1974 measured 2 to 3.5).
pub const CIRQUE_CREST_U: f32 = 0.4;
/// Cirque: width (in `u`) of the headwall, from the crest down to the floor. At the defaults it
/// falls about 1.4 km over about 1.1 km; the measured median slope of the back wall is about
/// 55 degrees (`tests/kinds.rs`; Evans and Cox 1974: steeper than 30 degrees).
pub const CIRQUE_HEADWALL_U: f32 = 0.38;
/// Cirque: level of the floor as a share of the height.
pub const CIRQUE_FLOOR: f32 = 0.06;
/// Valley Head: x (footprint units) of the closed, rounded head; the valley opens towards +x.
pub const VALLEY_HEAD_X: f32 = -0.35;
/// Valley Head: half width of the valley, footprint units.
pub const VALLEY_HALF_WIDTH: f32 = 0.32;
/// Valley Head: floor level at the head as a share of the height; it falls to 0 at the open end.
pub const VALLEY_HEAD_FLOOR: f32 = 0.45;

/// The cell level with its relief faded out where the cells are too small for the pixels.
fn faded_level(c: &CellSample) -> f32 {
    0.5 + (c.level - 0.5) * c.fade
}

/// Cirque: a basin with a high, curved back wall and an open lip (towards +x).
///
/// Shaped after the cirque measures of Evans and Cox 1974 (Area 6(2)): a length to height
/// ratio of 2 to 3.5 and a headwall steeper than 30 degrees above a gentle floor. The back wall
/// is full height at the back (-x), half height on the side arms, and gone at the lip; its
/// outer flank follows the profile (`outer`, the profile at `u / crest`), its headwall drops
/// concavely to the floor.
fn cirque(outer: f32, u: f32, n: [f32; 2], nz: &Noises, r: f32, sharp: f32) -> f32 {
    let radius = (n[0] * n[0] + n[1] * n[1]).sqrt();
    let facing = if radius > 1e-6 { n[0] / radius } else { 0.0 };
    // 1 at the back, 0.5 on the arms, 0 over the lip (within about 40 degrees of +x)
    let back = smooth01((0.75 - facing) / 1.5);
    let floor = CIRQUE_FLOOR * smooth01(u / 0.3) * (1.0 + 0.15 * r * nz.detail);
    // a ragged crest line
    let u_wall = u + 0.04 * r * nz.detail;
    let wall = if u_wall <= CIRQUE_CREST_U {
        outer
    } else {
        let t = sat((u_wall - CIRQUE_CREST_U) / CIRQUE_HEADWALL_U);
        // concave headwall: steep under the crest, easing onto the floor
        fmath::powf(1.0 - t, 1.25 + 0.5 * sat(sharp))
    };
    let gullies = 1.0 - 0.35 * r * (1.0 - ridge01(nz.detail, sharp));
    floor + back * wall * gullies * (1.0 - CIRQUE_FLOOR)
}

/// Valley Head: high ground (the profile `mass`) cut by a valley with a closed, rounded
/// amphitheatre head at [`VALLEY_HEAD_X`] that opens downhill towards +x; the floor falls from
/// the head to the footprint edge.
fn valley_head(mass: f32, n: [f32; 2], nz: &Noises, r: f32, sharp: f32) -> f32 {
    let mass = mass * (1.0 + 0.04 * r * nz.detail);
    let behind_head = (n[0] - VALLEY_HEAD_X).min(0.0);
    let from_axis = (behind_head * behind_head + n[1] * n[1]).sqrt();
    // a ragged wall line
    let from_axis = from_axis + 0.12 * r * nz.detail * VALLEY_HALF_WIDTH;
    let wall_width = VALLEY_HALF_WIDTH * (0.25 + 0.45 * (1.0 - sat(sharp)));
    let cut = smooth01((VALLEY_HALF_WIDTH - from_axis) / wall_width);
    // the floor leaves the head level (no crease) and runs out level at the open end
    let down = smooth01((n[0] - VALLEY_HEAD_X) / (1.0 - VALLEY_HEAD_X));
    let floor = VALLEY_HEAD_FLOOR * (1.0 - down) * (1.0 + 0.1 * r * nz.detail);
    let walls = terrace(mass, 4.0, sharp);
    let mass = mass + (walls - mass) * 0.3 * cut;
    mass + (mass.min(floor) - mass) * cut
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
        assert_eq!(KIND_OPTIONS.len(), 18);
        assert_eq!(KIND_OPTIONS.len(), Kind::ALL.len());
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
            cell: CellSample {
                level: 0.2,
                rim: 0.5,
                fade: 1.0,
                id: [0, 0],
            },
        };
        for k in Kind::ALL {
            let p = k.default_profile();
            for i in 0..=50 {
                let u = i as f32 / 50.0;
                for n in [[-1.0, 0.0], [0.0, 0.3], [0.5, -0.2], [0.0, 0.0]] {
                    let v = character(k, p, u, n, &nz, 1.0, 1.0, None);
                    assert!(v.is_finite() && v.abs() <= 1.5, "{k:?} u {u}: {v}");
                }
            }
            // at the edge every kind but Impact is (nearly) flat
            let e = character(k, p, 0.0, [0.0, 1.0], &nz, 0.5, 0.5, None);
            assert!(e.abs() < 0.05, "{k:?} edge {e}");
        }
    }

    fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
        (a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])
    }

    fn grid(lattice: Lattice, px: f64) -> CellGrid {
        CellGrid::new(lattice, 1500.0, px, 0.5, 7)
    }

    #[test]
    fn hex_cells_find_the_nearest_centre() {
        let g = grid(Lattice::Hex, 10.0);
        assert_eq!(g.spacing, 150.0);
        for k in 0..2000 {
            let p = [
                k as f64 * 37.3 - 30_000.0,
                (k * k % 977) as f64 * 11.1 - 5000.0,
            ];
            let c = cells(&g, p);
            let near = hex_centre(c.id[0], c.id[1], g.spacing);
            let d = dist2(p, near).sqrt();
            // no other centre of a wide search is nearer
            for j in c.id[1] - 3..=c.id[1] + 3 {
                for i in c.id[0] - 3..=c.id[0] + 3 {
                    let q = hex_centre(i, j, g.spacing);
                    let e = dist2(p, q).sqrt();
                    assert!(e >= d - 1e-9, "{p:?}: {:?} nearer than {:?}", [i, j], c.id);
                }
            }
            assert!(d <= g.spacing / 3f64.sqrt() + 1e-9);
        }
    }

    #[test]
    fn hex_cell_count_per_area_is_the_lattice_density() {
        // A window of whole lattice periods (8 columns, 4 row pairs) holds 64 cells; sampling
        // it finely finds that many distinct cells with their centre inside.
        let g = grid(Lattice::Hex, 1.0);
        let c = g.spacing;
        let (w, h) = (8.0 * c, 8.0 * SQRT3_2 * c);
        let (x0, y0) = (-0.21 * c, -0.37 * c);
        let mut ids = std::collections::BTreeSet::new();
        let steps = 400;
        for j in 0..steps {
            for i in 0..steps {
                let p = [
                    x0 + w * (i as f64 + 0.5) / steps as f64,
                    y0 + h * (j as f64 + 0.5) / steps as f64,
                ];
                let id = cells(&g, p).id;
                let q = hex_centre(id[0], id[1], c);
                if q[0] >= x0 && q[0] < x0 + w && q[1] >= y0 && q[1] < y0 + h {
                    ids.insert(id);
                }
            }
        }
        let expected = w * h / (SQRT3_2 * c * c);
        assert!((expected - 64.0).abs() < 1e-9);
        assert!(
            (ids.len() as f64 - expected).abs() <= 1.0,
            "{} cells",
            ids.len()
        );
    }

    #[test]
    fn plate_cells_find_the_nearest_jittered_site() {
        let g = grid(Lattice::Plates, 10.0);
        let mut sites = [Site::default(); MAX_SITES];
        for k in 0..2000 {
            let p = [
                k as f64 * 53.1 - 40_000.0,
                (k * 31 % 1013) as f64 * 17.7 - 9000.0,
            ];
            let c = cells(&g, p);
            // brute force over a 9 x 9 neighbourhood of grid cells
            let (ci, cj) = (
                (p[0] / g.spacing).floor() as i64,
                (p[1] / g.spacing).floor() as i64,
            );
            let mut best = (f64::INFINITY, [0i64; 2]);
            for dj in [-4i64, 0, 4] {
                for di in [-4i64, 0, 4] {
                    let n = plate_sites(
                        &g,
                        [p[0] + di as f64 * g.spacing, p[1] + dj as f64 * g.spacing],
                        &mut sites,
                    );
                    for s in &sites[..n] {
                        let d2 = dist2(p, s.pos);
                        if d2 < best.0 {
                            best = (d2, s.id);
                        }
                    }
                }
            }
            assert_eq!(c.id, best.1, "{p:?} near cell {ci} {cj}");
        }
    }

    #[test]
    fn cell_levels_are_continuous_across_edges() {
        for lattice in [Lattice::Plates, Lattice::Hex] {
            let g = grid(lattice, 4.0);
            let step = 0.05;
            let mut last = cells(&g, [0.0, 3.0]);
            let mut changes = 0;
            for k in 1..200_000 {
                let p = [k as f64 * step, 3.0 + 0.3 * k as f64 * step];
                let c = cells(&g, p);
                // the steepest step is a level change of 1 over the step band
                let jump = (c.level - last.level).abs() as f64;
                assert!(
                    jump < 4.0 * step / g.step_width,
                    "{lattice:?} at {p:?}: {jump}"
                );
                assert!((c.rim - last.rim).abs() < 0.05, "{lattice:?} rim at {p:?}");
                assert!((0.0..=1.0).contains(&c.level));
                changes += usize::from(c.id != last.id);
                last = c;
            }
            assert!(changes > 10, "{lattice:?}: {changes} cells crossed");
        }
    }

    #[test]
    fn cell_relief_fades_out_below_a_few_pixels() {
        assert_eq!(grid(Lattice::Hex, 100.0).fade, 0.0);
        assert_eq!(grid(Lattice::Hex, 10.0).fade, 1.0);
        let mid = grid(Lattice::Hex, 150.0 / 4.5).fade;
        assert!(mid > 0.0 && mid < 1.0);
        // steps and bevels never get narrower than a pixel
        let coarse = grid(Lattice::Hex, 50.0);
        assert_eq!(coarse.step_width, 50.0);
        assert_eq!(coarse.bevel_width, 50.0);
        assert_eq!(Kind::PlateField.lattice(), Some(Lattice::Plates));
        assert_eq!(Kind::Peak.lattice(), None);
    }

    #[test]
    fn cirque_has_a_high_back_wall_a_low_floor_and_an_open_lip() {
        let nz = Noises::default();
        let at =
            |u: f32, n: [f32; 2]| character(Kind::Cirque, Profile::Bell, u, n, &nz, 0.5, 0.5, None);
        let crest_r = 1.0 - CIRQUE_CREST_U;
        let back = at(CIRQUE_CREST_U, [-crest_r, 0.0]);
        let lip = at(CIRQUE_CREST_U, [crest_r, 0.0]);
        let floor = at(1.0, [0.0, 0.0]);
        assert!(back > 0.9, "back wall {back}");
        assert!(lip < 0.1, "lip {lip}");
        assert!((floor - CIRQUE_FLOOR).abs() < 0.02, "floor {floor}");
        let arm = at(CIRQUE_CREST_U, [0.0, crest_r]);
        assert!(arm > lip && arm < back, "arm {arm}");
        // length (lip to crest) over height at the default Size 3 km and Height 1.5 km
        let ratio = (1.0 + crest_r) * 3000.0 / 1500.0;
        assert!((2.0..=3.5).contains(&ratio), "{ratio}");
    }

    #[test]
    fn valley_head_is_closed_behind_and_open_downhill() {
        let nz = Noises::default();
        let at = |u: f32, n: [f32; 2]| {
            character(
                Kind::ValleyHead,
                Profile::Plateau,
                u,
                n,
                &nz,
                0.5,
                0.5,
                None,
            )
        };
        let plateau = at(0.8, [0.0, 0.6]);
        let head = at(0.8, [VALLEY_HEAD_X + 0.05, 0.0]);
        let behind = at(0.8, [VALLEY_HEAD_X - 0.4, 0.0]);
        let down = at(0.8, [0.6, 0.0]);
        assert!((plateau - 1.0).abs() < 0.05, "plateau {plateau}");
        assert!((behind - 1.0).abs() < 0.05, "behind the head {behind}");
        assert!(head < 0.5 && down < head, "head {head}, downhill {down}");
    }
}
