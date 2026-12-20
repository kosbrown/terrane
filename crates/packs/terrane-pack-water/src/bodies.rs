//! Water Bodies (`water.water_bodies`, plan 3.12): lakes, sea, dam reservoirs, streams and
//! forced lakes from shapes, as a static fill.
//!
//! - `prepare` at the simulation resolution S: the dam is added to the terrain; every closed
//!   curve of `lake_shapes` carves a forced lake at its level (the elevation of its knots, or
//!   the lowest terrain on its outline); the sea is the ground below sea level joined to the
//!   edge; a labelled priority-flood (Barnes et al. 2014, `ops::flow`) with the sea and the
//!   shapes as outlets gives the lake table (each lake at its spill level); lakes shallower or
//!   smaller than the limits are dropped. Receivers (Rho8) and drainage area (weighted by
//!   `rain`) give the stream polylines; the overflow of every lake held by the dam is traced
//!   downstream as a stream; MFD accumulation gives the `flow` map.
//! - `eval` (tile phase): the constrained local flood of [`crate::flood`] decides, per fine
//!   pixel, which body it belongs to; forced lakes are pointwise; streams are drawn from their
//!   polylines with a width that grows with the drainage area; the shore distance is a banded
//!   signed distance to the standing water.
//!
//! Reduced (plan): static fill, no time-stepped flow.

use crate::common::{
    band_cover, chaikin, crop_vec, field_of, height_on, input, mask_on, mask_set, metres, number,
    on_region, sim_res_param,
};
use crate::flood::{self, Body, BodyKind, CANDS, Cands, Coarse, DILATE};
use glam::DVec2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::distance::{halo_px as band_halo_px, signed_edt_banded};
use terrane_core::ops::flow::priority_flood::{Grid, NONE, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{HashKey, MFD_EXPONENT, Router, mfd, route};
use terrane_core::ops::flow::streams::extract;
use terrane_core::ops::fmath;
use terrane_core::ops::par;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::{PathSet, draw_tolerance};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Largest shore band in pixels (the halo pays for it).
pub const SHORE_MAX_PX: u32 = 63;
/// Most closed curves of `lake_shapes` that become lakes.
pub const MAX_SHAPES: usize = 64;
/// Horizontal run of a forced lake's shore per metre of depth.
pub const SHAPE_SHORE_RUN: f64 = 6.0;
/// Streams widen up to this factor of the drainage area threshold.
pub const STREAM_Q_MAX: f64 = 256.0;
/// Water types (standard output `water_type`).
pub const TYPE_RIVER: f32 = 1.0;
pub const TYPE_LAKE: f32 = 2.0;
pub const TYPE_SEA: f32 = 3.0;

static SEA_MODES: &[(&str, &str)] = &[
    ("world", "World sea level"),
    ("custom", "Custom level"),
    ("none", "No sea"),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "sea",
        "Sea",
        ParamKind::Enum {
            options: SEA_MODES,
            default: "world",
        },
    )
    .group("Sea")
    .help("Ground below this level and joined to the map edge is sea."),
    metres(
        "sea_level",
        "Sea level",
        (-20_000.0, 20_000.0),
        (-200.0, 1000.0),
        0.0,
    )
    .group("Sea")
    .help("The sea level when Sea is set to Custom level."),
    metres(
        "min_depth",
        "Smallest lake depth",
        (0.0, 1000.0),
        (0.0, 10.0),
        0.5,
    )
    .group("Lakes")
    .help("Hollows shallower than this stay dry."),
    number(
        "min_area",
        "Smallest lake area",
        (0.0, 1000.0),
        (0.0, 1.0),
        0.02,
    )
    .group("Lakes")
    .help("Hollows smaller than this many square kilometres stay dry."),
    metres(
        "shape_depth",
        "Shape lake depth",
        (0.1, 500.0),
        (1.0, 30.0),
        6.0,
    )
    .group("Lakes")
    .help("Depth of the lakes drawn with lake shapes."),
    number(
        "stream_area",
        "Stream start area",
        (0.001, 10_000.0),
        (0.2, 20.0),
        2.0,
    )
    .group("Streams")
    .help("Drainage area in square kilometres where a stream starts."),
    metres(
        "stream_width",
        "Stream width",
        (0.1, 500.0),
        (1.0, 30.0),
        6.0,
    )
    .group("Streams")
    .help("Width of a stream where it starts. Streams widen downstream."),
    metres("stream_depth", "Stream depth", (0.0, 50.0), (0.1, 3.0), 0.8)
        .group("Streams")
        .help("Water depth of a stream where it starts."),
    metres(
        "shore_band",
        "Shore band",
        (1.0, 10_000.0),
        (20.0, 1000.0),
        200.0,
    )
    .group("Shore")
    .help("Shore distance is measured up to this far from the water line."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Fills hollows with lakes, low ground by the edge with sea, and draws streams where \
           water collects. Lakes end at their real shore and fill only up to their lowest \
           pass. A dam raises a lake, and its overflow runs on as a stream. Closed lake shapes \
           force a lake inside each shape.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("dam", "Dam", PortKind::Height).optional(),
        InputSpec::new("rain", "Rain", PortKind::Mask).optional(),
        InputSpec::new("lake_shapes", "Lake shapes", PortKind::Path).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("water_surface", "Water surface", PortKind::Height),
        OutputSpec::new("water_depth", "Water depth", PortKind::Height),
        OutputSpec::new("water", "Water", PortKind::Mask),
        OutputSpec::new("lakes", "Lakes", PortKind::Mask),
        OutputSpec::new("sea", "Sea", PortKind::Mask),
        OutputSpec::new("streams", "Streams", PortKind::Mask),
        OutputSpec::new("fresh_water", "Fresh water", PortKind::Mask),
        OutputSpec::new("water_type", "Water type", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("flow", "Flow", PortKind::Mask),
        OutputSpec::new("shore_distance", "Shore distance", PortKind::Scalar),
        OutputSpec::new("lake_id", "Lake id", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 400.0,
        mem_layers: 16,
    },
    ..NodeSpec::new("water.water_bodies", "Water Bodies", "water")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// `None` = no sea.
    pub sea_level: Option<f32>,
    pub min_depth: f32,
    pub min_area_m2: f64,
    pub shape_depth: f64,
    pub stream_area_m2: f64,
    pub stream_width: f64,
    pub stream_depth: f64,
    pub shore_band: f64,
}

impl Settings {
    pub fn from_params(p: &Params, world_sea: f32) -> Result<Self, NodeError> {
        let sea_level = match p.choice("sea")? {
            "none" => None,
            "custom" => Some(p.float32("sea_level")?),
            _ => Some(world_sea),
        };
        Ok(Self {
            sea_level,
            min_depth: p.float32("min_depth")?.max(0.0),
            min_area_m2: p.float("min_area")?.max(0.0) * 1e6,
            shape_depth: p.float("shape_depth")?.max(0.01),
            stream_area_m2: p.float("stream_area")?.max(1e-6) * 1e6,
            stream_width: p.float("stream_width")?.max(0.01),
            stream_depth: p.float("stream_depth")?.max(0.0),
            shore_band: p.float("shore_band")?.max(1e-3),
        })
    }

    /// Stream width for a drainage area of `q` thresholds.
    pub fn width_at(&self, q: f64) -> f64 {
        self.stream_width * q.clamp(1.0, STREAM_Q_MAX).sqrt()
    }

    /// Stream depth for a drainage area of `q` thresholds.
    pub fn depth_at(&self, q: f64) -> f64 {
        self.stream_depth * fmath::powf64(q.clamp(1.0, STREAM_Q_MAX), 0.25)
    }

    /// The shore band at pixel size `px` (at most [`SHORE_MAX_PX`] pixels).
    pub fn band_at(&self, px: f64) -> f64 {
        self.shore_band.min(SHORE_MAX_PX as f64 * px).max(px * 0.5)
    }
}

/// A forced lake from a closed curve.
pub struct ShapeLake {
    pub grid: SegmentGrid,
    pub level: f32,
}

/// The `prepare` result.
pub struct WaterState {
    pub coarse: Coarse,
    pub shapes: Vec<ShapeLake>,
    /// Streams and dam overflows, attribute = drainage area in thresholds.
    pub streams: Option<SegmentGrid>,
    /// Flow map at S (0..1).
    pub flow: Arc<Field>,
    /// Statistics.
    pub lakes: usize,
    pub dam_lakes: usize,
    /// Overflow traces of dam lakes (world metres), for tests and statistics.
    pub overflows: Vec<Vec<DVec2>>,
}

impl SimState for WaterState {
    fn bytes(&self) -> u64 {
        let n = self.coarse.label.len() as u64;
        n * (4 + 4 * flood::CANDS as u64 + 1 + 4) + self.flow.bytes()
    }
}

/// The shape that holds `p` and its carved bed under terrain `h`: `(index, bed)`.
pub fn shape_bed(shapes: &[ShapeLake], depth: f64, p: DVec2, h: f32) -> Option<(usize, f32)> {
    for (k, s) in shapes.iter().enumerate() {
        if s.grid.inside(p) {
            let d = s.grid.nearest(p).map_or(f64::INFINITY, |n| n.dist);
            let run = depth * SHAPE_SHORE_RUN;
            let t = fmath::smoothstep(0.0, run as f32, d.min(run) as f32) as f64;
            let bed = (h as f64).min(s.level as f64 - depth * t.max(0.02));
            return Some((k, bed as f32));
        }
    }
    None
}

/// The forced lakes of the closed curves of `set`. Their level is the mean knot elevation, or
/// the lowest terrain `h` (on `hr`) along the outline.
fn shape_lakes(set: Option<&PathSet>, h: &Field, depth: f64) -> Result<Vec<ShapeLake>, NodeError> {
    let Some(set) = set else {
        return Ok(Vec::new());
    };
    let tol = draw_tolerance(h.region.px);
    let mut out = Vec::new();
    for c in set.paths.iter().filter(|c| c.closed).take(MAX_SHAPES) {
        let mut pts = c.flatten(tol);
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() < 3 || pts.iter().any(|q| !q.is_finite()) {
            continue;
        }
        let elev: Vec<f32> = c.knots.iter().filter_map(|k| k.elevation).collect();
        let level = if elev.is_empty() {
            let step = 0.5 * h.region.px;
            let mut m = f32::INFINITY;
            let n = pts.len();
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let k = ((a.distance(b) / step).ceil() as usize).max(1);
                for j in 0..k {
                    let q = a + (b - a) * (j as f64 / k as f64);
                    m = m.min(sample_bilinear(h, q, 0));
                }
            }
            m
        } else {
            elev.iter().sum::<f32>() / elev.len() as f32
        };
        if !level.is_finite() {
            continue;
        }
        let grid = SegmentGrid::new(
            &[Polyline::new(pts, true)],
            (depth * SHAPE_SHORE_RUN).max(1.0),
        )?;
        out.push(ShapeLake { grid, level });
    }
    Ok(out)
}

/// Sea cells: below `level` and 8-connected to the grid edge through such cells.
pub fn sea_cells(h: &[f32], grid: Grid, level: f32) -> Vec<bool> {
    let n = grid.len();
    let mut sea = vec![false; n];
    let mut q = std::collections::VecDeque::new();
    for i in 0..n as u32 {
        if grid.is_edge(i) && h[i as usize] < level {
            sea[i as usize] = true;
            q.push_back(i);
        }
    }
    while let Some(i) = q.pop_front() {
        for k in 0..8 {
            if let Some(j) = grid.neighbour(i, k)
                && !sea[j as usize]
                && h[j as usize] < level
            {
                sea[j as usize] = true;
                q.push_back(j);
            }
        }
    }
    sea
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = Settings::from_params(ctx.p(), ctx.world().sea_level)?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let pr = hf.region;
    let grid = Grid::of(&pr)?;
    let n = grid.len();
    let mut h = height_on(hf, pr);
    let dam = ctx.field("dam").map(|f| height_on(f, pr));
    if let Some(d) = &dam {
        for (a, b) in h.iter_mut().zip(d) {
            *a += b;
        }
    }
    let h_field = Field::from_vec(FieldKind::Height, pr, 1, &h)?;
    let shapes = shape_lakes(ctx.paths("lake_shapes"), &h_field, s.shape_depth)?;
    ctx.cancelled()?;
    // Forced lakes are carved and act as outlets.
    let mut outlet_mask = vec![false; n];
    if !shapes.is_empty() {
        let carved = par::map_chunks(n, 4096, |range| {
            range
                .map(|i| {
                    let (x, y) = grid.xy(i as u32);
                    let p = pr.pixel_center(x as i64, y as i64);
                    shape_bed(&shapes, s.shape_depth, p, h[i]).map(|(_, b)| b)
                })
                .collect::<Vec<_>>()
        });
        for (i, c) in carved.into_iter().flatten().enumerate() {
            if let Some(b) = c {
                h[i] = b;
                outlet_mask[i] = true;
            }
        }
    }
    let sea = match s.sea_level {
        Some(l) => sea_cells(&h, grid, l),
        None => vec![false; n],
    };
    for (o, s) in outlet_mask.iter_mut().zip(&sea) {
        *o |= *s;
    }
    let outlets = Outlets::edges_and_mask(&outlet_mask);
    let fl = priority_flood(&h, grid, &outlets)?;
    ctx.progress(0.3);
    ctx.cancelled()?;
    // The body table.
    let cell_m2 = pr.px * pr.px;
    let mut bodies: Vec<Body> = Vec::new();
    let mut label = vec![0u32; n];
    let bbox_of = |cells: &mut dyn Iterator<Item = usize>| {
        let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for i in cells {
            let (x, y) = grid.xy(i as u32);
            b[0] = b[0].min(x as i64);
            b[1] = b[1].min(y as i64);
            b[2] = b[2].max(x as i64);
            b[3] = b[3].max(y as i64);
        }
        b
    };
    if let Some(level) = s.sea_level
        && sea.iter().any(|v| *v)
    {
        let bbox = bbox_of(&mut (0..n).filter(|i| sea[*i]));
        bodies.push(Body {
            kind: BodyKind::Sea,
            level,
            bbox,
            dam: false,
        });
        for i in 0..n {
            if sea[i] {
                label[i] = 1;
            }
        }
    }
    // Lakes that pass the limits, in flood order.
    let mut lake_body = vec![0u32; fl.lakes.len() + 1];
    let mut deepest = Vec::new();
    for lk in &fl.lakes {
        if lk.max_depth() < s.min_depth || (lk.cells as f64) * cell_m2 < s.min_area_m2 {
            continue;
        }
        bodies.push(Body {
            kind: BodyKind::Lake,
            level: lk.level,
            bbox: [0; 4],
            dam: false,
        });
        lake_body[lk.id as usize] = bodies.len() as u32;
        deepest.push((bodies.len() as u32, lk.deepest, lk.outlet));
    }
    let mut boxes = vec![[i64::MAX, i64::MAX, i64::MIN, i64::MIN]; bodies.len()];
    for (i, lab) in label.iter_mut().enumerate() {
        let l = fl.lake[i];
        if l != 0 {
            let b = lake_body[l as usize];
            if b != 0 {
                *lab = b;
                let (x, y) = grid.xy(i as u32);
                let bx = &mut boxes[(b - 1) as usize];
                bx[0] = bx[0].min(x as i64);
                bx[1] = bx[1].min(y as i64);
                bx[2] = bx[2].max(x as i64);
                bx[3] = bx[3].max(y as i64);
            }
        }
    }
    for &(b, _, outlet) in &deepest {
        let bx = &mut boxes[(b - 1) as usize];
        let (x, y) = grid.xy(outlet);
        bx[0] = bx[0].min(x as i64);
        bx[1] = bx[1].min(y as i64);
        bx[2] = bx[2].max(x as i64);
        bx[3] = bx[3].max(y as i64);
        let body = &mut bodies[(b - 1) as usize];
        body.bbox = *bx;
        if let Some(d) = &dam {
            body.dam = (0..9).any(|k| {
                let (dx, dy) = (k % 3 - 1, k / 3 - 1);
                let (ox, oy) = grid.xy(outlet);
                let (nx, ny) = (ox as i64 + dx, oy as i64 + dy);
                nx >= 0
                    && ny >= 0
                    && nx < grid.w as i64
                    && ny < grid.h as i64
                    && d[(ny as u32 * grid.w + nx as u32) as usize] > 0.01
            });
        }
    }
    // Seeds: cells whose 8 neighbours carry the same label (outside the grid counts as the
    // same), and the deepest cell of every lake.
    let mut interior: Vec<bool> = par::map_chunks(n, 4096, |range| {
        range
            .map(|i| {
                let l = label[i];
                l != 0
                    && (0..8).all(|k| {
                        grid.neighbour(i as u32, k)
                            .is_none_or(|j| label[j as usize] == l)
                    })
            })
            .collect::<Vec<bool>>()
    })
    .concat();
    for &(_, d, _) in &deepest {
        interior[d as usize] = true;
    }
    // Candidates: the nearest labelled cells within DILATE cells (Chebyshev), nearest first,
    // lowest id on ties; a cell's own label comes first.
    let cand: Vec<Cands> = par::map_chunks(n, 4096, |range| {
        range
            .map(|i| {
                let (x, y) = grid.xy(i as u32);
                let mut found: Vec<(i64, u32)> = Vec::new();
                for dy in -DILATE..=DILATE {
                    for dx in -DILATE..=DILATE {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                            continue;
                        }
                        let l = label[(ny as u32 * grid.w + nx as u32) as usize];
                        if l != 0 {
                            let d = dx.abs().max(dy.abs());
                            match found.iter_mut().find(|e| e.1 == l) {
                                Some(e) => e.0 = e.0.min(d),
                                None => found.push((d, l)),
                            }
                        }
                    }
                }
                found.sort_unstable();
                let mut out = [0u32; CANDS];
                for (o, f) in out.iter_mut().zip(found) {
                    *o = f.1;
                }
                out
            })
            .collect::<Vec<Cands>>()
    })
    .concat();
    ctx.progress(0.5);
    ctx.cancelled()?;
    // Routing, drainage area and streams.
    let rain = mask_on(ctx.field("rain"), pr, 1.0);
    let res = (ctx.world().rect.size().x / pr.px).round().max(1.0) as u32;
    let factor = (res / 512).max(1);
    let key = HashKey::for_region(ctx.seed(), &pr, factor);
    let (recv, _) = route(&fl.filled, grid, &outlets, &Router::Rho8(key))?;
    let acc = recv.accumulate(&recv.stack()?, rain.as_deref())?;
    let thr = (s.stream_area_m2 / cell_m2).max(2.0) as f32;
    let streams = extract(&recv, &acc, thr, &pr)?;
    ctx.cancelled()?;
    let mut lines: Vec<Polyline> = Vec::new();
    for l in &streams.lines {
        let q: Vec<f32> = l.discharge.iter().map(|d| d / thr).collect();
        let (pts, q) = chaikin(&l.points, &q, 2);
        if pts.len() >= 2 {
            lines.push(Polyline::new(pts, false).with_attrs(q));
        }
    }
    let mut overflows = Vec::new();
    for (bi, b) in bodies.iter().enumerate() {
        if !b.dam {
            continue;
        }
        let Some(&(_, _, outlet)) = deepest.iter().find(|d| d.0 == bi as u32 + 1) else {
            continue;
        };
        let mut cells = vec![outlet];
        let mut c = outlet;
        while cells.len() < 4 * (grid.w + grid.h) as usize {
            let r = recv.recv[c as usize];
            if r == NONE {
                break;
            }
            cells.push(r);
            let l = label[r as usize];
            if l != 0 && l != bi as u32 + 1 {
                break;
            }
            c = r;
        }
        if cells.len() < 2 {
            continue;
        }
        let pts: Vec<DVec2> = cells
            .iter()
            .map(|&c| {
                let (x, y) = grid.xy(c);
                pr.pixel_center(x as i64, y as i64)
            })
            .collect();
        let qv = (acc[outlet as usize] / thr).max(1.0);
        let (pts, _) = chaikin(&pts, &[], 2);
        overflows.push(pts.clone());
        let nq = pts.len();
        lines.push(Polyline::new(pts, false).with_attrs(vec![qv; nq]));
    }
    let stream_grid = if lines.is_empty() {
        None
    } else {
        let reach = 0.5 * s.width_at(STREAM_Q_MAX) + pr.px;
        Some(SegmentGrid::new(&lines, reach)?)
    };
    // MFD flow map.
    let m = mfd(&fl.filled, &recv, &outlets, MFD_EXPONENT)?;
    let macc = m.accumulate(&m.order()?, rain.as_deref())?;
    let top = macc.iter().fold(1.0f32, |a, b| a.max(*b));
    let norm = fmath::ln(1.0 + top / thr).max(1e-6);
    let flow: Vec<f32> = macc
        .iter()
        .map(|a| fmath::saturate(fmath::ln(1.0 + a / thr) / norm))
        .collect();
    let lakes = bodies.iter().filter(|b| b.kind == BodyKind::Lake).count();
    let dam_lakes = bodies.iter().filter(|b| b.dam).count();
    ctx.stat("lakes", lakes as f64);
    ctx.stat("dam_lakes", dam_lakes as f64);
    ctx.stat("shape_lakes", shapes.len() as f64);
    ctx.stat(
        "sea_share",
        sea.iter().filter(|v| **v).count() as f64 / n as f64,
    );
    ctx.progress(1.0);
    Ok(GlobalState::new(WaterState {
        coarse: Coarse {
            region: pr,
            label: Arc::new(label),
            cand: Arc::new(cand),
            interior: Arc::new(interior),
            filled: Arc::new(fl.filled),
            bodies: Arc::new(bodies),
        },
        shapes,
        streams: stream_grid,
        flow: Arc::new(Field::from_vec(FieldKind::Mask, pr, 1, &flow)?),
        lakes,
        dam_lakes,
        overflows,
    }))
}

/// Halo in pixels of the tile phase: shore band, block and window of the flood.
pub fn halo_px() -> u32 {
    SHORE_MAX_PX + 1 + flood::halo_px()
}

/// The terrain (with the dam) and the forced-lake beds on `hr`: `(bed, shape index + 1)`.
fn beds(
    ctx: &EvalCtx,
    st: &WaterState,
    s: &Settings,
    hr: Region,
) -> Result<(Vec<f32>, Vec<u32>), NodeError> {
    let mut h = height_on(input(ctx, "height")?, hr);
    if let Some(d) = ctx.field("dam") {
        for (a, b) in h.iter_mut().zip(height_on(d, hr)) {
            *a += b;
        }
    }
    let mut shape = vec![0u32; h.len()];
    if !st.shapes.is_empty() {
        let w = hr.w as usize;
        let res = par::map_chunks(h.len(), 4096, |range| {
            range
                .map(|i| {
                    let p = hr.pixel_center((i % w) as i64, (i / w) as i64);
                    shape_bed(&st.shapes, s.shape_depth, p, h[i])
                })
                .collect::<Vec<_>>()
        });
        for (i, v) in res.into_iter().flatten().enumerate() {
            if let Some((k, b)) = v {
                h[i] = b;
                shape[i] = k as u32 + 1;
            }
        }
    }
    Ok((h, shape))
}

/// Per-pixel result of the tile phase.
#[derive(Clone, Copy, Default)]
struct Px {
    surface: f32,
    depth: f32,
    lake: f32,
    sea: f32,
    stream: f32,
    kind: f32,
    id: f32,
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = Settings::from_params(ctx.p(), ctx.world().sea_level)?;
    let st = ctx
        .global::<WaterState>()
        .ok_or_else(|| NodeError::Contract("water.water_bodies: no prepare state".into()))?;
    let hr = input(ctx, "height")?.region;
    let n = r.pixel_count() as usize;
    if !ctx.level().is_final {
        // A refine level below the request: only the height is read later (cheap).
        let (h, _) = beds(ctx, st, &s, hr)?;
        let h = crop_vec(&h, hr, r)?;
        let z = vec![0.0f32; n];
        ctx.set("height", field_of(FieldKind::Height, r, h.clone())?);
        ctx.set("water_surface", field_of(FieldKind::Height, r, h)?);
        for id in [
            "water_depth",
            "water",
            "lakes",
            "sea",
            "streams",
            "fresh_water",
            "flow",
        ] {
            let k = if id == "water_depth" {
                FieldKind::Height
            } else {
                FieldKind::Mask
            };
            ctx.set(id, field_of(k, r, z.clone())?);
        }
        for id in ["water_type", "shore_distance", "lake_id"] {
            ctx.set(id, field_of(FieldKind::Scalar, r, z.clone())?);
        }
        let masks = mask_set(ctx.masks("masks"), r, Vec::new())?;
        ctx.set("masks", masks);
        return Ok(());
    }
    let band = s.band_at(r.px);
    let bp = band_halo_px(band, r.px) + 1;
    let area = r.expand_px(bp);
    let (bed, shape) = beds(ctx, st, &s, hr)?;
    ctx.cancelled()?;
    let cancel = ctx.cancel_handle();
    let fw = flood::fine_water(&st.coarse, &bed, hr, area, cancel.as_deref())?;
    ctx.cancelled()?;
    let bed_a = crop_vec(&bed, hr, area)?;
    let shape_a = crop_vec(&shape, hr, area)?;
    let bodies = &st.coarse.bodies;
    let n_bodies = bodies.len() as u32;
    let aw = area.w as usize;
    let stop = AtomicBool::new(false);
    let px = r.px;
    let [ox, oy] = area.offset_of(&r).map_or([0, 0], |o| o);
    let (ox, oy) = (ox as usize, oy as usize);
    let rw = r.w as usize;
    // Standing water on the area (for the shore distance) and per pixel values on `r`.
    let standing: Vec<f32> = (0..bed_a.len())
        .map(|i| {
            if shape_a[i] != 0 || fw.body[i] != 0 {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    let rows = par::map_chunks(r.h as usize, 16, |ys| {
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            stop.store(true, Ordering::Relaxed);
            return Vec::new();
        }
        let mut out = Vec::with_capacity(ys.len() * rw);
        for y in ys {
            for x in 0..rw {
                let ai = (y + oy) * aw + x + ox;
                let b = bed_a[ai];
                let mut v = Px {
                    surface: b,
                    ..Px::default()
                };
                if shape_a[ai] != 0 {
                    let k = (shape_a[ai] - 1) as usize;
                    let level = st.shapes[k].level;
                    v.surface = level.max(b);
                    v.depth = (level - b).max(0.0);
                    v.lake = 1.0;
                    v.kind = TYPE_LAKE;
                    v.id = (n_bodies + 1 + k as u32) as f32;
                } else if fw.body[ai] != 0 {
                    let l = fw.body[ai];
                    let level = fw.levels[(l - 1) as usize];
                    v.surface = level.max(b);
                    v.depth = (level - b).max(0.0);
                    if bodies[(l - 1) as usize].kind == BodyKind::Sea {
                        v.sea = 1.0;
                        v.kind = TYPE_SEA;
                    } else {
                        v.lake = 1.0;
                        v.kind = TYPE_LAKE;
                        v.id = l as f32;
                    }
                } else if let Some(g) = &st.streams {
                    let p = r.pixel_center(x as i64, y as i64);
                    if let Some(nr) = g.nearest(p) {
                        let q = nr.attr as f64;
                        let half = 0.5 * s.width_at(q);
                        let c = band_cover(nr.dist, half, px);
                        if c > 0.0 {
                            v.stream = c;
                            v.depth = (s.depth_at(q) as f32) * c;
                            v.surface = b + v.depth;
                            if c >= 0.5 {
                                v.kind = TYPE_RIVER;
                            }
                        }
                    }
                }
                out.push(v);
            }
        }
        out
    });
    if stop.load(Ordering::Relaxed) {
        return Err(NodeError::Cancelled);
    }
    ctx.cancelled()?;
    let v: Vec<Px> = rows.into_iter().flatten().collect();
    if v.len() != n {
        return Err(NodeError::Failed("water.water_bodies: pixel count".into()));
    }
    let col = |f: &dyn Fn(&Px) -> f32| -> Vec<f32> { v.iter().map(f).collect() };
    let standing_f = field_of(FieldKind::Mask, area, standing)?;
    let shore = signed_edt_banded(&standing_f, r, 0.5, band)?;
    let water = field_of(
        FieldKind::Mask,
        r,
        col(&|q| q.lake.max(q.sea).max(q.stream)),
    )?;
    let depth = field_of(FieldKind::Height, r, col(&|q| q.depth))?;
    let fresh = field_of(FieldKind::Mask, r, col(&|q| q.lake.max(q.stream)))?;
    let sea = field_of(FieldKind::Mask, r, col(&|q| q.sea))?;
    let flow = field_of(FieldKind::Mask, r, on_region(&st.flow, r, false))?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![
            ("water", water.clone()),
            ("water_depth", depth.clone()),
            ("fresh_water", fresh.clone()),
            ("sea", sea.clone()),
            ("flow", flow.clone()),
        ],
    )?;
    ctx.set(
        "height",
        field_of(FieldKind::Height, r, crop_vec(&bed, hr, r)?)?,
    );
    ctx.set(
        "water_surface",
        field_of(FieldKind::Height, r, col(&|q| q.surface))?,
    );
    ctx.set("water_depth", depth);
    ctx.set("water", water);
    ctx.set("lakes", field_of(FieldKind::Mask, r, col(&|q| q.lake))?);
    ctx.set("sea", sea);
    ctx.set("streams", field_of(FieldKind::Mask, r, col(&|q| q.stream))?);
    ctx.set("fresh_water", fresh);
    ctx.set(
        "water_type",
        field_of(FieldKind::Scalar, r, col(&|q| q.kind))?,
    );
    ctx.set("flow", flow);
    ctx.set("shore_distance", shore.with_unit(Unit::Metres));
    ctx.set("lake_id", field_of(FieldKind::Scalar, r, col(&|q| q.id))?);
    ctx.set("masks", masks);
    Ok(())
}

/// Water Bodies.
pub struct WaterBodies;

impl Node for WaterBodies {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        match input {
            "height" | "dam" => halo_px() as f64 * px,
            _ => 0.0,
        }
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx)
    }
}
