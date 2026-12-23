//! `paint.sketch_height`: heights sketched with the Paint tool (Raise, Ridge, Carve, Flatten).
//! Pointwise.
//!
//! The strokes are the core stroke model (`terrane_core::paint::Stroke`), with values in metres.
//! The start height `h0` is the optional `height` input, or `base` without one. The layer's bake
//! (if any) is added as an offset: `g = h0 + (bake - background)`. Then every stroke is applied
//! in order with the core formula `v' = (1 - a) v + a target(v)`, `a = cover * opacity`
//! ([`apply`]; the core `PaintOp::apply` with the start height as the Erase target):
//!
//! | Tool (viewport) | Stroke op | Effect |
//! |---|---|---|
//! | Raise | `Add` | adds `value` metres |
//! | Ridge | `MaxWith` | lifts the ground to at least `value` metres (a crest line) |
//! | Carve | `Subtract` | removes `value` metres |
//! | Flatten | `FlattenTo` | moves the ground towards `value` metres |
//! | (Paint, MinWith) | `Paint`, `MinWith` | towards `value`; down to at most `value` |
//! | (Erase) | `Erase` | back towards the start height `h0` |
//!
//! The cross profile of a stroke is its radius and hardness (the flat inner part) together
//! with the node's `profile`, which shapes the falloff `s = (t - hardness) / (1 - hardness)`
//! (`t = distance / radius`): Smooth `1 - smoothstep(s)` (the core coverage), Sharp
//! `(1 - s)^2` (sharp crests and V-shaped cuts, concave flanks), Round `(1 - s^2)^2` (broad
//! round tops). All three meet the ground with zero slope, so stroke edges never show.
//!
//! One difference to the core targets: MaxWith and MinWith use a smooth maximum and minimum
//! ([`soft_max`], blend width `SOFT_FRACTION * |value|`), so where a Ridge meets ground of its
//! own height there is no crease line. Far from that height (more than the blend width) they
//! equal the core `max` / `min`. With Smooth, no input, `base` equal to the layer background
//! and no MaxWith or MinWith strokes, the result equals `PaintLayer::render(.., Height)` bit
//! for bit.
//!
//! `naturalize` adds ridged fBm scaled by the sketched height `d = v - h0`:
//! `out = v + naturalize * NATURALIZE_GAIN * d * w * n(x, y)`. The weight `w` starts at 1 and
//! every stroke blends it like a value (`w' = (1 - a) w + a target`) towards 0 for Flatten and
//! Paint strokes (a flattened area stays flat) and towards 1 for the others. `n` is a ridged
//! gradient fBm of period `detail_size` (octaves down to about four pixels, at most
//! [`MAX_OCTAVES`]) keyed by the node seed and `seed`. Unsketched ground (`d = 0`) is never
//! changed. Every value depends only on the world pixel, so tiles equal the whole image bit for
//! bit.

use crate::common::{Cancel, layer_of, num};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{Grid, NoiseKey, WPos};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::ops::par;
use terrane_core::paint::{
    BBoxIndex, PaintLayer, PaintOp, SparseBake, Stroke, coverage, segment_distance,
};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::{DRect, Region};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Scale of the naturalize detail: at `naturalize = 1` the detail is about +-50 % of the
/// sketched height.
pub const NATURALIZE_GAIN: f32 = 0.5;
/// Most octaves of the naturalize detail.
pub const MAX_OCTAVES: u32 = 8;
/// Amplitude factor per octave of the naturalize detail (below 0.5: calmer fine detail).
pub const DETAIL_GAIN: f32 = 0.45;
/// Salt of the naturalize noise key.
const SALT: u32 = 0x5e7c_0001;

/// The cross-profile shapes.
pub const PROFILES: &[(&str, &str)] =
    &[("smooth", "Smooth"), ("sharp", "Sharp"), ("round", "Round")];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "strokes",
        "Strokes",
        ParamKind::Paint {
            kind: FieldKind::Height,
        },
    )
    .help("The strokes you draw with the Raise, Ridge, Carve and Flatten tools. Values are metres."),
    num(
        "base",
        "Base height",
        (-20_000.0, 20_000.0),
        (0.0, 4_096.0),
        0.0,
        Unit::Metres,
    )
    .help("Start height where no Height input is connected, in metres."),
    ParamSpec::new(
        "profile",
        "Profile",
        ParamKind::Enum {
            options: PROFILES,
            default: "smooth",
        },
    )
    .ui(UiHint::Segmented)
    .help("Shape across a stroke. Smooth is soft, Sharp gives sharp crests, Round gives broad round tops."),
    num(
        "naturalize",
        "Naturalize",
        (0.0, 1.0),
        (0.0, 1.0),
        0.0,
        Unit::Ratio,
    )
    .help("Adds natural ridges and gullies to the sketched shapes. 0 keeps them smooth.")
    .mutation(0.3),
    num(
        "detail_size",
        "Detail size",
        (5.0, 50_000.0),
        (50.0, 5_000.0),
        600.0,
        Unit::Metres,
    )
    .help("Size of the largest naturalize ridges, in metres.")
    .mutation(0.3),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .help("Change it for another naturalize pattern."),
];

/// The spec as a constant (test fixtures copy it).
pub const SPEC_CONST: NodeSpec = NodeSpec {
    help: "Draw mountains, ridges, valleys and flats with the Paint tool. Strokes raise, carve \
           or level the ground. Naturalize adds ridges so the shapes look less drawn.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height).optional()],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 270.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 2,
    },
    ..NodeSpec::new("paint.sketch_height", "Sketch Height", "paint")
};

pub static SPEC: NodeSpec = SPEC_CONST;

/// The falloff shape across a stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Smooth,
    Sharp,
    Round,
}

impl Profile {
    pub fn from_id(id: &str) -> Result<Self, NodeError> {
        match id {
            "smooth" => Ok(Profile::Smooth),
            "sharp" => Ok(Profile::Sharp),
            "round" => Ok(Profile::Round),
            other => Err(NodeError::bad_param(
                "profile",
                format!("unknown profile `{other}`"),
            )),
        }
    }

    /// Coverage at `t = distance / radius` for `hardness`: 1 for `t <= hardness`, 0 for
    /// `t >= 1`. Smooth is exactly `terrane_core::paint::coverage`.
    pub fn cover(self, t: f64, hardness: f32) -> f32 {
        if self == Profile::Smooth {
            return coverage(t, hardness);
        }
        if t.is_nan() || t >= 1.0 {
            return 0.0;
        }
        let h = (hardness as f64).clamp(0.0, 1.0);
        if t <= h {
            return 1.0;
        }
        let s = ((t - h) / (1.0 - h)).clamp(0.0, 1.0);
        match self {
            Profile::Sharp => ((1.0 - s) * (1.0 - s)) as f32,
            _ => {
                let q = 1.0 - s * s;
                (q * q) as f32
            }
        }
    }
}

/// Sketch Height settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchSettings {
    pub base: f32,
    pub profile: Profile,
    pub naturalize: f32,
    pub detail_size: f32,
    /// Seed of the naturalize noise (node seed combined with the `seed` param).
    pub seed: u64,
}

impl SketchSettings {
    /// Reads the settings; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let base = p.float32("base")?;
        let naturalize = p.float32("naturalize")?;
        let detail_size = p.float32("detail_size")?;
        if !(base.is_finite() && naturalize.is_finite() && detail_size.is_finite()) {
            return Err(NodeError::bad_param("base", "values must be finite"));
        }
        Ok(Self {
            base,
            profile: Profile::from_id(p.choice("profile")?)?,
            naturalize: naturalize.clamp(0.0, 1.0),
            detail_size: detail_size.max(1.0),
            seed: combine_seeds(node_seed, p.seed("seed")?),
        })
    }

    /// The naturalize noise for pixels of `px` metres (`None` when naturalize is 0).
    pub fn detail_plan(&self, px: f64) -> Result<Option<FbmPlan>, NodeError> {
        if self.naturalize <= 0.0 {
            return Ok(None);
        }
        let octaves = octaves_for(self.detail_size, px, MAX_OCTAVES);
        let f = Fbm::new(
            NoiseKey::new(self.seed, SALT),
            Basis::Gradient,
            FbmMode::Ridged,
            self.detail_size,
            octaves,
            2.0,
            DETAIL_GAIN,
        )?;
        Ok(Some(f.plan()?))
    }
}

/// Blend width of the smooth MaxWith / MinWith, as a fraction of the stroke value.
pub const SOFT_FRACTION: f64 = 0.15;

/// Smooth maximum of `a` and `b` with blend width `k` (polynomial, C1):
/// `max(a, b) + h^2 k / 4`, `h = max(k - |a - b|, 0) / k`. Equals `max` when `|a - b| >= k`
/// or `k <= 0`.
pub fn soft_max(a: f64, b: f64, k: f64) -> f64 {
    let m = a.max(b);
    if k <= 0.0 {
        return m;
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    m + h * h * k * 0.25
}

/// Smooth minimum, `-soft_max(-a, -b, k)`.
pub fn soft_min(a: f64, b: f64, k: f64) -> f64 {
    -soft_max(-a, -b, k)
}

/// One stroke step at a pixel: `(1 - a) v + a target(v)` in f64, stored f32 (exactly `v` at
/// `a <= 0`). `h0` is the start height (the Erase target). MaxWith and MinWith use
/// [`soft_max`] / [`soft_min`]; every other op is the core `PaintOp::apply`.
pub fn apply(op: PaintOp, v: f32, value: f32, h0: f32, a: f32) -> f32 {
    let k = SOFT_FRACTION * (value as f64).abs();
    let t = match op {
        PaintOp::MaxWith => soft_max(v as f64, value as f64, k),
        PaintOp::MinWith => soft_min(v as f64, value as f64, k),
        _ => return op.apply(v, value, h0, a),
    };
    if a <= 0.0 {
        return v;
    }
    let a = a.min(1.0) as f64;
    ((1.0 - a) * v as f64 + a * t) as f32
}

/// Octaves from `period` down to about four pixels of `px`, 1..=`max`.
pub fn octaves_for(period: f32, px: f64, max: u32) -> u32 {
    let mut n = 1;
    let mut p = period as f64 / 2.0;
    while n < max && p >= 4.0 * px {
        n += 1;
        p /= 2.0;
    }
    n
}

/// World rectangle of the pixel centres of rows `rows` of `r`.
fn rows_rect(r: &Region, rows: &std::ops::Range<u32>) -> DRect {
    let [ix, iy] = r.world_px();
    let px = r.px;
    DRect {
        min: DVec2::new(
            (ix as f64 + 0.5) * px,
            ((iy + rows.start as i64) as f64 + 0.5) * px,
        ),
        max: DVec2::new(
            ((ix + r.w as i64 - 1) as f64 + 0.5) * px,
            ((iy + rows.end as i64 - 1) as f64 + 0.5) * px,
        ),
    }
}

/// World pixel indices whose centres can lie in `[lo, hi]` (one pixel of margin).
fn index_span(lo: f64, hi: f64, px: f64) -> (i64, i64) {
    (
        (lo / px - 0.5).floor() as i64 - 1,
        (hi / px - 0.5).ceil() as i64 + 1,
    )
}

/// Sketch Height on `start`'s region: `start` holds the start height `h0` (the input or the
/// base). Returns the height field.
pub fn render(
    layer: Option<&PaintLayer>,
    start: &Field,
    s: &SketchSettings,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    if start.channels != 1 {
        return Err(NodeError::Contract(
            "Sketch Height: the start field needs one channel".into(),
        ));
    }
    let mut out = start.clone();
    out.kind = FieldKind::Height;
    let Some(layer) = layer else {
        return Ok(out);
    };
    layer.validate()?;
    let r = start.region;
    let plan = if layer.bounds().is_some() {
        s.detail_plan(r.px)?
    } else {
        None
    };
    let naturalize = match plan {
        Some(plan) => Some(Naturalize {
            plan,
            grid: Grid::from_region(&r)?,
            k: s.naturalize * NATURALIZE_GAIN,
        }),
        None => None,
    };
    let index = layer.index();
    let w = r.w as usize;
    let h0_all = start.data();
    par::for_rows_mut(&mut out, |rows, band| {
        if cancel.is_set() || w == 0 {
            return;
        }
        let first = rows.start as usize * w;
        let h0_band = &h0_all[first..first + band.len()];
        let rows = BandRows { r, rows };
        if let Some(b) = layer.bake() {
            add_bake_offset(band, &rows, b, layer.background);
        }
        let mut wt = if naturalize.is_some() {
            vec![1.0f32; band.len()]
        } else {
            Vec::new()
        };
        apply_strokes(band, h0_band, &mut wt, &rows, layer, &index, s.profile);
        if let Some(nat) = &naturalize {
            naturalize_band(band, h0_band, &wt, &rows, nat);
        }
    });
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    Ok(out)
}

/// A band of rows of the region being rendered.
struct BandRows {
    r: Region,
    rows: std::ops::Range<u32>,
}

impl BandRows {
    /// Pixels per row.
    fn w(&self) -> usize {
        self.r.w as usize
    }

    /// Offset of row `y` (region row) in the band.
    fn offset(&self, y: u32) -> usize {
        (y - self.rows.start) as usize * self.w()
    }
}

/// Step 3 settings: the detail noise, its grid and the gain `naturalize * NATURALIZE_GAIN`.
struct Naturalize {
    plan: FbmPlan,
    grid: Grid,
    k: f32,
}

/// Step 1: the bake as an offset over the start height (`bake - background`).
fn add_bake_offset(band: &mut [f32], rows: &BandRows, b: &SparseBake, bg: f32) {
    let (w, px) = (rows.w(), rows.r.px);
    let [ix0, iy0] = rows.r.world_px();
    for y in rows.rows.clone() {
        let o = rows.offset(y);
        let iy = iy0 + y as i64;
        let row = &mut band[o..o + w];
        for (x, v) in row.iter_mut().enumerate() {
            let bv = if b.px() == px {
                b.value_at_index(ix0 + x as i64, iy, bg)
            } else {
                let c = DVec2::new(((ix0 + x as i64) as f64 + 0.5) * px, (iy as f64 + 0.5) * px);
                b.sample(c, bg)
            };
            if bv != bg {
                *v = (*v as f64 + (bv as f64 - bg as f64)) as f32;
            }
        }
    }
}

/// Step 2: the strokes in order. `wt` is the naturalize weight (empty without naturalize):
/// every stroke blends it towards [`naturalize_target`].
fn apply_strokes(
    band: &mut [f32],
    h0_band: &[f32],
    wt: &mut [f32],
    rows: &BandRows,
    layer: &PaintLayer,
    index: &BBoxIndex,
    profile: Profile,
) {
    let (w, px) = (rows.w(), rows.r.px);
    let [ix0, iy0] = rows.r.world_px();
    let band_rect = rows_rect(&rows.r, &rows.rows);
    let mut segs: Vec<(DVec2, DVec2)> = Vec::new();
    for si in index.query(&band_rect) {
        let Some(st) = layer.strokes().get(si) else {
            continue;
        };
        stroke_segments_in_band(st, &band_rect, &mut segs);
        if segs.is_empty() {
            continue;
        }
        let Some((x_lo, x_hi, y_lo, y_hi)) = stroke_pixel_span(st, rows) else {
            continue;
        };
        let target = naturalize_target(st.op);
        for y in y_lo..=y_hi {
            let cy = ((iy0 + y) as f64 + 0.5) * px;
            let o = (y as usize - rows.rows.start as usize) * w;
            let row = &mut band[o..o + w];
            let h0_row = &h0_band[o..o + w];
            let mut wt_row = wt.get_mut(o..o + w);
            for x in x_lo..=x_hi {
                let p = DVec2::new(((ix0 + x) as f64 + 0.5) * px, cy);
                let d = segs
                    .iter()
                    .map(|&(a, b)| segment_distance(p, a, b))
                    .fold(f64::INFINITY, f64::min);
                let a = profile.cover(d / st.radius, st.hardness) * st.opacity;
                let xi = x as usize;
                row[xi] = apply(st.op, row[xi], st.value, h0_row[xi], a);
                if let Some(wr) = wt_row.as_deref_mut()
                    && a > 0.0
                {
                    let am = a.min(1.0);
                    wr[xi] = (1.0 - am) * wr[xi] + am * target;
                }
            }
        }
    }
}

/// The naturalize weight a stroke blends towards: 0 for Flatten and Paint (a flattened area
/// stays flat), 1 for every other op.
fn naturalize_target(op: PaintOp) -> f32 {
    if matches!(op, PaintOp::FlattenTo | PaintOp::Paint) {
        0.0
    } else {
        1.0
    }
}

/// The segments of stroke `st` whose boxes reach into the rows of `band_rect`, into `segs`.
fn stroke_segments_in_band(st: &Stroke, band_rect: &DRect, segs: &mut Vec<(DVec2, DVec2)>) {
    segs.clear();
    for k in 0..st.segment_count() {
        let sb = st.segment_bbox(k);
        if sb.min.y <= band_rect.max.y && band_rect.min.y <= sb.max.y {
            segs.push(st.segment(k));
        }
    }
}

/// The region pixels `x_lo..=x_hi`, `y_lo..=y_hi` of the band that stroke `st` can touch;
/// `None` when it misses the band.
fn stroke_pixel_span(st: &Stroke, rows: &BandRows) -> Option<(i64, i64, i64, i64)> {
    let [ix0, iy0] = rows.r.world_px();
    let px = rows.r.px;
    let bb = st.bbox();
    let (sx0, sx1) = index_span(bb.min.x, bb.max.x, px);
    let (sy0, sy1) = index_span(bb.min.y, bb.max.y, px);
    let x_lo = (sx0 - ix0).max(0);
    let x_hi = (sx1 - ix0).min(rows.r.w as i64 - 1);
    let y_lo = (sy0 - iy0).max(rows.rows.start as i64);
    let y_hi = (sy1 - iy0).min(rows.rows.end as i64 - 1);
    (x_lo <= x_hi && y_lo <= y_hi).then_some((x_lo, x_hi, y_lo, y_hi))
}

/// Step 3: ridged detail scaled by the sketched height `v - h0` and the weight `wt`; rows
/// with no sketched pixel are skipped.
fn naturalize_band(
    band: &mut [f32],
    h0_band: &[f32],
    wt: &[f32],
    rows: &BandRows,
    nat: &Naturalize,
) {
    let w = rows.w();
    let mut ps = vec![WPos::default(); w];
    let mut n = vec![0.0f32; w];
    for y in rows.rows.clone() {
        let o = rows.offset(y);
        let row = &mut band[o..o + w];
        let h0_row = &h0_band[o..o + w];
        let wt_row = &wt[o..o + w];
        if row.iter().zip(h0_row).all(|(v, h)| v == h) {
            continue;
        }
        for (x, p) in ps.iter_mut().enumerate() {
            *p = nat.grid.center(x as u32, y);
        }
        nat.plan.eval_many(&ps, &mut n);
        for (((v, &h), &nv), &wv) in row.iter_mut().zip(h0_row).zip(&n).zip(wt_row) {
            let d = *v - h;
            if d != 0.0 {
                *v += nat.k * d * wv * nv;
            }
        }
    }
}

/// The start height on `r`: the input cropped to `r`, or `base` everywhere.
pub fn start_field(input: Option<&Field>, base: f32, r: Region) -> Result<Field, NodeError> {
    match input {
        Some(f) => {
            let mut c = if f.region == r {
                f.clone()
            } else {
                f.crop(&r)?
            };
            c.kind = FieldKind::Height;
            Ok(c)
        }
        None => Ok(Field::filled(FieldKind::Height, r, base)),
    }
}

/// Evaluates a Sketch Height with the given layer (the node reads it from its resource).
pub fn eval_with(ctx: &mut EvalCtx, layer: Option<&PaintLayer>) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let s = SketchSettings::from_params(ctx.p(), ctx.seed())?;
    let r = ctx.region();
    let start = start_field(ctx.field("height"), s.base, r)?;
    let cancel = Cancel::of(ctx);
    let out = render(layer, &start, &s, &cancel)?;
    ctx.cancelled()?;
    ctx.set("height", out);
    Ok(())
}

/// The Sketch Height node.
pub struct SketchHeight;

impl Node for SketchHeight {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let layer = layer_of(ctx, "strokes", "Sketch Height")?;
        eval_with(ctx, layer.as_ref())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::testutil::height_layer;
    use terrane_core::ctx::MemBackend;
    use terrane_core::data::ResourceId;
    use terrane_core::paint::Stroke;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    fn settings(profile: Profile, naturalize: f32) -> SketchSettings {
        SketchSettings {
            base: 0.0,
            profile,
            naturalize,
            detail_size: 600.0,
            seed: 7,
        }
    }

    fn whole(res: u32) -> Region {
        WorldInfo::default().grid_region(res)
    }

    fn get(f: &Field, x: f64, y: f64) -> f32 {
        let px = f.region.px;
        f.get((x / px) as u32, (y / px) as u32, 0).unwrap()
    }

    fn one(st: Stroke, start: &Field, profile: Profile) -> Field {
        let mut l = PaintLayer::new();
        l.push(st).unwrap();
        render(Some(&l), start, &settings(profile, 0.0), &Cancel::default()).unwrap()
    }

    #[test]
    fn profiles_by_hand() {
        for p in [Profile::Smooth, Profile::Sharp, Profile::Round] {
            assert_eq!(p.cover(0.0, 0.0), 1.0);
            assert_eq!(p.cover(0.3, 0.5), 1.0);
            assert_eq!(p.cover(1.0, 0.0), 0.0);
            assert_eq!(p.cover(2.0, 0.0), 0.0);
            assert_eq!(p.cover(f64::NAN, 0.0), 0.0);
        }
        assert_eq!(Profile::Sharp.cover(0.5, 0.0), 0.25);
        assert_eq!(Profile::Sharp.cover(0.75, 0.5), 0.25);
        assert!((Profile::Round.cover(0.6, 0.0) - 0.4096).abs() < 1e-6);
        assert_eq!(Profile::Smooth.cover(0.5, 0.0), 0.5);
        for t in [0.1, 0.37, 0.8] {
            assert_eq!(Profile::Smooth.cover(t, 0.2), coverage(t, 0.2));
            // Round >= Sharp everywhere.
            assert!(Profile::Round.cover(t, 0.0) >= Profile::Sharp.cover(t, 0.0));
            // Zero slope at the foot: tiny values just inside the radius.
            for p in [Profile::Smooth, Profile::Sharp, Profile::Round] {
                assert!(p.cover(0.999, 0.0) < 1e-4, "{p:?}");
            }
        }
        assert_eq!(Profile::from_id("sharp").unwrap(), Profile::Sharp);
        assert!(Profile::from_id("square").is_err());
    }

    #[test]
    fn soft_max_and_min() {
        assert_eq!(soft_max(3.0, 10.0, 2.0), 10.0);
        assert_eq!(soft_max(10.0, 3.0, 0.0), 10.0);
        assert_eq!(soft_max(5.0, 5.0, 4.0), 6.0);
        assert_eq!(soft_min(5.0, 5.0, 4.0), 4.0);
        assert_eq!(soft_min(-3.0, 8.0, 1.0), -3.0);
        // Continuous slope across a = b: small steps give small changes.
        let f = |a: f64| soft_max(a, 100.0, 15.0);
        for a in [80.0, 90.0, 99.0, 100.0, 101.0, 110.0, 120.0] {
            let d = (f(a + 1e-3) - f(a - 1e-3)) / 2e-3;
            assert!((0.0..=1.0 + 1e-9).contains(&d), "{a} {d}");
            assert!(f(a) >= a.max(100.0));
        }
        // apply: exact v at a = 0, exactly the soft target at a = 1, core for other ops.
        assert_eq!(apply(PaintOp::MaxWith, 50.0, 400.0, 0.0, 0.0), 50.0);
        assert_eq!(apply(PaintOp::MaxWith, 50.0, 400.0, 0.0, 1.0), 400.0);
        assert_eq!(apply(PaintOp::MaxWith, 400.0, 400.0, 0.0, 1.0), 415.0);
        assert_eq!(apply(PaintOp::MinWith, 400.0, 400.0, 0.0, 1.0), 385.0);
        for op in [PaintOp::Add, PaintOp::Erase, PaintOp::FlattenTo] {
            assert_eq!(
                apply(op, 10.0, 30.0, 5.0, 0.3),
                op.apply(10.0, 30.0, 5.0, 0.3)
            );
        }
    }

    #[test]
    fn octaves_down_to_four_pixels() {
        assert_eq!(octaves_for(600.0, 64.0, 8), 2); // 300 >= 256, 150 < 256
        assert_eq!(octaves_for(600.0, 1.0, 8), 8);
        assert_eq!(octaves_for(10.0, 100.0, 8), 1);
    }

    /// Smooth, no input, base = background, no MaxWith / MinWith: the core render, bit for bit
    /// (with a bake, at the bake's pixel size and at another).
    #[test]
    fn smooth_without_input_equals_the_core_render() {
        let mut l = PaintLayer::new();
        l.set_bake(height_layer().bake().cloned());
        for st in height_layer().strokes() {
            if !matches!(st.op, PaintOp::MaxWith | PaintOp::MinWith) {
                l.push(st.clone()).unwrap();
            }
        }
        assert_eq!(l.len(), 5);
        for res in [256, 200, 512] {
            let r = whole(res);
            let core = l.render(r, FieldKind::Height).unwrap();
            let start = start_field(None, l.background, r).unwrap();
            let out = render(
                Some(&l),
                &start,
                &settings(Profile::Smooth, 0.0),
                &Cancel::default(),
            )
            .unwrap();
            assert!(out.bits_eq(&core), "res {res}");
        }
    }

    /// One stroke of every op over a 1000 m start height (hard dab, 1000 m radius, 128 m px).
    #[test]
    fn each_op_by_hand() {
        let r = whole(128);
        let start = Field::filled(FieldKind::Height, r, 1000.0);
        let dab = |op| Stroke::dab(op, [8000.0, 8000.0], 1000.0).hardness(1.0);
        let cases = [
            (PaintOp::Add, 250.0, 1250.0),
            (PaintOp::Subtract, 250.0, 750.0),
            (PaintOp::Paint, 250.0, 250.0),
            (PaintOp::FlattenTo, 600.0, 600.0),
            (PaintOp::MaxWith, 1400.0, 1400.0),
            (PaintOp::MaxWith, 400.0, 1000.0),
            (PaintOp::MinWith, 400.0, 400.0),
            (PaintOp::MinWith, 1400.0, 1000.0),
            (PaintOp::Erase, 0.0, 1000.0),
        ];
        for (op, value, inside) in cases {
            let out = one(dab(op).value(value), &start, Profile::Smooth);
            assert_eq!(get(&out, 8000.0, 8000.0), inside, "{op:?} {value}");
            assert_eq!(get(&out, 8000.0, 8800.0), inside, "{op:?} {value}");
            assert_eq!(get(&out, 8000.0, 9300.0), 1000.0, "{op:?} outside");
        }
        // Half opacity: half way.
        let out = one(
            dab(PaintOp::Add).value(200.0).opacity(0.5),
            &start,
            Profile::Sharp,
        );
        assert_eq!(get(&out, 8000.0, 8000.0), 1100.0);
        // Erase restores the start height after a raise.
        let mut l = PaintLayer::new();
        l.push(dab(PaintOp::Add).value(300.0)).unwrap();
        l.push(Stroke::dab(PaintOp::Erase, [8000.0, 8000.0], 400.0).hardness(1.0))
            .unwrap();
        let out = render(
            Some(&l),
            &start,
            &settings(Profile::Smooth, 0.0),
            &Cancel::default(),
        )
        .unwrap();
        assert_eq!(get(&out, 8000.0, 8000.0), 1000.0);
        assert_eq!(get(&out, 8000.0, 8700.0), 1300.0);
    }

    /// Sharp and Round on a soft ridge: the half-radius values follow the profile formulas.
    #[test]
    fn cross_profiles_on_a_ridge() {
        let r = whole(256); // 64 m pixels, centres at 32 + 64 k
        let start = Field::filled(FieldKind::Height, r, 0.0);
        // A ridge along x = 8032 (a pixel-centre column), radius 1024 m, height 400 m.
        let ridge = Stroke::new(
            PaintOp::MaxWith,
            vec![[8032.0, 0.0], [8032.0, 16384.0]],
            1024.0,
        )
        .hardness(0.0)
        .value(400.0);
        let at = |f: &Field, dx: f64| get(f, 8032.0 + dx, 8032.0);
        let sharp = one(ridge.clone(), &start, Profile::Sharp);
        assert_eq!(at(&sharp, 0.0), 400.0);
        assert!((at(&sharp, 512.0) - 100.0).abs() < 1e-3);
        assert!((at(&sharp, 768.0) - 25.0).abs() < 1e-3);
        let round = one(ridge.clone(), &start, Profile::Round);
        assert!((at(&round, 512.0) - 400.0 * 0.5625).abs() < 1e-3);
        let smooth = one(ridge, &start, Profile::Smooth);
        assert!((at(&smooth, 512.0) - 200.0).abs() < 1e-3);
        assert!((at(&smooth, 256.0) - 400.0 * 0.84375).abs() < 1e-3);
        assert_eq!(at(&smooth, 1100.0), 0.0);
    }

    #[test]
    fn the_input_is_the_start_and_erase_target() {
        let r = whole(128);
        let mut input = Field::new(FieldKind::Height, r);
        for y in 0..r.h {
            for x in 0..r.w {
                input.set(x, y, 0, 100.0 + x as f32 * 3.0 + y as f32);
            }
        }
        let l = height_layer();
        let s = SketchSettings {
            naturalize: 0.6,
            ..settings(Profile::Round, 0.0)
        };
        let out = render(Some(&l), &input, &s, &Cancel::default()).unwrap();
        // Far from every stroke and the bake: the input, bit for bit (naturalize adds nothing
        // where nothing is sketched).
        assert_eq!(get(&out, 16000.0, 300.0), get(&input, 16000.0, 300.0));
        // Under the Flatten dab (hardness 0.6, radius 900): its value, plus detail.
        let v = get(&out, 12000.0, 6000.0);
        assert!(v.is_finite());
        assert!(out.all_finite());
        // The node with the input wired gives the same.
        let mut params = Params::defaults(SPEC.params);
        params.set("strokes", ParamValue::Paint(Some(ResourceId(1))));
        params.set("profile", ParamValue::Enum("round".into()));
        params.set("naturalize", ParamValue::Float(0.6));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params)
            .unwrap()
            .input("height", input.clone())
            .resource(ResourceId(1), l.to_resource().unwrap());
        b.run(&SketchHeight).unwrap();
        let node_out = b.output_field("height").unwrap();
        let node_s =
            SketchSettings::from_params(&Params::normalize(SPEC.params, &params).unwrap(), 0);
        let expect = render(Some(&l), &input, &node_s.unwrap(), &Cancel::default()).unwrap();
        assert!(node_out.bits_eq(&expect));
    }

    #[test]
    fn naturalize_scales_with_the_sketched_height() {
        let r = whole(512); // 32 m pixels
        let start = Field::filled(FieldKind::Height, r, 200.0);
        let mut l = PaintLayer::new();
        l.push(Stroke::dab(PaintOp::Add, [5000.0, 8000.0], 2500.0).value(1000.0))
            .unwrap();
        l.push(Stroke::dab(PaintOp::Add, [11000.0, 8000.0], 2500.0).value(100.0))
            .unwrap();
        let c = Cancel::default();
        let plain = render(Some(&l), &start, &settings(Profile::Smooth, 0.0), &c).unwrap();
        let nat = render(Some(&l), &start, &settings(Profile::Smooth, 1.0), &c).unwrap();
        // Detail amplitude around each dab centre, relative to its height.
        let dev = |cx: f64| {
            let mut m = 0.0f32;
            for k in -20..=20 {
                let x = cx + k as f64 * 40.0;
                m = m.max((get(&nat, x, 8000.0) - get(&plain, x, 8000.0)).abs());
            }
            m
        };
        let (big, small) = (dev(5000.0), dev(11000.0));
        assert!(big > 50.0, "{big}");
        assert!(big <= 1000.0 * NATURALIZE_GAIN + 1e-3);
        assert!(small <= 100.0 * NATURALIZE_GAIN + 1e-3);
        assert!(big > 4.0 * small, "{big} {small}");
        // Nothing changes where nothing is sketched.
        assert_eq!(get(&nat, 16000.0, 16000.0), 200.0);
        // A Flatten over the big dab removes the detail inside its hard core.
        let mut lf = l.clone();
        lf.push(
            Stroke::dab(PaintOp::FlattenTo, [5000.0, 8000.0], 1200.0)
                .hardness(0.8)
                .value(700.0),
        )
        .unwrap();
        let flat = render(Some(&lf), &start, &settings(Profile::Smooth, 1.0), &c).unwrap();
        for k in -20..=20 {
            assert_eq!(get(&flat, 5000.0 + k as f64 * 40.0, 8000.0), 700.0);
        }
        // A different seed gives different detail.
        let other = render(
            Some(&l),
            &start,
            &SketchSettings {
                seed: 8,
                ..settings(Profile::Smooth, 1.0)
            },
            &c,
        )
        .unwrap();
        assert!(!other.bits_eq(&nat));
    }

    #[test]
    fn tiles_equal_the_whole_and_cancel_stops() {
        let l = height_layer();
        let r = whole(384);
        let s = settings(Profile::Sharp, 0.7);
        let c = Cancel::default();
        let start = Field::filled(FieldKind::Height, r, 50.0);
        let full = render(Some(&l), &start, &s, &c).unwrap();
        let [ix, iy] = r.world_px();
        for (x0, y0, w, h) in [(0, 0, 129, 97), (129, 97, 255, 287), (300, 11, 84, 300)] {
            let t = Region::on_grid(r.px, ix + x0, iy + y0, w, h);
            let tile = render(Some(&l), &start.crop(&t).unwrap(), &s, &c).unwrap();
            assert!(tile.bits_eq(&full.crop(&t).unwrap()), "tile {x0} {y0}");
        }
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert!(matches!(
            render(Some(&l), &start, &s, &Cancel(Some(flag))),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn settings_and_start_field() {
        let p = Params::defaults(SPEC.params);
        let s = SketchSettings::from_params(&p, 3).unwrap();
        assert_eq!(s.profile, Profile::Smooth);
        assert_eq!(s.naturalize, 0.0);
        assert!(s.detail_plan(10.0).unwrap().is_none());
        let s2 = SketchSettings {
            naturalize: 0.5,
            ..s.clone()
        };
        assert_eq!(s2.detail_plan(10.0).unwrap().unwrap().octaves.len(), 4);
        let mut bad = p.clone();
        bad.set("profile", ParamValue::Enum("square".into()));
        assert!(SketchSettings::from_params(&bad, 3).is_err());
        let r = whole(64);
        let f = start_field(None, 12.5, r).unwrap();
        assert!(f.data().iter().all(|&v| v == 12.5));
        let big = Field::filled(FieldKind::Scalar, r.expand_px(3), 4.0);
        let c = start_field(Some(&big), 0.0, r).unwrap();
        assert_eq!(c.region, r);
        assert_eq!(c.kind, FieldKind::Height);
        assert!(
            render(None, &c, &s, &Cancel::default())
                .unwrap()
                .bits_eq(&c)
        );
    }
}
