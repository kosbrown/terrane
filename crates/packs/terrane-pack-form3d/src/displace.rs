//! `form3d.volume_displace`: 2.7D displacement (plan 3.10).
//!
//! The height field is read as a triangle mesh with one vertex per pixel centre. Each vertex is
//! moved along the smoothed surface normal by a 3D noise (or a triplanar pattern) read at the
//! vertex's 3D position. The moved triangles are drawn from above into a max-z buffer: only the
//! top surface is kept. Where the moved surface folds over itself (overhangs), the `overhang`
//! mask shows the gap between the top layer and the lowest layer under it.
//!
//! **Tiles.** Every vertex, normal and noise value depends only on world positions and the input
//! inside the halo, and the drawing uses world pixel coordinates, so a tile has the same bits as
//! the same part of a whole request.
//!
//! **Every pixel is written.** A vertex moves sideways by at most the amplitude `A`. The mesh
//! covers the request region grown by `ceil(A / px) + 2` pixels, so its moved border stays more
//! than a pixel outside the request region, and a continuous moved mesh covers everything
//! inside its moved border. The edge test is inclusive and every edge is computed in one
//! canonical vertex order, so two triangles that share an edge leave no crack between them. The
//! node reports `uncovered_px` (always 0 in the tests) and would write the input height there.

use crate::common::{
    Cancel, finite, int_in, metres, metres_log, offset_in, px_of, ratio, seed_of, smooth64,
};
use crate::noise3::{Fbm3, Mode3, wpos3};
use crate::pattern::{self, KINDS, Kind, Pattern};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::{blur, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

const SOURCES: &[(&str, &str)] = &[("noise", "3D noise"), ("pattern", "Pattern")];

const IS_PATTERN: Cond = Cond::Is {
    param: "source",
    value: CondValue::Enum("pattern"),
};
const IS_NOISE: Cond = Cond::Is {
    param: "source",
    value: CondValue::Enum("noise"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "source",
        "Source",
        ParamKind::Enum {
            options: SOURCES,
            default: "noise",
        },
    )
    .help("What moves the surface: a 3D noise, or a pattern projected from three sides.")
    .ui(UiHint::Segmented),
    metres("amplitude", "Amplitude", (0.0, 2000.0), (0.0, 80.0), 12.0)
        .help("Largest distance a point of the surface moves, in metres. 0 gives the input back.")
        .mutation(0.2),
    metres_log("scale", "Scale", (1.0, 1.0e5), (16.0, 2000.0), 80.0)
        .help("Size of the largest noise features in metres.")
        .visible_when(IS_NOISE)
        .mutation(0.15),
    crate::common::int("octaves", "Octaves", 1, 8, 3)
        .help("Number of noise layers. More layers add finer detail.")
        .visible_when(IS_NOISE),
    ratio("roughness", "Roughness", (0.0, 1.0), 0.5)
        .help("How strong each finer noise layer is.")
        .visible_when(IS_NOISE)
        .mutation(0.15),
    ParamSpec::new(
        "pattern",
        "Pattern",
        ParamKind::Enum {
            options: KINDS,
            default: "cells",
        },
    )
    .help("The pattern projected onto the surface.")
    .visible_when(IS_PATTERN)
    .ui(UiHint::Dropdown),
    metres_log("pattern_size", "Pattern size", (1.0, 1.0e5), (16.0, 2000.0), 160.0)
        .help("Size of one pattern tile in metres.")
        .visible_when(IS_PATTERN),
    crate::common::int("count", "Count", 1, 64, 4)
        .help("Number of pattern cells across one tile.")
        .visible_when(IS_PATTERN),
    metres("smoothing", "Normal smoothing", (0.0, 200.0), (0.0, 40.0), 8.0)
        .help("Blur radius in metres for the surface direction. More smoothing moves the surface in calmer directions.")
        .mutation(0.2),
    ratio("steep_only", "Steep only", (0.0, 1.0), 0.5)
        .help("1 moves only steep slopes and cliffs; 0 moves flat ground the same as cliffs.")
        .mutation(0.2),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another random noise."),
];

const INPUTS: &[InputSpec] = &[InputSpec::new("height", "Height", PortKind::Height)];
const OUTPUTS: &[OutputSpec] = &[
    OutputSpec::new("height", "Height", PortKind::Height),
    OutputSpec::new("overhang", "Overhang", PortKind::Mask),
];

/// The spec of Volume Displace.
pub static SPEC: NodeSpec = NodeSpec {
    help: "Moves the surface in 3D along its direction by a noise or a pattern, then keeps the \
           top surface as seen from above. Steep slopes move sideways, so cliffs get bulges and \
           hollows. The overhang mask shows where the moved surface folds over itself.",
    params: PARAMS,
    inputs: INPUTS,
    outputs: OUTPUTS,
    locality: Locality::Halo,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 680.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 6,
    },
    ..NodeSpec::new("form3d.volume_displace", "Volume Displace", "form3d")
};

/// What moves the vertices.
#[derive(Clone, Debug)]
pub enum Source {
    Noise(Fbm3),
    Pattern { pattern: Pattern, size: f64 },
}

/// The settings of a Volume Displace node.
#[derive(Clone, Debug)]
pub struct DisplaceOp {
    pub amplitude: f64,
    pub smoothing: f64,
    pub steep_only: f64,
    pub source: Source,
}

/// The pixel counts of a request at pixel size `px`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    /// Largest sideways move in pixels (ceil).
    pub move_px: u32,
    /// Vertex ring around the request region: `move_px + 2`.
    pub mesh_px: u32,
    /// Blur halo of the normal smoothing.
    pub blur_px: u32,
}

impl Margins {
    /// The whole halo in pixels: mesh ring, one pixel for the slope, blur halo.
    pub fn halo_px(&self) -> u32 {
        self.mesh_px + 1 + self.blur_px
    }
}

impl DisplaceOp {
    /// The settings from normalised params and the world seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let seed = seed_of(p, world_seed)?;
        let source = match p.choice("source")? {
            "noise" => Source::Noise(Fbm3::new(
                NoiseKey::new(seed, 0xD15B_0001),
                Mode3::Standard,
                finite(p, "scale")?,
                int_in(p, "octaves", 1, 8)? as u32,
                2.0,
                finite(p, "roughness")?,
            )?),
            "pattern" => {
                let size = finite(p, "pattern_size")?;
                if size <= 0.0 {
                    return Err(NodeError::bad_param("pattern_size", "must be positive"));
                }
                Source::Pattern {
                    pattern: Pattern {
                        kind: Kind::from_id(p.choice("pattern")?)?,
                        count: int_in(p, "count", 1, 64)? as u32,
                        groove: 0.05,
                        bevel: 1.0,
                        jitter: 0.3,
                        key: NoiseKey::new(seed, 0xD15B_0002),
                    },
                    size,
                }
            }
            other => {
                return Err(NodeError::bad_param(
                    "source",
                    format!("unknown source `{other}`"),
                ));
            }
        };
        Ok(Self {
            amplitude: finite(p, "amplitude")?.max(0.0),
            smoothing: finite(p, "smoothing")?.max(0.0),
            steep_only: finite(p, "steep_only")?.clamp(0.0, 1.0),
            source,
        })
    }

    /// The margins at pixel size `px`.
    pub fn margins(&self, px: f64) -> Margins {
        let move_px = px_of(self.amplitude, px);
        Margins {
            move_px,
            mesh_px: move_px + 2,
            blur_px: blur::halo_px(self.smoothing, px),
        }
    }

    /// The signed displacement in `[-1, 1]` at the 3D point `(x, y, z)` metres with the unit
    /// normal `n`.
    pub fn value(&self, x: f64, y: f64, z: f64, n: [f64; 3]) -> f64 {
        match &self.source {
            Source::Noise(f) => f64::from(f.eval(wpos3(x, y, z))),
            Source::Pattern { pattern, size } => {
                // triplanar: the pattern seen along x, y and z, weighted by the normal
                let w = n.map(|c| {
                    let a = c * c;
                    a * a
                });
                let sum = w[0] + w[1] + w[2];
                if sum <= 0.0 {
                    return 0.0;
                }
                let t = |a: f64| a.rem_euclid(*size) / size;
                let px = pattern::sample(pattern, t(y), t(z)).height;
                let py = pattern::sample(pattern, t(x), t(z)).height;
                let pz = pattern::sample(pattern, t(x), t(y)).height;
                ((w[0] * px + w[1] * py + w[2] * pz) / sum * 2.0 - 1.0).clamp(-1.0, 1.0)
            }
        }
    }

    /// The moved vertex `(X, Y, Z)` (X, Y in world pixel units, Z metres) of the pixel centre at
    /// world pixel `(vx, vy)` with height `h` and smoothed slope `(gx, gy)` (metres per metre).
    pub fn vertex(&self, px: f64, vx: i64, vy: i64, h: f32, g: [f64; 2]) -> [f64; 3] {
        let x = vx as f64 + 0.5;
        let y = vy as f64 + 0.5;
        let h = f64::from(h);
        if self.amplitude <= 0.0 {
            return [x, y, h];
        }
        let len = (g[0] * g[0] + g[1] * g[1] + 1.0).sqrt();
        let n = [-g[0] / len, -g[1] / len, 1.0 / len];
        let side = (n[0] * n[0] + n[1] * n[1]).sqrt();
        let weight = 1.0 - self.steep_only * (1.0 - smooth64(0.25, 0.7, side));
        let d = self.amplitude * weight * self.value(x * px, y * px, h, n);
        [x + n[0] * d / px, y + n[1] * d / px, h + n[2] * d]
    }
}

/// A moved vertex with its canonical order key (world pixel index, row-major from the south).
#[derive(Clone, Copy, Debug)]
struct Vtx {
    p: [f64; 3],
    key: (i64, i64),
}

/// Orientation of `p` against the edge `a -> b`, computed in the canonical order of the two
/// vertices, so the shared edge of two triangles gives exactly opposite values.
#[inline]
fn edge(a: &Vtx, b: &Vtx, p: [f64; 2]) -> f64 {
    let o =
        |a: &[f64; 3], b: &[f64; 3]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    if a.key <= b.key {
        o(&a.p, &b.p)
    } else {
        -o(&b.p, &a.p)
    }
}

/// The result of drawing the moved mesh onto a band of rows.
struct Band<'a> {
    top: &'a mut [f32],
    bot: &'a mut [f32],
    hit: &'a mut [bool],
    /// World pixel of the band's pixel (0, 0).
    ox: i64,
    oy: i64,
    w: usize,
    h: usize,
}

impl Band<'_> {
    fn triangle(&mut self, a: &Vtx, b: &Vtx, c: &Vtx) {
        let area = edge(b, c, [a.p[0], a.p[1]]);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let s = area.signum();
        let min_x = a.p[0].min(b.p[0]).min(c.p[0]);
        let max_x = a.p[0].max(b.p[0]).max(c.p[0]);
        let min_y = a.p[1].min(b.p[1]).min(c.p[1]);
        let max_y = a.p[1].max(b.p[1]).max(c.p[1]);
        // pixel centres i + 0.5 inside [min, max]
        let x0 = ((min_x - 0.5).ceil() as i64 - self.ox).max(0);
        let x1 = ((max_x - 0.5).floor() as i64 - self.ox).min(self.w as i64 - 1);
        let y0 = ((min_y - 0.5).ceil() as i64 - self.oy).max(0);
        let y1 = ((max_y - 0.5).floor() as i64 - self.oy).min(self.h as i64 - 1);
        for y in y0..=y1 {
            let py = (self.oy + y) as f64 + 0.5;
            for x in x0..=x1 {
                let p = [(self.ox + x) as f64 + 0.5, py];
                let w0 = edge(b, c, p) * s;
                let w1 = edge(c, a, p) * s;
                let w2 = edge(a, b, p) * s;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = ((w0 * a.p[2] + w1 * b.p[2] + w2 * c.p[2]) / (area * s)) as f32;
                let i = y as usize * self.w + x as usize;
                if self.hit[i] {
                    self.top[i] = self.top[i].max(z);
                    self.bot[i] = self.bot[i].min(z);
                } else {
                    self.top[i] = z;
                    self.bot[i] = z;
                    self.hit[i] = true;
                }
            }
        }
    }
}

/// The Volume Displace node.
pub struct VolumeDisplace;

impl Node for VolumeDisplace {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        match DisplaceOp::new(p, 0) {
            Ok(op) => f64::from(op.margins(px).halo_px()) * px,
            Err(_) => 0.0,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = DisplaceOp::new(ctx.p(), ctx.world().seed)?;
        let r = ctx.region();
        let m = op.margins(r.px);
        let src = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?
            .clone();
        let cancel = Cancel(ctx.cancel_handle());
        let mesh = r.expand_px(m.mesh_px);
        let slope_r = mesh.expand_px(1);
        offset_in(&src, &slope_r.expand_px(m.blur_px), "height")?;
        let smooth = if op.smoothing > 0.0 {
            blur::gaussian(&src, slope_r, op.smoothing)?
        } else {
            src.crop(&slope_r)?
        };
        ctx.cancelled()?;
        let verts = moved_vertices(&op, &src, &smooth, mesh, &cancel)?;
        let reach = i64::from(m.move_px) + 2;
        let (mut top, bot, miss) = rasterize_mesh(&verts, mesh, r, reach, src.unit, &cancel);
        cancel.check()?;
        ctx.cancelled()?;
        let (over, uncovered) = fill_uncovered_and_overhang(&mut top, &bot, &miss, &src, &op)?;
        ctx.stat("uncovered_px", uncovered as f64);
        ctx.set("height", top);
        ctx.set("overhang", over);
        Ok(())
    }
}

/// Rows per parallel chunk of the vertex pass.
const VERTEX_CHUNK_ROWS: usize = 8;
/// A gap between the top and the bottom of the moved surface of this share of the amplitude
/// counts as a full overhang.
const OVERHANG_SCALE_OF_AMPLITUDE: f64 = 0.25;

/// The moved vertices, one per pixel centre of the `mesh` region, row by row. `smooth` is the
/// smoothed height on `mesh` grown by one pixel (for the gradient).
fn moved_vertices(
    op: &DisplaceOp,
    src: &Field,
    smooth: &Field,
    mesh: Region,
    cancel: &Cancel,
) -> Result<Vec<Vtx>, NodeError> {
    let px = mesh.px;
    let (mw, mh) = (mesh.w as usize, mesh.h as usize);
    let [mx0, my0] = mesh.world_px();
    let [so_x, so_y] = offset_in(src, &mesh, "height")?;
    let sw = src.region.w as usize;
    let bw = smooth.region.w as usize;
    let sdata = src.data();
    let bdata = smooth.data();
    let verts: Vec<Vtx> = par::map_chunks(mh, VERTEX_CHUNK_ROWS, |range| {
        let mut out = Vec::with_capacity(range.len() * mw);
        for b in range {
            if cancel.is_set() {
                return out;
            }
            for a in 0..mw {
                let h = sdata[(so_y + b) * sw + so_x + a];
                let bi = (b + 1) * bw + a + 1;
                let gx = f64::from(bdata[bi + 1] - bdata[bi - 1]) / (2.0 * px);
                let gy = f64::from(bdata[bi + bw] - bdata[bi - bw]) / (2.0 * px);
                let (vx, vy) = (mx0 + a as i64, my0 + b as i64);
                out.push(Vtx {
                    p: op.vertex(px, vx, vy, h, [gx, gy]),
                    key: (vy, vx),
                });
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    cancel.check()?;
    if verts.len() != mw * mh {
        return Err(NodeError::Failed("volume_displace: vertex count".into()));
    }
    Ok(verts)
}

/// Draws the moved mesh band by band: the top and bottom height of the surface over each
/// pixel of `r`, and 1 where no triangle covers the pixel. Each band draws the quads whose
/// vertices can move `reach` pixels into its rows.
fn rasterize_mesh(
    verts: &[Vtx],
    mesh: Region,
    r: Region,
    reach: i64,
    unit: Unit,
    cancel: &Cancel,
) -> (Field, Field, Field) {
    let (mw, mh) = (mesh.w as usize, mesh.h as usize);
    let my0 = mesh.world_px()[1];
    let w = r.w as usize;
    let [ox, oy] = r.world_px();
    let mut top = Field::new(FieldKind::Height, r).with_unit(unit);
    let mut bot = Field::new(FieldKind::Height, r);
    let mut miss = Field::new(FieldKind::Mask, r);
    par::for_rows_mut_n(&mut [&mut top, &mut bot, &mut miss], |rows, bands| {
        let [tb, bb, mb] = bands else { return };
        if cancel.is_set() {
            return;
        }
        let nrows = rows.len();
        let mut hit = vec![false; nrows * w];
        let band_oy = oy + i64::from(rows.start);
        let mut band = Band {
            top: tb,
            bot: bb,
            hit: &mut hit,
            ox,
            oy: band_oy,
            w,
            h: nrows,
        };
        let q0 = (band_oy - reach - my0).max(0) as usize;
        let q1 = ((band_oy + nrows as i64 + reach - my0).max(0) as usize).min(mh - 1);
        for qb in q0..q1 {
            for qa in 0..mw - 1 {
                let v00 = &verts[qb * mw + qa];
                let v10 = &verts[qb * mw + qa + 1];
                let v01 = &verts[(qb + 1) * mw + qa];
                let v11 = &verts[(qb + 1) * mw + qa + 1];
                band.triangle(v00, v10, v11);
                band.triangle(v00, v11, v01);
            }
        }
        for (i, h) in hit.iter().enumerate() {
            mb[i] = if *h { 0.0 } else { 1.0 };
        }
    });
    (top, bot, miss)
}

/// Uncovered pixels (none expected) take the input height; elsewhere the overhang is the gap
/// between top and bottom over [`OVERHANG_SCALE_OF_AMPLITUDE`] of the amplitude. Returns the
/// overhang mask and the number of uncovered pixels.
fn fill_uncovered_and_overhang(
    top: &mut Field,
    bot: &Field,
    miss: &Field,
    src: &Field,
    op: &DisplaceOp,
) -> Result<(Field, u64), NodeError> {
    let r = top.region;
    let w = r.w as usize;
    let sw = src.region.w as usize;
    let sdata = src.data();
    let [io_x, io_y] = offset_in(src, &r, "height")?;
    let mut uncovered = 0u64;
    let scale = (OVERHANG_SCALE_OF_AMPLITUDE * op.amplitude).max(1e-6) as f32;
    let mut over = Field::new(FieldKind::Mask, r);
    for y in 0..r.h as usize {
        for x in 0..w {
            let i = y * w + x;
            if miss.data()[i] > 0.0 {
                uncovered += 1;
                top.data_mut()[i] = sdata[(io_y + y) * sw + io_x + x];
                over.data_mut()[i] = 0.0;
            } else {
                let gap = top.data()[i] - bot.data()[i];
                over.data_mut()[i] = (gap / scale).clamp(0.0, 1.0);
            }
        }
    }
    Ok((over, uncovered))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;
    use terrane_core::world::WorldInfo;

    fn hill(r: Region) -> Field {
        // a steep cone with a cliff band, plus small bumps
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let [ox, oy] = r.world_px();
            let (cx, cy) = (
                (ox + x as i64) as f32 * r.px as f32,
                (oy + y as i64) as f32 * r.px as f32,
            );
            let (dx, dy) = (cx - 200.0, cy - 150.0);
            let d = (dx * dx + dy * dy).sqrt();
            let cliff = if d < 90.0 { 60.0 } else { 0.0 };
            (300.0 - 1.4 * d).max(0.0) + cliff + 3.0 * ((cx * 0.05) as i32 % 3) as f32
        })
    }

    fn run(params: &Params, r: Region) -> (MemBackend, Field) {
        let w = WorldInfo::default();
        let plan = plan_inputs(
            &VolumeDisplace,
            &Params::normalize(PARAMS, params).unwrap(),
            r,
            &w,
        );
        let src = hill(plan[0].region);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(params)
            .unwrap()
            .input("height", src.clone());
        b.run(&VolumeDisplace).unwrap();
        (b, src)
    }

    fn uncovered(b: &MemBackend) -> f64 {
        b.stats()
            .iter()
            .find(|(k, _)| *k == "uncovered_px")
            .map(|(_, v)| *v)
            .unwrap()
    }

    #[test]
    fn amplitude_zero_gives_the_input() {
        let r = Region::on_grid(2.0, 3, -5, 150, 140);
        for source in ["noise", "pattern"] {
            let p = Params::defaults(PARAMS)
                .with("amplitude", ParamValue::Float(0.0))
                .with("source", ParamValue::Enum(source.into()));
            let (b, src) = run(&p, r);
            let out = b.output_field("height").unwrap();
            let want = src.crop(&r).unwrap();
            for (a, w) in out.data().iter().zip(want.data()) {
                assert!((a - w).abs() <= 1e-4, "{a} {w}");
            }
            assert_eq!(uncovered(&b), 0.0);
            assert!(
                b.output_field("overhang")
                    .unwrap()
                    .data()
                    .iter()
                    .all(|v| *v == 0.0)
            );
        }
    }

    #[test]
    fn every_pixel_is_written_up_to_the_halo() {
        let r = Region::on_grid(2.0, 0, 0, 200, 160);
        for (amp, steep, source, smoothing) in [
            (12.0, 0.5, "noise", 8.0),
            (60.0, 0.0, "noise", 0.0),
            (150.0, 1.0, "noise", 30.0),
            (40.0, 0.0, "pattern", 4.0),
            (120.0, 0.3, "pattern", 0.0),
        ] {
            let p = Params::defaults(PARAMS)
                .with("amplitude", ParamValue::Float(amp))
                .with("steep_only", ParamValue::Float(steep))
                .with("smoothing", ParamValue::Float(smoothing))
                .with("scale", ParamValue::Float(30.0))
                .with("source", ParamValue::Enum(source.into()));
            let (b, _) = run(&p, r);
            assert_eq!(uncovered(&b), 0.0, "{amp} {source}");
            assert!(b.output_field("height").unwrap().all_finite());
        }
    }

    #[test]
    fn large_moves_fold_into_overhangs() {
        let r = Region::on_grid(2.0, 0, 0, 200, 160);
        let p = Params::defaults(PARAMS)
            .with("amplitude", ParamValue::Float(60.0))
            .with("scale", ParamValue::Float(40.0))
            .with("smoothing", ParamValue::Float(2.0));
        let (b, src) = run(&p, r);
        let over = b.output_field("overhang").unwrap();
        let n = over.data().iter().filter(|v| **v > 0.5).count();
        assert!(n > 0, "no overhangs");
        let out = b.output_field("height").unwrap();
        let want = src.crop(&r).unwrap();
        let diff: f32 = out
            .data()
            .iter()
            .zip(want.data())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff / out.data().len() as f32 > 1.0);
    }

    #[test]
    fn tiles_equal_the_whole() {
        let whole = Region::on_grid(2.0, 10, 20, 90, 80);
        let p = Params::defaults(PARAMS)
            .with("amplitude", ParamValue::Float(30.0))
            .with("scale", ParamValue::Float(40.0));
        let (b, _) = run(&p, whole);
        let all = b.output_field("height").unwrap().clone();
        for t in [
            Region::on_grid(2.0, 10, 20, 37, 41),
            Region::on_grid(2.0, 47, 61, 53, 39),
        ] {
            let (bt, _) = run(&p, t);
            let part = bt.output_field("height").unwrap();
            assert!(part.bits_eq(&all.crop(&t).unwrap()));
        }
    }

    #[test]
    fn shared_edges_are_exact_opposites() {
        let a = Vtx {
            p: [0.3, 0.1, 0.0],
            key: (0, 0),
        };
        let b = Vtx {
            p: [7.9, 3.3, 0.0],
            key: (0, 1),
        };
        for q in [[1.0, 1.0], [4.1, 1.7], [-3.0, 9.0]] {
            assert_eq!(edge(&a, &b, q), -edge(&b, &a, q));
        }
    }

    #[test]
    fn halo_covers_the_mesh() {
        let p = Params::normalize(PARAMS, &Params::defaults(PARAMS)).unwrap();
        let op = DisplaceOp::new(&p, 0).unwrap();
        let m = op.margins(4.0);
        assert_eq!(m.move_px, 3);
        assert_eq!(m.mesh_px, 5);
        assert_eq!(
            VolumeDisplace.halo_m(&p, 4.0, "height"),
            f64::from(m.halo_px()) * 4.0
        );
    }
}
