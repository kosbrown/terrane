//! "Show waves" of Export color image: waves, foam and depth colours on the water of the
//! finished picture (owner's choice of 2026-12-30).
//!
//! The export paints over the whole-world image ([`paint`]); the document does not change. The
//! water comes from a Water Bodies node ([`sources_for`]) and from River Channel nodes:
//!
//! 1. the sea and the lakes get a colour ramp by depth, light at the shore and dark in the deep;
//! 2. the open sea gets a swell of three wave trains, shaded by its slope, with gusts and
//!    whitecaps; large water gets ripples;
//! 3. the coast gets a foam edge and broken crests parallel to the shore; lakes get no surf. A
//!    salt lake has the colours of the sea, but the calm water of a lake and no foam at all;
//! 4. rivers get one blue and a least width.
//!
//! Every length is a share of the image width: a *unit* is 1/[`UNITS`] of the width, so a small
//! and a large picture look the same. The edge of the map is no shore. The planes are quantised
//! and built one after the other, so the extra memory stays far below the picture's own.

use std::collections::{BTreeSet, VecDeque};
use std::f32::consts::TAU;
use std::ops::Range;

use terrane_core::eval::request::CancelToken;
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, NodeId, PortRef};
use terrane_core::ops::{blur, fmath, hash, par};
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;

use super::{
    CONSTANT_TYPE, FINISHED_LOOK, MAP_SHEET_TYPE, MapStyleKind, StyleInputs, WATER_BODIES_TYPE,
    WaterPorts, height_ends, natural::WATER_TINT_TYPE, recipe, srgb,
};

/// Why the switch is off in a document without water.
pub const NO_WATER: &str = "Add Water Bodies first.";
/// Type id of the River Channel node.
const RIVER_CHANNEL_TYPE: &str = "water.river_channel";
/// Type id of the Lava Tint node.
const LAVA_TINT_TYPE: &str = "color.lava_tint";

/// The nodes whose water the export paints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaterSources {
    /// The Water Bodies node (`water_depth`, `water_type`).
    pub bodies: NodeId,
    /// The River Channel nodes above the colour (`water`).
    pub channels: Vec<NodeId>,
    /// The lava and steam masks of the Lava Tint nodes above the colour: both stay over the
    /// water. A Water Tint after a Lava Tint draws its water over the lava, so that lava is not in
    /// the list.
    pub lava: Vec<PortRef>,
}

/// The water of the colour `colour`, or why there is none to paint. `style` is the map style
/// applied to the document; it counts only when its nodes feed the colour. A Map Sheet above the
/// colour is a finished look, too: it draws its own water. Water behind a
/// muted node counts only when the node passes it on.
pub fn sources_for(
    g: &GraphDoc,
    reg: &Registry,
    colour: &PortRef,
    style: Option<MapStyleKind>,
) -> Result<WaterSources, &'static str> {
    let edges = g.edges_with_links();
    let above = nearest_first(g, reg, &edges, colour);
    let of_type = |n: &NodeId, type_id: &str| {
        g.nodes
            .get(n)
            .is_some_and(|d| d.type_id == type_id && !d.bypass)
    };
    if above.iter().any(|n| of_type(n, MAP_SHEET_TYPE))
        || style.is_some_and(|kind| has_finished_look(g, &above, kind))
    {
        return Err(FINISHED_LOOK);
    }
    let bodies = above
        .iter()
        .copied()
        .find(|n| of_type(n, WATER_BODIES_TYPE))
        .or_else(|| {
            // the node nearest to the end of the height chain: in the chain, or on a branch
            let chain = nearest_first(g, reg, &edges, &height_of(g, reg, colour)?);
            chain.into_iter().find_map(|n| {
                if of_type(&n, WATER_BODIES_TYPE) {
                    return Some(n);
                }
                edges
                    .iter()
                    .filter(|e| e.from.node == n && e.to.port == "height")
                    .map(|e| e.to.node)
                    .find(|n| of_type(n, WATER_BODIES_TYPE))
            })
        })
        .ok_or(NO_WATER)?;
    let under_water: BTreeSet<NodeId> = above
        .iter()
        .filter(|n| of_type(n, WATER_TINT_TYPE))
        .flat_map(|n| nearest_first(g, reg, &edges, &PortRef::new(*n, "color")))
        .collect();
    let lava = edges
        .iter()
        .filter(|e| matches!(e.to.port.as_str(), "lava" | "steam") && above.contains(&e.to.node))
        .filter(|e| of_type(&e.to.node, LAVA_TINT_TYPE) && !under_water.contains(&e.to.node))
        .map(|e| e.from.clone())
        .collect();
    let mut channels: Vec<NodeId> = above
        .into_iter()
        .filter(|n| of_type(n, RIVER_CHANNEL_TYPE))
        .collect();
    channels.sort_unstable();
    Ok(WaterSources {
        bodies,
        channels,
        lava,
    })
}

/// The node of `start` and every node whose result it uses, the nearest first. A muted node is
/// not in the list. As in the engine, it passes only the first wire of its primary input on,
/// and only to its primary output.
pub(super) fn nearest_first(
    g: &GraphDoc,
    reg: &Registry,
    edges: &[Edge],
    start: &PortRef,
) -> Vec<NodeId> {
    let mut seen = BTreeSet::new();
    let mut todo = VecDeque::from([start]);
    let mut out = Vec::new();
    while let Some(from) = todo.pop_front() {
        let Some(doc) = g.nodes.get(&from.node) else {
            continue;
        };
        let wires = edges.iter().filter(|e| e.to.node == from.node);
        if doc.bypass {
            let primary = reg.spec(&doc.type_id).and_then(|s| s.primary);
            let Some((input, _)) = primary.filter(|(_, output)| *output == from.port) else {
                continue;
            };
            if seen.insert(from.node) {
                let first = wires.filter(|e| e.to.port == input).min_by_key(|e| e.slot);
                todo.extend(first.map(|e| &e.from));
            }
        } else if seen.insert(from.node) {
            out.push(from.node);
            todo.extend(wires.map(|e| &e.from));
        }
    }
    out
}

/// The height that belongs to the colour `colour`: of the heights that the height Outputs write,
/// the one that the colour reads, or that has the nearest node in common with it. A project can
/// have more than one terrain. Without a common node it is the first one ([`height_end`]).
pub(super) fn height_of(g: &GraphDoc, reg: &Registry, colour: &PortRef) -> Option<PortRef> {
    let edges = g.edges_with_links();
    let above = nearest_first(g, reg, &edges, colour);
    // how far the common node is from the colour and from the height
    let far = |height: &PortRef| {
        let chain = nearest_first(g, reg, &edges, height);
        above
            .iter()
            .enumerate()
            .find_map(|(i, n)| Some((i, chain.iter().position(|c| c == n)?)))
            .unwrap_or((usize::MAX, usize::MAX))
    };
    height_ends(g).min_by_key(far)
}

/// True when nodes of the style `kind` are in `above` and the style draws its own water. The
/// recipe gives each node a note, which tells the style's nodes from the user's.
fn has_finished_look(g: &GraphDoc, above: &[NodeId], kind: MapStyleKind) -> bool {
    if kind == MapStyleKind::Natural {
        return false;
    }
    let node = NodeId(0);
    let chain = recipe(
        kind,
        &StyleInputs {
            height: PortRef::new(node, "height"),
            water: WaterPorts { node },
            world: WorldInfo::default(),
        },
    );
    above.iter().filter_map(|n| g.nodes.get(n)).any(|d| {
        // every style can have the same Constant node
        d.type_id != CONSTANT_TYPE
            && d.note.is_some()
            && chain
                .nodes
                .iter()
                .any(|r| r.type_id == d.type_id && r.note == d.note)
    })
}

/// Values of [`WaterMaps::kind`].
pub const DRY: u8 = 0;
pub const RIVER: u8 = 1;
pub const LAKE: u8 = 2;
pub const SEA: u8 = 3;
pub const SALT_LAKE: u8 = 4;

/// A lake, fresh or salt.
fn is_lake(kind: u8) -> bool {
    kind == LAKE || kind == SALT_LAKE
}

/// The share of a pixel above which a stream or a River Channel makes it a river.
const STREAM_COVER: f32 = 0.3;
const CHANNEL_COVER: f32 = 0.5;

/// The water of the image, one value per pixel in the order of the colour field.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterMaps {
    /// Water depth in metres.
    pub depth: Vec<f32>,
    /// [`DRY`], [`RIVER`], [`LAKE`], [`SEA`] or [`SALT_LAKE`].
    pub kind: Vec<u8>,
}

impl WaterMaps {
    /// From the ports `water_depth`, `water_type` and `streams` of Water Bodies and the masks
    /// `water` of the River Channels, all on the grid of the image. A stream or a channel is a
    /// river where the water type is dry: the type has only streams that cover half a pixel.
    pub fn from_fields(
        depth: &Field,
        kind: &Field,
        streams: &Field,
        channels: &[&Field],
    ) -> Result<Self, String> {
        let size = (depth.w(), depth.h());
        let fits = |f: &Field| (f.w(), f.h()) == size && f.channels == 1;
        if !fits(depth) || !fits(kind) || !fits(streams) || !channels.iter().all(|c| fits(c)) {
            return Err("the water maps do not have the size of the image.".to_string());
        }
        let mut kinds: Vec<u8> = kind
            .data()
            .iter()
            // NaN is dry
            .map(|v| v.round().clamp(0.0, f32::from(SALT_LAKE)) as u8)
            .collect();
        let channels = channels.iter().map(|c| (*c, CHANNEL_COVER));
        for (mask, least) in channels.chain([(streams, STREAM_COVER)]) {
            for (k, &v) in kinds.iter_mut().zip(mask.data()) {
                if *k == DRY && v > least {
                    *k = RIVER;
                }
            }
        }
        Ok(Self {
            depth: depth.data().to_vec(),
            kind: kinds,
        })
    }
}

/// Units across the image width (the recipe was drawn on a picture of 1024 pixels).
const UNITS: f32 = 1024.0;
/// Gaps up to twice this many units between lake pixels, or between a lake and the sea, are
/// water (bars of one or two pixels). Land with no lake near it stays: an islet of a few pixels.
const CLOSE_WATER: f32 = 2.0;
const CLOSE_SEA: f32 = 1.0;
/// Softness of the edge of the sea and the lakes, units (at least [`MIN_EDGE_PX`] pixels).
const EDGE_SIGMA: f32 = 0.6;
const MIN_EDGE_PX: f32 = 0.5;
/// Blur of the depth, units.
const DEPTH_SIGMA: f32 = 3.0;
/// Depth of the darkest colour, in steps of [`DEPTH_STEP_M`].
const DEPTH_STEPS: f32 = 250.0;
const DEPTH_STEP_M: f32 = 2.0;
/// The shore distance is kept up to this share of the width; everything is open water above.
const SHORE_CAP: f32 = 0.0625;
/// A river fades out over this range of distances from its core, units.
const RIVER_FADE: (f32, f32) = (0.1, 2.05);
const RIVER_OPACITY: f32 = 0.92;

const RIVER_COLOUR: [u8; 3] = [0x3f, 0x93, 0xb8];
const FOAM_COLOUR: [u8; 3] = [0xf4, 0xfa, 0xfa];
/// The colour ramps over the logarithm of the depth.
const SEA_RAMP: &[(f32, [u8; 3])] = &[
    (0.0, [0x8f, 0xd0, 0xcf]),
    (0.25, [0x4f, 0xa9, 0xbd]),
    (0.5, [0x2d, 0x7b, 0xa6]),
    (0.75, [0x1c, 0x54, 0x86]),
    (1.0, [0x13, 0x3c, 0x69]),
];
const LAKE_RAMP: &[(f32, [u8; 3])] = &[
    (0.0, [0x8c, 0xcf, 0xe0]),
    (0.3, [0x55, 0xb0, 0xd8]),
    (0.6, [0x2f, 0x86, 0xbd]),
    (1.0, [0x1d, 0x5f, 0x96]),
];

/// The work memory of [`paint`], bytes per pixel (measured at 8192 pixels).
pub const PAINT_BYTES_PER_PX: u64 = 15;

/// Paint the water of `maps` over the linear RGBA image `colour`. Alpha is kept, and so are all
/// bits of pixels away from water. The result does not depend on the number of threads (it runs
/// in the pool of the caller). Maps of another size change nothing. Once `cancel` is set the
/// work stops at the next band of rows, and the image is not complete.
pub fn paint(colour: &mut Field, maps: &WaterMaps, cancel: &CancelToken) {
    let size = Size {
        w: colour.w() as usize,
        h: colour.h() as usize,
    };
    let n = size.w * size.h;
    if n == 0 || colour.channels != 4 || maps.depth.len() != n || maps.kind.len() != n {
        return;
    }
    if maps.kind.iter().all(|&k| k == DRY) {
        return;
    }
    let planes = Planes::new(Job { size, cancel }, maps);
    if cancel.is_cancelled() {
        return;
    }
    let look = Look::new(size);
    let row_len = size.w * 4;
    par::for_rows_mut(colour, |rows, band| {
        if cancel.is_cancelled() {
            return;
        }
        let mut scratch = Scratch::default();
        look.prepare(
            &planes,
            rows.start as usize..rows.end as usize,
            &mut scratch,
        );
        for (k, y) in rows.enumerate() {
            let out = &mut band[k * row_len..(k + 1) * row_len];
            look.paint_row(&planes, y as usize, k, &mut scratch, out);
        }
    });
}

/// Bytes that [`LavaPixels`] needs for each pixel with lava.
pub const LAVA_BYTES_PER_PX: u64 = size_of::<LavaPixel>() as u64;

/// A pixel with lava: its place in the image, its colour without waves and its share of lava.
#[derive(Clone, Copy)]
struct LavaPixel {
    at: u32,
    rgb: [f32; 3],
    lava: f32,
}

/// The lava of the image before [`paint`]: lakes and rivers do not run over lava. Only the
/// pixels with lava are kept, because a copy of the whole image needs 1 GB at 8192 pixels.
pub struct LavaPixels(Vec<LavaPixel>);

impl LavaPixels {
    /// The pixels of the RGBA image `colour` where one of the masks `lava` is above 0. A mask of
    /// another size gives no lava.
    pub fn of(colour: &Field, lava: &[&Field]) -> Self {
        let size = (colour.w(), colour.h());
        let fits = |f: &Field, channels: u8| (f.w(), f.h()) == size && f.channels == channels;
        if lava.is_empty() || !fits(colour, 4) || !lava.iter().all(|f| fits(f, 1)) {
            return Self(Vec::new());
        }
        let pixels = colour.data().chunks_exact(4).enumerate();
        let kept = pixels.filter_map(|(i, px)| {
            // max of NaN and 0 is 0
            let m = lava.iter().fold(0.0_f32, |m, f| m.max(f.data()[i]));
            (m > 0.0).then(|| LavaPixel {
                at: i as u32,
                rgb: [px[0], px[1], px[2]],
                lava: m.min(1.0),
            })
        });
        Self(kept.collect())
    }

    /// The number of pixels with lava.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Put the lava back over the water of `colour`, the painted image.
    pub fn put_back(&self, colour: &mut Field) {
        let data = colour.data_mut();
        for p in &self.0 {
            let px = &mut data[p.at as usize * 4..][..3];
            if p.lava >= 1.0 {
                px.copy_from_slice(&p.rgb);
                continue;
            }
            for (c, o) in px.iter_mut().zip(p.rgb) {
                *c += (o - *c) * p.lava;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Size {
    w: usize,
    h: usize,
}

impl Size {
    /// Pixels per unit.
    fn scale(self) -> f32 {
        self.w as f32 / UNITS
    }
}

/// The size of the planes, and the token that stops the work.
#[derive(Clone, Copy)]
struct Job<'a> {
    size: Size,
    cancel: &'a CancelToken,
}

/// The value of the pixels that are not made after a cancel.
trait Blank: Copy + Send {
    const BLANK: Self;
}

impl Blank for bool {
    const BLANK: Self = false;
}

impl Blank for u16 {
    const BLANK: Self = 0;
}

impl Blank for u32 {
    const BLANK: Self = 0;
}

impl Blank for f32 {
    const BLANK: Self = 0.0;
}

impl<const C: usize> Blank for [f32; C] {
    const BLANK: Self = [0.0; C];
}

/// One value per pixel, stored in bands of rows (the pieces that the threads make).
struct Plane<T> {
    w: usize,
    bands: Vec<Vec<T>>,
}

const BAND: usize = par::BAND_ROWS as usize;

impl<T: Blank> Plane<T> {
    /// `make` gives the values of a band of rows.
    fn new(job: Job<'_>, make: impl Fn(Range<usize>) -> Vec<T> + Sync) -> Self {
        let Size { w, h } = job.size;
        Self {
            w,
            bands: par::map_chunks(h, BAND, |rows| {
                if job.cancel.is_cancelled() {
                    vec![T::BLANK; rows.len() * w]
                } else {
                    make(rows)
                }
            }),
        }
    }

    fn row(&self, y: usize) -> &[T] {
        &self.bands[y / BAND][y % BAND * self.w..][..self.w]
    }
}

/// `v` of 0..1 in 16 bits, and back.
fn pack(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

fn unpack(v: u16) -> f32 {
    f32::from(v) * (1.0 / 65535.0)
}

/// Exact squared distance in pixels from each pixel to the nearest one where `seed(x, y)`
/// holds, at most `cap_px` squared, through `finish`. Outside the image there are no seeds.
/// Felzenszwalb and Huttenlocher (2012), as in `ops::distance`, but with 2 bytes per pixel of
/// work memory: an 8192 pixel image needs it.
fn squared_distance<T: Blank>(
    job: Job<'_>,
    cap_px: f32,
    seed: impl Fn(usize, usize) -> bool + Sync,
    finish: impl Fn(f32) -> T + Sync,
) -> Plane<T> {
    let Size { w, h } = job.size;
    let cap = cap_px.ceil().clamp(1.0, 60_000.0) as u16;
    let far = cap + 1;
    let cap2 = f32::from(cap) * f32::from(cap);
    // the distance to the nearest seed in the column; row x of this plane is column x
    let transposed = Job {
        size: Size { w: h, h: w },
        ..job
    };
    let columns = Plane::new(transposed, |xs| {
        let mut out = vec![far; xs.len() * h];
        let mut run = vec![far; xs.len()];
        for y in 0..h {
            for (k, r) in run.iter_mut().enumerate() {
                *r = if seed(xs.start + k, y) {
                    0
                } else {
                    far.min(*r + 1)
                };
                out[k * h + y] = *r;
            }
        }
        run.fill(far);
        for y in (0..h).rev() {
            for (k, r) in run.iter_mut().enumerate() {
                let o = &mut out[k * h + y];
                *r = if *o == 0 { 0 } else { far.min(*r + 1) };
                *o = (*o).min(*r);
            }
        }
        out
    });
    Plane::new(job, |ys| {
        let rows = ys.len();
        let mut g = vec![far; rows * w];
        for x in 0..w {
            for (k, &v) in columns.row(x)[ys.clone()].iter().enumerate() {
                g[k * w + x] = v;
            }
        }
        let mut out = Vec::with_capacity(rows * w);
        // the lower envelope of parabolas: apex, height at the apex, start
        let mut env: Vec<(i64, i64, f64)> = Vec::with_capacity(w);
        for g in g.chunks_exact(w) {
            env.clear();
            for (q, &d) in g.iter().enumerate().filter(|(_, d)| **d < far) {
                let (q, f) = (q as i64, i64::from(d) * i64::from(d));
                let mut start = f64::NEG_INFINITY;
                while let Some(&(p, fp, sp)) = env.last() {
                    let s = ((f + q * q) - (fp + p * p)) as f64 / (2 * (q - p)) as f64;
                    if s > sp {
                        start = s;
                        break;
                    }
                    env.pop();
                }
                env.push((q, f, start));
            }
            let mut k = 0;
            for x in 0..w {
                while env.get(k + 1).is_some_and(|e| e.2 < x as f64) {
                    k += 1;
                }
                let d2 = env.get(k).map_or(cap2, |&(p, f, _)| {
                    let d = x as i64 - p;
                    ((d * d + f) as f32).min(cap2)
                });
                out.push(finish(d2));
            }
        }
        out
    })
}

fn mask(job: Job<'_>, on: impl Fn(usize, usize) -> bool + Sync) -> Plane<bool> {
    Plane::new(job, |ys| {
        ys.flat_map(|y| (0..job.size.w).map(move |x| (x, y)))
            .map(|(x, y)| on(x, y))
            .collect()
    })
}

/// `wet`, grown and then shrunk by `radius` pixels: closes small gaps. The map edge is no shore.
fn closed(job: Job<'_>, radius: f32, wet: impl Fn(usize, usize) -> bool + Sync) -> Plane<bool> {
    if radius < 1.0 {
        return mask(job, wet);
    }
    let r2 = radius * radius * 1.0001;
    let grown = squared_distance(job, radius + 1.0, wet, |d2| d2 <= r2);
    squared_distance(job, radius + 1.0, |x, y| !grown.row(y)[x], |d2| d2 > r2)
}

/// Gaussian blur of `C` values per pixel with `sigma` pixels, through `finish`. `fill` gives a
/// row of the source; the edge pixels repeat.
fn blurred<const C: usize, T: Blank>(
    job: Job<'_>,
    sigma: f32,
    fill: impl Fn(usize, &mut [[f32; C]]) + Sync,
    finish: impl Fn([f32; C]) -> T + Sync,
) -> Plane<T> {
    let taps = blur::gauss_taps(f64::from(sigma));
    let r = taps.radius as usize;
    let weights = &taps.weights;
    let Size { w, h } = job.size;
    let across = Plane::new(job, |ys| {
        let mut out = vec![[0.0_f32; C]; ys.len() * w];
        let mut src = vec![[0.0_f32; C]; w + 2 * r];
        for (y, out) in ys.zip(out.chunks_exact_mut(w)) {
            fill(y, &mut src[r..r + w]);
            let (first, last) = (src[r], src[r + w - 1]);
            src[..r].fill(first);
            src[r + w..].fill(last);
            for (i, &k) in weights.iter().enumerate() {
                add_taps(out, k, &src[r - i..][..w], &src[r + i..][..w], i == 0);
            }
        }
        out
    });
    Plane::new(job, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        let mut sum = vec![[0.0_f32; C]; w];
        for y in ys {
            sum.fill([0.0; C]);
            for (i, &k) in weights.iter().enumerate() {
                let (lo, hi) = (y.saturating_sub(i), (y + i).min(h - 1));
                add_taps(&mut sum, k, across.row(lo), across.row(hi), i == 0);
            }
            out.extend(sum.iter().map(|&v| finish(v)));
        }
        out
    })
}

/// `out += k * (a + b)`, or `k * a` for the centre tap.
fn add_taps<const C: usize>(
    out: &mut [[f32; C]],
    k: f32,
    a: &[[f32; C]],
    b: &[[f32; C]],
    centre: bool,
) {
    let kb = if centre { 0.0 } else { k };
    for ((o, a), b) in out.iter_mut().zip(a).zip(b) {
        for c in 0..C {
            o[c] += k * a[c] + kb * b[c];
        }
    }
}

/// What the look reads at each pixel.
struct Planes {
    /// Sea; other open water is a lake.
    sea: Plane<bool>,
    /// Which lakes are salt; `None` without salt lakes.
    salt: Option<Plane<bool>>,
    /// Opacity of the open water, packed.
    cover: Plane<u16>,
    /// Place in the colour ramp, packed.
    ramp: Plane<u16>,
    /// Distance to the shore as a share of [`SHORE_CAP`], packed.
    shore: Plane<u16>,
    /// Opacity of the rivers, packed; `None` without rivers.
    river: Option<Plane<u16>>,
}

impl Planes {
    fn new(job: Job<'_>, maps: &WaterMaps) -> Self {
        let (w, s) = (job.size.w, job.size.scale());
        let (open, sea) = open_water(job, maps);
        let ln_deepest = fmath::ln_1p(DEPTH_STEPS);
        let ramp = blurred(
            job,
            DEPTH_SIGMA * s,
            |y, row| {
                let depth = &maps.depth[y * w..(y + 1) * w];
                for ((o, &d), &wet) in row.iter_mut().zip(depth).zip(open.row(y)) {
                    // `max` turns NaN into no depth
                    *o = if wet {
                        [d.max(0.0).clamp(0.0, 1e5), 1.0]
                    } else {
                        [0.0; 2]
                    };
                }
            },
            |[depth, wet]| {
                let d = depth / wet.max(1e-3);
                pack(fmath::ln_1p(d / DEPTH_STEP_M) / ln_deepest)
            },
        );
        let sigma = (EDGE_SIGMA * s).max(MIN_EDGE_PX);
        let cover = blurred(
            job,
            sigma,
            |y, row| {
                for (o, &wet) in row.iter_mut().zip(open.row(y)) {
                    *o = [f32::from(u8::from(wet))];
                }
            },
            |[v]| pack(v),
        );
        // the first pixel of the shore has the same distance in units at every image size
        let (px, half) = (1.0 / w as f32, 0.5 / UNITS);
        let shore = squared_distance(
            job,
            SHORE_CAP * w as f32 + 1.0,
            |x, y| !open.row(y)[x],
            |d2| {
                if d2 == 0.0 {
                    return 0;
                }
                pack(((d2.sqrt() - 0.5) * px + half) / SHORE_CAP)
            },
        );
        Self {
            sea,
            salt: salt_lakes(job, maps),
            cover,
            ramp,
            shore,
            river: rivers(job, maps),
        }
    }
}

/// The open water, and which of it is the sea. Narrow bars of land beside a lake are water of
/// the nearest kind.
fn open_water(job: Job<'_>, maps: &WaterMaps) -> (Plane<bool>, Plane<bool>) {
    let (w, s) = (job.size.w, job.size.scale());
    let kind = |x: usize, y: usize| maps.kind[y * w + x];
    let has_sea = maps.kind.contains(&SEA);
    if !maps.kind.iter().any(|&k| is_lake(k)) {
        let wet = |x: usize, y: usize| kind(x, y) == SEA;
        return (mask(job, wet), mask(job, wet));
    }
    let filled = closed(job, CLOSE_WATER * s, |x, y| kind(x, y) >= LAKE);
    if !has_sea {
        return (filled, mask(job, |_, _| false));
    }
    // a bar between two waters is at most this wide
    let reach = 2.0 * CLOSE_WATER * s;
    let reach2 = reach * reach * 1.0001;
    let to = |of: fn(u8) -> bool| {
        squared_distance(job, reach + 1.0, move |x, y| of(kind(x, y)), |d2| d2)
    };
    let (lake, sea) = (to(is_lake), to(|k| k == SEA));
    let open = mask(job, |x, y| {
        kind(x, y) >= LAKE || (filled.row(y)[x] && lake.row(y)[x] <= reach2)
    });
    drop(filled);
    let nearer = mask(job, |x, y| sea.row(y)[x] < lake.row(y)[x]);
    drop((lake, sea));
    let inner = closed(job, CLOSE_SEA * s, |x, y| kind(x, y) == SEA);
    let sea = mask(job, |x, y| inner.row(y)[x] || nearer.row(y)[x]);
    (open, sea)
}

/// Where the nearest lake is a salt lake; `None` without salt lakes. The open water also covers
/// narrow bars beside a lake, so this is a map of the nearest kind and not of the lakes alone.
fn salt_lakes(job: Job<'_>, maps: &WaterMaps) -> Option<Plane<bool>> {
    if !maps.kind.contains(&SALT_LAKE) {
        return None;
    }
    let w = job.size.w;
    let kind = |x: usize, y: usize| maps.kind[y * w + x];
    let reach = 2.0 * CLOSE_WATER * job.size.scale() + 1.0;
    let to = |of: u8| squared_distance(job, reach, move |x, y| kind(x, y) == of, |d2| d2);
    let (salt, fresh) = (to(SALT_LAKE), to(LAKE));
    Some(mask(job, |x, y| salt.row(y)[x] < fresh.row(y)[x]))
}

/// The opacity of the rivers. A river keeps its width; one narrower than a unit becomes a line
/// that is about two units wide.
fn rivers(job: Job<'_>, maps: &WaterMaps) -> Option<Plane<u16>> {
    if !maps.kind.contains(&RIVER) {
        return None;
    }
    let size = job.size;
    let (w, s) = (size.w, size.scale());
    let river = |x: usize, y: usize| maps.kind[y * w + x] == RIVER;
    // the core: half a unit inside the banks, or the middle line of a narrow river
    let inside = 0.5 * s;
    let depth = squared_distance(job, inside + 2.0, |x, y| !river(x, y), |d2| d2 as u32);
    let core2 = (inside * inside) as u32;
    let core = Plane::new(job, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            let row = depth.row(y);
            let up = depth.row(y.saturating_sub(1));
            let down = depth.row((y + 1).min(size.h - 1));
            let ridge = |v: u32, a: u32, b: u32| v >= a && v >= b && v > a.min(b);
            out.extend((0..w).map(|x| {
                let v = row[x];
                let (left, right) = (row[x.saturating_sub(1)], row[(x + 1).min(w - 1)]);
                v > 0 && (v >= core2 || ridge(v, left, right) || ridge(v, up[x], down[x]))
            }));
        }
        out
    });
    drop(depth);
    let unit = 1.0 / s;
    Some(squared_distance(
        job,
        RIVER_FADE.1 * s + 1.0,
        |x, y| core.row(y)[x],
        |d2| pack(1.0 - smoothstep(RIVER_FADE.0, RIVER_FADE.1, d2.sqrt() * unit)),
    ))
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn linear([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b, _] = srgb(r, g, b);
    [r, g, b]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

/// A colour ramp in linear light.
struct Ramp(Vec<(f32, [f32; 3])>);

impl Ramp {
    fn new(stops: &[(f32, [u8; 3])]) -> Self {
        Self(stops.iter().map(|&(t, c)| (t, linear(c))).collect())
    }

    fn at(&self, t: f32) -> [f32; 3] {
        for pair in self.0.windows(2) {
            let ((a, from), (b, to)) = (pair[0], pair[1]);
            if t <= b {
                return mix(from, to, ((t - a) / (b - a)).max(0.0));
            }
        }
        self.0.last().map_or([0.0; 3], |s| s.1)
    }
}

/// Most values along a side of a noise lattice; a longer image repeats it.
const LATTICE_MAX: usize = 2048;
/// Seed of the noise. The picture of a project never changes.
const NOISE_SEED: u64 = 4;

/// One octave: random values on a lattice, joined by a cubic spline.
struct Octave {
    size: Size,
    /// Spline coefficients, with 3 repeated values at the end of each row.
    coeffs: Vec<f32>,
    amplitude: f32,
    per_unit: f32,
    /// For each image column: the first of 4 coefficients and their weights.
    columns: Vec<(u32, [f32; 4])>,
}

/// Lattice noise in 0..1 on the padded columns of the image: octaves of half the period and
/// half the amplitude.
struct Noise(Vec<Octave>);

impl Noise {
    fn new(frame: &Frame, period: f32, octaves: u32, salt: u32) -> Self {
        let total: f32 = (0..octaves).map(|k| 0.5_f32.powi(k as i32)).sum();
        let octave = |k: u32| {
            let amplitude = 0.5_f32.powi(k as i32);
            let per_unit = 1.0 / (period * amplitude);
            let side = |px: usize| {
                let cells = (px as f32 / frame.size.scale() * per_unit).ceil();
                (cells as usize + 4).min(LATTICE_MAX)
            };
            let size = Size {
                w: side(frame.size.w),
                h: side(frame.size.h),
            };
            let columns = (0..frame.size.w + 2 * frame.pad)
                .map(|x| {
                    let u = frame.units(x as i64 - frame.pad as i64);
                    let (i, weights) = spline_at(u * per_unit + 1.0, size.w);
                    (i as u32, weights)
                })
                .collect();
            Octave {
                size,
                coeffs: spline_lattice(size, salt, k),
                amplitude: amplitude / total,
                per_unit,
                columns,
            }
        };
        Self((0..octaves).map(octave).collect())
    }

    /// The values of the image row at `y` units into `out`; `line` is scratch.
    fn row(&self, y: f32, line: &mut Vec<f32>, out: &mut Vec<f32>) {
        out.clear();
        for o in &self.0 {
            let stride = o.size.w + 3;
            let (j, wy) = spline_at(y * o.per_unit + 1.0, o.size.h);
            line.clear();
            line.resize(stride, 0.0);
            for (k, w) in wy.iter().enumerate() {
                let row = &o.coeffs[(j + k) % o.size.h * stride..][..stride];
                for (l, c) in line.iter_mut().zip(row) {
                    *l += w * o.amplitude * c;
                }
            }
            out.resize(o.columns.len(), 0.0);
            for (v, (i, w)) in out.iter_mut().zip(&o.columns) {
                let c = &line[*i as usize..][..4];
                *v += w[0] * c[0] + w[1] * c[1] + w[2] * c[2] + w[3] * c[3];
            }
        }
    }
}

/// The first coefficient (of a lattice side of `n`, repeated) and the weights at `x`.
fn spline_at(x: f32, n: usize) -> (usize, [f32; 4]) {
    let cell = x.floor();
    let t = x - cell;
    let i = (cell as i64 - 1).rem_euclid(n as i64) as usize;
    let (t2, t3) = (t * t, t * t * t);
    let weights = [
        1.0 - 3.0 * t + 3.0 * t2 - t3,
        4.0 - 6.0 * t2 + 3.0 * t3,
        1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3,
        t3,
    ];
    (i, weights.map(|w| w * (1.0 / 6.0)))
}

/// The coefficients of the cubic spline through random values of 0..1.
fn spline_lattice(size: Size, salt: u32, octave: u32) -> Vec<f32> {
    let Size { w, h } = size;
    let mut v: Vec<f64> = (0..h * w)
        .map(|i| {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            f64::from(hash::hash_unit(NOISE_SEED, salt, x, y, octave))
        })
        .collect();
    let mut line = Vec::new();
    for y in 0..h {
        spline_filter(&mut v, y * w, 1, w, &mut line);
    }
    for x in 0..w {
        spline_filter(&mut v, x, w, h, &mut line);
    }
    let mut out = Vec::with_capacity(h * (w + 3));
    for row in v.chunks_exact(w) {
        out.extend((0..w + 3).map(|x| row[x % w] as f32));
    }
    out
}

/// Turn `n` periodic values into spline coefficients in place (Unser 1999: one causal and one
/// anticausal pass).
fn spline_filter(v: &mut [f64], start: usize, step: usize, n: usize, line: &mut Vec<f64>) {
    /// After this many steps the pole's memory is below the precision of f64.
    const WARM_UP: usize = 32;
    let pole = 3.0_f64.sqrt() - 2.0;
    line.clear();
    line.extend((0..n).map(|i| v[start + i * step]));
    let mut c = 0.0;
    for i in (0..n)
        .rev()
        .cycle()
        .take(WARM_UP)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        c = 6.0 * line[i] + pole * c;
    }
    for x in line.iter_mut() {
        c = 6.0 * *x + pole * c;
        *x = c;
    }
    let mut c = 0.0;
    for i in (0..n)
        .cycle()
        .take(WARM_UP)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        c = pole * (c - line[i]);
    }
    for i in (0..n).rev() {
        c = pole * (c - line[i]);
        v[start + i * step] = c;
    }
}

/// The image as the look sees it: units from the north-west corner, with `pad` more pixels on
/// each side for the slopes.
#[derive(Clone, Copy, Debug)]
struct Frame {
    size: Size,
    /// One unit in pixels (at least one pixel).
    pad: usize,
}

impl Frame {
    /// The position of the centre of pixel `i` (0 is the centre of the first unit).
    fn units(&self, i: i64) -> f32 {
        ((i as f64 + 0.5) * f64::from(UNITS) / self.size.w as f64 - 0.5) as f32
    }

    /// The units of field row `y` (row 0 is the south edge; the look counts from the north).
    fn row_units(&self, y: i64) -> f32 {
        self.units(self.size.h as i64 - 1 - y)
    }
}

/// One wave train of the swell: `weight * sin` of the position along `dir`, in waves.
struct WaveTrain {
    weight: f32,
    dir: [f32; 2],
    waves: f32,
}

impl WaveTrain {
    fn new(length: f32, degrees: f32, weight: f32) -> Self {
        let a = degrees.to_radians();
        Self {
            weight,
            dir: [fmath::cos(a), fmath::sin(a)],
            waves: 1.0 / length,
        }
    }

    fn at(&self, x: f32, y: f32, warp: f32) -> f32 {
        let p = (x * self.dir[0] + y * self.dir[1] + warp) * self.waves;
        self.weight * fmath::sin(TAU * (p - p.floor()))
    }
}

/// The recipe, ready for one image size.
struct Look {
    frame: Frame,
    sea: Ramp,
    lake: Ramp,
    river: [f32; 3],
    foam: [f32; 3],
    swell: [WaveTrain; 3],
    warp: [Noise; 2],
    ripples: Noise,
    gusts: Noise,
    caps: Noise,
    surf: Noise,
    fine: Noise,
    patches: Noise,
}

/// Row buffers of one band. The noise rows have the padded width.
#[derive(Default)]
struct Scratch {
    line: Vec<f32>,
    warp: [Vec<f32>; 2],
    /// Swell and ripples: padded rows of the whole band, one after the other.
    swell: Vec<f32>,
    ripples: Vec<f32>,
    row: Vec<f32>,
    gusts: Vec<f32>,
    caps: Vec<f32>,
    surf: Vec<f32>,
    fine: Vec<f32>,
    patches: Vec<f32>,
}

impl Look {
    fn new(size: Size) -> Self {
        let frame = Frame {
            size,
            pad: (size.scale().round() as usize).max(1),
        };
        let noise =
            |period: f32, octaves: u32, salt: u32| Noise::new(&frame, period, octaves, salt);
        Self {
            sea: Ramp::new(SEA_RAMP),
            lake: Ramp::new(LAKE_RAMP),
            river: linear(RIVER_COLOUR),
            foam: linear(FOAM_COLOUR),
            swell: [
                WaveTrain::new(0.0125, 62.0, 1.0),
                WaveTrain::new(0.0095, 41.0, 0.7),
                WaveTrain::new(0.0155, 88.0, 0.6),
            ],
            warp: [noise(90.0, 3, 1), noise(60.0, 3, 2)],
            ripples: noise(4.5, 2, 9),
            gusts: noise(120.0, 3, 5),
            caps: noise(9.0, 2, 12),
            surf: noise(34.0, 4, 7),
            fine: noise(4.0, 3, 8),
            patches: noise(11.0, 2, 21),
            frame,
        }
    }

    fn padded_width(&self) -> usize {
        self.frame.size.w + 2 * self.frame.pad
    }

    /// The swell and the ripples of the rows `rows` and of `pad` rows around them. A band
    /// without open water needs none.
    fn prepare(&self, planes: &Planes, rows: Range<usize>, s: &mut Scratch) {
        s.swell.clear();
        s.ripples.clear();
        if rows
            .clone()
            .all(|y| planes.cover.row(y).iter().all(|&c| c == 0))
        {
            return;
        }
        let pad = self.frame.pad as i64;
        for y in rows.start as i64 - pad..rows.end as i64 + pad {
            let v = self.frame.row_units(y);
            self.warp[0].row(v, &mut s.line, &mut s.warp[0]);
            self.warp[1].row(v, &mut s.line, &mut s.warp[1]);
            self.ripples.row(v, &mut s.line, &mut s.row);
            s.ripples.extend_from_slice(&s.row);
            let north = v / UNITS;
            for (x, (a, b)) in s.warp[0].iter().zip(&s.warp[1]).enumerate() {
                let east = self.frame.units(x as i64 - pad) / UNITS;
                let (a, b) = ((a - 0.5) * 0.05, (b - 0.5) * 0.03);
                let sum = self.swell[0].at(east, north, a)
                    + self.swell[1].at(east, north, b)
                    + self.swell[2].at(east, north, a - b);
                s.swell.push(sum / 2.3);
            }
        }
    }

    /// Paint field row `y`, the row `k` of the prepared band.
    fn paint_row(&self, planes: &Planes, y: usize, k: usize, s: &mut Scratch, out: &mut [f32]) {
        let cover = planes.cover.row(y);
        let river = planes.river.as_ref().map(|r| r.row(y));
        if cover.iter().any(|&c| c > 0) {
            let v = self.frame.row_units(y as i64);
            self.gusts.row(v, &mut s.line, &mut s.gusts);
            self.caps.row(v, &mut s.line, &mut s.caps);
            self.surf.row(v, &mut s.line, &mut s.surf);
            self.fine.row(v, &mut s.line, &mut s.fine);
            self.patches.row(v, &mut s.line, &mut s.patches);
        } else if river.is_none() {
            return;
        }
        for (x, px) in out.chunks_exact_mut(4).enumerate() {
            let cover = unpack(cover[x]);
            let river = river.map_or(0.0, |r| unpack(r[x])) * (1.0 - cover);
            if cover == 0.0 && river == 0.0 {
                continue;
            }
            let land = [px[0], px[1], px[2]].map(|v| if v.is_finite() { v } else { 0.0 });
            let mut c = mix(land, self.river, river * RIVER_OPACITY);
            if cover > 0.0 {
                c = mix(c, self.open_water(planes, x, y, k, s), cover);
            }
            px[..3].copy_from_slice(&c);
        }
    }

    /// The colour of the sea or a lake at (`x`, `y`).
    fn open_water(&self, planes: &Planes, x: usize, y: usize, k: usize, s: &Scratch) -> [f32; 3] {
        let sea = planes.sea.row(y)[x];
        let salt_lake = !sea && planes.salt.as_ref().is_some_and(|p| p.row(y)[x]);
        let shore = unpack(planes.shore.row(y)[x]) * SHORE_CAP;
        let t = unpack(planes.ramp.row(y)[x]);
        let i = x + self.frame.pad;
        let gust = smoothstep(0.3, 0.75, s.gusts[i]);
        let open = smoothstep(0.012, 0.05, shore);

        let base = if sea || salt_lake {
            self.sea.at(t)
        } else {
            self.lake.at(t)
        };
        let (waves, ripples) = if sea {
            (open * (0.35 + 0.65 * gust), 0.6)
        } else {
            (0.35 * open, 0.8)
        };
        let shade = self.slope(&s.swell, i, k) * 0.95 * waves
            + self.slope(&s.ripples, i, k) * 0.55 * ripples * smoothstep(0.006, 0.02, shore);
        let light = 1.0 + shade.clamp(-0.45, 0.7);
        let water = base.map(|v| v * light);

        let (fine, patches) = (s.fine[i], s.patches[i]);
        let ragged = shore + (fine - 0.5) * 0.0045 + (patches - 0.5) * 0.002;
        let edge = 1.0 - smoothstep(0.0006, 0.0034, ragged);
        let foam = if sea {
            let swell = s.swell[(k + self.frame.pad) * self.padded_width() + i];
            let caps = smoothstep(0.62, 0.95, swell)
                * smoothstep(0.60, 0.72, s.caps[i])
                * smoothstep(0.45, 0.8, gust)
                * open;
            (edge * 0.8).max(surf(shore, s.surf[i], fine, patches) * 0.55) + caps * 0.55
        } else if salt_lake {
            0.0
        } else {
            edge * 0.18
        };
        mix(water, self.foam, foam.clamp(0.0, 0.95))
    }

    /// How much the heights `v` of the band fall to the south-east at the padded column `i` of
    /// its row `k`, per unit (the light comes from the north-west).
    fn slope(&self, v: &[f32], i: usize, k: usize) -> f32 {
        let (w, pad) = (self.padded_width(), self.frame.pad);
        let at = (k + pad) * w + i;
        // the rows of the field go north, so the row below in the picture is one before
        let east = v[at + pad] - v[at - pad];
        let south = v[at - pad * w] - v[at + pad * w];
        -(east + south) * self.frame.size.scale() / (2 * pad) as f32
    }
}

/// Crests along the shore at the distance `shore`: broken lines that fade out seaward.
fn surf(shore: f32, bend: f32, fine: f32, patches: f32) -> f32 {
    const SPACING: f32 = 0.0062;
    let near = smoothstep(0.0015, 0.004, shore) * (1.0 - smoothstep(0.010, 0.022, shore));
    if near == 0.0 {
        return 0.0;
    }
    let phase = shore / SPACING + (bend - 0.5) * 2.2 + (fine - 0.5) * 0.35;
    let crest = (0.5 + 0.5 * fmath::cos(TAU * phase)).powi(4);
    crest * near * smoothstep(0.44, 0.62, patches * 0.65 + fine * 0.35)
}

#[cfg(test)]
mod tests {
    use super::super::tests::registry;
    use super::*;
    use crate::import::{OUTPUT_TYPE, PALETTE_MAP_TYPE};
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::field::FieldKind;
    use terrane_core::graph::NodeDoc;
    use terrane_core::region::Region;

    const LAND: [f32; 4] = [0.2, 0.15, 0.1, 0.75];

    fn image(w: usize, h: usize) -> Field {
        let r = Region::on_grid(16.0, 0, 0, w as u32, h as u32);
        Field::from_fn(FieldKind::Color, r, |_, _, c| LAND[c as usize])
    }

    /// Maps from `f(x, y)` = (kind, depth), with x and y in shares of the width.
    fn maps(w: usize, h: usize, f: impl Fn(f32, f32) -> (u8, f32)) -> WaterMaps {
        let (kind, depth) = (0..w * h)
            .map(|i| {
                let at = |v: usize| (v as f32 + 0.5) / w as f32;
                f(at(i % w), at(i / w))
            })
            .unzip();
        WaterMaps { depth, kind }
    }

    /// A round island with a lake and a river in the sea; the sea is deep at the map edge.
    fn island(x: f32, y: f32) -> (u8, f32) {
        let r = (x - 0.5).hypot(y - 0.5);
        if r > 0.3 {
            (SEA, (r - 0.3) * 3000.0)
        } else if (x - 0.5).hypot(y - 0.4) < 0.08 {
            (LAKE, 20.0)
        } else if (y - 0.6).abs() < 0.002 {
            (RIVER, 1.0)
        } else {
            (DRY, 0.0)
        }
    }

    fn painted(w: usize, h: usize, m: &WaterMaps) -> Field {
        let mut f = image(w, h);
        paint(&mut f, m, &CancelToken::new());
        f
    }

    fn rgb(f: &Field, x: usize, y: usize) -> [f32; 3] {
        std::array::from_fn(|c| f.get(x as u32, y as u32, c as u8).expect("inside"))
    }

    fn mean(px: impl Iterator<Item = [f32; 3]>) -> [f32; 3] {
        let (mut sum, mut n) = ([0.0_f64; 3], 0.0);
        for p in px {
            (0..3).for_each(|c| sum[c] += f64::from(p[c]));
            n += 1.0;
        }
        assert!(n > 0.0);
        sum.map(|v| (v / n) as f32)
    }

    /// The pixels of a picture with their place in shares of the width.
    fn pixels(f: &Field) -> impl Iterator<Item = (f32, f32, [f32; 3])> + '_ {
        let (w, h) = (f.w() as usize, f.h() as usize);
        (0..w * h).map(move |i| {
            let at = |v: usize| (v as f32 + 0.5) / w as f32;
            (at(i % w), at(i / w), rgb(f, i % w, i / w))
        })
    }

    /// A graph of nodes (type, note) and wires (from, to, input of to).
    fn graph(
        nodes: &[(&str, Option<&str>)],
        wires: &[(usize, usize, &str)],
    ) -> (GraphDoc, Vec<NodeId>) {
        let mut g = GraphDoc::new();
        let ids: Vec<NodeId> = nodes
            .iter()
            .map(|(type_id, note)| {
                let mut n = NodeDoc::new(type_id);
                n.note = note.map(str::to_string);
                g.add_node(n)
            })
            .collect();
        for &(from, to, input) in wires {
            g.connect(Edge {
                from: PortRef::new(ids[from], "out"),
                to: PortRef::new(ids[to], input),
                slot: 0,
            })
            .expect("wire");
        }
        (g, ids)
    }

    #[test]
    fn water_behind_a_muted_node_counts_only_when_the_node_passes_it_on() {
        let nodes = [
            (WATER_BODIES_TYPE, None),
            (RIVER_CHANNEL_TYPE, None),
            (RIVER_CHANNEL_TYPE, None),
            ("basic.mask_blend", None),
            ("color.water_tint", None),
        ];
        let wires = [(0, 4, "color"), (1, 3, "a"), (2, 3, "b")];
        let (mut g, ids) = graph(&nodes, &wires);
        let blend = |port: &str| Edge {
            from: PortRef::new(ids[3], port),
            to: PortRef::new(ids[4], "water_depth"),
            slot: 0,
        };
        g.connect(blend("height")).expect("wire");
        let reg = registry();
        let colour = PortRef::new(ids[4], "color");
        let channels = |g: &GraphDoc| sources_for(g, &reg, &colour, None).expect("water").channels;
        assert_eq!(channels(&g), [ids[1], ids[2]]);
        g.nodes.get_mut(&ids[3]).expect("node").bypass = true;
        assert_eq!(channels(&g), [ids[1]], "the primary input");
        g.edges.retain(|e| e.from.port != "height");
        g.connect(blend("mask")).expect("wire");
        assert_eq!(channels(&g), [], "another output of a muted node is zero");
    }

    #[test]
    fn the_lava_of_every_lava_tint_above_the_colour_is_found() {
        let (mut g, ids) = graph(
            &[
                (WATER_BODIES_TYPE, None),
                ("landform.lava_flow", None),
                (LAVA_TINT_TYPE, None),
                (LAVA_TINT_TYPE, None),
            ],
            &[
                (0, 2, "color"),
                (1, 2, "lava"),
                (1, 2, "steam"),
                (1, 3, "lava"),
            ],
        );
        let reg = registry();
        let colour = PortRef::new(ids[2], "color");
        // the second Lava Tint does not feed the colour
        let found = sources_for(&g, &reg, &colour, None).expect("water");
        assert_eq!(found.lava, vec![PortRef::new(ids[1], "out"); 2]);
        // a muted Lava Tint passes the colour on and draws no lava (needs the installed node)
        g.nodes.get_mut(&ids[2]).expect("node").bypass = true;
        let found = sources_for(&g, &reg, &colour, None).expect("water");
        assert!(found.lava.is_empty());
    }

    /// Order Palette Map, Lava Tint, Water Tint: the user's water lies over the lava.
    #[test]
    fn lava_under_a_later_water_tint_does_not_come_back_over_the_waves() {
        let nodes = [
            (WATER_BODIES_TYPE, None),
            ("landform.lava_flow", None),
            (LAVA_TINT_TYPE, None),
            (WATER_TINT_TYPE, None),
            (LAVA_TINT_TYPE, None),
        ];
        let wires = [
            (1, 2, "lava"),
            (2, 3, "color"),
            (0, 3, "water_depth"),
            (3, 4, "color"),
            (1, 4, "lava"),
        ];
        let (g, ids) = graph(&nodes, &wires);
        let reg = registry();
        let lava = |i: usize| {
            let colour = PortRef::new(ids[i], "color");
            sources_for(&g, &reg, &colour, None).expect("water").lava
        };
        assert_eq!(lava(3), []);
        // a second Lava Tint after the water shows its lava
        assert_eq!(lava(4), [PortRef::new(ids[1], "out")]);
    }

    #[test]
    fn the_height_of_a_colour_is_that_of_its_own_terrain() {
        let nodes = [
            ("basic.noise", None),
            ("basic.noise", None),
            ("erosion.thermal_erosion", None),
            ("color.palette_map", None),
            ("color.palette_map", None),
            ("color.palette_map", None),
        ];
        // terrain A is node 0; terrain B is node 1 and its erosion 2
        let (mut g, ids) = graph(
            &nodes,
            &[(1, 2, "height"), (0, 3, "value"), (2, 4, "value")],
        );
        for i in [0, 2] {
            let out = g.add_node(crate::import::output_node("height", "h", [0.0, 0.0]));
            g.connect(Edge {
                from: PortRef::new(ids[i], "out"),
                to: PortRef::new(out, "height"),
                slot: 0,
            })
            .expect("wire");
        }
        let reg = registry();
        let height = |g: &GraphDoc, i: usize| {
            let from = height_of(g, &reg, &PortRef::new(ids[i], "out")).expect("height");
            ids.iter().position(|n| *n == from.node)
        };
        assert_eq!(height(&g, 3), Some(0));
        assert_eq!(height(&g, 4), Some(2));
        // no height of its own: the first one
        assert_eq!(height(&g, 5), Some(0));
        // a colour of the ground before the erosion belongs to the same terrain
        g.edges.retain(|e| e.to.node != ids[4]);
        g.connect(Edge {
            from: PortRef::new(ids[1], "out"),
            to: PortRef::new(ids[4], "value"),
            slot: 0,
        })
        .expect("wire");
        assert_eq!(height(&g, 4), Some(2));
    }

    #[test]
    fn a_colour_without_water_uses_the_water_of_the_height() {
        let nodes = [
            ("basic.noise", None),
            (WATER_BODIES_TYPE, None),
            ("basic.blur", None),
            (OUTPUT_TYPE, None),
            (PALETTE_MAP_TYPE, None),
        ];
        let reg = registry();
        // in the height chain, and on a branch of it
        for wires in [
            [
                (0, 1, "height"),
                (1, 2, "height"),
                (2, 3, "height"),
                (0, 4, "value"),
            ],
            [
                (0, 2, "height"),
                (2, 1, "height"),
                (2, 3, "height"),
                (0, 4, "value"),
            ],
        ] {
            let (g, ids) = graph(&nodes, &wires);
            let want = WaterSources {
                bodies: ids[1],
                channels: vec![],
                lava: vec![],
            };
            let colour = PortRef::new(ids[4], "color");
            assert_eq!(sources_for(&g, &reg, &colour, None), Ok(want), "{wires:?}");
        }
    }

    #[test]
    fn the_water_above_the_colour_comes_first() {
        let reg = registry();
        let nodes = [
            ("basic.noise", None),
            (RIVER_CHANNEL_TYPE, None),
            (WATER_BODIES_TYPE, None),
            ("color.water_tint", None),
            (WATER_BODIES_TYPE, None),
        ];
        let wires = [
            (0, 1, "height"),
            (1, 2, "height"),
            (2, 3, "water_depth"),
            (0, 4, "height"),
        ];
        let (mut g, ids) = graph(&nodes, &wires);
        let colour = PortRef::new(ids[3], "color");
        let want = WaterSources {
            bodies: ids[2],
            channels: vec![ids[1]],
            lava: vec![],
        };
        assert_eq!(sources_for(&g, &reg, &colour, None), Ok(want));
        // the other Water Bodies does not read a height Output, so it does not count
        g.nodes.get_mut(&ids[2]).expect("node").bypass = true;
        assert_eq!(sources_for(&g, &reg, &colour, None), Err(NO_WATER));
    }

    #[test]
    fn a_finished_style_counts_only_when_it_feeds_the_colour() {
        let reg = registry();
        let inputs = StyleInputs {
            height: PortRef::new(NodeId(7), "height"),
            water: WaterPorts { node: NodeId(8) },
            world: WorldInfo::default(),
        };
        let chain = recipe(MapStyleKind::OldMap, &inputs);
        let last = &chain.nodes[chain.out.0];
        let nodes = [
            (WATER_BODIES_TYPE, None),
            (last.type_id.as_str(), last.note.as_deref()),
            (last.type_id.as_str(), None),
        ];
        let (g, ids) = graph(&nodes, &[(0, 1, "a"), (0, 2, "a")]);
        let of = |i: usize, style| sources_for(&g, &reg, &PortRef::new(ids[i], "color"), style);
        assert_eq!(of(1, Some(MapStyleKind::OldMap)), Err(FINISHED_LOOK));
        assert!(of(1, Some(MapStyleKind::Natural)).is_ok());
        assert!(of(1, None).is_ok());
        // a node of the user, while the style is somewhere else
        assert!(of(2, Some(MapStyleKind::OldMap)).is_ok());
    }

    #[test]
    fn dry_pixels_keep_their_bits_and_alpha_is_kept() {
        const N: usize = 256;
        let f = painted(N, N, &maps(N, N, island));
        let mut dry = 0;
        for (i, px) in f.data().chunks_exact(4).enumerate() {
            assert_eq!(px[3].to_bits(), LAND[3].to_bits());
            assert!(px.iter().all(|v| v.is_finite()));
            let near = |d: i32| {
                let (x, y) = ((i % N) as i32, (i / N) as i32);
                (-d..=d).any(|dy| {
                    (-d..=d).any(|dx| {
                        let at = |v: i32| (v as f32 + 0.5) / N as f32;
                        island(at(x + dx), at(y + dy)).0 != DRY
                    })
                })
            };
            if !near(3) {
                dry += 1;
                assert_eq!(px, LAND, "pixel {i}");
            } else if !near(0) {
                continue;
            } else {
                assert_ne!(px, LAND, "wet pixel {i}");
            }
        }
        assert!(dry > 1000);
    }

    #[test]
    fn the_thread_count_does_not_change_a_bit() {
        let (w, h) = (300, 170);
        let m = maps(w, h, island);
        let run = |threads| {
            let pool = EvalPool::new("water-test", threads, 0).expect("pool");
            pool.install(|| painted(w, h, &m))
        };
        assert!(run(1).bits_eq(&run(4)));
    }

    #[test]
    fn lava_stays_over_the_water() {
        let n = 128;
        let before = image(n, n);
        let mut f = painted(n, n, &maps(n, n, island));
        let wet = f.clone();
        let r = Region::on_grid(16.0, 0, 0, n as u32, n as u32);
        // lava on the left half, half of it on the next 8 columns; NaN is no lava
        let lava = Field::from_fn(FieldKind::Mask, r, |x, _, _| match x {
            0..64 => 1.0,
            64..72 => 0.5,
            72..80 => f32::NAN,
            _ => 0.0,
        });
        let kept = LavaPixels::of(&before, &[&lava]);
        assert_eq!(kept.len(), 72 * n, "only the pixels with lava");
        kept.put_back(&mut f);
        for y in 0..n {
            for x in 0..n {
                let (now, dry, water) = (rgb(&f, x, y), rgb(&before, x, y), rgb(&wet, x, y));
                match x {
                    0..64 => assert_eq!(now, dry, "lava at {x}, {y}"),
                    64..72 => {
                        for c in 0..3 {
                            assert!((now[c] - 0.5 * (dry[c] + water[c])).abs() < 1e-6);
                        }
                    }
                    _ => assert_eq!(now, water, "no lava at {x}, {y}"),
                }
            }
        }
        // a mask of another size changes nothing
        let mut same = wet.clone();
        let small = Field::filled(FieldKind::Mask, Region::on_grid(16.0, 0, 0, 8, 8), 1.0);
        LavaPixels::of(&before, &[&small]).put_back(&mut same);
        assert_eq!(same.data(), wet.data());
    }

    #[test]
    fn a_cancelled_paint_changes_nothing() {
        let (w, h) = (300, 170);
        let cancel = CancelToken::new();
        cancel.cancel();
        let mut f = image(w, h);
        paint(&mut f, &maps(w, h, island), &cancel);
        assert!(f.bits_eq(&image(w, h)));
    }

    #[test]
    fn a_cancel_stops_each_plane() {
        let cancel = CancelToken::new();
        let job = Job {
            size: Size { w: 8, h: 4 * BAND },
            cancel: &cancel,
        };
        let pool = EvalPool::new("water-test", 1, 0).expect("pool");
        let made = std::sync::atomic::AtomicUsize::new(0);
        let plane = pool.install(|| {
            Plane::new(job, |rows| {
                made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                cancel.cancel();
                vec![7_u16; rows.len() * 8]
            })
        });
        assert_eq!(made.into_inner(), 1, "one band, then the cancel");
        assert_eq!(plane.row(4 * BAND - 1), [0; 8]);
    }

    #[test]
    fn the_open_sea_has_waves_and_whitecaps() {
        const N: usize = 1024;
        // one depth and no shore, so the colour ramp, the foam edge and the surf are constant
        let f = painted(N, N, &maps(N, N, |_, _| (SEA, 100.0)));
        let px: Vec<[f32; 3]> = pixels(&f).map(|p| p.2).collect();
        let mut blue: Vec<f32> = px.iter().map(|p| p[2]).collect();
        blue.sort_by(f32::total_cmp);
        let (dark, light) = (blue[N * N / 20], blue[N * N * 19 / 20]);
        assert!(light > dark * 1.25, "swell: {dark} to {light}");
        // a whitecap adds red; the light of the waves scales all channels
        let base = linear_sea(100.0);
        let caps = px.iter().filter(|p| p[0] > base[0] * 1.7 + 0.03).count();
        let share = caps as f32 / px.len() as f32;
        assert!((0.0005..0.05).contains(&share), "whitecaps: {share}");
    }

    /// The colour of a calm sea of the depth `m`.
    fn linear_sea(m: f32) -> [f32; 3] {
        Ramp::new(SEA_RAMP).at(fmath::ln_1p(m / DEPTH_STEP_M) / fmath::ln_1p(DEPTH_STEPS))
    }

    #[test]
    fn an_islet_stays_and_a_bar_beside_a_lake_is_water_of_the_nearest_kind() {
        const N: usize = 256;
        // at 1 unit = 1 px: sea with islets of 4 x 4 and 1 x 1, and a lake behind a bar of 3
        let size = Size { w: 1024, h: N };
        let kind = |x: usize, y: usize| match (x, y) {
            (20..24, 20..24) | (40, 40) => DRY,
            (500..503, _) => DRY,
            (503.., _) => LAKE,
            _ => SEA,
        };
        let m = WaterMaps {
            depth: vec![20.0; size.w * N],
            kind: (0..size.w * N)
                .map(|i| kind(i % size.w, i / size.w))
                .collect(),
        };
        let cancel = CancelToken::new();
        let job = Job {
            size,
            cancel: &cancel,
        };
        let (open, sea) = open_water(job, &m);
        for y in 0..N {
            for x in 0..size.w {
                let islet = x < 500 && kind(x, y) == DRY;
                assert_eq!(open.row(y)[x], !islet, "open ({x}, {y})");
                if !islet {
                    assert_eq!(sea.row(y)[x], x < 501, "sea ({x}, {y})");
                }
            }
        }
        // without a lake, too
        let only_sea = WaterMaps {
            kind: m.kind.iter().map(|&k| k.min(1) * SEA).collect(),
            depth: m.depth,
        };
        assert!(!open_water(job, &only_sea).0.row(22)[22]);
    }

    #[test]
    fn the_map_edge_is_no_shore() {
        const N: usize = 512;
        // sea everywhere, all of it shallow: only the edge could make foam
        let f = painted(N, N, &maps(N, N, |_, _| (SEA, 10.0)));
        let border = |x: f32, y: f32| x.min(y).min(1.0 - x).min(1.0 - y) < 0.004;
        let edge = mean(pixels(&f).filter(|p| border(p.0, p.1)).map(|p| p.2));
        let inner = mean(pixels(&f).filter(|p| !border(p.0, p.1)).map(|p| p.2));
        for c in 0..3 {
            assert!((edge[c] - inner[c]).abs() < 0.03, "{edge:?} {inner:?}");
        }
    }

    /// The mean red of a ring of the round water `kind` between two distances from its shore.
    /// Foam is the only red in the water.
    fn red_ring(f: &Field, from: f32, to: f32) -> f32 {
        let ring = pixels(f).filter(|&(x, y, _)| {
            let shore = 0.3 - (x - 0.5).hypot(y - 0.5);
            shore > from && shore < to
        });
        mean(ring.map(|p| p.2))[0]
    }

    #[test]
    fn the_sea_has_foam_and_surf_and_a_lake_has_none() {
        const N: usize = 1024;
        let round = |kind: u8| {
            let m = maps(N, N, move |x, y| {
                let wet = (x - 0.5).hypot(y - 0.5) < 0.3;
                if wet { (kind, 12.0) } else { (DRY, 0.0) }
            });
            painted(N, N, &m)
        };
        let (sea, lake) = (round(SEA), round(LAKE));
        // the foam edge, the surf, and water behind the surf
        let rings = |f: &Field| {
            [(0.0, 0.0015), (0.004, 0.010), (0.024, 0.030)].map(|(a, b)| red_ring(f, a, b))
        };
        let (s, l) = (rings(&sea), rings(&lake));
        assert!(s[0] > s[2] + 0.3, "foam edge {s:?}");
        assert!(s[1] > s[2] + 0.02, "surf {s:?}");
        assert!((l[1] - l[2]).abs() < 0.005, "no surf {l:?}");
        assert!(l[0] < l[2] + 0.2, "thin edge {l:?}");
    }

    /// A salt lake has the colour of the sea, without its surf and without any foam.
    #[test]
    fn a_salt_lake_is_a_calm_sea_without_foam() {
        const N: usize = 1024;
        let round = |kind: u8| {
            let m = maps(N, N, move |x, y| {
                let wet = (x - 0.5).hypot(y - 0.5) < 0.3;
                if wet { (kind, 12.0) } else { (DRY, 0.0) }
            });
            painted(N, N, &m)
        };
        let (salt, lake) = (round(SALT_LAKE), round(LAKE));
        let ring = |f: &Field, a, b| red_ring(f, a, b);
        let middle = |f: &Field| {
            mean(
                pixels(f)
                    .filter(|p| (p.0 - 0.5).hypot(p.1 - 0.5) < 0.2)
                    .map(|p| p.2),
            )
        };
        let (got, want) = (middle(&salt), linear_sea(12.0));
        assert!(
            (0..3).all(|c| (got[c] - want[c]).abs() < 0.02),
            "{got:?} {want:?}"
        );
        assert!(
            (middle(&lake)[2] - got[2]).abs() > 0.05,
            "not the colour of a lake"
        );
        let (edge, surf, open) = (
            ring(&salt, 0.0015, 0.003),
            ring(&salt, 0.004, 0.010),
            ring(&salt, 0.024, 0.030),
        );
        assert!((surf - open).abs() < 0.005, "surf {surf} {open}");
        assert!((edge - open).abs() < 0.02, "foam {edge} {open}");
    }

    /// Salt and fresh lakes in one picture keep their own colours, with and without a sea.
    #[test]
    fn a_salt_lake_beside_a_lake_and_the_sea_keeps_its_colour() {
        const N: usize = 512;
        for with_sea in [false, true] {
            let m = maps(N, N, move |x, y| {
                if (x - 0.25).hypot(y - 0.5) < 0.12 {
                    (SALT_LAKE, 30.0)
                } else if (x - 0.6).hypot(y - 0.5) < 0.12 {
                    (LAKE, 30.0)
                } else if with_sea && x > 0.85 {
                    (SEA, 30.0)
                } else {
                    (DRY, 0.0)
                }
            });
            let f = painted(N, N, &m);
            let at = |cx: f32| {
                mean(
                    pixels(&f)
                        .filter(|p| (p.0 - cx).hypot(p.1 - 0.5) < 0.05)
                        .map(|p| p.2),
                )
            };
            let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|c| (a[c] - b[c]).abs() < 0.03);
            assert!(
                near(at(0.25), linear_sea(30.0)),
                "sea {with_sea}: {:?}",
                at(0.25)
            );
            assert!(
                !near(at(0.6), linear_sea(30.0)),
                "sea {with_sea}: {:?}",
                at(0.6)
            );
        }
    }

    #[test]
    fn deep_sea_is_darker_than_shallow_sea() {
        const N: usize = 256;
        let f = painted(
            N,
            N,
            &maps(N, N, |x, _| (SEA, if x < 0.5 { 3.0 } else { 400.0 })),
        );
        let side = |deep: bool| {
            let of = pixels(&f).filter(|p| if deep { p.0 > 0.6 } else { p.0 < 0.4 });
            mean(of.map(|p| p.2))
        };
        let (shallow, deep) = (side(false), side(true));
        assert!(
            (0..3).all(|c| deep[c] < shallow[c] * 0.6),
            "{shallow:?} {deep:?}"
        );
    }

    #[test]
    fn small_and_large_pictures_have_the_same_look() {
        let look = |n: usize| {
            let f = painted(n, n, &maps(n, n, island));
            let all = mean(pixels(&f).map(|p| p.2));
            let deep = mean(pixels(&f).filter(|p| p.0.max(p.1) > 0.9).map(|p| p.2));
            let lake = mean(
                pixels(&f)
                    .filter(|p| (p.0 - 0.5).hypot(p.1 - 0.4) < 0.07)
                    .map(|p| p.2),
            );
            [all, deep, lake]
        };
        let small = look(256);
        for n in [512, 1024] {
            for (a, b) in small.iter().zip(look(n)) {
                for c in 0..3 {
                    assert!((a[c] - b[c]).abs() < 0.012, "{n} px: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_thin_river_has_the_same_width_in_a_large_picture() {
        /// Blue-green cover of a line, in units of the width.
        fn width(n: usize, line_px: usize) -> f32 {
            let (h, mid) = (n / 8, n / 16);
            let river = |i: usize| (mid..mid + line_px).contains(&(i / n));
            let m = WaterMaps {
                depth: vec![1.0; n * h],
                kind: (0..n * h).map(|i| u8::from(river(i))).collect(),
            };
            let f = painted(n, h, &m);
            let full = (linear(RIVER_COLOUR)[2] - LAND[2]) * RIVER_OPACITY;
            let sum: f32 = (0..h).map(|y| rgb(&f, n / 2, y)[2] - LAND[2]).sum();
            sum / full / (n as f32 / UNITS)
        }
        let line = width(1024, 1);
        assert!((1.6..2.2).contains(&line), "{line}");
        for (n, px, want) in [(4096, 1, line), (4096, 3, line), (4096, 12, line + 2.0)] {
            let got = width(n, px);
            assert!(
                (got - want).abs() < 0.3,
                "{px} px of {n}: {got}, not {want}"
            );
        }
        assert!((width(1024, 3) - line - 2.0).abs() < 0.1);
    }

    #[test]
    fn images_that_are_not_square() {
        for (w, h) in [(400, 100), (100, 400), (1, 50), (50, 1), (1, 1), (33, 65)] {
            let m = maps(w, h, |x, _| if x < 0.4 { (DRY, 0.0) } else { (SEA, 50.0) });
            let f = painted(w, h, &m);
            assert!(f.all_finite(), "{w} x {h}");
            assert_ne!(rgb(&f, w - 1, h - 1), rgb(&image(w, h), 0, 0), "{w} x {h}");
        }
    }

    #[test]
    fn a_dry_map_and_maps_of_another_size_change_nothing() {
        let before = image(64, 40);
        assert!(painted(64, 40, &maps(64, 40, |_, _| (DRY, 5.0))).bits_eq(&before));
        assert!(painted(64, 40, &maps(32, 40, |_, _| (SEA, 5.0))).bits_eq(&before));
    }

    #[test]
    fn a_depth_that_is_not_a_number_is_safe() {
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, f32::MAX];
        let mut m = maps(128, 128, island);
        for (i, d) in m.depth.iter_mut().enumerate().filter(|(i, _)| i % 7 == 0) {
            *d = bad[i / 7 % bad.len()];
        }
        assert!(painted(128, 128, &m).all_finite());
        m.depth.fill(f32::NAN);
        assert!(painted(128, 128, &m).all_finite());
    }

    #[test]
    fn maps_from_fields_add_channels_as_rivers() {
        let r = Region::on_grid(1.0, 0, 0, 5, 1);
        let field = |kind, v: [f32; 5]| Field::from_vec(kind, r, 1, &v).expect("field");
        let depth = field(FieldKind::Height, [0.0, 1.0, 2.0, 3.0, 0.0]);
        let kind = field(FieldKind::Scalar, [0.0, 0.0, 4.0, 3.0, f32::NAN]);
        let channel = field(FieldKind::Mask, [0.5, 0.6, 1.0, 1.0, 0.0]);
        let none = field(FieldKind::Mask, [0.0; 5]);
        let m = WaterMaps::from_fields(&depth, &kind, &none, &[&channel]).expect("maps");
        assert_eq!(m.kind, [DRY, RIVER, SALT_LAKE, SEA, DRY]);
        // a stream narrower than half a pixel is a river
        let streams = field(FieldKind::Mask, [0.29, 0.31, 1.0, 1.0, 0.45]);
        let m = WaterMaps::from_fields(&depth, &kind, &streams, &[]).expect("maps");
        assert_eq!(m.kind, [DRY, RIVER, SALT_LAKE, SEA, RIVER]);
        assert_eq!(m.depth, depth.data());
        let small = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 4, 1));
        assert!(WaterMaps::from_fields(&depth, &kind, &none, &[&small]).is_err());
    }

    #[test]
    fn the_noise_goes_through_its_lattice_values() {
        let size = Size { w: 9, h: 7 };
        let c = spline_lattice(size, 3, 0);
        for y in 0..size.h {
            let (j, wy) = spline_at(y as f32, size.h);
            for x in 0..size.w {
                let (i, wx) = spline_at(x as f32, size.w);
                let v: f32 = (0..16)
                    .map(|k| wy[k / 4] * wx[k % 4] * c[(j + k / 4) % size.h * 12 + i + k % 4])
                    .sum();
                let want = hash::hash_unit(NOISE_SEED, 3, x as i64, y as i64, 0);
                assert!((v - want).abs() < 1e-5, "({x}, {y}): {v} {want}");
            }
        }
    }

    #[test]
    fn distances_are_exact_and_capped() {
        let size = Size { w: 41, h: 37 };
        let cancel = CancelToken::new();
        let job = Job {
            size,
            cancel: &cancel,
        };
        let seed = |x: usize, y: usize| hash::hash_unit(1, 0, x as i64, y as i64, 0) > 0.985;
        let d = squared_distance(job, 9.0, seed, |d2| d2);
        for y in 0..size.h {
            for x in 0..size.w {
                let mut best = 81.0_f32;
                for (sx, sy) in (0..size.h).flat_map(|sy| (0..size.w).map(move |sx| (sx, sy))) {
                    if seed(sx, sy) {
                        let (dx, dy) = (sx as f32 - x as f32, sy as f32 - y as f32);
                        best = best.min(dx * dx + dy * dy);
                    }
                }
                assert_eq!(d.row(y)[x], best, "({x}, {y})");
            }
        }
    }

    /// The largest export. Run it alone:
    /// `cargo test -p terrane-app-core --release -- --ignored paints_the_largest --nocapture`.
    #[test]
    #[ignore = "needs 3 GB of memory; prints the time"]
    fn paints_the_largest_image() {
        const N: usize = 8192;
        let m = maps(N, N, island);
        let mut f = image(N, N);
        for threads in [1, 4] {
            let pool = EvalPool::new("water-test", threads, 0).expect("pool");
            let before = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            let t = std::time::Instant::now();
            pool.install(|| paint(&mut f, &m, &CancelToken::new()));
            println!("{threads} threads: {:.1} s", t.elapsed().as_secs_f64());
            let after = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            for (when, s) in [("before", before), ("after", after)] {
                for l in s
                    .lines()
                    .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"))
                {
                    println!("{when} {l}");
                }
            }
        }
        assert!(f.all_finite());
    }
}
