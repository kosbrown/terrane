//! Definition of done of E7: deliberately broken sample nodes are each caught by the matching
//! conformance rule; good sample nodes of every locality pass every rule; the bless flow works.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{
    ConformanceCfg, GlobalState, InputPlan, InputRequest, Node, SimState, halo_px,
};
use terrane_core::ops::{blur, fmath, hash, volume};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, Rule, check_pack};
use terrane_testkit::fixtures::{self, Terrain};
use terrane_testkit::golden::{Golden, GoldenError, GoldenOutcome};
use terrane_testkit::images::{self, ShadeOpts};

// ---- helpers --------------------------------------------------------------------------------

fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.into()))
}

const H_IN: &[InputSpec] = &[InputSpec::new("height", "Height", PortKind::Height)];
const H_OUT: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];

/// A Pointwise spec: height in, height out, primary pair.
macro_rules! pointwise {
    ($name:ident, $id:expr, $params:expr) => {
        static $name: NodeSpec = NodeSpec {
            params: $params,
            inputs: H_IN,
            outputs: H_OUT,
            primary: Some(("height", "height")),
            ..NodeSpec::new($id, "Sample", "sample")
        };
    };
}

/// `out[i] = f(world_x, world_y, h)` on the region.
fn map_pointwise(ctx: &mut EvalCtx, f: impl Fn(i64, i64, f32) -> f32) -> Result<(), NodeError> {
    let r = ctx.region();
    let h = input(ctx, "height")?.crop(&r)?;
    let [ox, oy] = r.world_px();
    let mut o = h.clone();
    for y in 0..r.h {
        if y % 64 == 0 {
            ctx.cancelled()?;
        }
        for (x, v) in o.row_mut(y).iter_mut().enumerate() {
            *v = f(ox + x as i64, oy + y as i64, *v);
        }
    }
    ctx.set("height", o);
    Ok(())
}

/// Separable box mean of channel 0 with radius `rad` px, written on `out` (`src` must cover
/// `out` grown by `rad`). Fixed summation order per pixel.
fn box_blur(src: &Field, out: Region, rad: u32) -> Result<Field, NodeError> {
    let grown = out.expand_px(rad);
    let [ax, ay] = src
        .region
        .offset_of(&grown)
        .ok_or_else(|| NodeError::Contract("box_blur: source does not cover the halo".into()))?;
    let (gw, gh) = (grown.w as usize, grown.h as usize);
    let rad = rad as usize;
    // horizontal pass on the grown rows, output columns only
    let mut tmp = vec![0f64; out.w as usize * gh];
    for y in 0..gh {
        let row = src.row(ay + y as u32);
        for x in 0..out.w as usize {
            let mut s = 0f64;
            for k in 0..=2 * rad {
                s += row[ax as usize + x + k] as f64;
            }
            tmp[y * out.w as usize + x] = s;
        }
    }
    let _ = gw;
    let n = ((2 * rad + 1) * (2 * rad + 1)) as f64;
    let mut o = Field::new(src.kind, out);
    let w = out.w as usize;
    for y in 0..out.h as usize {
        for x in 0..w {
            let mut s = 0f64;
            for k in 0..=2 * rad {
                s += tmp[(y + k) * w + x];
            }
            o.data_mut()[y * w + x] = (s / n) as f32;
        }
    }
    Ok(o)
}

// ---- good sample nodes ----------------------------------------------------------------------

static P_ADD: &[ParamSpec] = &[ParamSpec::float("offset", "Offset", -100.0, 100.0, 10.0)];
pointwise!(GOOD_ADD, "sample.good_add", P_ADD);
/// Pointwise: height + offset.
struct GoodAdd;
impl Node for GoodAdd {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_ADD
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let k = ctx.p().float32("offset")?;
        map_pointwise(ctx, |_, _, h| h + k)
    }
}

static P_BLUR: &[ParamSpec] = &[ParamSpec::float("radius", "Radius m", 50.0, 1000.0, 600.0)];
static GOOD_BLUR: NodeSpec = NodeSpec {
    params: P_BLUR,
    inputs: H_IN,
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Halo,
    ..NodeSpec::new("sample.good_blur", "Blur", "sample")
};
/// Halo: box mean with a radius in metres (its default needs the halo fallback in set-up 3b).
struct GoodBlur;
impl Node for GoodBlur {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_BLUR
    }
    fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
        p.float("radius").unwrap_or(0.0)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let rad = halo_px(ctx.p().float("radius")?, r.px);
        let o = box_blur(input(ctx, "height")?, r, rad)?;
        ctx.set("height", o);
        Ok(())
    }
}

static P_SHIFT: &[ParamSpec] = &[ParamSpec::float("shift", "Shift m", 0.0, 500.0, 200.0)];
static GOOD_SHIFT: NodeSpec = NodeSpec {
    params: P_SHIFT,
    inputs: H_IN,
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Pull,
    ..NodeSpec::new("sample.good_shift", "Shift", "sample")
};
fn shifted(out: Region, shift_m: f64) -> Region {
    let s = (shift_m / out.px).round() as i64;
    let [x, y] = out.world_px();
    Region::on_grid(out.px, x + s, y, out.w, out.h)
}
/// Pull: reads the input `shift` metres to the east (declared exactly).
struct GoodShift;
impl Node for GoodShift {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_SHIFT
    }
    fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        InputPlan::Explicit(vec![InputRequest {
            input: "height",
            region: shifted(out, p.float("shift").unwrap_or(0.0)),
            lod: 0,
        }])
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let src = ctx.fetch("height", shifted(r, ctx.p().float("shift")?))?;
        let o = Field::from_vec(FieldKind::Height, r, 1, src.data())?;
        ctx.set("height", o);
        Ok(())
    }
}

struct Coarse(Arc<Field>);
impl SimState for Coarse {
    fn bytes(&self) -> u64 {
        self.0.bytes()
    }
}
static P_GLOBAL: &[ParamSpec] = &[ParamSpec::float("gain", "Gain", 0.0, 2.0, 0.5)];
const G_IN: &[InputSpec] = &[InputSpec::new("a", "A", PortKind::Height)];
macro_rules! global_spec {
    ($name:ident, $id:expr) => {
        static $name: NodeSpec = NodeSpec {
            params: P_GLOBAL,
            inputs: G_IN,
            outputs: H_OUT,
            primary: Some(("a", "height")),
            context_inputs: &["a"],
            locality: Locality::Global {
                base_res: 64,
                default_res: 256,
                max_res: 8192,
            },
            ..NodeSpec::new($id, "Global", "sample")
        };
    };
}
global_spec!(GOOD_GLOBAL, "sample.good_global");
global_spec!(MISALIGNED, "sample.misaligned_global");

/// Global: `prepare` keeps the input at S; the tile phase adds `gain` x (coarse value - 1000),
/// sampled nearest on the world lattice of S (`world_aligned`) or on a lattice that starts at
/// the region's own origin (the bug).
fn global_eval(ctx: &mut EvalCtx, world_aligned: bool) -> Result<(), NodeError> {
    let c = ctx
        .global::<Coarse>()
        .ok_or_else(|| NodeError::Contract("no prepare state".into()))?
        .0
        .clone();
    let r = ctx.region();
    let gain = ctx.p().float32("gain")?;
    let a = input(ctx, "a")?.crop(&r)?;
    let k = (c.region.px / r.px).round().max(1.0) as i64;
    let [ox, oy] = r.world_px();
    let [cx, cy] = c.region.world_px();
    let w = r.w as usize;
    let mut o = a.clone();
    for (i, v) in o.data_mut().iter_mut().enumerate() {
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        let (gx, gy) = if world_aligned {
            ((ox + x).div_euclid(k), (oy + y).div_euclid(k))
        } else {
            (ox.div_euclid(k) + x / k, oy.div_euclid(k) + y / k)
        };
        *v += gain * (c.get_clamped(gx - cx, gy - cy, 0) - 1000.0);
    }
    ctx.set("height", o);
    Ok(())
}
fn global_prepare(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let a = ctx
        .field("a")
        .ok_or_else(|| NodeError::MissingInput("a".into()))?;
    Ok(GlobalState::new(Coarse(Arc::new(a.clone()))))
}
struct GoodGlobal;
impl Node for GoodGlobal {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_GLOBAL
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        global_prepare(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        global_eval(ctx, true)
    }
}

static P_VOL: &[ParamSpec] = &[
    ParamSpec::float("radius", "Radius m", 100.0, 400.0, 200.0),
    ParamSpec::float("keep", "Keep scale m", 50.0, 150.0, 100.0),
    ParamSpec::float("strength", "Strength", 0.0, 1.0, 1.0),
];
static GOOD_VOLUME: NodeSpec = NodeSpec {
    params: P_VOL,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Halo,
    ..NodeSpec::new("sample.good_volume", "Smooth (volume)", "sample")
};
/// Halo, volume rule of E2: candidate = box mean; `out = h + (d - LP(d))`.
struct GoodVolume;
impl GoodVolume {
    fn lp_margin_m(keep: f64, px: f64) -> f64 {
        let lod = volume::plan(keep, Region::on_grid(px, 0, 0, 1, 1)).lod();
        3.0 * keep + 4.0 * (1u64 << lod) as f64 * px
    }
}
impl Node for GoodVolume {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_VOLUME
    }
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        let r = p.float("radius").unwrap_or(0.0);
        let k = p.float("keep").unwrap_or(0.0);
        r + Self::lp_margin_m(k, px) + px
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            volume: true,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let out = ctx.region();
        let (rm, keep, st) = (
            ctx.p().float("radius")?,
            ctx.p().float("keep")?,
            ctx.p().float32("strength")?,
        );
        let rpx = halo_px(rm, out.px);
        let h = input(ctx, "height")?;
        let lpx = halo_px(Self::lp_margin_m(keep, out.px), out.px);
        let dreg = out.expand_px(lpx);
        let cand = box_blur(h, dreg, rpx)?;
        let hd = h.crop(&dreg)?;
        let mask = ctx.field("mask").map(|m| m.crop(&dreg)).transpose()?;
        let d = volume::masked_delta(&hd, &cand, mask.as_ref(), None, st)?;
        let lp = blur::low_pass(&d, out, keep)?;
        let o = volume::combine(&hd, &d, &lp, out)?;
        ctx.set("height", o);
        Ok(())
    }
}

fn register_good(r: &mut Registry) {
    r.add(GoodAdd);
    r.add(GoodBlur);
    r.add(GoodShift);
    r.add(GoodGlobal);
    r.add(GoodVolume);
}

// ---- broken sample nodes, one per rule ------------------------------------------------------

// Rule 1: the output covers one pixel more on every side.
pointwise!(WRONG_SIZE, "sample.wrong_size", &[]);
struct WrongSize;
impl Node for WrongSize {
    fn spec(&self) -> &'static NodeSpec {
        &WRONG_SIZE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region().expand_px(1);
        ctx.set("height", Field::filled(FieldKind::Height, r, 1.0));
        Ok(())
    }
}

// Rule 2: a sum split into as many chunks as there are threads (f32 partial sums).
pointwise!(THREAD_SUM, "sample.thread_sum", &[]);
struct ThreadSum;
impl Node for ThreadSum {
    fn spec(&self) -> &'static NodeSpec {
        &THREAD_SUM
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        // Reading the thread count is a contract error (plan 2.9); this node does it on purpose.
        let n = rayon::current_num_threads().max(1);
        map_pointwise(ctx, |x, y, h| {
            let terms: Vec<f32> = (0..16u32)
                .map(|k| h * hash::hash_unit(7, k, x, y, 0) * [1.0, 1e-3, 1e3, 0.1][k as usize % 4])
                .collect();
            let chunk = terms.len().div_ceil(n);
            terms
                .chunks(chunk)
                .map(|c| c.iter().sum::<f32>())
                .sum::<f32>()
        })
    }
}

// Rule 3a: a tile-local pyramid (4 x 4 blocks from the input's own origin, align_px left at 1).
static TILE_PYRAMID: NodeSpec = NodeSpec {
    inputs: H_IN,
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Halo,
    ..NodeSpec::new("sample.tile_pyramid", "Pyramid", "sample")
};
struct TilePyramid;
impl Node for TilePyramid {
    fn spec(&self) -> &'static NodeSpec {
        &TILE_PYRAMID
    }
    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        4.0 * px
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let a = input(ctx, "height")?;
        let [ax, ay] = a
            .region
            .offset_of(&r)
            .ok_or_else(|| NodeError::Contract("no cover".into()))?;
        let o = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (bx, by) = ((ax + x) / 4 * 4, (ay + y) / 4 * 4);
            let mut s = 0.0f64;
            for j in 0..4 {
                for i in 0..4 {
                    s += a.get_clamped((bx + i) as i64, (by + j) as i64, 0) as f64;
                }
            }
            (s / 16.0) as f32
        });
        ctx.set("height", o);
        Ok(())
    }
}

// Rule 3b only: upsampling of the coarse state on a lattice that starts at the region's origin.
struct MisalignedGlobal;
impl Node for MisalignedGlobal {
    fn spec(&self) -> &'static NodeSpec {
        &MISALIGNED
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        global_prepare(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        global_eval(ctx, false)
    }
}

// Rule 4: a pattern with a frequency in pixels, not metres.
pointwise!(PIXEL_FREQ, "sample.pixel_freq", &[]);
struct PixelFreq;
impl Node for PixelFreq {
    fn spec(&self) -> &'static NodeSpec {
        &PIXEL_FREQ
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        map_pointwise(ctx, |x, y, h| {
            h + 200.0 * fmath::sin(1.3 * x as f32) * fmath::sin(0.9 * y as f32)
        })
    }
}

// Rule 5: a slow loop that never checks the cancel flag.
pointwise!(NO_CANCEL, "sample.no_cancel", &[]);
pointwise!(GOOD_CANCEL, "sample.good_cancel", &[]);
fn slow_rows(ctx: &mut EvalCtx, check: bool) -> Result<(), NodeError> {
    let r = ctx.region();
    for _ in 0..r.h {
        if check {
            ctx.cancelled()?;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    map_pointwise(ctx, |_, _, h| h)
}
fn small(l: Locality, size: u32) -> ConformanceCfg {
    ConformanceCfg {
        size,
        ..ConformanceCfg::for_locality(l)
    }
}
struct NoCancel;
impl Node for NoCancel {
    fn spec(&self) -> &'static NodeSpec {
        &NO_CANCEL
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        slow_rows(ctx, false)
    }
    fn conformance(&self) -> ConformanceCfg {
        small(Locality::Pointwise, 64)
    }
}
struct GoodCancel;
impl Node for GoodCancel {
    fn spec(&self) -> &'static NodeSpec {
        &GOOD_CANCEL
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        slow_rows(ctx, true)
    }
    fn conformance(&self) -> ConformanceCfg {
        small(Locality::Pointwise, 64)
    }
}

// Rule 6: a static counter (hidden state).
pointwise!(COUNTER, "sample.counter", &[]);
static CALLS: AtomicU64 = AtomicU64::new(0);
struct Counter;
impl Node for Counter {
    fn spec(&self) -> &'static NodeSpec {
        &COUNTER
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let n = CALLS.fetch_add(1, Ordering::SeqCst) as f32;
        map_pointwise(ctx, |_, _, h| h + n)
    }
}

// Rule 6: writes a file beside ctx (in the temporary directory) on every evaluation.
pointwise!(FILE_LEAK, "sample.file_leak", &[]);
const LEAK_FILE: &str = "terrane-sample-leak";
fn leak_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("{LEAK_FILE}-{}.txt", std::process::id()))
}
struct FileLeak;
impl Node for FileLeak {
    fn spec(&self) -> &'static NodeSpec {
        &FILE_LEAK
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let _ = std::fs::write(leak_path(), b"state");
        map_pointwise(ctx, |_, _, h| h)
    }
}

// Rule 7: NaN for negative values of a parameter (default positive).
static P_SQRT: &[ParamSpec] = &[ParamSpec::float("k", "K", -1.0, 0.1, 0.05)];
pointwise!(NAN_PARAM, "sample.nan_param", P_SQRT);
struct NanParam;
impl Node for NanParam {
    fn spec(&self) -> &'static NodeSpec {
        &NAN_PARAM
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let k = ctx.p().float32("k")?;
        map_pointwise(ctx, |_, _, h| h + 10.0 * k.sqrt())
    }
}

// Rule 8: declares volume but raises the terrain.
pointwise!(VOLUME_GAIN, "sample.volume_gain", &[]);
struct VolumeGain;
impl Node for VolumeGain {
    fn spec(&self) -> &'static NodeSpec {
        &VOLUME_GAIN
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        map_pointwise(ctx, |_, _, h| h + 5.0)
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            volume: true,
            ..small(Locality::Pointwise, 256)
        }
    }
}

// Rule 9: height in, height out, but no primary pair (bypass would give zeros).
static NO_PRIMARY: NodeSpec = NodeSpec {
    inputs: H_IN,
    outputs: H_OUT,
    ..NodeSpec::new("sample.no_primary", "No primary", "sample")
};
struct NoPrimary;
impl Node for NoPrimary {
    fn spec(&self) -> &'static NodeSpec {
        &NO_PRIMARY
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        map_pointwise(ctx, |_, _, h| h * 0.5)
    }
}

// Rule 10: declares the region 3 px east, fetches 4 px east.
static UNDECLARED_FETCH: NodeSpec = NodeSpec {
    inputs: H_IN,
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Pull,
    ..NodeSpec::new("sample.undeclared_fetch", "Fetch", "sample")
};
struct UndeclaredFetch;
impl Node for UndeclaredFetch {
    fn spec(&self) -> &'static NodeSpec {
        &UNDECLARED_FETCH
    }
    fn input_regions(&self, _p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        let [x, y] = out.world_px();
        InputPlan::Explicit(vec![InputRequest {
            input: "height",
            region: Region::on_grid(out.px, x + 3, y, out.w, out.h),
            lod: 0,
        }])
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let [x, y] = r.world_px();
        let src = ctx.fetch("height", Region::on_grid(r.px, x + 4, y, r.w, r.h))?;
        let o = Field::from_vec(FieldKind::Height, r, 1, src.data())?;
        ctx.set("height", o);
        Ok(())
    }
}

// Rule 10 (second form): a 2 px neighbourhood read with halo 0 (clamped at the field's edge).
static UNDECLARED_HALO: NodeSpec = NodeSpec {
    inputs: H_IN,
    outputs: H_OUT,
    primary: Some(("height", "height")),
    locality: Locality::Halo,
    ..NodeSpec::new("sample.undeclared_halo", "Halo", "sample")
};
struct UndeclaredHalo;
impl Node for UndeclaredHalo {
    fn spec(&self) -> &'static NodeSpec {
        &UNDECLARED_HALO
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let a = input(ctx, "height")?;
        let [ax, ay] = a
            .region
            .offset_of(&r)
            .ok_or_else(|| NodeError::Contract("no cover".into()))?;
        let o = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (cx, cy) = ((ax + x) as i64, (ay + y) as i64);
            (a.get_clamped(cx - 2, cy, 0) + a.get_clamped(cx + 2, cy, 0)) * 0.5
        });
        ctx.set("height", o);
        Ok(())
    }
    fn conformance(&self) -> ConformanceCfg {
        small(Locality::Halo, 128)
    }
}

// Rule 11: about 300 sines per pixel.
pointwise!(SLOW, "sample.slow", &[]);
struct Slow;
impl Node for Slow {
    fn spec(&self) -> &'static NodeSpec {
        &SLOW
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        map_pointwise(ctx, |_, _, h| {
            let mut v = h;
            for i in 0..300 {
                v = fmath::sin(v + i as f32) * 0.5 + h;
            }
            v
        })
    }
    fn conformance(&self) -> ConformanceCfg {
        small(Locality::Pointwise, 128)
    }
}

// ---- tests ----------------------------------------------------------------------------------

fn check(n: impl Node, rules: Option<&[Rule]>) -> terrane_testkit::conformance::NodeReport {
    let mut c = Checker::new(Arc::new(n));
    if let Some(r) = rules {
        c = c.only(r);
    }
    let rep = c.run();
    println!("{}", rep.summary());
    rep
}

#[test]
fn good_sample_nodes_of_every_locality_pass_every_rule() {
    let rep = check_pack(register_good, Tier::Quick);
    println!("{}", rep.summary());
    rep.assert_ok();
    assert_eq!(rep.nodes.len(), 5);
    let by = |id: &str| rep.nodes.iter().find(|n| n.type_id == id).unwrap();
    // the rules that apply really ran
    assert!(by("sample.good_volume").passed(Rule::Volume));
    assert!(by("sample.good_global").passed(Rule::TilesB));
    assert!(by("sample.good_blur").passed(Rule::TilesB));
    assert!(by("sample.good_blur").passed(Rule::Coherence));
    assert!(by("sample.good_add").passed(Rule::Speed));
    assert!(by("sample.good_shift").passed(Rule::DeclaredRegions));
    // set-up 3b reports an accuracy number for the coarse-path nodes
    assert!(!by("sample.good_global").accuracy.is_empty());
    assert!(!by("sample.good_blur").accuracy.is_empty());
}

#[test]
fn rule_1_catches_a_wrong_output_size() {
    assert!(check(WrongSize, None).failed(Rule::OutputSize));
}

#[test]
fn rule_2_catches_a_sum_that_depends_on_the_thread_count() {
    let rep = check(ThreadSum, None);
    assert!(rep.failed(Rule::Determinism));
    // it is per pixel, so tiles and the rest are fine: only rule 2 sees it
    assert!(rep.passed(Rule::TilesA) && rep.passed(Rule::HiddenState));
}

#[test]
fn rule_3a_catches_a_tile_local_pyramid() {
    assert!(check(TilePyramid, None).failed(Rule::TilesA));
}

#[test]
fn only_set_up_3b_catches_world_misaligned_upsampling() {
    let rep = check(MisalignedGlobal, None);
    assert!(rep.failed(Rule::TilesB), "{}", rep.summary());
    assert_eq!(rep.failures(), vec![Rule::TilesB], "{}", rep.summary());
    assert!(rep.passed(Rule::TilesA));
}

#[test]
fn rule_4_catches_a_pattern_in_pixels() {
    let rep = check(PixelFreq, None);
    assert!(rep.failed(Rule::Coherence));
    assert!(rep.passed(Rule::TilesA));
}

#[test]
fn rule_5_catches_a_node_that_ignores_cancel() {
    let rules = [Rule::Cancel, Rule::OutputSize];
    let bad = check(NoCancel, Some(&rules));
    assert!(bad.failed(Rule::Cancel));
    assert!(bad.passed(Rule::OutputSize));
    let good = check(GoodCancel, Some(&rules));
    assert!(good.passed(Rule::Cancel), "{}", good.summary());
}

#[test]
fn rule_6_catches_hidden_state() {
    assert!(check(Counter, None).failed(Rule::HiddenState));
}

#[test]
fn rule_6_catches_a_file_write_outside_ctx() {
    let rep = check(FileLeak, None);
    // the parent's own runs of the other rules wrote into the real temporary directory
    let _ = std::fs::remove_file(leak_path());
    assert_eq!(rep.failures(), vec![Rule::HiddenState], "{}", rep.summary());
    let Some(terrane_testkit::conformance::Outcome::Fail(m)) = rep.outcome(Rule::HiddenState)
    else {
        panic!("{}", rep.summary());
    };
    assert!(m.contains("files written outside ctx"), "{m}");
    assert!(m.contains(&format!("new tmp/{LEAK_FILE}-")), "{m}");
    // a clean node passes rule 6 with the sandbox check done (not merely skipped)
    let good = check(GoodAdd, Some(&[Rule::HiddenState]));
    assert!(good.passed(Rule::HiddenState), "{}", good.summary());
    let notes = &good.results[0].notes;
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("no file written in the sandbox")),
        "{notes:?}"
    );
}

#[test]
fn rule_7_catches_nan_for_random_params() {
    let rep = check(NanParam, None);
    assert!(rep.failed(Rule::Finite));
    assert!(rep.passed(Rule::OutputSize));
}

#[test]
fn rule_8_catches_a_volume_change() {
    let rep = check(VolumeGain, None);
    assert!(rep.failed(Rule::Volume));
    assert!(rep.passed(Rule::TilesA));
}

#[test]
fn rule_9_catches_a_missing_primary_pair() {
    let rep = check(NoPrimary, None);
    assert_eq!(rep.failures(), vec![Rule::Bypass], "{}", rep.summary());
}

#[test]
fn rule_10_catches_reads_outside_the_declared_regions() {
    assert!(check(UndeclaredFetch, None).failed(Rule::DeclaredRegions));
    assert!(check(UndeclaredHalo, None).failed(Rule::DeclaredRegions));
}

#[test]
fn rule_11_catches_a_slow_pointwise_node() {
    let rep = check(Slow, None);
    assert!(rep.failed(Rule::Speed));
    assert!(rep.passed(Rule::TilesA));
}

#[test]
fn full_tier_adds_thread_counts_and_parameter_sets() {
    let rep = Checker::new(Arc::new(ThreadSum))
        .tier(Tier::Full)
        .only(&[Rule::Determinism])
        .run();
    assert!(rep.failed(Rule::Determinism));
    let good = Checker::new(Arc::new(GoodAdd))
        .tier(Tier::Full)
        .cfg(small(Locality::Pointwise, 128))
        .only(&[Rule::Determinism, Rule::TilesA, Rule::Bypass])
        .run();
    assert!(good.is_ok(), "{}", good.summary());
    let notes = &good.results[0].notes[0];
    assert!(notes.contains("[2, 3, 7]"), "{notes}");
}

#[test]
fn bless_flow_on_harness_output() {
    let dir = tempfile::tempdir().unwrap();
    let w = WorldInfo::default();
    let f = fixtures::terrain(Terrain::Ridges, 1, &w, w.grid_region(64));
    let png = images::encode_png(64, 64, 1, &images::hillshade(&f, ShadeOpts::default())).unwrap();
    let g = Golden::new(dir.path()).with_bless(false);
    assert!(matches!(
        g.check_field("ridges", &f, 0.0),
        Err(GoldenError::Missing { .. })
    ));
    let b = g.clone().with_bless(true);
    assert_eq!(
        b.check_field("ridges", &f, 0.0).unwrap(),
        GoldenOutcome::Blessed
    );
    assert_eq!(
        b.check_bytes("ridges.png", &png).unwrap(),
        GoldenOutcome::Blessed
    );
    assert_eq!(
        g.check_field("ridges", &f, 0.0).unwrap(),
        GoldenOutcome::Match
    );
    assert_eq!(
        g.check_bytes("ridges.png", &png).unwrap(),
        GoldenOutcome::Match
    );
    let other = fixtures::terrain(Terrain::Ridges, 2, &w, w.grid_region(64));
    assert!(matches!(
        g.check_field("ridges", &other, 1e-5),
        Err(GoldenError::Mismatch { .. })
    ));
}
